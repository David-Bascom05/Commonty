//! commonty-ci-workflow promises: workflows are found only at the folder's
//! workflows root, a bad workflow is listed as invalid and never stops the
//! others, private code and strangers' pull requests get the trigger rules,
//! secrets open only on machines they were sealed to, and filters, schedules and
//! caches follow GitHub's rules within bounds.

use commonty_ci_core::trigger::{RunsOn, SecretMode, Secrets, TriggerDecision};
use commonty_ci_workflow::cache::{may_save, read_scopes, save, write_scope, Entry};
use commonty_ci_workflow::cron::Cron;
use commonty_ci_workflow::event::{self, Event, Repo};
use commonty_ci_workflow::glob::{included, matches, Budget};
use commonty_ci_workflow::secrets::{current, for_job, Scope, SecretRecord};
use commonty_ci_workflow::{plan, workflow_paths, Facts, Settings, Who, DEFAULT_FOLDER};
use crypto_box::SecretKey;
use ed25519_dalek::SigningKey;

const CI: &[u8] = b"name: CI\non: [push, pull_request]\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps: [{run: make}]\n";

fn repo(public: bool) -> Repo {
    Repo { owner: "david".into(), name: "tool".into(), default_branch: "main".into(), public }
}

fn push(r: &Repo, git_ref: &str) -> Event {
    Event::push(r, git_ref, event::ZERO, &"b".repeat(40), false, "david", None, vec![])
}

fn facts<'a>(r: &'a Repo, s: &'a Settings, writer: bool, approved: bool) -> Facts<'a> {
    Facts { repo: r, settings: s, account_mode: SecretMode::Broker, who: Who { writer, approved }, allowance_left: true, run_id: 1, run_number: 1 }
}

