// The merge queue on the owner's device (docs/design/ci.md, Merge queue):
// the facts for `commonty_git_core::queue::plan`, gathered afresh from the
// records and the copy, and its steps carried out. Nothing is kept here: a
// candidate is the branch `queue/<number>`, so any device may run any pass.

use crate::app::Local;
use crate::collabapp::{self, Held};
use crate::gitcli::Git;
use crate::repo::{self, Fresh, Loaded, Update};
use crate::storage::Storage;
use commonty_git_core::collab::{Body, Field, Kind, Method, Rung, Thread};
use commonty_git_core::protect::{self, Enforcement, Rule, Ruleset, Target};
use commonty_git_core::queue::{plan, Candidate, Entry, Step, Tested, MOST_DEPTH};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const PREFIX: &str = "refs/heads/queue/";
/// The ruleset the queue's own setting writes
pub const SETTING: &str = "merge queue";

pub fn branch(number: u64) -> String {
    format!("{PREFIX}{number}")
}

fn hex(b: &[u8]) -> String {
    crate::record::hex(b)
}

fn oid(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect()
}

/// The jobs a move of branches and tags raises (`pushed`: ref, before,
/// after) and a queue's candidates raise (`built`), into the device's CI
/// queue. A job whose check already passed on that very commit is not run
/// again: what the queue proved, the base does not repeat
pub fn raise(c: &mut dyn Storage, local: &Local, repo: &str, pushed: &[(String, String, String)], built: &[(String, u64, String, String)]) -> Result<(), String> {
    jobs(c, local, repo, pushed, built, None).map(drop)
}

/// The cron lines of `file` on the default branch that came due in
/// (since, until], once however often they did; how many of its jobs wait
/// for a box now. None is added while one from before still waits.
pub fn scheduled(c: &mut dyn Storage, local: &Local, repo: &str, file: &str, since: u64, until: u64) -> Result<usize, String> {
    let waits = |s: &crate::dispatch::JobSpec| s.repo == repo && s.workflow == file && s.event == "schedule";
    let before = crate::dispatch::Queue::at(&local.dir).list().iter().filter(|s| waits(s)).count();
    if before > 0 {
        return Ok(before);
    }
    let (l, _) = local.fill(c, repo)?;
    let (_, meta) = l.meta.as_ref().ok_or("no such repository")?;
    let r = named(local, repo, meta);
    let Some(tip) = l.target(&format!("refs/heads/{}", r.default_branch)) else { return Ok(0) };
    let files: Vec<_> = crate::dispatch::workflow_files(&local.bare(repo), &tip, commonty_ci_workflow::DEFAULT_FOLDER)?.into_iter().filter(|(p, _)| p == file).collect();
    // one run however many lines came due: they build the same commit
    let due = crate::dispatch::due_schedules(&r, &tip, &files, since, until).into_iter().next();
    due.map_or(Ok(0), |event| of_events(c, local, repo, &r, vec![event], None, Some(file)))
}

/// The jobs of `file` for what the default branch is at now, as its push
/// raises them: for a push whose own could not be raised. How many wait for a
/// box now.
pub fn pushed_again(c: &mut dyn Storage, local: &Local, repo: &str, file: &str) -> Result<usize, String> {
    let (l, _) = local.fill(c, repo)?;
    let (_, meta) = l.meta.as_ref().ok_or("no such repository")?;
    let r = named(local, repo, meta);
    let on = format!("refs/heads/{}", r.default_branch);
    let Some(tip) = l.target(&on) else { return Ok(0) };
    let events = crate::dispatch::push_events(&r, &[(on, commonty_ci_workflow::event::ZERO.into(), tip)], &local.bare(repo), &local.username);
    of_events(c, local, repo, &r, events, None, Some(file))
}

fn named(local: &Local, repo: &str, meta: &crate::record::Meta) -> commonty_ci_workflow::event::Repo {
    commonty_ci_workflow::event::Repo { owner: local.username.clone(), name: repo.into(), default_branch: meta.default_branch.clone(), public: meta.public }
}

