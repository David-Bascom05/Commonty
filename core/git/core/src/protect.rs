// Branch and tag protection (git.md, Branch protection): GitHub's rulesets,
// every rule of theirs, plus rules by folder. A ruleset is a repository
// register (collab.rs, Field::Ruleset), signed by someone with Manage, so
// every reader holds the same rules and checks every push against them: the
// box before it takes a push, and every device again when it reads one.
//
// `check` is the whole decision, from facts the caller gathers (the commits
// a push brings, the pull request it merges, its reviews and checks). A rule
// a push breaks is allowed only where the ruleset's bypass list names the
// pusher, for that rule; such a push says so in its signed tip record.

use crate::collab::{Key, Method, Rung};
use crate::glob::{fold, matches};
use crate::wire::{line_ok, In, Out};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Branch = 0,
    Tag = 1,
}

// 0 off, 1 enforced, 2 evaluated only (broken rules are reported, nothing refused)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enforcement {
    Disabled = 0,
    Active = 1,
    Evaluate = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    // everyone at this rung or above
    Rung(Rung),
    Person(Key),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bypass {
    pub who: Who,
    // the rule (its kind, Rule::kind) it may bypass; none for every rule
    pub rule: Option<u8>,
    // only when merging a pull request, never a direct push
    pub pulls_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    StartsWith = 0,
    EndsWith = 1,
    Contains = 2,
    Glob = 3,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pub op: Op,
    // the text must not match, instead of must
    pub negate: bool,
    pub text: Vec<u8>,
}

impl Pattern {
    fn hit(&self, text: &[u8], s: &[u8]) -> bool {
        match self.op {
            Op::StartsWith => s.starts_with(text),
            Op::EndsWith => s.ends_with(text),
            Op::Contains => text.is_empty() || s.windows(text.len()).any(|w| w == text),
            Op::Glob => matches(text, s),
        }
    }

