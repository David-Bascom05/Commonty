use commonty_git_core::collab::{Method, Rung};
use commonty_git_core::glob::matches;
use commonty_git_core::protect::*;
use commonty_git_core::stack::*;
use proptest::prelude::*;

fn key(n: u8) -> [u8; 32] {
    [n; 32]
}

fn main_rules(rules: Vec<Rule>, bypass: Vec<Bypass>) -> Vec<(Vec<u8>, Ruleset)> {
    vec![(
        b"main".to_vec(),
        Ruleset { target: Target::Branch, enforcement: Enforcement::Active, include: vec![b"~DEFAULT_BRANCH".to_vec()], exclude: vec![], rules, bypass },
    )]
}

fn push(actor: u8, rung: Rung) -> Push {
    Push {
        refname: b"refs/heads/main".to_vec(),
        default_branch: b"main".to_vec(),
        created: false,
        deleted: false,
        forced: false,
        actor: key(actor),
        rung,
        commits: vec![Commit { id: vec![1; 20], merge: false, signed: true, message: b"Fix the crash".to_vec(), author_email: b"a@b.c".to_vec(), committer_email: b"a@b.c".to_vec() }],
        files: vec![File { path: b"src/main.rs".to_vec(), size: 100, owners: vec![] }],
        pull: None,
        queued: false,
    }
}

fn pr(author: u8, approvals: Vec<(u8, Rung, bool)>) -> Pull {
    Pull {
        queued: false,
        author: key(author),
        last_pusher: key(author),
        approvals: approvals.into_iter().map(|(w, r, c)| Approval { who: key(w), rung: r, current: c }).collect(),
        changes_requested: false,
        unresolved: 0,
        checks: vec![],
        up_to_date: true,
        deployed: vec![],
        method: Method::Merge,
        stacked: false,
    }
}

fn pull_rule(approvals: u8, dismiss_stale: bool) -> Rule {
    Rule::PullRequest { approvals, dismiss_stale, code_owners: false, last_push: false, resolved: true, methods: 0 }
}

#[test]
fn patterns() {
    assert!(matches(b"main", b"main"));
    assert!(matches(b"release/*", b"release/1.0"));
    assert!(!matches(b"release/*", b"release/1/x"));
    assert!(matches(b"release/**", b"release/1/x"));
    assert!(matches(b"**/*.rs", b"a/b/c.rs"));
    assert!(matches(b"*.rs", b"c.rs") && !matches(b"*.rs", b"a/c.rs"));
    assert!(matches(b"v?.*", b"v1.2") && !matches(b"v?", b"v/"));
    assert!(matches(b"*", b"") && !matches(b"a", b""));
}

#[test]
fn rulesets_read_back() {
    let rs = Ruleset {
        target: Target::Branch,
        enforcement: Enforcement::Evaluate,
        include: vec![b"~DEFAULT_BRANCH".to_vec(), b"release/*".to_vec()],
        exclude: vec![b"release/old".to_vec()],
        rules: vec![
            Rule::Creation,
            Rule::Update,
            Rule::Deletion,
            Rule::NonFastForward,
            Rule::LinearHistory,
            Rule::Signatures,
            Rule::PullRequest { approvals: 2, dismiss_stale: true, code_owners: true, last_push: true, resolved: false, methods: 3 },
            Rule::Checks { names: vec![b"test".to_vec()], strict: true, elsewhere: true },
            Rule::Deployments { envs: vec![b"staging".to_vec()] },
            Rule::MergeQueue { depth: 3 },
            Rule::Workflows { paths: vec![b".commonty/workflows/ci.yml".to_vec()] },
            Rule::Message(Pattern { op: Op::StartsWith, negate: false, text: b"[".to_vec() }),
            Rule::AuthorEmail(Pattern { op: Op::EndsWith, negate: false, text: b"@example.com".to_vec() }),
            Rule::CommitterEmail(Pattern { op: Op::Contains, negate: true, text: b"bot".to_vec() }),
            Rule::RefName(Pattern { op: Op::Glob, negate: false, text: b"v*".to_vec() }),
            Rule::FilePath { paths: vec![b"secrets/**".to_vec()] },
            Rule::PathLength { most: 200 },
            Rule::Extension { exts: vec![b"exe".to_vec()] },
            Rule::FileSize { most: 1 << 20 },
            Rule::Folder { path: b"firmware/".to_vec(), approvals: 1, code_owners: true, writers: vec![key(9)] },
        ],
        bypass: vec![
            Bypass { who: Who::Rung(Rung::Manage), rule: None, pulls_only: false },
            Bypass { who: Who::Person(key(7)), rule: Some(R_CHECKS), pulls_only: true },
        ],
    };
    let b = rs.encode();
    assert_eq!(Ruleset::decode(&b), Some(rs));
    assert_eq!(Ruleset::decode(&b[..b.len() - 1]), None);
}

