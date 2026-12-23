//! Typed and spoken phrasings for everything Projects publishes, each with
//! the decision it must get (docs/design/monty-w7.md, Tests). Held to the
//! manifest, and a place the members reach by a parameter carries one.

use commonty_projects_monty::manifest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Go(&'static str),
    Act(&'static str),
    Routine(&'static str),
}
use Want::*;

const CASES: &[(&str, Want)] = &[
    ("open my inbox", Go("projects.inbox")),
    ("what needs my attention", Go("projects.inbox")),
    ("show my issues", Go("projects.my-issues")),
    ("what is assigned to me", Go("projects.my-issues")),
    ("go to the engineering team", Go("projects.team")),
    ("open the triage", Go("projects.triage")),
    ("show the issues of ENG", Go("projects.issues")),
    ("open the board", Go("projects.board")),
    ("show the kanban for the home team", Go("projects.board")),
    ("show the calendar of due dates", Go("projects.calendar")),
    ("open the current sprint", Go("projects.active-cycle")),
    ("show the active cycle", Go("projects.active-cycle")),
    ("list the projects of the team", Go("projects.projects")),
    ("open the launch project", Go("projects.project")),
    ("open ENG-42", Go("projects.issue")),
    ("show issue ENG-42", Go("projects.issue")),
    ("show the roadmap", Go("projects.roadmap")),
    ("what was shared with me", Go("projects.shared-with-me")),
    (
        "show the gantt for the launch project",
        Go("projects.gantt"),
    ),
    ("who has too much work", Go("projects.workload")),
    ("open my timesheet", Go("projects.time")),
    ("show the reports", Go("projects.reports")),
    (
        "open the settings of the engineering team",
        Go("projects.team-settings"),
    ),
    ("who is on the team", Go("projects.members")),
    ("take me to the import page", Go("projects.import")),
    ("show the integrations", Go("projects.integrations")),
    (
        "open the notification settings",
        Go("projects.notifications"),
    ),
    ("find the issues about the gate", Act("projects.search")),
    ("search my issues for login", Act("projects.search")),
    (
        "make a new issue called fix the gate in ENG",
        Act("projects.issue-create"),
    ),
    (
        "create an issue for the broken login",
        Act("projects.issue-create"),
    ),
    ("move ENG-42 to in progress", Act("projects.issue-status")),
    ("cancel ENG-42", Act("projects.issue-status")),
    ("mark this issue done", Act("projects.issue-status")),
    ("make ENG-42 urgent", Act("projects.issue-priority")),
    (
        "set the priority of this to low",
        Act("projects.issue-priority"),
    ),
    ("assign ENG-42 to Sam", Act("projects.issue-assign")),
    ("give this issue to Priya", Act("projects.issue-assign")),
    ("assign ENG-42 to me", Act("projects.issue-assign-me")),
    ("I will take this one", Act("projects.issue-assign-me")),
    (
        "set the due date of ENG-42 to Friday",
        Act("projects.issue-due"),
    ),
    ("this is due next week", Act("projects.issue-due")),
    (
        "comment on ENG-42 that I am looking at it",
        Act("projects.issue-comment"),
    ),
    (
        "reply on this issue that it is fixed",
        Act("projects.issue-comment"),
    ),
    (
        "link ENG-42 to the pull request",
        Act("projects.issue-link"),
    ),
    (
        "attach the design page to this issue",
        Act("projects.issue-link"),
    ),
    (
        "accept ENG-50 into the backlog",
        Act("projects.triage-accept"),
    ),
    ("accept this triage issue", Act("projects.triage-accept")),
    (
        "decline ENG-51 as a duplicate",
        Act("projects.triage-decline"),
    ),
    (
        "decline this issue because it is out of scope",
        Act("projects.triage-decline"),
    ),
    ("how do I make an issue", Routine("projects.new-issue-tour")),
    (
        "show me how to add a task",
        Routine("projects.new-issue-tour"),
    ),
    ("how does the board work", Routine("projects.board-tour")),
    (
        "show me how to switch views",
        Routine("projects.board-tour"),
    ),
    ("how do I triage", Routine("projects.triage-tour")),
    (
        "walk me through accepting issues",
        Routine("projects.triage-tour"),
    ),
    (
        "how do I connect a repository to a team",
        Routine("projects.link-git-tour"),
    ),
    (
        "how do pull requests close issues",
        Routine("projects.link-git-tour"),
    ),
    (
        "how do I import from another tracker",
        Routine("projects.import-tour"),
    ),
    (
        "show me where to import issues",
        Routine("projects.import-tour"),
    ),
];

fn count(f: fn(&'static str) -> Want, id: &str) -> usize {
    CASES
        .iter()
        .filter(|(_, w)| match (w, f("")) {
            (Go(a), Go(_)) | (Act(a), Act(_)) | (Routine(a), Routine(_)) => *a == id,
            _ => false,
        })
        .count()
}

#[test]
fn every_phrasing_names_something_published() {
    let m = manifest();
    for (t, w) in CASES {
        let ok = match w {
            Go(i) => m.place(i).is_some(),
            Act(i) => m.action(i).is_some(),
            Routine(i) => m.routine(i).is_some(),
        };
        assert!(ok, "'{t}' wants {w:?}, which is not published");
    }
}

#[test]
fn everything_published_has_phrasings() {
    let m = manifest();
    for p in &m.places {
        assert!(count(Go, &p.id) >= 1, "place {}", p.id);
    }
    for a in &m.actions {
        assert!(count(Act, &a.id) >= 2, "action {}", a.id);
    }
    for r in &m.routines {
        assert!(count(Routine, &r.id) >= 2, "routine {}", r.id);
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

#[test]
fn aliases_are_unique() {
    let mut seen = std::collections::HashMap::new();
    for p in &manifest().places {
        for a in &p.say {
            if let Some(o) = seen.insert(a.clone(), p.id.clone()) {
                panic!("alias '{a}' on {o} and {}", p.id);
            }
        }
    }
}

#[test]
fn no_routine_changes_anything() {
    use commonty_monty_api::Step;
    fn walk(s: &[Step]) {
        for x in s {
            match x {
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