    // Failing closed both ways: what must match matches only as written;
    // what must not match must not match even as folded (glob::fold), so
    // "BOT" or a Cyrillic "bоt" is still a "bot".
    pub fn ok(&self, s: &[u8]) -> bool {
        if self.negate {
            !(self.hit(&self.text, s) || self.hit(&fold(&self.text), &fold(s)))
        } else {
            self.hit(&self.text, s)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    // only those who may bypass create, update or delete matching refs
    Creation,
    Update,
    Deletion,
    // no force-push
    NonFastForward,
    // no merge commits
    LinearHistory,
    // every new commit signed, and the signature checks out
    Signatures,
    PullRequest {
        approvals: u8,
        // an approval counts only for the change it approved (patch id)
        dismiss_stale: bool,
        // each changed file with code owners needs one of them to approve
        code_owners: bool,
        // someone other than whoever pushed last approves
        last_push: bool,
        // every conversation resolved
        resolved: bool,
        // the methods allowed: bits 1 merge, 2 squash, 4 rebase; 0 all
        methods: u8,
    },
    Checks {
        names: Vec<Vec<u8>>,
        // the pull request includes the base's newest commit
        strict: bool,
        // the checks ran on a machine the pull request's author doesn't own (ci.md, Checks)
        elsewhere: bool,
    },
    Deployments { envs: Vec<Vec<u8>> },
    // changes land only by the merge queue (queue.rs), which tests `depth`
    // candidates at once
    MergeQueue { depth: u8 },
    // these workflow files' checks pass (ci.md)
    Workflows { paths: Vec<Vec<u8>> },
    Message(Pattern),
    AuthorEmail(Pattern),
    CommitterEmail(Pattern),
    // the name of a ref made
    RefName(Pattern),
    // no change to a file matching any of these
    FilePath { paths: Vec<Vec<u8>> },
    PathLength { most: u32 },
    // no file with these extensions (without the dot)
    Extension { exts: Vec<Vec<u8>> },
    FileSize { most: u64 },
    // Under `path`: how many approvals changes there need (overriding the
    // pull request rule's number, more or fewer), whether a code owner's,
    // and, if any are named, who alone may change it.
    Folder { path: Vec<u8>, approvals: u8, code_owners: bool, writers: Vec<Key> },
}

pub const R_CREATION: u8 = 0;
pub const R_UPDATE: u8 = 1;
pub const R_DELETION: u8 = 2;
pub const R_NON_FAST_FORWARD: u8 = 3;
pub const R_LINEAR: u8 = 4;
pub const R_SIGNATURES: u8 = 5;
pub const R_PULL: u8 = 6;
pub const R_CHECKS: u8 = 7;
pub const R_DEPLOYMENTS: u8 = 8;
pub const R_QUEUE: u8 = 9;
pub const R_WORKFLOWS: u8 = 10;
pub const R_MESSAGE: u8 = 11;
pub const R_AUTHOR_EMAIL: u8 = 12;
pub const R_COMMITTER_EMAIL: u8 = 13;
pub const R_REF_NAME: u8 = 14;
pub const R_FILE_PATH: u8 = 15;
pub const R_PATH_LENGTH: u8 = 16;
pub const R_EXTENSION: u8 = 17;
pub const R_FILE_SIZE: u8 = 18;
pub const R_FOLDER: u8 = 19;

impl Rule {
    pub fn kind(&self) -> u8 {
        match self {
            Rule::Creation => R_CREATION,
            Rule::Update => R_UPDATE,
            Rule::Deletion => R_DELETION,
            Rule::NonFastForward => R_NON_FAST_FORWARD,
            Rule::LinearHistory => R_LINEAR,
            Rule::Signatures => R_SIGNATURES,
            Rule::PullRequest { .. } => R_PULL,
            Rule::Checks { .. } => R_CHECKS,
            Rule::Deployments { .. } => R_DEPLOYMENTS,
            Rule::MergeQueue { .. } => R_QUEUE,
            Rule::Workflows { .. } => R_WORKFLOWS,
            Rule::Message(_) => R_MESSAGE,
            Rule::AuthorEmail(_) => R_AUTHOR_EMAIL,
            Rule::CommitterEmail(_) => R_COMMITTER_EMAIL,
            Rule::RefName(_) => R_REF_NAME,
            Rule::FilePath { .. } => R_FILE_PATH,
            Rule::PathLength { .. } => R_PATH_LENGTH,
            Rule::Extension { .. } => R_EXTENSION,
            Rule::FileSize { .. } => R_FILE_SIZE,
            Rule::Folder { .. } => R_FOLDER,
        }
    }
}

// what each rule is called, for errors and the settings page
pub fn rule_name(kind: u8) -> &'static str {
    match kind {
        R_CREATION => "restrict creations",
        R_UPDATE => "restrict updates",
        R_DELETION => "restrict deletions",
        R_NON_FAST_FORWARD => "block force pushes",
        R_LINEAR => "require linear history",
        R_SIGNATURES => "require signed commits",
        R_PULL => "require a pull request before merging",
        R_CHECKS => "require status checks to pass",
        R_DEPLOYMENTS => "require deployments to succeed",
        R_QUEUE => "require merge queue",
        R_WORKFLOWS => "require workflows to pass",
        R_MESSAGE => "commit message pattern",
        R_AUTHOR_EMAIL => "commit author email pattern",
        R_COMMITTER_EMAIL => "committer email pattern",
        R_REF_NAME => "name pattern",
        R_FILE_PATH => "restrict file paths",
        R_PATH_LENGTH => "restrict file path length",
        R_EXTENSION => "restrict file extensions",
        R_FILE_SIZE => "restrict file size",
        R_FOLDER => "folder rule",
        _ => "rule",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ruleset {
    pub target: Target,
    pub enforcement: Enforcement,
    // short names (`main`, `release/*`); `~DEFAULT_BRANCH` and `~ALL` as on GitHub
    pub include: Vec<Vec<u8>>,
    pub exclude: Vec<Vec<u8>>,
    pub rules: Vec<Rule>,
    pub bypass: Vec<Bypass>,
}

const MOST_LIST: u64 = 100;
const MOST_PATTERN: usize = 255;

fn write_list(o: &mut Out, v: &[Vec<u8>]) {
    o.var(v.len() as u64);
    for x in v {
        o.bytes(x);
    }
}

fn read_list(i: &mut In) -> Option<Vec<Vec<u8>>> {
    let n = i.small(MOST_LIST)?;
    let mut v = Vec::new();
    for _ in 0..n {
        let x = i.bytes(MOST_PATTERN)?;
        if !line_ok(x) {
            return None;
        }
        v.push(x.to_vec());
    }
    Some(v)
}

fn write_pattern(o: &mut Out, p: &Pattern) {
    o.u8(p.op as u8 | if p.negate { 8 } else { 0 });
    o.bytes(&p.text);
}

fn read_pattern(i: &mut In) -> Option<Pattern> {
    let b = i.u8()?;
    let op = match b & 7 {
        0 => Op::StartsWith,
        1 => Op::EndsWith,
        2 => Op::Contains,
        3 => Op::Glob,
        _ => return None,
    };
    if b & !15 != 0 {
        return None;
    }
    let text = i.bytes(MOST_PATTERN)?.to_vec();
    Some(Pattern { op, negate: b & 8 == 8, text })
}

fn rung_from(b: u8) -> Option<Rung> {
    Some(match b {
        1 => Rung::Read,
        2 => Rung::Comment,
        3 => Rung::Write,
        4 => Rung::Manage,
        5 => Rung::Owner,
        _ => return None,
    })
}

fn bit(b: bool, n: u8) -> u8 {
    if b {
        1 << n
    } else {
        0
    }
}

impl Ruleset {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Out::default();
        o.u8(self.target as u8 | (self.enforcement as u8) << 1);
        write_list(&mut o, &self.include);
        write_list(&mut o, &self.exclude);
        o.var(self.rules.len() as u64);
        for r in &self.rules {
            o.u8(r.kind());
            match r {
                Rule::PullRequest { approvals, dismiss_stale, code_owners, last_push, resolved, methods } => {
                    o.u8(*approvals);
                    o.u8(bit(*dismiss_stale, 0) | bit(*code_owners, 1) | bit(*last_push, 2) | bit(*resolved, 3));
                    o.u8(*methods);
                }
                Rule::Checks { names, strict, elsewhere } => {
                    write_list(&mut o, names);
                    o.u8(bit(*strict, 0) | bit(*elsewhere, 1));
                }
                Rule::Deployments { envs } => write_list(&mut o, envs),
                Rule::MergeQueue { depth } => o.u8(*depth),
                Rule::Workflows { paths } | Rule::FilePath { paths } => write_list(&mut o, paths),
                Rule::Extension { exts } => write_list(&mut o, exts),
                Rule::Message(p) | Rule::AuthorEmail(p) | Rule::CommitterEmail(p) | Rule::RefName(p) => write_pattern(&mut o, p),
                Rule::PathLength { most } => o.var(*most as u64),
                Rule::FileSize { most } => o.var(*most),
                Rule::Folder { path, approvals, code_owners, writers } => {
                    o.bytes(path);
                    o.u8(*approvals);
                    o.u8(bit(*code_owners, 0));
                    o.var(writers.len() as u64);
                    for w in writers {
                        o.raw(w);
                    }
                }
                _ => {}
            }
        }
        o.var(self.bypass.len() as u64);
        for b in &self.bypass {
            match b.who {
                Who::Rung(r) => o.u8(r as u8),
                Who::Person(_) => o.u8(0),
            }
            if let Who::Person(k) = &b.who {
                o.raw(k);
            }
            o.u8(b.rule.unwrap_or(0xff));
            o.u8(b.pulls_only as u8);
        }
        o.buf
    }

    pub fn decode(bytes: &[u8]) -> Option<Ruleset> {
        let mut i = In::new(bytes);
        let head = i.u8()?;
        let target = match head & 1 {
            0 => Target::Branch,
            _ => Target::Tag,
        };
        let enforcement = match head >> 1 {
            0 => Enforcement::Disabled,
            1 => Enforcement::Active,
            2 => Enforcement::Evaluate,
            _ => return None,
        };
        let include = read_list(&mut i)?;
        let exclude = read_list(&mut i)?;
        let n = i.small(MOST_LIST)?;
        let mut rules = Vec::new();
        for _ in 0..n {
            let r = match i.u8()? {
                R_CREATION => Rule::Creation,
                R_UPDATE => Rule::Update,
                R_DELETION => Rule::Deletion,
                R_NON_FAST_FORWARD => Rule::NonFastForward,
                R_LINEAR => Rule::LinearHistory,
                R_SIGNATURES => Rule::Signatures,
                R_PULL => {
                    let approvals = i.u8()?;
                    let f = i.u8()?;
                    let methods = i.u8()?;
                    if approvals > 10 || f & !15 != 0 || methods & !7 != 0 {
                        return None;
                    }
                    Rule::PullRequest { approvals, dismiss_stale: f & 1 != 0, code_owners: f & 2 != 0, last_push: f & 4 != 0, resolved: f & 8 != 0, methods }
                }
                R_CHECKS => {
                    let names = read_list(&mut i)?;
                    let f = i.u8()?;
                    if f & !3 != 0 {
                        return None;
                    }
                    Rule::Checks { names, strict: f & 1 != 0, elsewhere: f & 2 != 0 }
                }
                R_DEPLOYMENTS => Rule::Deployments { envs: read_list(&mut i)? },
                R_QUEUE => {
                    let depth = i.u8()?;
                    if depth == 0 || depth > crate::queue::MOST_DEPTH {
                        return None;
                    }
                    Rule::MergeQueue { depth }
                }
                R_WORKFLOWS => Rule::Workflows { paths: read_list(&mut i)? },
                R_MESSAGE => Rule::Message(read_pattern(&mut i)?),
                R_AUTHOR_EMAIL => Rule::AuthorEmail(read_pattern(&mut i)?),
                R_COMMITTER_EMAIL => Rule::CommitterEmail(read_pattern(&mut i)?),
                R_REF_NAME => Rule::RefName(read_pattern(&mut i)?),
                R_FILE_PATH => Rule::FilePath { paths: read_list(&mut i)? },
                R_PATH_LENGTH => Rule::PathLength { most: i.small(u32::MAX as u64)? as u32 },
                R_EXTENSION => Rule::Extension { exts: read_list(&mut i)? },
                R_FILE_SIZE => Rule::FileSize { most: i.var()? },
                R_FOLDER => {
                    let path = i.bytes(MOST_PATTERN)?.to_vec();
                    let approvals = i.u8()?;
                    let f = i.u8()?;
                    if approvals > 10 || f & !1 != 0 || !line_ok(&path) {
                        return None;
                    }
                    let w = i.small(MOST_LIST)?;
                    let mut writers = Vec::new();
                    for _ in 0..w {
                        writers.push(i.arr::<32>()?);
                    }
                    Rule::Folder { path, approvals, code_owners: f & 1 != 0, writers }
                }
                _ => return None,
            };
            rules.push(r);
        }
        let b = i.small(MOST_LIST)?;
        let mut bypass = Vec::new();
        for _ in 0..b {
            let w = i.u8()?;
            let who = if w == 0 { Who::Person(i.arr::<32>()?) } else { Who::Rung(rung_from(w)?) };
            let rule = match i.u8()? {
                0xff => None,
                k if k <= R_FOLDER => Some(k),
                _ => return None,
            };
            let pulls_only = match i.u8()? {
                0 => false,
                1 => true,
                _ => return None,
            };
            bypass.push(Bypass { who, rule, pulls_only });
        }
        let r = Ruleset { target, enforcement, include, exclude, rules, bypass };
        (i.done() && r.encode() == bytes).then_some(r)
    }

    // whether the ruleset covers a ref (`refs/heads/main`)
    pub fn covers(&self, refname: &[u8], default_branch: &[u8]) -> bool {
        let prefix: &[u8] = match self.target {
            Target::Branch => b"refs/heads/",
            Target::Tag => b"refs/tags/",
        };
        let Some(short) = refname.strip_prefix(prefix) else { return false };
        // as written, or folded (glob::fold: case, look-alikes): a ruleset
        // only restricts, so covering more fails closed
        let hit = |pats: &Vec<Vec<u8>>| {
            pats.iter().any(|p| match p.as_slice() {
                b"~ALL" => true,
                b"~DEFAULT_BRANCH" => self.target == Target::Branch && (short == default_branch || fold(short) == fold(default_branch)),
                _ => matches(p, short) || matches(&fold(p), &fold(short)),
            })
        };
        let excluded = self.exclude.iter().any(|p| match p.as_slice() {
            b"~ALL" => true,
            b"~DEFAULT_BRANCH" => self.target == Target::Branch && short == default_branch,
            _ => matches(p, short),
        });
        self.enforcement != Enforcement::Disabled && hit(&self.include) && !excluded
    }
}

// A commit a push brings (reachable from the new tip, not from the old)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commit {
    pub id: Vec<u8>,
    pub merge: bool,
    // signed, and the signature checks out against its author's keys
    pub signed: bool,
    pub message: Vec<u8>,
    pub author_email: Vec<u8>,
    pub committer_email: Vec<u8>,
}

// A file the push changes, against the old tip (or the pull request's base)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct File {
    pub path: Vec<u8>,
    // its size now; 0 when deleted
    pub size: u64,
    // the accounts CODEOWNERS names for it, on the base branch
    pub owners: Vec<Key>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub who: Key,
    pub rung: Rung,
    // it approved the change as it is now (the same patch id), not an older one
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRun {
    pub name: Vec<u8>,
    // the workflow file it came from
    pub workflow: Vec<u8>,
    pub passed: bool,
    // ran on a machine the pull request's author owns
    pub authors_machine: bool,
}

// the pull request a push merges
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    pub author: Key,
    // who pushed its newest revision
    pub last_pusher: Key,
    pub approvals: Vec<Approval>,
    // a current "request changes" from someone with Write, not dismissed
    pub changes_requested: bool,
    pub unresolved: u32,
    pub checks: Vec<CheckRun>,
    // its head includes the base's newest commit
    pub up_to_date: bool,
    // environments deployed from its head
    pub deployed: Vec<Vec<u8>>,
    pub method: Method,
    // its base is another open pull request's branch (a stack): merge that first
    pub stacked: bool,
    // this move is the merge queue's (queue.rs): a tested candidate
    pub queued: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Push {
    pub refname: Vec<u8>,
    pub default_branch: Vec<u8>,
    pub created: bool,
    pub deleted: bool,
    // not a fast-forward
    pub forced: bool,
    pub actor: Key,
    pub rung: Rung,
    pub commits: Vec<Commit>,
    pub files: Vec<File>,
    pub pull: Option<Pull>,
    // made by the merge queue
    pub queued: bool,
}

// a rule a push breaks: which ruleset (its name), which rule, why, and
// whether the pusher may bypass it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    pub ruleset: Vec<u8>,
    pub rule: u8,
    pub why: String,
    pub bypassed: bool,
    // in an evaluate-only ruleset: reported, never refused
    pub evaluated: bool,
}