/// The workflows of `commit` once more (git.md, Programs): for the branches
/// and tags at it, queued here and now; for open pull requests with it as
/// head, at the next pass over them. What already passed on the commit is not
/// run again, unless `all`. A new run's checks replace the old run's
pub fn again(c: &mut dyn Storage, local: &Local, repo: &str, commit: &str, all: bool) -> Result<Value, String> {
    let runs = crate::dispatch::Queue::at(&local.dir).runs();
    if runs.live(repo).iter().any(|r| r.commit == commit) {
        return Err("a run of this commit is still going".into());
    }
    let pulls = crate::pulls::again(c, local, repo, commit, all)?;
    let (l, _) = local.fill(c, repo)?;
    let (mut pushed, mut built) = (Vec::new(), Vec::new());
    for name in l.refs.keys() {
        let Some(target) = l.target(name) else { continue };
        let branch = name.starts_with("refs/heads/");
        if !(branch || name.starts_with("refs/tags/")) || Git::at(&local.bare(repo)).rev_parse(&format!("{target}^{{commit}}")).ok().as_deref() != Some(commit) {
            continue;
        }
        match name.strip_prefix(PREFIX).and_then(|n| n.parse().ok()) {
            Some(number) => built.push((name.clone(), number, String::new(), commit.to_string())),
            None => pushed.push((name.clone(), commonty_ci_workflow::event::ZERO.to_string(), target.clone())),
        }
    }
    if pushed.is_empty() && built.is_empty() && pulls.is_empty() {
        return Err("no branch, tag or open pull request is at this commit".into());
    }
    runs.forget(repo, commit)?;
    let jobs = jobs(c, local, repo, &pushed, &built, Some(all))?;
    Ok(json!({ "queued": jobs, "pulls": pulls }))
}

/// The jobs of `specs` whose check passed on their commit are counted as
/// passed, unless others need them
pub(crate) fn prove(held: &[commonty_git_core::protect::CheckRun], specs: &[crate::dispatch::JobSpec], queue: &crate::dispatch::Queue) -> Result<BTreeSet<String>, String> {
    // one run a workflow, proven by any of its legs
    let mut runs: BTreeMap<_, _> = BTreeMap::new();
    runs.extend(specs.iter().map(|s| (&s.workflow, s)));
    let mut out = BTreeSet::new();
    for (workflow, spec) in runs {
        let names = held.iter().filter(|r| r.passed && r.workflow == workflow.as_bytes()).map(|r| String::from_utf8_lossy(&r.name).into_owned()).collect::<BTreeSet<_>>();
        if !names.is_empty() {
            out.extend(queue.runs().prove(spec, names, queue, repo::now())?.queued.into_iter().map(|s| s.job));
        }
    }
    Ok(out)
}

/// The jobs of these events, queued; how many are left to run. `rerun`: asked
/// for once more, `true` for all of them
fn jobs(c: &mut dyn Storage, local: &Local, repo: &str, pushed: &[(String, String, String)], built: &[(String, u64, String, String)], rerun: Option<bool>) -> Result<usize, String> {
    use commonty_ci_workflow::event::Event;
    let meta = repo::locate(c, repo).0.map(|(_, m)| m).ok_or("no such repository")?;
    let r = named(local, repo, &meta);
    let bare = local.bare(repo);
    let mut events = crate::dispatch::push_events(&r, pushed, &bare, &local.username);
    for (dst, _, _, commit) in built {
        let on = Git::at(&bare).rev_parse(&format!("{commit}^1"))?;
        let changed = crate::dispatch::changed_files(&bare, &on, commit);
        events.push(Event::merge_group(&r, dst, commit, &meta.default_branch, &on, &local.username, changed));
    }
    of_events(c, local, repo, &r, events, rerun, None)
}

