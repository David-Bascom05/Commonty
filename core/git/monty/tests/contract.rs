use commonty_git_monty::*;
use commonty_monty_api::*;

fn repo(space: &str, owner: &str, name: &str, kind: RepoOwner) -> Repo {
    Repo {
        space: space.into(),
        owner: owner.into(),
        name: name.into(),
        owner_kind: kind,
        description: "A site".into(),
        topics: vec!["web".into()],
        public: false,
        updated: 1,
        branches: vec![("main".into(), "first".into())],
        pulls: vec![(7, "Fix the gate".into(), false)],
        issues: vec![(3, "Gate sticks".into(), true)],
    }
}

fn screen() -> GitScreen {
    GitScreen {
        place: "git.repo-commits".into(),
        title: "alice/site".into(),
        repo: Some("alice/site".into()),
        branch: Some("main".into()),
        description: Some("A site".into()),
        public: Some(false),
        commits: vec!["Fix the gate".into()],
        selected: vec![],
    }
}

fn app() -> GitMonty {
    GitMonty::new(
        Some(screen()),
        vec![repo("space", "alice", "site", RepoOwner::Member)],
    )
}

/// the kit every app runs: validators, state within its schema, items valid
#[test]
fn monty_contract() {
    let reqs = request_set();
    kit::assert_clean(kit::check_app(&app(), &reqs, &Limits::default()));
}

#[test]
fn registry_with_the_fixture_apps() {
    let reqs = request_set()
        .with("files.move", Effect::Change)
        .with("settings.setApp", Effect::Change);
    let files = mock::MockApp::new(fixtures::files());
    let settings = mock::MockApp::new(fixtures::settings());
    let g = app();
    kit::assert_clean(kit::check_registry(
        &[&files, &g, &settings],
        &reqs,
        &Limits::default(),
    ));
}

/// Threat 2: an account request or namespace cannot be published, and every
/// action's request is one agent.md has
#[test]
fn no_account_actions_and_every_request_exists() {
    let m = manifest();
    let reqs = request_set();
    for a in &m.actions {
        assert!(a.id.starts_with("git."), "{}", a.id);
        assert!(reqs.floor(&a.request).is_some(), "{}", a.request);
        assert!(!a.request.starts_with("account") && !a.request.starts_with("manage"));
    }
}

/// Risky ones are marked so: they always ask
#[test]
fn public_and_delete_are_risky_and_private_is_not_destructive() {
    let m = manifest();
    let e = |id: &str| m.action(id).unwrap().effect;
    assert_eq!(e("git.public"), Effect::Risky);
    assert_eq!(e("git.delete"), Effect::Risky);
    assert_eq!(e("git.repos-list"), Effect::Read);
    assert_eq!(e("git.refs-list"), Effect::Read);
    // merging asks every time; reviews and comments are the member's words
    assert_eq!(e("git.pull-merge"), Effect::Risky);
    assert_eq!(e("git.pull-approve"), Effect::Change);
    assert_eq!(e("git.issue-close"), Effect::Change);
}

/// the requests asked of agent.md are all used and none is a second way in
#[test]
fn collaboration_requests_are_all_used() {
    for (n, _) in requests() {
        assert!(
            manifest().actions.iter().any(|a| a.request == n),
            "{n} unused"
        );
    }
}

/// pull request and issue titles are other people's words unless the member
/// wrote them
#[test]
fn pull_and_issue_items_carry_their_author() {
    let items = app().items("space");
    let pull = items.iter().find(|i| i.kind == "pull").unwrap();
    let issue = items.iter().find(|i| i.kind == "issue").unwrap();
    assert_eq!(pull.origin, Origin::Foreign);
    assert_eq!(issue.origin, Origin::Member);
    assert_eq!(pull.place, "git.pull");
}

/// Threat 5: nothing that can lose data is a parameter Monty can set
#[test]
fn lose_missing_is_not_in_the_grammar() {
    let m = manifest();
    for a in &m.actions {
        for p in &a.params {
            assert_ne!(p.name, "losemissing");
            assert_ne!(p.name, "loseMissing");
        }
    }
}

/// no push in version one: Monty has no working copy
#[test]
fn no_push_action() {
    assert!(manifest().actions.iter().all(|a| a.request != "git.push"));
}

/// Threat 1: other people's words are foreign
#[test]
fn foreign_text_is_marked() {
    let m = manifest();
    let origin = |n: &str| m.state.fields.iter().find(|f| f.name == n).unwrap().origin;
    assert_eq!(origin("branch"), Origin::Foreign);
    assert_eq!(origin("commit-message"), Origin::Foreign);
    let g = GitMonty::new(None, vec![repo("space", "bob", "theirs", RepoOwner::Other)]);
    let items = g.items("space");
    assert!(items
        .iter()
        .filter(|i| i.kind == "repo" || i.kind == "branch")
        .all(|i| i.origin == Origin::Foreign));
    let mine = app().items("space");
    assert_eq!(
        mine.iter().find(|i| i.kind == "repo").unwrap().origin,
        Origin::Member
    );
    assert_eq!(
        mine.iter().find(|i| i.kind == "branch").unwrap().origin,
        Origin::Foreign
    );
    // a screen with a commit message has foreign text, so a change asks
    assert!(app().state().unwrap().has_foreign(Audience::Decision));
}

/// An app cannot say more than its schema: the core drops what it lists not
#[test]
fn state_is_cut_to_the_schema() {
    let mut s = screen().state();
    s.fields.push(Field {
        name: "token".into(),
        value: "x".into(),
        origin: Origin::App,
        share: Share::Decide,
    });
    let n = s.normalize(&manifest(), &Limits::default()).unwrap();
    assert!(n.fields.iter().all(|f| f.name != "token"));
    assert!(n.summary.len() <= 600);
}

/// Threat 7: a query in one space never returns another's
#[test]
fn spaces_do_not_mix() {
    let g = GitMonty::new(
        None,
        vec![
            repo("one", "alice", "site", RepoOwner::Member),
            repo("two", "alice", "other", RepoOwner::Member),
        ],
    );
    let ids: Vec<_> = g.items("one").into_iter().map(|i| i.id).collect();
    assert!(ids.iter().all(|i| i.contains("site")));
    assert!(g.items("three").is_empty());
}

/// Descriptions come from what the repository holds and are capped; control
/// characters never reach the model
#[test]
fn descriptions_are_one_clean_line() {
    let mut r = repo("space", "alice", "site", RepoOwner::Member);
    r.description = format!("a\u{0}b\n{}", "x".repeat(1000));
    let g = GitMonty::new(None, vec![r]);
    let items = g.items("space");
    kit::assert_clean(validate::validate_items(
        &manifest(),
        &items,
        &Limits::default(),
    ));
    assert!(items[0].description.len() <= 300);
    assert!(!items[0].description.contains('\n'));
}

/// the app never asks for the state on a timer; a screen with none shares
/// none
#[test]
fn no_screen_no_state() {
    assert!(GitMonty::new(None, vec![]).state().is_none());
}

/// The version changes with the manifest (the cached prefix is keyed on it)
#[test]
fn version_pinned_to_the_manifest() {
    // if this fails, bump VERSION and the number here together
    let json = format!("{:?}", manifest());
    let mut h: u64 = 1469598103934665603;
    for b in json.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    assert_eq!(
        (VERSION, h),
        (1, PINNED),
        "bump VERSION when the manifest changes"
    );
}

const PINNED: u64 = 18222205210574387039;