pub fn may_bypass(rs: &Ruleset, rule: u8, actor: &Key, rung: Rung, via_pull: bool) -> bool {
    rs.bypass.iter().any(|b| {
        let who = match b.who {
            Who::Rung(r) => rung >= r,
            Who::Person(k) => k == *actor,
        };
        who && b.rule.is_none_or(|k| k == rule) && (!b.pulls_only || via_pull)
    })
}

// a path under a folder rule's path (`docs`, `docs/`, or a file's own path)
fn under_exact(folder: &[u8], path: &[u8]) -> bool {
    let f = folder.strip_suffix(b"/").unwrap_or(folder);
    path.starts_with(f) && (path.len() == f.len() || path[f.len()] == b'/')
}

// as written, or folded (glob::fold): for what a folder restricts
fn under(folder: &[u8], path: &[u8]) -> bool {
    under_exact(folder, path) || under_exact(&fold(folder), &fold(path))
}

// what a file needs from folder rules: the deepest folder matching as
// written decides, and a folder matching only once folded may only add to
// that (a file spelled like `DOCS/` never takes `docs/`'s easier rule)
fn folder_need(rs: &[&Ruleset], path: &[u8], otherwise: u8) -> (u8, bool) {
    let exact = deepest_by(rs, path, under_exact);
    let folded = deepest_by(rs, path, under);
    let of = |r: Option<&Rule>| match r {
        Some(Rule::Folder { approvals, code_owners, .. }) => (*approvals, *code_owners),
        _ => (otherwise, false),
    };
    let (a, c) = of(exact);
    let (b, d) = of(folded);
    if exact == folded {
        (a, c)
    } else {
        (a.max(b), c || d)
    }
}

