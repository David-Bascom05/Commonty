//! The phrasings Git ships for everything it publishes (docs/design/monty-w7.md,
//! Tests): typed and spoken, each with the decision it must get. They are
//! data for W3's evaluation set; here they are held to the manifest, so a
//! phrasing cannot name something that is not published, and nothing is
//! published without phrasings.

use commonty_git_monty::manifest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Go(&'static str),
    Act(&'static str),
    Routine(&'static str),
}
use Want::*;

const CASES: &[(&str, Want)] = &[
    ("go to my repositories", Go("git.repos")),
    ("show my repos", Go("git.repos")),
    ("open my code", Go("git.repos")),
    ("take me to the site repository", Go("git.repo")),
    ("show the files of the site repo", Go("git.repo-code")),
    ("show me the source of site", Go("git.repo-code")),
    ("show the commits of site", Go("git.repo-commits")),
    ("open the log", Go("git.repo-commits")),
    ("what branches does site have", Go("git.repo-branches")),
    ("show the tags", Go("git.repo-branches")),
    ("open the issues of site", Go("git.repo-issues")),
    ("show the bugs", Go("git.repo-issues")),
    ("open the pull requests", Go("git.repo-pulls")),
    ("show the PRs of site", Go("git.repo-pulls")),
    ("did the build pass", Go("git.repo-checks")),
    ("show the CI runs of site", Go("git.repo-checks")),
    ("show the releases of site", Go("git.repo-releases")),
    (
        "open the settings of the site repository",
        Go("git.repo-settings"),
    ),
    ("make a new repository", Go("git.new-repo")),
    ("create a repo", Go("git.new-repo")),
    ("open the public page of site", Go("git.site")),
    ("open pull request 7 of site", Go("git.pull")),
    ("show me that pull request", Go("git.pull")),
    ("list the open pull requests of site", Act("git.pulls-list")),
    ("which PRs are waiting in site", Act("git.pulls-list")),
    (
        "open a pull request from fix-gate into main in site",
        Act("git.pull-create"),
    ),
    ("ask to merge my branch into main", Act("git.pull-create")),
    ("approve pull request 7", Act("git.pull-approve")),
    ("approve this PR", Act("git.pull-approve")),
    ("merge pull request 7", Act("git.pull-merge")),
    ("squash and merge this pull request", Act("git.pull-merge")),
    ("list the open issues of site", Act("git.issues-list")),
    ("what bugs are open in site", Act("git.issues-list")),
    (
        "open an issue in site called the gate sticks",
        Act("git.issue-create"),
    ),
    ("report a bug in site", Act("git.issue-create")),
    (
        "comment on issue 3 that I can reproduce it",
        Act("git.issue-comment"),
    ),
    (
        "reply on this pull request that it looks good",
        Act("git.issue-comment"),
    ),
    ("close issue 3", Act("git.issue-close")),
    ("this bug is fixed, close it", Act("git.issue-close")),
    ("list my repositories", Act("git.repos-list")),
    ("what repositories do I have", Act("git.repos-list")),
    ("list the branches of site", Act("git.refs-list")),
    (
        "which tags does the site repository have",
        Act("git.refs-list"),
    ),
    (
        "set the description of site to a small website",
        Act("git.describe"),
    ),
    (
        "describe the site repository as my homepage",
        Act("git.describe"),
    ),
    ("make site private", Act("git.private")),
    ("make the site repository private again", Act("git.private")),
    ("make site public", Act("git.public")),
    (
        "publish the site repository so anyone can read it",
        Act("git.public"),
    ),
    ("delete the site repository", Act("git.delete")),
    ("remove the old repo for good", Act("git.delete")),
    ("how do I add a repository", Routine("git.add-repo-tour")),
    (
        "walk me through making a repo",
        Routine("git.add-repo-tour"),
    ),
    ("how do I clone site", Routine("git.clone-tour")),
    ("where is the clone link", Routine("git.clone-tour")),
    (
        "what does making a repo public mean",
        Routine("git.go-public-tour"),
    ),
    (
        "show me how to make a repository public",
        Routine("git.go-public-tour"),
    ),
    (
        "how do I open a pull request",
        Routine("git.pull-request-tour"),
    ),
    (
        "show me how to ask for a merge",
        Routine("git.pull-request-tour"),
    ),
];

#[test]
fn every_phrasing_names_something_published() {
    let m = manifest();
    for (text, want) in CASES {
        let ok = match want {
            Go(id) => m.place(id).is_some(),
            Act(id) => m.action(id).is_some(),
            Routine(id) => m.routine(id).is_some(),
        };
        assert!(ok, "'{text}' wants {want:?}, which is not published");
    }
}

#[test]
fn everything_published_has_at_least_two_phrasings() {
    let m = manifest();
    let n = |f: fn(&'static str) -> Want, id: &str| {
        CASES
            .iter()
            .filter(|(_, x)| match (x, f("")) {
                (Go(a), Go(_)) | (Act(a), Act(_)) | (Routine(a), Routine(_)) => *a == id,
                _ => false,
            })
            .count()
    };
    // places that are reached through another place's phrasing (the bare
    // repository) or only by a routine step carry fewer; none carries none
    for p in &m.places {
        let c = n(Go, &p.id);
        assert!(c >= 1, "place {} has no phrasing", p.id);
    }
    for a in &m.actions {
        let c = n(Act, &a.id);
        assert!(c >= 2, "action {} has {c} phrasings", a.id);
    }
    for r in &m.routines {
        let c = n(Routine, &r.id);
        assert!(c >= 2, "routine {} has {c} phrasings", r.id);
    }
}

#[test]
fn phrasings_are_distinct_and_plain() {
    let mut seen = std::collections::HashSet::new();
    for (t, _) in CASES {
        assert!(seen.insert(*t), "'{t}' twice");
        assert!(t.len() < 120 && !t.contains('\n'));
    }
}

/// a spoken alias in a place's `say` is a phrasing too (voice uses the same
/// decisions): each is short and not shared by two places
#[test]
fn aliases_are_unique() {
    let m = manifest();
    let mut seen = std::collections::HashMap::new();
    for p in &m.places {
        for a in &p.say {
            if let Some(other) = seen.insert(a.clone(), p.id.clone()) {
                panic!("alias '{a}' is on {} and {}", other, p.id);
            }
        }
    }
}

/// The go-public tour explains and points; the change itself is the card
/// of `git.public`, never a step of a routine.
#[test]
fn no_routine_changes_anything() {
    use commonty_monty_api::Step;
    fn walk(steps: &[Step]) {
        for s in steps {
            match s {
                Step::Run { action, .. } => panic!("routine runs {action}"),
                Step::Branch {
                    then, otherwise, ..
                } => {
                    walk(then);
                    walk(otherwise)
                }
                _ => {}
            }
        }
    }
    for r in &manifest().routines {
        walk(&r.steps);
    }
}