// the jobs of `events`, of the workflow `only` if one is named
fn of_events(c: &mut dyn Storage, local: &Local, repo: &str, r: &commonty_ci_workflow::event::Repo, events: Vec<commonty_ci_workflow::event::Event>, rerun: Option<bool>, only: Option<&str>) -> Result<usize, String> {
    let bare = local.bare(repo);
    let settings = commonty_ci_workflow::Settings { on_failure: crate::secrets::on_failure(c, repo), ..Default::default() };
    let queue = crate::dispatch::Queue::at(&local.dir);
    let public = repo::locate(c, repo).1;
    let signers = c.signers();
    let held = crate::checks::Held::from_area(repo::area(c, repo, public).as_mut(), &signers, format!("{}/{repo}", local.username)).results();
    let mut queued = BTreeSet::new();
    for event in events {
        let mut files = crate::dispatch::workflow_files(&bare, &event.sha, &settings.folder)?;
        files.retain(|(p, _)| only.is_none_or(|o| o == p));
        // every action the workflows use pinned, imported on first use; a
        // workflow whose actions cannot be is listed with why, as invalid
        let (lock, failed) = crate::actions::for_workflows(c, local, repo, &files)?;
        let lock = crate::actions::signed_for_job(c, &lock);
        let files: Vec<(String, Vec<u8>)> = files.into_iter().filter(|(p, _)| !failed.iter().any(|(f, _)| f == p)).collect();
        let d = crate::dispatch::Dispatch {
            pull: None,
            repo: r,
            settings: &settings,
            account_mode: commonty_ci_core::trigger::SecretMode::Broker,
            who: commonty_ci_workflow::Who { writer: true, approved: false },
            allowance_left: crate::dispatch::allowance_left(&local.dir, repo::now()),
            now: repo::now(),
            actions: Some(&lock),
        };
        let (specs, invalid) = crate::dispatch::dispatch(&d, &files, &event, &queue)?;
        queued.extend(specs.iter().map(|s| s.job.clone()));
        // a queue's candidate is new, so only a re-run has proof for it
        if rerun.map_or(event.name == "push", |all| !all) {
            queued.extend(prove(&held.runs(&event.sha, None), &specs, &queue)?);
        }
        let wrong: Vec<(String, String)> = failed.into_iter().chain(invalid).collect();
        for (path, why) in &wrong {
            eprintln!("git: {repo}: {path}: {why}");
        }
        if event.name == "push" && event.git_ref == format!("refs/heads/{}", r.default_branch) {
            let why = wrong.iter().find(|(p, _)| p == crate::siteapp::FILE).map(|(_, why)| why.as_str());
            crate::siteapp::note_unbuilt(local, repo, &event.sha, why)?;
        }
    }
    Ok(queue.list().iter().filter(|s| queued.contains(&s.job)).count())
}