#[test]
fn what_a_ruleset_covers() {
    let rs = &main_rules(vec![], vec![])[0].1;
    assert!(rs.covers(b"refs/heads/main", b"main"));
    assert!(!rs.covers(b"refs/heads/dev", b"main"));
    assert!(!rs.covers(b"refs/tags/main", b"main"));
}

#[test]
fn a_direct_push_needs_a_pull_request_unless_bypassed() {
    let rules = main_rules(vec![pull_rule(1, false)], vec![Bypass { who: Who::Rung(Rung::Manage), rule: Some(R_PULL), pulls_only: false }]);
    let b = check(&rules, &push(2, Rung::Write));
    assert!(!allowed(&b));
    assert!(refusal(b"refs/heads/main", &b).contains("protected branch hook declined"));
    let b = check(&rules, &push(1, Rung::Manage));
    assert!(allowed(&b));
    assert_eq!(bypassed(&b), vec![(b"main".to_vec(), R_PULL)]);
}

#[test]
fn approvals_count_from_writers_other_than_the_author() {
    let rules = main_rules(vec![pull_rule(2, true)], vec![]);
    let mut p = push(2, Rung::Write);
    // the author's own, a reader's and a stale one do not count
    p.pull = Some(pr(5, vec![(5, Rung::Write, true), (6, Rung::Read, true), (7, Rung::Write, false), (8, Rung::Write, true)]));
    assert!(!allowed(&check(&rules, &p)));
    p.pull = Some(pr(5, vec![(8, Rung::Write, true), (9, Rung::Manage, true)]));
    assert!(allowed(&check(&rules, &p)));
    // without dismissing stale approvals an older one counts
    let rules = main_rules(vec![pull_rule(2, false)], vec![]);
    p.pull = Some(pr(5, vec![(7, Rung::Write, false), (8, Rung::Write, true)]));
    assert!(allowed(&check(&rules, &p)));
}

#[test]
fn folders_change_how_many_approvals() {
    let rules = main_rules(
        vec![
            pull_rule(1, false),
            Rule::Folder { path: b"docs".to_vec(), approvals: 0, code_owners: false, writers: vec![] },
            Rule::Folder { path: b"core/".to_vec(), approvals: 2, code_owners: true, writers: vec![] },
        ],
        vec![],
    );
    let mut p = push(2, Rung::Write);
    p.files = vec![File { path: b"docs/a.md".to_vec(), size: 3, owners: vec![] }];
    p.pull = Some(pr(5, vec![]));
    assert!(allowed(&check(&rules, &p)));
    p.files.push(File { path: b"core/x.rs".to_vec(), size: 3, owners: vec![key(9)] });
    p.pull = Some(pr(5, vec![(8, Rung::Write, true), (6, Rung::Write, true)]));
    let b = check(&rules, &p);
    assert!(!allowed(&b), "a code owner must approve core/");
    p.pull = Some(pr(5, vec![(8, Rung::Write, true), (9, Rung::Write, true)]));
    assert!(allowed(&check(&rules, &p)));
}

#[test]
fn folder_writers() {
    let rules = main_rules(vec![Rule::Folder { path: b"firmware".to_vec(), approvals: 0, code_owners: false, writers: vec![key(4)] }], vec![]);
    let mut p = push(2, Rung::Write);
    assert!(allowed(&check(&rules, &p)));
    p.files = vec![File { path: b"firmware/boot.c".to_vec(), size: 1, owners: vec![] }];
    assert!(!allowed(&check(&rules, &p)));
    p.actor = key(4);
    assert!(allowed(&check(&rules, &p)));
    // a file merely named like the folder is not under it
    p.actor = key(2);
    p.files = vec![File { path: b"firmware2/x".to_vec(), size: 1, owners: vec![] }];
    assert!(allowed(&check(&rules, &p)));
}

