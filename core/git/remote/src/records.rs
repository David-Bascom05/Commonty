// A member's repositories as another app on the device links to them
// (projects.md, Integrations, Git): by their opaque ids, with the branches,
// pull requests and issues of those it asks for. Read from the signed
// records, checked here; a repository is never copied for it.

use crate::app::Local;
use crate::collabapp::{checks_json, own, text};
use crate::record::{hex, Meta};
use crate::repo::{self, Loaded};
use crate::storage::Storage;
use crate::talk;
use commonty_git_core::collab::{Kind, Thread};
use commonty_git_view::Repo;
use serde_json::{json, Value};

// of a pull request, the commits read for the issues they name
const COMMITS: usize = 50;

/// Every repository: its id (none before its first issue), name and default
/// branch; and with `held`, what those in `ids` hold. One whose records could
/// not be read whole has no `held`: what was read of it before stands
pub fn read(c: &mut dyn Storage, local: &Local, ids: &[String]) -> Result<Value, String> {
    let all = repo::list_seen(c, Some(&local.dir.join("kept")));
    let mut out = Vec::new();
    for m in all {
        let id = m.rid.map(|r| hex(&r));
        let mut v = json!({ "id": id, "repo": m.repo, "name": format!("{}/{}", local.username, m.repo), "defaultBranch": m.default_branch });
        if id.is_some_and(|i| ids.contains(&i)) {
            match held(c, local, &m) {
                Ok(h) => v["held"] = h,
                Err(e) => eprintln!("git: {}: its records are not read whole: {e}", m.repo),
            }
        }
        out.push(v);
    }
    Ok(json!(out))
}

fn held(c: &mut dyn Storage, local: &Local, m: &Meta) -> Result<Value, String> {
    let rid = m.rid.ok_or("it has no id")?;
    // what others wrote in a public one comes from the site alone: without
    // its answer the list would lack theirs
    let served = match (&local.site, m.public) {
        (Some(site), true) => talk::fetch(site, &local.username, &m.repo)?,
        _ => vec![],
    };
    let h = own(c, local, &m.repo, rid, m.public, served);
    let (owner, signers, kept) = (c.owner(), c.signers(), local.kept(&m.repo));
    let tips = Loaded::load_seen(repo::area(c, &m.repo, m.public).as_mut(), &owner, &m.repo, &signers, Some(&kept)).with_kept(&kept, &owner, &m.repo, &signers);
    let branches: Vec<String> = tips.listing().into_iter().filter_map(|(r, _)| r.strip_prefix("refs/heads/").map(str::to_string)).collect();
    let checks = crate::checks::list(c, &m.repo).unwrap_or_default();
    // the copy, where this device has one
    let copy = Repo::open(&local.bare(&m.repo)).ok();
    let shown = || h.fold.threads.iter().filter(|t| t.hidden != 2);
    let pulls: Vec<Value> = shown().filter(|t| t.kind == Kind::Pull).map(|t| pull(t, &checks, copy.as_ref())).collect();
    let issues: Vec<Value> = shown().filter(|t| t.kind == Kind::Issue).map(|t| json!({ "number": t.number, "title": text(&t.title), "open": t.state == 0 })).collect();
    Ok(json!({ "branches": branches, "pulls": pulls, "issues": issues }))
}

fn pull(t: &Thread, checks: &[commonty_ci_workflow::checks::Check], copy: Option<&Repo>) -> Value {
    let open = t.merged.is_none() && t.state == 0;
    let state = match () {
        _ if t.merged.is_some() => "merged",
        _ if !open => "closed",
        _ if t.draft => "draft",
        _ if !t.reviewers.is_empty() => "review",
        _ => "open",
    };
    let last = t.revisions.last().map(|r| (hex(&r.head), hex(&r.base)));
    let said = last.as_ref().map(|(head, _)| checks_json(checks, head)).unwrap_or_default();
    let said: Vec<&str> = said.as_array().into_iter().flatten().filter_map(|k| k["conclusion"].as_str()).collect();
    let bad = said.iter().any(|w| ["failure", "cancelled"].contains(w));
    let named = last.as_ref().zip(copy).filter(|_| open).map(|((head, base), r)| commits(r, head, base)).unwrap_or_default();
    json!({
        "number": t.number, "title": text(&t.title), "text": text(&t.body), "state": state, "base": text(&t.base),
        // a fork's branch is none of this repository's
        "branch": t.head.as_ref().filter(|h| h.fork.is_none()).map(|h| text(&h.branch)).unwrap_or_default(),
        "checks": if said.is_empty() { "" } else if bad { "failing" } else { "passing" },
        "messages": named,
    })
}

// the first lines of its commits' messages; none when its base is not met,
// so that no other's are taken for its own
fn commits(r: &Repo, head: &str, base: &str) -> Vec<String> {
    let Ok(l) = r.commits(Some(head), "", "", Some(COMMITS), None) else { return vec![] };
    let own: Vec<String> = l.commits.iter().take_while(|c| c.id != base).map(|c| c.summary.clone()).collect();
    if own.len() == l.commits.len() { vec![] } else { own }
}