#[test]
fn workflows_are_only_yaml_files_directly_in_the_workflows_folder() {
    let paths: Vec<String> = [
        ".commonty/workflows/a.yml",
        ".commonty/workflows/b.yaml",
        ".commonty/workflows/deep/c.yml",
        ".commonty/workflows/.yml",
        ".commonty/workflows/notes.txt",
        "src/.commonty/workflows/d.yml",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(workflow_paths(DEFAULT_FOLDER, &paths), vec![".commonty/workflows/a.yml", ".commonty/workflows/b.yaml"]);
}

#[test]
fn a_malformed_workflow_is_listed_invalid_and_never_panics() {
    let r = repo(true);
    let s = Settings::default();
    let deep = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
    let files = vec![
        (".commonty/workflows/binary.yml".to_string(), vec![0xff, 0xfe, 0x00, 0x80]),
        (".commonty/workflows/empty.yml".to_string(), vec![]),
        (".commonty/workflows/deep.yml".to_string(), deep.into_bytes()),
        (".commonty/workflows/ci.yml".to_string(), CI.to_vec()),
    ];
    let p = plan(&facts(&r, &s, true, false), &files, &push(&r, "refs/heads/main"));
    assert_eq!(p.invalid.len(), 3);
    assert_eq!(p.jobs.len(), 1);
}

#[test]
fn every_job_of_a_private_repository_runs_on_owner_hardware() {
    let r = repo(false);
    let s = Settings::default();
    let p = plan(&facts(&r, &s, true, false), &[(".commonty/workflows/ci.yml".into(), CI.to_vec())], &push(&r, "refs/heads/main"));
    assert!(!p.jobs.is_empty());
    assert!(p.jobs.iter().all(|j| matches!(j.decision, TriggerDecision::Run(RunsOn::OwnerHardware, _))));
}

#[test]
fn a_strangers_fork_pull_request_waits_for_approval() {
    let r = repo(true);
    let s = Settings::default();
    let them = Repo { owner: "stranger".into(), ..r.clone() };
    let e = Event::pull_request(&r, false, "opened", 9, "t", "main", &"a".repeat(40), "x", &"b".repeat(40), Some(&them), false, "stranger", "stranger", None);
    let files = [(".commonty/workflows/ci.yml".to_string(), CI.to_vec())];
    let waiting = plan(&facts(&r, &s, false, false), &files, &e);
    assert!(waiting.jobs.iter().all(|j| j.decision == TriggerDecision::Wait));
    let approved = plan(&facts(&r, &s, false, true), &files, &e);
    assert!(approved.jobs.iter().all(|j| j.decision == TriggerDecision::Run(RunsOn::AnyBox, Secrets::None)));
}

#[test]
fn a_push_fires_only_on_the_branches_its_workflow_names() {
    let r = repo(true);
    let s = Settings::default();
    let only_main = b"on:\n  push:\n    branches: [main, 'release/*']\njobs:\n  t:\n    runs-on: x\n    steps: [{run: a}]\n".to_vec();
    let files = [(".commonty/workflows/m.yml".to_string(), only_main)];
    let f = facts(&r, &s, true, false);
    assert_eq!(plan(&f, &files, &push(&r, "refs/heads/main")).jobs.len(), 1);
    assert_eq!(plan(&f, &files, &push(&r, "refs/heads/release/1")).jobs.len(), 1);
    assert_eq!(plan(&f, &files, &push(&r, "refs/heads/release/1/x")).jobs.len(), 0);
    assert_eq!(plan(&f, &files, &push(&r, "refs/heads/dev")).jobs.len(), 0);
}

#[test]
fn a_secret_opens_only_on_a_machine_it_was_sealed_to_and_only_untouched() {
    let device = SigningKey::from_bytes(&[1; 32]);
    let box_key = SecretKey::from([2u8; 32]);
    let other = SecretKey::from([3u8; 32]);
    let r = SecretRecord::seal([9; 32], Scope::Account, "TOKEN", 1, "hunter2", &[box_key.public_key().to_bytes()], &device).unwrap();
    assert!(r.verify());
    assert_eq!(r.open(&box_key).unwrap().as_str(), "hunter2");
    assert!(r.open(&other).is_err());
    let mut tampered = r.clone();
    tampered.name = "OTHER".into();
    assert!(!tampered.verify());
    assert!(tampered.open(&box_key).is_err());
    for bad in ["lower", "1ST", "GITHUB_TOKEN", ""] {
        assert!(SecretRecord::seal([9; 32], Scope::Account, bad, 1, "v", &[box_key.public_key().to_bytes()], &device).is_err());
    }
}

#[test]
fn the_newest_secret_record_wins_and_the_narrowest_scope_a_job_sees() {
    let device = SigningKey::from_bytes(&[1; 32]);
    let to = [SecretKey::from([2u8; 32]).public_key().to_bytes()];
    let seal = |scope: Scope, name: &str, seq: u64| SecretRecord::seal([9; 32], scope, name, seq, "v", &to, &device).unwrap();
    let records = vec![
        seal(Scope::Account, "A", 1),
        seal(Scope::Repository("tool".into()), "A", 1),
        seal(Scope::Environment("tool".into(), "prod".into()), "A", 1),
        seal(Scope::Account, "GONE", 1),
        SecretRecord::deletion([9; 32], Scope::Account, "GONE", 2, &device),
    ];
    assert!(current(&records).iter().all(|r| r.name != "GONE"));
    let job = for_job(&records, "tool", Some("prod"));
    assert_eq!(job.len(), 1);
    assert_eq!(job[0].scope, Scope::Environment("tool".into(), "prod".into()));
    let other = for_job(&records, "else", None);
    assert_eq!(other[0].scope, Scope::Account);
}

#[test]
fn filter_patterns_keep_star_within_a_path_part_and_refuse_runaway_work() {
    let mut b = Budget::new(u64::MAX);
    assert!(matches("src/*.rs", "src/a.rs", &mut b).unwrap());
    assert!(!matches("src/*.rs", "src/x/a.rs", &mut b).unwrap());
    assert!(matches("src/**", "src/x/a.rs", &mut b).unwrap());
    let list = vec!["docs/**".to_string(), "!docs/private/**".to_string()];
    assert!(included(&list, "docs/a.md", &mut b).unwrap());
    assert!(!included(&list, "docs/private/a.md", &mut b).unwrap());
    assert!(matches("*", &"a".repeat(100), &mut Budget::new(10)).is_err());
    assert!(matches("*", &"a".repeat(5000), &mut b).is_err());
}

#[test]
fn a_schedule_fires_on_its_minute_and_never_more_often_than_five_minutes() {
    let c = Cron::parse("30 4 * * *").unwrap();
    let day = 86_400;
    assert!(c.fires(day + 4 * 3600 + 30 * 60));
    assert_eq!(c.next(day), Some(day + 4 * 3600 + 30 * 60));
    assert!(Cron::parse("* * * * *").is_err());
    assert!(Cron::parse("*/2 * * * *").is_err());
    assert!(Cron::parse("0 0 * *").is_err());
    assert!(Cron::parse("61 0 * * *").is_err());
}

#[test]
fn a_pull_request_cache_never_writes_the_default_branch_and_saves_never_replace() {
    let r = repo(true);
    let pr = Event::pull_request(&r, false, "opened", 3, "t", "main", &"a".repeat(40), "x", &"b".repeat(40), None, false, "l", "l", None);
    assert_eq!(write_scope(&pr), "refs/pull/3/head");
    assert!(read_scopes(&pr, "main").contains(&"refs/heads/main".to_string()));
    let target = Event::pull_request(&r, true, "opened", 3, "t", "main", &"a".repeat(40), "x", &"b".repeat(40), None, false, "l", "l", None);
    assert!(!may_save(&target, "main", true));
    assert!(!may_save(&push(&r, "refs/heads/main"), "main", false));

    let entry = Entry { scope: "refs/heads/main".into(), key: "k".into(), version: "v".into(), object: "o".into(), size: 1, created: 1 };
    let mut entries = Vec::new();
    save(&mut entries, entry.clone()).unwrap();
    assert!(save(&mut entries, Entry { created: 2, ..entry.clone() }).is_err());
    assert!(save(&mut entries, Entry { key: "a,b".into(), ..entry }).is_err());
}

#[test]
fn a_job_starts_only_once_every_job_it_needs_has_finished() {
    let graph = commonty_ci_workflow::graph::Graph::parse(b"jobs: {a: {runs-on: x}, b: {needs: a, runs-on: x}}").unwrap();
    let mut progress = graph.start().unwrap();
    let mut context = commonty_ci_workflow::expr::Contexts::default();
    context.set("github", serde_json::json!({}));
    let first = graph.advance(&mut progress, &context).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].job, "a");
    assert!(graph.advance(&mut progress, &context).unwrap().is_empty());
    progress.report("a", 0, commonty_ci_workflow::graph::Conclusion::Success, Default::default()).unwrap();
    assert_eq!(graph.advance(&mut progress, &context).unwrap()[0].job, "b");
}