#[test]
fn checks_and_where_they_ran() {
    let rules = main_rules(vec![Rule::Checks { names: vec![b"test".to_vec()], strict: true, elsewhere: true }], vec![]);
    let mut p = push(2, Rung::Write);
    let mut pull = pr(5, vec![]);
    pull.checks = vec![CheckRun { name: b"test".to_vec(), workflow: b"ci.yml".to_vec(), passed: true, authors_machine: true }];
    p.pull = Some(pull.clone());
    assert!(!allowed(&check(&rules, &p)), "on the author's own machine");
    pull.checks[0].authors_machine = false;
    p.pull = Some(pull.clone());
    assert!(allowed(&check(&rules, &p)));
    // another run of the same name that failed blocks it too
    pull.checks.push(CheckRun { name: b"test".to_vec(), workflow: b"other.yml".to_vec(), passed: false, authors_machine: false });
    p.pull = Some(pull.clone());
    assert!(!allowed(&check(&rules, &p)));
    pull.checks.pop();
    pull.up_to_date = false;
    p.pull = Some(pull);
    assert!(!allowed(&check(&rules, &p)));
}

#[test]
fn the_other_rules() {
    let all = main_rules(
        vec![
            Rule::Deletion,
            Rule::NonFastForward,
            Rule::LinearHistory,
            Rule::Signatures,
            Rule::Message(Pattern { op: Op::Glob, negate: false, text: b"*".to_vec() }),
            Rule::FilePath { paths: vec![b"secrets/**".to_vec()] },
            Rule::PathLength { most: 20 },
            Rule::Extension { exts: vec![b"exe".to_vec()] },
            Rule::FileSize { most: 1000 },
        ],
        vec![],
    );
    let ok = push(2, Rung::Write);
    assert!(check(&all, &ok).is_empty());
    type Change = Box<dyn Fn(&mut Push)>;
    let cases: Vec<(u8, Change)> = vec![
        (R_DELETION, Box::new(|p| p.deleted = true)),
        (R_NON_FAST_FORWARD, Box::new(|p| p.forced = true)),
        (R_LINEAR, Box::new(|p| p.commits[0].merge = true)),
        (R_SIGNATURES, Box::new(|p| p.commits[0].signed = false)),
        (R_FILE_PATH, Box::new(|p| p.files[0].path = b"secrets/a/key".to_vec())),
        (R_PATH_LENGTH, Box::new(|p| p.files[0].path = b"a/very/long/path/name.rs".to_vec())),
        (R_EXTENSION, Box::new(|p| p.files[0].path = b"bin/x.exe".to_vec())),
        (R_FILE_SIZE, Box::new(|p| p.files[0].size = 5000)),
    ];
    for (rule, f) in cases {
        let mut p = ok.clone();
        f(&mut p);
        let b = check(&all, &p);
        assert!(b.iter().any(|x| x.rule == rule), "{}", rule_name(rule));
        assert!(!allowed(&b));
    }
}

#[test]
fn evaluate_only_reports() {
    let mut rules = main_rules(vec![Rule::NonFastForward], vec![]);
    rules[0].1.enforcement = Enforcement::Evaluate;
    let mut p = push(2, Rung::Write);
    p.forced = true;
    let b = check(&rules, &p);
    assert_eq!(b.len(), 1);
    assert!(allowed(&b));
    assert!(bypassed(&b).is_empty());
}

#[test]
fn bypass_for_pull_requests_only() {
    let rules = main_rules(vec![Rule::Checks { names: vec![b"test".to_vec()], strict: false, elsewhere: false }], vec![Bypass { who: Who::Person(key(7)), rule: Some(R_CHECKS), pulls_only: true }]);
    let mut p = push(7, Rung::Write);
    assert!(!allowed(&check(&rules, &p)));
    p.pull = Some(pr(5, vec![]));
    assert!(allowed(&check(&rules, &p)));
}

