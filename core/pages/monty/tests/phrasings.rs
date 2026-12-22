//! Typed and spoken phrasings for everything Pages publishes
//! (docs/design/monty-w7.md, Tests), held to the manifest.

use commonty_pages_monty::manifest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Go(&'static str),
    Act(&'static str),
    Routine(&'static str),
}
use Want::*;

const CASES: &[(&str, Want)] = &[
    ("open my notes", Go("pages.home")),
    ("go to my documents", Go("pages.home")),
    ("open the trip notes page", Go("pages.page")),
    ("open the budget database", Go("pages.database")),
    ("show the table of tasks", Go("pages.database")),
    ("open the trips section", Go("pages.section")),
    ("find a page about taxes", Go("pages.search")),
    ("search my pages", Go("pages.search")),
    ("open the trash", Go("pages.trash")),
    ("show my deleted pages", Go("pages.trash")),
    ("show my published pages", Go("pages.published")),
    ("which pages are public", Go("pages.published")),
    ("take me to import", Go("pages.import")),
    ("open the export screen", Go("pages.export")),
    ("open the settings of pages", Go("pages.settings")),
    (
        "look for pages that mention the move",
        Act("pages.page-search"),
    ),
    ("search the pages for passport", Act("pages.page-search")),
    (
        "make a new page called packing list in trips",
        Act("pages.page-create"),
    ),
    (
        "create a page for the meeting notes",
        Act("pages.page-create"),
    ),
    ("rename this page to final plan", Act("pages.page-rename")),
    (
        "change the title of trip notes to italy",
        Act("pages.page-rename"),
    ),
    ("move trip notes into the archive", Act("pages.page-move")),
    ("put this page under work", Act("pages.page-move")),
    ("delete the packing list page", Act("pages.page-trash")),
    ("move this page to the trash", Act("pages.page-trash")),
    ("bring back the packing list", Act("pages.page-restore")),
    ("restore the page I deleted", Act("pages.page-restore")),
    ("publish the trip notes", Act("pages.page-publish")),
    ("make this page public", Act("pages.page-publish")),
    ("take the trip notes link down", Act("pages.page-unpublish")),
    (
        "stop sharing this page publicly",
        Act("pages.page-unpublish"),
    ),
    ("save this page as a file", Act("pages.page-export")),
    ("export the trip notes", Act("pages.page-export")),
    ("how do I make a page", Routine("pages.new-page-tour")),
    (
        "show me how to start a new note",
        Routine("pages.new-page-tour"),
    ),
    ("how do I share a page", Routine("pages.share-tour")),
    (
        "let someone else edit this page",
        Routine("pages.share-tour"),
    ),
    ("what is a public link", Routine("pages.publish-tour")),
    ("how do I publish a page", Routine("pages.publish-tour")),
    (
        "how do I add a view to a database",
        Routine("pages.database-tour"),
    ),
    ("show me how databases work", Routine("pages.database-tour")),
    (
        "how do I bring in pages from another app",
        Routine("pages.import-tour"),
    ),
    (
        "show me where to import notes",
        Routine("pages.import-tour"),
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
    for r in &manifest().routines {
        for s in &r.steps {
            assert!(!matches!(s, Step::Run { .. }), "{} runs an action", r.id);
        }
    }
}
