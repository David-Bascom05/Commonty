//! The owner's branch and tag rules as the settings page reads and writes
//! them (docs/design/git.md, Branch protection): every rule a ruleset record
//! holds, by name, so that one read and saved again is the same record

use crate::app::Local;
use crate::collabapp::{self, Held};
use crate::storage::Storage;
use commonty_git_core::collab::{Field, Key, Rung};
use commonty_git_core::protect::{Bypass, Enforcement, Op, Pattern, Rule, Ruleset, Target, Who};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// merge, squash and rebase, as the rule's bits
const METHODS: [&str; 3] = ["merge", "squash", "rebase"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Set {
    pub name: String,
    #[serde(default)]
    pub tags: bool,
    /// `active`, `evaluate` (reported, nothing refused) or `disabled`
    pub enforcement: String,
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    pub rules: Vec<One>,
    #[serde(default)]
    pub bypass: Vec<Passes>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum One {
    Creation,
    Update,
    Deletion,
    NonFastForward,
    LinearHistory,
    Signatures,
    PullRequest {
        #[serde(default)]
        approvals: u8,
        #[serde(default)]
        dismiss_stale: bool,
        #[serde(default)]
        code_owners: bool,
        #[serde(default)]
        last_push: bool,
        #[serde(default)]
        resolved: bool,
        /// those allowed; none named, all
        #[serde(default)]
        methods: Vec<String>,
    },
    Checks {
        names: Vec<String>,
        #[serde(default)]
        strict: bool,
        #[serde(default)]
        elsewhere: bool,
    },
    Deployments { envs: Vec<String> },
    MergeQueue { depth: u8 },
    Workflows { paths: Vec<String> },
    Message(Matching),
    AuthorEmail(Matching),
    CommitterEmail(Matching),
    RefName(Matching),
    FilePath { paths: Vec<String> },
    PathLength { most: u32 },
    Extension { exts: Vec<String> },
    FileSize { most: u64 },
    Folder {
        path: String,
        #[serde(default)]
        approvals: u8,
        #[serde(default)]
        code_owners: bool,
        /// account keys, as hex
        #[serde(default)]
        writers: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Matching {
    /// `startsWith`, `endsWith`, `contains` or `glob`
    pub op: String,
    #[serde(default)]
    pub negate: bool,
    pub text: String,
}

/// Who may pass a rule over: a role and above, or one account
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Passes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// the one rule, by its number; left out, every rule
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<u8>,
    #[serde(default)]
    pub pulls_only: bool,
}

const ROLES: [(&str, Rung); 5] = [("read", Rung::Read), ("comment", Rung::Comment), ("write", Rung::Write), ("manage", Rung::Manage), ("owner", Rung::Owner)];
const OPS: [(&str, Op); 4] = [("startsWith", Op::StartsWith), ("endsWith", Op::EndsWith), ("contains", Op::Contains), ("glob", Op::Glob)];

fn bytes(v: &[String]) -> Vec<Vec<u8>> {
    v.iter().map(|s| s.clone().into_bytes()).collect()
}

fn texts(v: &[Vec<u8>]) -> Vec<String> {
    v.iter().map(|s| String::from_utf8_lossy(s).into_owned()).collect()
}

fn account(hex: &str) -> Result<Key, String> {
    let digits = hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    let mut key = [0; 32];
    for (i, b) in key.iter_mut().enumerate() {
        *b = digits.then(|| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).flatten().ok_or("not an account")?;
    }
    Ok(key)
}

fn hex(key: &Key) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

fn pattern(m: &Matching) -> Result<Pattern, String> {
    let op = OPS.iter().find(|o| o.0 == m.op).ok_or("a pattern starts with, ends with, contains or is a glob")?.1;
    Ok(Pattern { op, negate: m.negate, text: m.text.clone().into_bytes() })
}

fn matching(p: &Pattern) -> Matching {
    let op = OPS.iter().find(|o| o.1 == p.op).map_or("glob", |o| o.0);
    Matching { op: op.into(), negate: p.negate, text: String::from_utf8_lossy(&p.text).into_owned() }
}

fn rule(one: &One) -> Result<Rule, String> {
    Ok(match one {
        One::Creation => Rule::Creation,
        One::Update => Rule::Update,
        One::Deletion => Rule::Deletion,
        One::NonFastForward => Rule::NonFastForward,
        One::LinearHistory => Rule::LinearHistory,
        One::Signatures => Rule::Signatures,
        One::PullRequest { approvals, dismiss_stale, code_owners, last_push, resolved, methods } => {
            let mut bits = 0;
            for m in methods {
                bits |= 1 << METHODS.iter().position(|x| x == m).ok_or("merge, squash or rebase")?;
            }
            Rule::PullRequest { approvals: *approvals, dismiss_stale: *dismiss_stale, code_owners: *code_owners, last_push: *last_push, resolved: *resolved, methods: bits }
        }
        One::Checks { names, strict, elsewhere } => Rule::Checks { names: bytes(names), strict: *strict, elsewhere: *elsewhere },
        One::Deployments { envs } => Rule::Deployments { envs: bytes(envs) },
        One::MergeQueue { depth } => Rule::MergeQueue { depth: *depth },
        One::Workflows { paths } => Rule::Workflows { paths: bytes(paths) },
        One::Message(m) => Rule::Message(pattern(m)?),
        One::AuthorEmail(m) => Rule::AuthorEmail(pattern(m)?),
        One::CommitterEmail(m) => Rule::CommitterEmail(pattern(m)?),
        One::RefName(m) => Rule::RefName(pattern(m)?),
        One::FilePath { paths } => Rule::FilePath { paths: bytes(paths) },
        One::PathLength { most } => Rule::PathLength { most: *most },
        One::Extension { exts } => Rule::Extension { exts: bytes(exts) },
        One::FileSize { most } => Rule::FileSize { most: *most },
        One::Folder { path, approvals, code_owners, writers } => Rule::Folder {
            path: path.clone().into_bytes(),
            approvals: *approvals,
            code_owners: *code_owners,
            writers: writers.iter().map(|w| account(w)).collect::<Result<_, _>>()?,
        },
    })
}

fn one(rule: &Rule) -> One {
    let text = |s: &[u8]| String::from_utf8_lossy(s).into_owned();
    match rule {
        Rule::Creation => One::Creation,
        Rule::Update => One::Update,
        Rule::Deletion => One::Deletion,
        Rule::NonFastForward => One::NonFastForward,
        Rule::LinearHistory => One::LinearHistory,
        Rule::Signatures => One::Signatures,
        Rule::PullRequest { approvals, dismiss_stale, code_owners, last_push, resolved, methods } => One::PullRequest {
            approvals: *approvals,
            dismiss_stale: *dismiss_stale,
            code_owners: *code_owners,
            last_push: *last_push,
            resolved: *resolved,
            methods: METHODS.iter().enumerate().filter(|(i, _)| methods & (1 << i) != 0).map(|(_, m)| m.to_string()).collect(),
        },
        Rule::Checks { names, strict, elsewhere } => One::Checks { names: texts(names), strict: *strict, elsewhere: *elsewhere },
        Rule::Deployments { envs } => One::Deployments { envs: texts(envs) },
        Rule::MergeQueue { depth } => One::MergeQueue { depth: *depth },
        Rule::Workflows { paths } => One::Workflows { paths: texts(paths) },
        Rule::Message(p) => One::Message(matching(p)),
        Rule::AuthorEmail(p) => One::AuthorEmail(matching(p)),
        Rule::CommitterEmail(p) => One::CommitterEmail(matching(p)),
        Rule::RefName(p) => One::RefName(matching(p)),
        Rule::FilePath { paths } => One::FilePath { paths: texts(paths) },
        Rule::PathLength { most } => One::PathLength { most: *most },
        Rule::Extension { exts } => One::Extension { exts: texts(exts) },
        Rule::FileSize { most } => One::FileSize { most: *most },
        Rule::Folder { path, approvals, code_owners, writers } => {
            One::Folder { path: text(path), approvals: *approvals, code_owners: *code_owners, writers: writers.iter().map(hex).collect() }
        }
    }
}

impl Set {
    // as the record holds it, refused unless every reader would read it back
    fn encoded(&self) -> Result<Vec<u8>, String> {
        let enforcement = match self.enforcement.as_str() {
            "active" => Enforcement::Active,
            "evaluate" => Enforcement::Evaluate,
            "disabled" => Enforcement::Disabled,
            _ => return Err("a rule set is active, evaluate or disabled".into()),
        };
        if self.include.is_empty() {
            return Err("say which branches or tags the rules are for".into());
        }
        let mut bypass = Vec::new();
        for p in &self.bypass {
            let who = match (&p.role, &p.account) {
                (Some(r), None) => Who::Rung(ROLES.iter().find(|x| x.0 == r).ok_or("not a role")?.1),
                (None, Some(a)) => Who::Person(account(a)?),
                _ => return Err("a bypass names a role or an account".into()),
            };
            bypass.push(Bypass { who, rule: p.rule, pulls_only: p.pulls_only });
        }
        let value = Ruleset {
            target: if self.tags { Target::Tag } else { Target::Branch },
            enforcement,
            include: bytes(&self.include),
            exclude: bytes(&self.exclude),
            rules: self.rules.iter().map(rule).collect::<Result<_, _>>()?,
            bypass,
        }
        .encode();
        match Ruleset::decode(&value) {
            Some(_) => Ok(value),
            None => Err("a value in these rules is too long, too large or out of range".into()),
        }
    }

    fn of(name: &[u8], s: &Ruleset) -> Set {
        Set {
            name: String::from_utf8_lossy(name).into_owned(),
            tags: s.target == Target::Tag,
            enforcement: match s.enforcement {
                Enforcement::Active => "active",
                Enforcement::Evaluate => "evaluate",
                Enforcement::Disabled => "disabled",
            }
            .into(),
            include: texts(&s.include),
            exclude: texts(&s.exclude),
            rules: s.rules.iter().map(one).collect(),
            bypass: s
                .bypass
                .iter()
                .map(|b| {
                    let (role, account) = match b.who {
                        Who::Rung(r) => (ROLES.iter().find(|x| x.1 == r).map(|x| x.0.to_string()), None),
                        Who::Person(k) => (None, Some(hex(&k))),
                    };
                    Passes { role, account, rule: b.rule, pulls_only: b.pulls_only }
                })
                .collect(),
        }
    }
}

fn current(h: &Held) -> Vec<Set> {
    let rules = crate::protect::rules_of(&h.acc, &h.recs, &h.fold);
    rules.current.values().filter_map(|at| rules.writes.get(at)).filter_map(|(name, set, _)| Some(Set::of(name, set.as_ref()?))).collect()
}

/// The rule sets of the member's repository `repo`, by name
pub fn list(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<Value, String> {
    let mut sets = match collabapp::held(c, local, &local.username, repo, false)? {
        Some(h) => current(&h),
        None => Vec::new(),
    };
    sets.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(json!({ "sets": sets }))
}

/// Writes `value` (none removes) as the rule set `name`
fn write(c: &mut dyn Storage, local: &Local, repo: &str, name: &str, value: Option<Vec<u8>>) -> Result<(), String> {
    let h = collabapp::held(c, local, &local.username, repo, true)?.ok_or("no such repository")?;
    h.writable()?;
    if value.is_none() && !current(&h).iter().any(|s| s.name == name) {
        return Err(format!("there is no rule set {name}"));
    }
    let record = collabapp::set(&h, 0, Field::Ruleset, name.as_bytes().to_vec(), value.unwrap_or_default(), &c.owner())?;
    collabapp::write(c, &h, repo, &[record])
}

pub fn save(c: &mut dyn Storage, local: &Local, repo: &str, set: &Set) -> Result<Value, String> {
    let value = set.encoded()?;
    write(c, local, repo, &set.name, Some(value))?;
    list(c, local, repo)
}

pub fn delete(c: &mut dyn Storage, local: &Local, repo: &str, name: &str) -> Result<Value, String> {
    write(c, local, repo, name, None)?;
    list(c, local, repo)
}

/// Said where `needs_others` keeps a repository's name
pub const NAME_STAYS: &str = "This repository has a rule that needs checks, approvals or a pull request, or commits that came in under one. It keeps its name for now.";

/// Whether something of the repository counts by what a new name does not
/// take along (checks, and what other people wrote): an active rule set that
/// asks for it, or a branch whose record was judged by one
pub(crate) fn needs_others(c: &mut dyn Storage, repo: &str) -> bool {
    let (meta, public) = crate::repo::locate(c, repo);
    let Some((_, m)) = meta else { return false };
    let Some(rid) = m.rid else { return false };
    let (owner, signers) = (c.owner(), c.signers());
    let mut area = crate::repo::area(c, repo, public);
    let recs = crate::talk::load(area.as_mut(), &owner, &rid, &signers, &[], None);
    let acc = crate::talk::access(&owner, public);
    let rules = crate::protect::rules_of(&acc, &recs, &commonty_git_core::collab::fold(&acc, &recs));
    let asks = |s: &Ruleset| {
        s.enforcement == Enforcement::Active
            && s.rules.iter().any(|r| match r {
                Rule::PullRequest { .. } | Rule::Checks { .. } | Rule::Deployments { .. } | Rule::MergeQueue { .. } | Rule::Workflows { .. } => true,
                Rule::Folder { approvals, code_owners, .. } => *approvals > 0 || *code_owners,
                _ => false,
            })
    };
    let write = |w: &commonty_git_core::collab::Ref| rules.writes.get(w).and_then(|(_, s, _)| s.as_ref()).is_some_and(asks);
    rules.current.values().any(write)
        || crate::repo::Loaded::load(area.as_mut(), &owner, repo, &signers).refs.values().flatten().any(|(_, t)| t.protection.rules.iter().any(write))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_is_read_back_as_it_was_saved() {
        let all = json!({ "name": "main", "tags": false, "enforcement": "evaluate", "include": ["~DEFAULT_BRANCH", "release/*"], "exclude": ["release/old"],
            "rules": [
                { "type": "creation" }, { "type": "update" }, { "type": "deletion" }, { "type": "nonFastForward" }, { "type": "linearHistory" }, { "type": "signatures" },
                { "type": "pullRequest", "approvals": 2, "dismissStale": true, "codeOwners": false, "lastPush": true, "resolved": false, "methods": ["merge", "rebase"] },
                { "type": "checks", "names": ["test"], "strict": true, "elsewhere": false },
                { "type": "deployments", "envs": ["release"] }, { "type": "mergeQueue", "depth": 3 }, { "type": "workflows", "paths": [".commonty/workflows/test.yml"] },
                { "type": "message", "op": "startsWith", "negate": false, "text": "git: " }, { "type": "authorEmail", "op": "endsWith", "negate": true, "text": "@x" },
                { "type": "committerEmail", "op": "contains", "negate": false, "text": "@" }, { "type": "refName", "op": "glob", "negate": false, "text": "v*" },
                { "type": "filePath", "paths": ["secret/**"] }, { "type": "pathLength", "most": 200 }, { "type": "extension", "exts": ["exe"] }, { "type": "fileSize", "most": 1000 },
                { "type": "folder", "path": "core", "approvals": 1, "codeOwners": true, "writers": ["ab".repeat(32)] },
            ],
            "bypass": [{ "role": "manage", "pullsOnly": true }, { "account": "cd".repeat(32), "rule": 3, "pullsOnly": false }] });
        let set: Set = serde_json::from_value(all.clone()).unwrap();
        let read = Ruleset::decode(&set.encoded().unwrap()).unwrap();
        assert_eq!(read.rules.len(), 20);
        assert_eq!(serde_json::to_value(Set::of(b"main", &read)).unwrap(), all);
        for (field, bad) in [("enforcement", json!("on")), ("include", json!([])), ("bypass", json!([{ "pullsOnly": false }])), ("rules", json!([{ "type": "mergeQueue", "depth": 0 }]))] {
            let mut wrong = all.clone();
            wrong[field] = bad;
            assert!(serde_json::from_value::<Set>(wrong).unwrap().encoded().is_err(), "{field}");
        }
    }
}