#[test]
fn stacks_merge_bottom_first() {
    let prs = vec![
        Pr { number: 1, base: b"main".to_vec(), head: Some(b"a".to_vec()), head_ok: true },
        Pr { number: 2, base: b"a".to_vec(), head: Some(b"b".to_vec()), head_ok: true },
        Pr { number: 3, base: b"b".to_vec(), head: Some(b"c".to_vec()), head_ok: true },
        Pr { number: 4, base: b"a".to_vec(), head: Some(b"d".to_vec()), head_ok: true },
        Pr { number: 5, base: b"main".to_vec(), head: None, head_ok: false },
    ];
    assert!(!stacked(&prs, &prs[0]));
    assert!(stacked(&prs, &prs[1]) && stacked(&prs, &prs[2]));
    assert_eq!(stack(&prs, 3), vec![1, 2, 4, 3]);
    assert_eq!(to_rebase(&prs, 1), vec![2, 4, 3]);
    assert_eq!(to_rebase(&prs, 2), vec![3]);
    assert_eq!(retarget(&prs, 1), vec![(2, b"main".to_vec()), (4, b"main".to_vec())]);
    assert!(approval_holds(b"p", b"p", true) && !approval_holds(b"p", b"q", true) && approval_holds(b"p", b"q", false));
    // branches based on each other end
    let cyc = vec![Pr { number: 1, base: b"b".to_vec(), head: Some(b"a".to_vec()), head_ok: true }, Pr { number: 2, base: b"a".to_vec(), head: Some(b"b".to_vec()), head_ok: true }];
    assert_eq!(stack(&cyc, 1).len(), 2);
}

#[test]
fn nobody_holds_up_another_by_naming_its_base() {
    // a stranger's pull request "from" main, or from a branch they did not push
    assert!(!head_ok(b"main", b"dev", b"main", true, false, true));
    assert!(!head_ok(b"dev", b"dev", b"main", true, false, true));
    assert!(!head_ok(b"release", b"main", b"main", true, true, true));
    assert!(!head_ok(b"feature", b"main", b"main", true, false, false));
    assert!(!head_ok(b"feature", b"main", b"main", false, false, true));
    assert!(head_ok(b"feature", b"main", b"main", true, false, true));
    let prs = vec![
        Pr { number: 1, base: b"main".to_vec(), head: Some(b"feature".to_vec()), head_ok: true },
        Pr { number: 9, base: b"dev".to_vec(), head: Some(b"main".to_vec()), head_ok: head_ok(b"main", b"dev", b"main", true, false, true) },
    ];
    assert!(!stacked(&prs, &prs[0]));
}

proptest! {
    #[test]
    fn any_bytes_are_a_ruleset_or_not(b in prop::collection::vec(any::<u8>(), 0..120)) {
        if let Some(r) = Ruleset::decode(&b) {
            prop_assert_eq!(r.encode(), b);
        }
    }

    // a rule is ever passed over only by someone the ruleset names for it
    #[test]
    fn bypass_only_as_listed(actor in 0u8..4, rung in 1u8..6, forced in any::<bool>(), deleted in any::<bool>()) {
        let rung = [Rung::Read, Rung::Comment, Rung::Write, Rung::Manage, Rung::Owner][rung as usize - 1];
        let rules = main_rules(vec![Rule::NonFastForward, Rule::Deletion, pull_rule(1, false)], vec![Bypass { who: Who::Person(key(1)), rule: Some(R_DELETION), pulls_only: false }, Bypass { who: Who::Rung(Rung::Owner), rule: None, pulls_only: false }]);
        let mut p = push(actor, rung);
        p.forced = forced;
        p.deleted = deleted;
        for b in check(&rules, &p) {
            if b.bypassed {
                prop_assert!(rung == Rung::Owner || (actor == 1 && b.rule == R_DELETION));
            }
        }
    }

    #[test]
    fn globs_never_panic(p in prop::collection::vec(prop_oneof![Just(b'*'), Just(b'?'), Just(b'/'), Just(b'a')], 0..12), s in prop::collection::vec(prop_oneof![Just(b'/'), Just(b'a'), Just(b'b')], 0..12)) {
        let _ = matches(&p, &s);
        prop_assert!(matches(b"**", &s));
    }
}