#[test]
fn a_value_filled_into_a_job_never_becomes_an_expression() {
    let mut document: yaml_serde::Value = yaml_serde::from_str("jobs: {a: {needs: b, env: {V: '${{ needs.b.outputs.x }}'}}}").unwrap();
    let resolved = commonty_ci_workflow::graph::Resolved {
        artifacts: None,
        needs: serde_json::json!({"b": {"outputs": {"x": "${{ secrets.KEY }}"}}}).as_object().unwrap().clone(),
        ..Default::default()
    };
    assert!(commonty_ci_workflow::resolve::job_document(&mut document, "a", Some(&resolved), &["KEY"]).is_err());
}

#[test]
fn a_job_never_asks_for_more_than_the_boxs_owner_gives_one() {
    use commonty_ci_workflow::images::{builtin, size, Size};
    let most = Size { cpu_millis: 2000, memory_bytes: 4 << 30, scratch_bytes: 8 << 30 };
    let asked = vec!["nixos".to_string(), "cpu-64".to_string(), "memory-512gb".to_string()];
    let image = &builtin()[0];
    assert_eq!(size(image, &asked, Size { cpu_millis: 1000, memory_bytes: 1 << 30, scratch_bytes: 1 << 40 }, Some(most)), most);
}

#[test]
fn a_job_is_offered_only_the_secrets_it_names() {
    let yaml = b"jobs: {a: {steps: [{run: 'echo ${{ secrets.ONE }}'}]}, b: {steps: []}}";
    let names = commonty_ci_workflow::secrets::referenced(yaml, "a").unwrap();
    assert_eq!(names.into_iter().collect::<Vec<_>>(), ["ONE"]);
    assert!(commonty_ci_workflow::secrets::referenced(yaml, "b").unwrap().is_empty());
}

#[test]
fn a_job_that_names_kvm_needs_virtualization() {
    let yaml = b"jobs: {vm: {runs-on: ubuntu-24.04, steps: [{run: 'ls -l /dev/kvm'}]}, plain: {steps: [{run: make}]}}";
    assert!(commonty_ci_workflow::images::needs_kvm(yaml, "vm"));
    assert!(!commonty_ci_workflow::images::needs_kvm(yaml, "plain"));
}
