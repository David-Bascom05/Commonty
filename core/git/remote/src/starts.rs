// What started a run and who (docs/design/ci.md, The run page): a signed note
// beside the runs' records, one a dispatch, written with the run's first
// record. A run's record itself has no room for it: an older app and an older
// box read that format exactly, and neither reads this folder.

use crate::dispatch::JobSpec;
use crate::record::{hex, id_of, Key};
use crate::repo::{area, locate, Fresh};
use crate::signed::{encode, newest, Record};
use crate::storage::Storage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// What started a run, as the run list and the run page show it
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct By {
    /// GitHub's name of the event: "push", "pull_request", "schedule"
    pub event: String,
    /// the branch or tag
    pub branch: String,
    /// the username it was started by
    pub actor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<u64>,
}

impl By {
    pub fn of(spec: &JobSpec) -> By {
        By {
            event: spec.event.clone(),
            branch: spec.branch.clone(),
            actor: spec.context.github["actor"].as_str().unwrap_or("").into(),
            pull: spec.pull,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    pub owner: Key,
    pub repo: String,
    pub commit: String,
    pub workflow: String,
    /// later for a later dispatch: the newest of a commit and workflow counts
    pub run_id: u64,
    pub by: By,
}

// a branch may be as long as git lets it, a workflow's path as a record's
const MOST_TEXT: usize = 1024;

impl Record for Start {
    const DIR: &'static str = "starts";
    fn owner(&self) -> Key {
        self.owner
    }
    fn repo(&self) -> &str {
        &self.repo
    }
    fn name(&self) -> String {
        format!("{}\0{}", self.commit, self.workflow)
    }
    fn seq(&self) -> u64 {
        self.run_id
    }
    fn objects(&self) -> Vec<(String, u64)> {
        vec![]
    }
    fn renamed(&self, to: &str) -> Self {
        Start { repo: to.into(), ..self.clone() }
    }
    fn shape_ok(&self) -> bool {
        let text = |s: &str| s.len() <= MOST_TEXT && !s.chars().any(char::is_control);
        self.commit.len() == 40
            && self.commit.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && [&self.workflow, &self.by.event, &self.by.branch, &self.by.actor].iter().all(|s| text(s))
    }
}

/// Written beside the record of one of the run's jobs. Every job of a run
/// says the same bytes, so only the first writes them
pub fn keep(c: &mut dyn Storage, repo: &str, spec: &JobSpec, fresh: &Fresh) -> Result<(), String> {
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let start = Start {
        owner: c.owner(),
        repo: repo.into(),
        commit: spec.commit.clone(),
        workflow: spec.workflow.clone(),
        run_id: spec.run_id,
        by: By::of(spec),
    };
    if !start.shape_ok() {
        return Err("what started the run is not a note's shape".into());
    }
    let b = encode(&start, c.device_key().as_ref())?;
    let name = hex(&id_of(&b));
    let mut a = area(c, repo, public);
    if a.names(Start::DIR).contains(&name) {
        return Ok(());
    }
    a.put_all(None, &[(format!("{}/{name}", Start::DIR), b)])?;
    a.done()
}

/// What started each run, by commit and workflow; a run of before these
/// notes has none
pub fn list(c: &mut dyn Storage, repo: &str) -> BTreeMap<(String, String), By> {
    let (owner, signers, public) = (c.owner(), c.signers(), locate(c, repo).1);
    newest::<Start>(area(c, repo, public).as_mut(), &owner, repo, &signers)
        .into_values()
        .map(|s| ((s.commit, s.workflow), s.by))
        .collect()
}

/// The first line of each commit's message, of the commits this device has
pub fn messages(bare: &std::path::Path, commits: &BTreeSet<String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let all: Vec<&String> = commits.iter().filter(|c| c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit())).collect();
    if !bare.is_dir() {
        return out;
    }
    // as many as a command line holds on every system
    for some in all.chunks(500) {
        let said = crate::gitcli::Git::at(bare)
            .cmd()
            .args(["log", "--no-walk=unsorted", "--ignore-missing", "--encoding=UTF-8", "--format=%H %s"])
            .args(some)
            .arg("--")
            .output();
        let Ok(o) = said else { continue };
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some((commit, subject)) = line.split_once(' ') {
                out.insert(commit.into(), subject.chars().take(300).collect());
            }
        }
    }
    out
}