#[test]
fn names_spelled_otherwise_are_caught() {
    use commonty_git_core::glob::fold;
    assert_eq!(fold(b"Secrets/./KEY.EXE. "), b"secrets/key.exe");
    assert_eq!(fold("ѕecrets\u{200b}/x.ｅｘｅ".as_bytes()), b"secrets/x.exe");
    assert_eq!(fold(b"a//b/run.exe:stream"), b"a/b/run.exe");
    let all = main_rules(vec![Rule::Extension { exts: vec![b"exe".to_vec()] }, Rule::FilePath { paths: vec![b"secrets/**".to_vec()] }], vec![]);
    let caught = |path: &[u8]| {
        let mut p = push(2, Rung::Write);
        p.files[0].path = path.to_vec();
        !allowed(&check(&all, &p))
    };
    for path in [&b"bin/x.EXE"[..], b"bin/x.exe.", b"bin/x.exe ", b"bin/x.Exe:zone", "bin/x.е\u{0445}e".as_bytes(), b"Secrets/key", b"./secrets/key", "ѕecrets/key".as_bytes()] {
        assert!(caught(path), "{}", String::from_utf8_lossy(path));
    }
    assert!(!caught(b"src/exe/main.rs") && !caught(b"docs/secrets.md") && !caught(b"Makefile"));
    // a rule naming the extension in capitals still catches it, as written and folded
    let caps = main_rules(vec![Rule::Extension { exts: vec![b".EXE".to_vec()] }], vec![]);
    for path in [&b"a/x.exe"[..], b"a/x.EXE", b"a/x.Exe."] {
        let mut p = push(2, Rung::Write);
        p.files[0].path = path.to_vec();
        assert!(!allowed(&check(&caps, &p)), "{}", String::from_utf8_lossy(path));
    }
    // a folder's writers, spelled otherwise
    let rules = main_rules(vec![Rule::Folder { path: b"firmware".to_vec(), approvals: 0, code_owners: false, writers: vec![key(4)] }], vec![]);
    let mut p = push(2, Rung::Write);
    p.files[0].path = b"FirmWare/./boot.c".to_vec();
    assert!(!allowed(&check(&rules, &p)));
    // an easier folder rule is never taken by a name that only folds to it
    let rules = main_rules(vec![pull_rule(1, false), Rule::Folder { path: b"docs".to_vec(), approvals: 0, code_owners: false, writers: vec![] }], vec![]);
    let mut p = push(2, Rung::Write);
    p.pull = Some(pr(5, vec![]));
    p.files[0].path = b"docs/a.md".to_vec();
    assert!(allowed(&check(&rules, &p)));
    p.files[0].path = b"DOCS/a.md".to_vec();
    assert!(!allowed(&check(&rules, &p)));
    // a ruleset on `release/*` covers `Release/1`; one excluding `old` does not exclude `OLD`
    let mut rs = main_rules(vec![Rule::Creation], vec![]);
    rs[0].1.include = vec![b"release/*".to_vec()];
    rs[0].1.exclude = vec![b"release/old".to_vec()];
    assert!(rs[0].1.covers(b"refs/heads/Release/1", b"main"));
    assert!(rs[0].1.covers(b"refs/heads/release/OLD", b"main"));
    assert!(!rs[0].1.covers(b"refs/heads/release/old", b"main"));
    // a message that must not say "bot" may not say it in capitals or Cyrillic either
    let pat = Pattern { op: Op::Contains, negate: true, text: b"bot".to_vec() };
    assert!(!pat.ok(b"by BOT") && !pat.ok("by bоt".as_bytes()) && pat.ok(b"by me"));
}


#[test]
fn a_tall_stack_is_quick() {
    let start = std::time::Instant::now();
    let prs: Vec<Pr> = (1..=20_000u64).map(|n| Pr { number: n, base: if n == 1 { b"main".to_vec() } else { format!("b{}", n - 1).into_bytes() }, head: Some(format!("b{n}").into_bytes()), head_ok: true }).collect();
    assert_eq!(stack(&prs, 20_000).len(), 20_000);
    assert_eq!(to_rebase(&prs, 1).len(), 19_999);
    assert_eq!(retarget(&prs, 1), vec![(2, b"main".to_vec())]);
    assert!(start.elapsed().as_secs() < 5);
}