/// A pass, and the jobs it raises
pub fn run(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<Value, String> {
    let done = pass(c, local, repo)?;
    // the steps stand whether or not their jobs could be raised
    if let Err(e) = raise(c, local, repo, &done.merged, &done.built) {
        eprintln!("git: {repo}: CI for the queue: {e}");
    }
    Ok(json!({ "steps": done.steps }))
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn owned(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<Held, String> {
    collabapp::held(c, local, &local.username, repo, false)?.ok_or_else(|| "no such repository".to_string())
}

fn pull(h: &Held, number: u64) -> Result<&Thread, String> {
    h.fold.threads.iter().find(|t| t.number == number && t.kind == Kind::Pull).ok_or_else(|| "no such pull request".to_string())
}

/// Puts an open pull request in the queue at the head its branch is at now,
/// or takes it out
pub fn set_queued(c: &mut dyn Storage, local: &Local, repo: &str, number: u64, on: bool) -> Result<Value, String> {
    let mut h = owned(c, local, repo)?;
    if on && collabapp::revise(c, local, &h, repo, number)? {
        h = owned(c, local, repo)?;
    }
    let t = pull(&h, number)?;
    if t.merged.is_some() || t.state != 0 {
        return Err("not an open pull request".into());
    }
    let mut value = Vec::new();
    if on {
        if t.draft {
            return Err("a draft is not queued: mark it ready first".into());
        }
        let head = t.head.as_ref().ok_or("not a pull request")?;
        if head.fork.is_some() {
            return Err("a fork's pull request is not queued: merge it by hand".into());
        }
        let (l, _) = local.fill(c, repo)?;
        let tip = l.target(&format!("refs/heads/{}", text(&head.branch))).ok_or("its branch is gone")?;
        value = t.revisions.last().map(|r| r.head.clone()).filter(|r| hex(r) == tip).ok_or("its newest commits are not recorded yet: try again")?;
    }
    let record = collabapp::set(&h, number, Field::Queue, vec![], value.clone(), &c.owner())?;
    collabapp::write(c, &h, repo, &[record])?;
    Ok(json!({ "number": number, "queued": on.then(|| hex(&value)) }))
}

/// The queue's setting: on the default branch with `depth` candidates tested
/// at once, each needing the checks named `checks`, or off (None). While on,
/// nothing else lands there
pub fn set_depth(c: &mut dyn Storage, local: &Local, repo: &str, depth: Option<u8>, checks: &[String]) -> Result<Value, String> {
    let h = collabapp::held(c, local, &local.username, repo, true)?.ok_or("no such repository")?;
    let value = match depth {
        Some(depth) if (1..=MOST_DEPTH).contains(&depth) => Ruleset {
            target: Target::Branch,
            enforcement: Enforcement::Active,
            include: vec![b"~DEFAULT_BRANCH".to_vec()],
            exclude: vec![],
            rules: std::iter::once(Rule::MergeQueue { depth })
                .chain((!checks.is_empty()).then(|| Rule::Checks { names: checks.iter().map(|n| n.as_bytes().to_vec()).collect(), strict: false, elsewhere: false }))
                .collect(),
            bypass: vec![],
        }
        .encode(),
        Some(_) => return Err(format!("the queue tests 1 to {MOST_DEPTH} at once")),
        None => vec![],
    };
    let record = collabapp::set(&h, 0, Field::Ruleset, SETTING.into(), value, &c.owner())?;
    collabapp::write(c, &h, repo, &[record])?;
    Ok(json!({ "depth": depth, "checks": if depth.is_some() { checks } else { &[] } }))
}

// what the rulesets covering `base` ask: the queue's depth, and the checks
// and workflows that must pass
struct Asked {
    depth: u8,
    names: Vec<Vec<u8>>,
    workflows: Vec<Vec<u8>>,
}

fn asked(sets: &[(Vec<u8>, Ruleset)], base: &str, default: &str) -> Asked {
    let mut a = Asked { depth: 0, names: vec![], workflows: vec![] };
    for (_, s) in sets.iter().filter(|(_, s)| s.enforcement == Enforcement::Active && s.covers(base.as_bytes(), default.as_bytes())) {
        for r in &s.rules {
            match r {
                // two settings: the more careful one
                Rule::MergeQueue { depth } => a.depth = if a.depth == 0 { *depth } else { a.depth.min(*depth) },
                Rule::Checks { names, .. } => a.names.extend(names.iter().cloned()),
                Rule::Workflows { paths } => a.workflows.extend(paths.iter().cloned()),
                _ => {}
            }
        }
    }
    a.depth = a.depth.max(1);
    a
}

/// What a pass did
#[derive(Default)]
pub struct Passed {
    /// (ref, before, after) of what it pushed: candidates to test, and the
    /// base branches moved; the caller raises their jobs
    pub built: Vec<(String, u64, String, String)>,
    pub merged: Vec<(String, String, String)>,
    pub steps: Vec<Value>,
}

/// One pass over every base branch's queue
pub fn pass(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<Passed, String> {
    let mut done = Passed::default();
    let Some(h) = collabapp::held(c, local, &local.username, repo, false)? else { return Ok(done) };
    let (l, _) = local.fill(c, repo)?;
    let listing: BTreeMap<String, String> = l.listing().into_iter().collect();
    let numbers: Vec<u64> = listing.keys().filter_map(|r| r.strip_prefix(PREFIX)?.parse().ok()).collect();
    let open = |t: &&Thread| t.kind == Kind::Pull && t.merged.is_none() && t.state == 0;
    let mut bases: Vec<Vec<u8>> = h.fold.threads.iter().filter(open).filter(|t| t.queued.is_some() || numbers.contains(&t.number)).map(|t| t.base.clone()).collect();
    bases.sort();
    bases.dedup();
    // candidates of pull requests merged, closed or unknown
    for n in &numbers {
        if !h.fold.threads.iter().filter(open).any(|t| t.number == *n) {
            drop_branch(c, local, repo, *n)?;
        }
    }
    for base in bases {
        one(c, local, repo, &text(&base), &mut done)?;
    }
    Ok(done)
}

// The pass of one base branch: plan, then carry out, in the plan's order
fn one(c: &mut dyn Storage, local: &Local, repo: &str, base: &str, done: &mut Passed) -> Result<(), String> {
    let h = owned(c, local, repo)?;
    let (l, _) = local.fill(c, repo)?;
    let listing: BTreeMap<String, String> = l.listing().into_iter().collect();
    let git = Git::at(&local.bare(repo));
    let base_ref = format!("refs/heads/{base}");
    let default = l.meta.as_ref().map(|(_, m)| m.default_branch.clone()).unwrap_or_else(|| "main".into());
    let rules = crate::protect::rules_of(&h.acc, &h.recs, &h.fold);
    let sets = rules.by(&rules.named()).unwrap_or_default();
    let asked = asked(&sets, &base_ref, &default);
    let of_base: Vec<&Thread> = h.fold.threads.iter().filter(|t| t.kind == Kind::Pull && t.merged.is_none() && t.state == 0 && t.base == base.as_bytes()).collect();

    let entries: Vec<Entry> = of_base
        .iter()
        .filter_map(|t| {
            let (head, since) = t.queued.clone()?;
            let now = t
                .head
                .as_ref()
                .filter(|x| x.fork.is_none())
                .and_then(|x| listing.get(&format!("refs/heads/{}", text(&x.branch))))
                .map(|s| oid(s))
                .unwrap_or_default();
            Some(Entry { number: t.number, head, now, since, draft: t.draft })
        })
        .collect();
    let Some(base_tip) = listing.get(&base_ref).cloned() else {
        for e in &entries {
            eject(c, local, repo, e.number, "its base branch is gone", done)?;
        }
        return Ok(());
    };

    let mut candidates = Vec::new();
    for t in &of_base {
        let Some(commit) = listing.get(&branch(t.number)) else { continue };
        let out = git.cmd().args(["show", "-s", "--format=%P %ct", commit]).output().map_err(|e| format!("git: {e}"))?;
        let line = String::from_utf8_lossy(&out.stdout);
        let parts: Vec<&str> = line.split_whitespace().collect();
        // not one the queue made (its tree is not the merge of its parents):
        // dropped, and made again from the records
        let [on, head, made] = parts.as_slice() else {
            drop_branch(c, local, repo, t.number)?;
            continue;
        };
        if !crate::protect::is_merge_of(&git, commit, on, head) {
            drop_branch(c, local, repo, t.number)?;
            continue;
        }
        let tested = tested(c, local, repo, &h, &l, &git, &rules, &sets, &asked, t.number, &base_ref, &default, on, commit)?;
        candidates.push(Candidate { number: t.number, commit: oid(commit), on: oid(on), head: oid(head), made: made.parse().unwrap_or(0), tested });
    }

    for step in plan(&oid(&base_tip), &entries, &candidates, asked.depth) {
        match step {
            Step::Eject { number, why } => eject(c, local, repo, number, &why, done)?,
            Step::Drop { number } => drop_branch(c, local, repo, number)?,
            Step::Build { number, on, head } => build(c, local, repo, number, &hex(&on), &hex(&head), done)?,
            Step::Merge { number, commit } => {
                let h = owned(c, local, repo)?;
                let commit = hex(&commit);
                match collabapp::land(c, local, &h, repo, number, &commit, Method::Merge) {
                    Ok(()) => {
                        done.merged.push((base_ref.clone(), base_tip.clone(), commit.clone()));
                        done.steps.push(json!({ "number": number, "step": "merged", "commit": commit }));
                        drop_branch(c, local, repo, number)?;
                    }
                    // a rule the queue cannot meet (reviews, say): out, saying which
                    Err(e) => eject(c, local, repo, number, &e, done)?,
                }
            }
        }
    }
    Ok(())
}

// What the candidate's checks say, by the very judgement the merge will get
#[allow(clippy::too_many_arguments)]
fn tested(
    c: &mut dyn Storage,
    local: &Local,
    repo: &str,
    h: &Held,
    l: &Loaded,
    git: &Git,
    rules: &crate::protect::Rules,
    sets: &[(Vec<u8>, Ruleset)],
    asked: &Asked,
    number: u64,
    base_ref: &str,
    default: &str,
    on: &str,
    commit: &str,
) -> Result<Tested, String> {
    if asked.names.is_empty() && asked.workflows.is_empty() {
        return Ok(Tested::Never("the merge queue needs a required check: none is set for this branch".into()));
    }
    let author = hex(&pull(h, number)?.author);
    if let Err(e) = crate::checks::ask_owners(c, repo, commit, &author) {
        eprintln!("git: who owns the runners not asked: {e}");
    }
    let public = repo::locate(c, repo).1;
    let signers = c.signers();
    let held = crate::checks::Held::from_area(repo::area(c, repo, public).as_mut(), &signers, format!("{}/{repo}", local.username)).results();
    let raw = held.runs(commit, Some(&author));
    let judged = crate::protect::judged_runs(git, &|x| held.runs(x, Some(&author)), commit, Some(commit), Some(on));
    let wanted = asked.names.iter().map(|n| (false, n)).chain(asked.workflows.iter().map(|w| (true, w)));
    let mut missing = false;
    for (by_path, want) in wanted {
        let is = |r: &protect::CheckRun| if by_path { r.workflow == *want } else { r.name == *want };
        if judged.iter().any(is) {
            continue;
        }
        if raw.iter().any(is) {
            return Ok(Tested::Never(format!(
                "the required check \"{}\" ran from a workflow the base branch does not have as it ran (this changes or adds it), so the queue cannot trust its result: merge it by hand with the queue off",
                text(want)
            )));
        }
        missing = true;
    }
    if missing && judged.iter().all(|r| r.passed) {
        return Ok(Tested::Pending);
    }
    let mut facts = crate::protect::pull_of(l, git, rules, &h.fold, &h.acc, number, &h.owner, Some(on), Some(commit), default, &held).ok_or("no such pull request")?;
    facts.method = Method::Merge;
    Ok(match crate::protect::judge(git, sets, base_ref, default, Some(on), Some(commit), false, h.owner, Rung::Owner, Some(facts), &|_| None) {
        Ok(_) if judged.iter().any(|r| r.passed) => Tested::Passed,
        Ok(_) => Tested::Pending,
        Err(e) => Tested::Failed(e.split('\n').map(str::trim).collect::<Vec<_>>().join("; ")),
    })
}

fn push(c: &mut dyn Storage, local: &Local, repo: &str, update: Update) -> Result<(), String> {
    let (l, _) = local.fill(c, repo)?;
    let listed: BTreeMap<String, String> = l.listing().into_iter().collect();
    let fresh = Fresh::sync(c, crate::device::Settings::seen(&local.dir, repo)?);
    let git = Git::at(&local.bare(repo));
    let kept = local.kept(repo);
    commonty_agent::server::require_authorized()?;
    // only ever a queue branch: moved or deleted as the queue pleases
    let (answers, _) = repo::push(c, &git, repo, &local.username, &[update], &listed, &fresh, &kept, &|_, _| true);
    answers.into_iter().try_for_each(|(_, a)| a)
}

fn drop_branch(c: &mut dyn Storage, local: &Local, repo: &str, number: u64) -> Result<(), String> {
    let (l, _) = local.fill(c, repo)?;
    if l.target(&branch(number)).is_none() {
        return Ok(());
    }
    push(c, local, repo, Update { src: None, dst: branch(number), force: true })
}

fn build(c: &mut dyn Storage, local: &Local, repo: &str, number: u64, on: &str, head: &str, done: &mut Passed) -> Result<(), String> {
    let h = owned(c, local, repo)?;
    let t = pull(&h, number)?;
    let from = t.head.as_ref().map(|x| text(&x.branch)).unwrap_or_default();
    let title = format!("Merge pull request #{number} from {from}\n\n{}", text(&t.title));
    let git = Git::at(&local.bare(repo));
    let (merged, conflict) = collabapp::merge_commit(&git, on, head, Method::Merge, &title, &local.username)?;
    let Some(commit) = merged.filter(|_| !conflict) else {
        return eject(c, local, repo, number, "it has conflicts with what is ahead of it: merge the base into it and push", done);
    };
    let (l, _) = local.fill(c, repo)?;
    let before = l.target(&branch(number)).unwrap_or_else(|| commonty_ci_workflow::event::ZERO.into());
    push(c, local, repo, Update { src: Some(commit.clone()), dst: branch(number), force: true })?;
    done.built.push((branch(number), number, before, commit.clone()));
    done.steps.push(json!({ "number": number, "step": "testing", "commit": commit }));
    Ok(())
}

// out of the queue, saying why on the pull request
fn eject(c: &mut dyn Storage, local: &Local, repo: &str, number: u64, why: &str, done: &mut Passed) -> Result<(), String> {
    let h = owned(c, local, repo)?;
    let record = collabapp::set(&h, number, Field::Queue, vec![], vec![], &c.owner())?;
    let said = Body::Comment { thread: number, text: format!("Taken out of the merge queue: {why}").into_bytes() };
    collabapp::write(c, &h, repo, &[record, said])?;
    done.steps.push(json!({ "number": number, "step": "ejected", "why": why }));
    Ok(())
}