fn deepest_by<'a>(rs: &[&'a Ruleset], path: &[u8], under: fn(&[u8], &[u8]) -> bool) -> Option<&'a Rule> {
    let mut best: Option<&Rule> = None;
    let mut len = 0;
    for r in rs.iter().flat_map(|r| r.rules.iter()) {
        if let Rule::Folder { path: p, .. } = r {
            if under(p, path) && (best.is_none() || p.len() > len) {
                best = Some(r);
                len = p.len();
            }
        }
    }
    best
}

fn short(s: &[u8]) -> String {
    String::from_utf8_lossy(s).into_owned()
}

// Every rule of every ruleset covering the ref that the push breaks. The push
// may go ahead when `allowed` says so: each broken rule is bypassed, or in an
// evaluate-only ruleset.
pub fn check(rulesets: &[(Vec<u8>, Ruleset)], p: &Push) -> Vec<Broken> {
    let mut out = Vec::new();
    let covering: Vec<&(Vec<u8>, Ruleset)> = rulesets.iter().filter(|(_, r)| r.covers(&p.refname, &p.default_branch)).collect();
    let active: Vec<&Ruleset> = covering.iter().map(|(_, r)| r).filter(|r| r.enforcement == Enforcement::Active).collect();
    let via_pull = p.pull.is_some();
    for (name, rs) in &covering {
        let mut broke = |rule: u8, why: String| {
            out.push(Broken {
                ruleset: name.clone(),
                rule,
                why,
                bypassed: may_bypass(rs, rule, &p.actor, p.rung, via_pull),
                evaluated: rs.enforcement == Enforcement::Evaluate,
            });
        };
        for rule in &rs.rules {
            match rule {
                Rule::Creation if p.created => broke(R_CREATION, "only those allowed may create it".into()),
                Rule::Update if !p.created && !p.deleted => broke(R_UPDATE, "only those allowed may update it".into()),
                Rule::Deletion if p.deleted => broke(R_DELETION, "it may not be deleted".into()),
                Rule::NonFastForward if p.forced && !p.created && !p.deleted => broke(R_NON_FAST_FORWARD, "it may not be force-pushed".into()),
                Rule::LinearHistory => {
                    if let Some(c) = p.commits.iter().find(|c| c.merge) {
                        broke(R_LINEAR, format!("{} is a merge commit; history must be linear", hexs(&c.id)));
                    }
                }
                Rule::Signatures => {
                    if let Some(c) = p.commits.iter().find(|c| !c.signed) {
                        broke(R_SIGNATURES, format!("{} is not signed with a key that checks out", hexs(&c.id)));
                    }
                }
                Rule::PullRequest { approvals, dismiss_stale, code_owners, last_push, resolved, methods } if !p.deleted => match &p.pull {
                    None => broke(R_PULL, "changes must be made through a pull request".into()),
                    Some(pr) => {
                        // how many approvals: the most any changed file needs, a
                        // folder rule's number for files under it
                        let mut need = 0u8;
                        let mut owners_needed = *code_owners;
                        if p.files.is_empty() {
                            need = *approvals;
                        }
                        for f in &p.files {
                            need = need.max(folder_need(&active, &f.path, *approvals).0);
                        }
                        let counts = |a: &Approval| a.rung >= Rung::Write && a.who != pr.author && (a.current || !*dismiss_stale);
                        let got = pr.approvals.iter().filter(|a| counts(a)).count();
                        if got < need as usize {
                            broke(R_PULL, format!("{need} approving review{} needed, {got} given", if need == 1 { " is" } else { "s are" }));
                        }
                        if pr.changes_requested {
                            broke(R_PULL, "a reviewer with write access asked for changes".into());
                        }
                        if *last_push && !pr.approvals.iter().any(|a| counts(a) && a.who != pr.last_pusher && a.current) {
                            broke(R_PULL, "the last push must be approved by someone other than who pushed it".into());
                        }
                        if *resolved && pr.unresolved > 0 {
                            broke(R_PULL, format!("{} conversation{} not resolved", pr.unresolved, if pr.unresolved == 1 { " is" } else { "s are" }));
                        }
                        if *methods != 0 && *methods & (1 << (pr.method as u8 - 1)) == 0 {
                            broke(R_PULL, "that merge method is not allowed here".into());
                        }
                        if pr.stacked {
                            broke(R_PULL, "the pull request below this one in its stack must merge first".into());
                        }
                        for f in &p.files {
                            let folder_owners = folder_need(&active, &f.path, 0).1;
                            if (owners_needed || folder_owners) && !f.owners.is_empty() && !pr.approvals.iter().any(|a| counts(a) && f.owners.contains(&a.who)) {
                                broke(R_PULL, format!("{} needs a code owner's approval", short(&f.path)));
                                owners_needed = false;
                            }
                        }
                    }
                },
                Rule::Checks { names, strict, elsewhere } if !p.deleted => {
                    let checks = p.pull.as_ref().map(|pr| pr.checks.as_slice()).unwrap_or(&[]);
                    for n in names {
                        // every run of that name passes, and there is one
                        let named: Vec<&CheckRun> = checks.iter().filter(|c| c.name == *n).collect();
                        let ok = !named.is_empty() && named.iter().all(|c| c.passed && !(*elsewhere && c.authors_machine));
                        if !ok {
                            let place = if *elsewhere { " on a machine the author doesn't own" } else { "" };
                            broke(R_CHECKS, format!("the check \"{}\" must pass{place}", short(n)));
                        }
                    }
                    if *strict && p.pull.as_ref().is_some_and(|pr| !pr.up_to_date) {
                        broke(R_CHECKS, "the branch must be up to date with its base".into());
                    }
                }
                Rule::Deployments { envs } if !p.deleted => {
                    let deployed = p.pull.as_ref().map(|pr| pr.deployed.as_slice()).unwrap_or(&[]);
                    for e in envs.iter().filter(|e| !deployed.contains(e)) {
                        broke(R_DEPLOYMENTS, format!("the deployment to {} must succeed first", short(e)));
                    }
                }
                Rule::MergeQueue { .. } if !p.queued && !p.deleted => broke(R_QUEUE, "changes must go through the merge queue".into()),
                Rule::Workflows { paths } if !p.deleted => {
                    let checks = p.pull.as_ref().map(|pr| pr.checks.as_slice()).unwrap_or(&[]);
                    for w in paths {
                        let ran: Vec<&CheckRun> = checks.iter().filter(|c| c.workflow == *w).collect();
                        if ran.is_empty() || ran.iter().any(|c| !c.passed) {
                            broke(R_WORKFLOWS, format!("the workflow {} must pass", short(w)));
                        }
                    }
                }
                Rule::Message(pat) => {
                    if let Some(c) = p.commits.iter().find(|c| !pat.ok(&c.message)) {
                        broke(R_MESSAGE, format!("{}'s message does not match the required pattern", hexs(&c.id)));
                    }
                }
                Rule::AuthorEmail(pat) => {
                    if let Some(c) = p.commits.iter().find(|c| !pat.ok(&c.author_email)) {
                        broke(R_AUTHOR_EMAIL, format!("{}'s author email does not match the required pattern", hexs(&c.id)));
                    }
                }
                Rule::CommitterEmail(pat) => {
                    if let Some(c) = p.commits.iter().find(|c| !pat.ok(&c.committer_email)) {
                        broke(R_COMMITTER_EMAIL, format!("{}'s committer email does not match the required pattern", hexs(&c.id)));
                    }
                }
                Rule::RefName(pat) if p.created => {
                    let name = p.refname.splitn(3, |b| *b == b'/').nth(2).unwrap_or(&[]);
                    if !pat.ok(name) {
                        broke(R_REF_NAME, "the name does not match the required pattern".into());
                    }
                }
                Rule::FilePath { paths } => {
                    for f in &p.files {
                        // as written, or folded (glob::fold): `Secrets/./KEY.` is `secrets/key`
                        if paths.iter().any(|pat| matches(pat, &f.path) || matches(&fold(pat), &fold(&f.path))) {
                            broke(R_FILE_PATH, format!("{} may not be changed", short(&f.path)));
                        }
                    }
                }
                Rule::PathLength { most } => {
                    for f in p.files.iter().filter(|f| f.path.len() > *most as usize) {
                        broke(R_PATH_LENGTH, format!("{} is longer than {most} characters", short(&f.path)));
                    }
                }
                Rule::Extension { exts } => {
                    for f in &p.files {
                        // the extension as written and as folded (case, look-alikes,
                        // trailing dots, a stream after ':'): either one matching breaks it
                        let ext_of = |path: &[u8]| -> Vec<u8> {
                            let name = path.rsplit(|b| *b == b'/').next().unwrap_or(&[]);
                            match name.iter().rposition(|b| *b == b'.') {
                                Some(i) => name[i + 1..].to_vec(),
                                None => Vec::new(),
                            }
                        };
                        let (raw, folded) = (ext_of(&f.path), ext_of(&fold(&f.path)));
                        let hit = exts.iter().any(|x| {
                            let x = x.strip_prefix(b".").unwrap_or(x);
                            (!raw.is_empty() && raw == x) || (!folded.is_empty() && folded == fold(x))
                        });
                        if f.size > 0 && hit {
                            broke(R_EXTENSION, format!("{}: files of that kind may not be added", short(&f.path)));
                        }
                    }
                }
                Rule::FileSize { most } => {
                    for f in p.files.iter().filter(|f| f.size > *most) {
                        broke(R_FILE_SIZE, format!("{} is {} bytes, more than the {most} allowed", short(&f.path), f.size));
                    }
                }
                Rule::Folder { path, approvals, code_owners, writers } => {
                    let under: Vec<&File> = p.files.iter().filter(|f| under(path, &f.path)).collect();
                    if under.is_empty() {
                        continue;
                    }
                    if !writers.is_empty() && !writers.contains(&p.actor) {
                        broke(R_FOLDER, format!("only some people may change {}", short(path)));
                    }
                    // with a pull request rule in this ruleset, its check counts the folders
                    let has_pull = rs.rules.iter().any(|r| r.kind() == R_PULL);
                    if (*approvals > 0 || *code_owners) && !has_pull && !p.deleted {
                        match &p.pull {
                            None => broke(R_FOLDER, format!("changes under {} must be made through a pull request", short(path))),
                            Some(pr) => {
                                let counts = |a: &Approval| a.rung >= Rung::Write && a.who != pr.author && a.current;
                                let got = pr.approvals.iter().filter(|a| counts(a)).count();
                                if got < *approvals as usize {
                                    broke(R_FOLDER, format!("changes under {} need {approvals} approving reviews, {got} given", short(path)));
                                }
                                if *code_owners {
                                    for f in under.iter().filter(|f| !f.owners.is_empty()) {
                                        if !pr.approvals.iter().any(|a| counts(a) && f.owners.contains(&a.who)) {
                                            broke(R_FOLDER, format!("{} needs a code owner's approval", short(&f.path)));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

// whether a push with these broken rules may go ahead
pub fn allowed(broken: &[Broken]) -> bool {
    broken.iter().all(|b| b.bypassed || b.evaluated)
}

// the rules a push that goes ahead bypassed, for its tip record: (ruleset, rule)
pub fn bypassed(broken: &[Broken]) -> Vec<(Vec<u8>, u8)> {
    let mut v: Vec<(Vec<u8>, u8)> = broken.iter().filter(|b| b.bypassed && !b.evaluated).map(|b| (b.ruleset.clone(), b.rule)).collect();
    v.sort();
    v.dedup();
    v
}

fn hexs(id: &[u8]) -> String {
    let mut s = String::new();
    for b in id.iter().take(4) {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

// the refusal as git shows it ("protected branch hook declined"), one line per rule
pub fn refusal(refname: &[u8], broken: &[Broken]) -> String {
    let mut s = format!("protected branch hook declined: {} is protected", short(refname));
    for b in broken.iter().filter(|b| !b.bypassed && !b.evaluated) {
        s.push_str(&format!("\n  {} ({}): {}", rule_name(b.rule), short(&b.ruleset), b.why));
    }
    s
}
