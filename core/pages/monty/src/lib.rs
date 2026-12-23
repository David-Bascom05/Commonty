//! Pages' manifest for Monty (docs/design/monty-w7.md, Pages and Sites).
//!
//! Built against pages.md as designed (pull request 363). Actions map to the
//! requests Pages adds to agent.md (see [`requests`]); until they are there
//! the tests add them with `RequestSet::with`. Monty never types into a page:
//! no action edits a block, and page text is never in the state, only titles
//! and the kind of the selection. Public links wait for photos.md's links, so
//! the publishing action is written and ships when they work.

use commonty_monty_api::*;

pub mod data;
pub use data::{Page, PagesScreen};

const SERVICE: &str = "pages";

pub fn requests() -> Vec<(&'static str, Effect)> {
    vec![
        ("pages.search", Effect::Read),
        ("pages.export", Effect::Read),
        ("pages.create", Effect::Change),
        ("pages.rename", Effect::Change),
        ("pages.move", Effect::Change),
        ("pages.trash", Effect::Change),
        ("pages.restore", Effect::Change),
        ("pages.publish", Effect::Risky),
        ("pages.unpublish", Effect::Change),
    ]
}

pub fn request_set() -> RequestSet {
    requests()
        .into_iter()
        .fold(RequestSet::agent(), |r, (n, e)| r.with(n, e))
}

fn place(
    id: &str,
    title: &str,
    description: &str,
    screen: &str,
    say: &[&str],
    params: &[(&str, &str)],
) -> Place {
    Place {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        say: say.iter().map(|s| s.to_string()).collect(),
        route: ScreenRoute {
            screen: screen.into(),
        },
        params: params.iter().map(|(n, k)| item(n, k)).collect(),
        needs: Some(SERVICE.into()),
    }
}

fn item(name: &str, kind: &str) -> Param {
    Param::new(name, ParamType::Item { kind: kind.into() })
}

fn text(name: &str, max: u32) -> Param {
    Param::new(name, ParamType::Text { max })
}

fn control(id: &str, place: &str, label: &str) -> Control {
    Control {
        id: id.into(),
        place: place.into(),
        label: label.into(),
    }
}

fn action(
    id: &str,
    title: &str,
    description: &str,
    params: Vec<Param>,
    effect: Effect,
    request: &str,
) -> Action {
    Action {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params,
        effect,
        request: request.into(),
        undo: None,
        needs: Some(SERVICE.into()),
    }
}

fn go(place: &str) -> Step {
    Step::Go {
        place: place.into(),
        params: Default::default(),
    }
}

fn point(control: &str, text: &str) -> Step {
    Step::Point {
        control: control.into(),
        text: text.into(),
    }
}

fn say(text: &str) -> Step {
    Step::Say { text: text.into() }
}

fn wait_click(control: &str) -> Step {
    Step::Wait {
        event: WaitEvent::Clicked {
            control: control.into(),
        },
        timeout_secs: 120,
    }
}

fn routine(id: &str, title: &str, description: &str, steps: Vec<Step>) -> Routine {
    Routine {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params: vec![],
        needs_service: Some(SERVICE.into()),
        needs_place: None,
        steps,
    }
}

fn field(name: &str, origin: Origin, share: Share) -> FieldSpec {
    FieldSpec {
        name: name.into(),
        origin,
        share,
    }
}

/// Bump with any change to the manifest; a test pins its hash.
pub const VERSION: u32 = 1;

pub fn manifest() -> Manifest {
    Manifest {
        app: SERVICE.into(),
        version: VERSION,
        places: vec![
            place(
                "pages.home",
                "Pages",
                "The member's pages and sections",
                "pages/home",
                &["my notes", "documents"],
                &[],
            ),
            place(
                "pages.page",
                "Page",
                "One page",
                "pages/page",
                &[],
                &[("page", "page")],
            ),
            place(
                "pages.database",
                "Database",
                "One database: its table, board and other views",
                "pages/database",
                &["table"],
                &[("database", "database")],
            ),
            place(
                "pages.section",
                "Section",
                "A section's sidebar of pages",
                "pages/section",
                &[],
                &[("section", "section")],
            ),
            place(
                "pages.search",
                "Search",
                "Search the member's pages",
                "pages/search",
                &["find a page"],
                &[],
            ),
            place(
                "pages.trash",
                "Trash",
                "Pages moved to Trash, kept 30 days; restore them here",
                "pages/trash",
                &["deleted pages", "bin"],
                &[],
            ),
            place(
                "pages.published",
                "Published pages",
                "The pages the member made public and their links",
                "pages/published",
                &["public pages", "shared links"],
                &[],
            ),
            place(
                "pages.import",
                "Import",
                "Bring pages in from files or another tool",
                "pages/import",
                &[],
                &[],
            ),
            place(
                "pages.export",
                "Export",
                "Save pages as files",
                "pages/export",
                &[],
                &[],
            ),
            place(
                "pages.settings",
                "Pages settings",
                "How Pages keeps and shares pages",
                "pages/settings",
                &[],
                &[],
            ),
        ],
        controls: vec![
            control("pages.new-page", "pages.home", "New page"),
            control("pages.new-database", "pages.home", "New database"),
            control("pages.share-button", "pages.page", "Share"),
            control("pages.publish-button", "pages.page", "Publish"),
            control("pages.comments-tab", "pages.page", "Comments"),
            control("pages.history-button", "pages.page", "History"),
            control("pages.add-view", "pages.database", "Add a view"),
            control("pages.export-button", "pages.export", "Export"),
            control("pages.import-button", "pages.import", "Import"),
        ],
        actions: vec![
            action(
                "pages.page-search",
                "Search pages",
                "Find pages by their title or, where allowed, their text",
                vec![text("query", 100)],
                Effect::Read,
                "pages.search",
            ),
            action(
                "pages.page-create",
                "New page",
                "Make a new page under a section, with a title",
                vec![item("section", "section"), text("title", 200)],
                Effect::Change,
                "pages.create",
            ),
            action(
                "pages.page-rename",
                "Rename a page",
                "Change a page's title",
                vec![item("page", "page"), text("title", 200)],
                Effect::Change,
                "pages.rename",
            ),
            action(
                "pages.page-move",
                "Move a page",
                "Move a page into a section or under another page",
                vec![item("page", "page"), item("into", "section")],
                Effect::Change,
                "pages.move",
            ),
            action(
                "pages.page-trash",
                "Move to Trash",
                "Move a page to Trash; it is kept 30 days",
                vec![item("page", "page")],
                Effect::Change,
                "pages.trash",
            ),
            action(
                "pages.page-restore",
                "Restore a page",
                "Bring a page back from Trash",
                vec![item("page", "page")],
                Effect::Change,
                "pages.restore",
            ),
            action(
                "pages.page-publish",
                "Publish a page",
                "Make a page public by a link anyone can open",
                vec![item("page", "page")],
                Effect::Risky,
                "pages.publish",
            ),
            action(
                "pages.page-unpublish",
                "Unpublish a page",
                "Take a page's public link down",
                vec![item("page", "page")],
                Effect::Change,
                "pages.unpublish",
            ),
            action(
                "pages.page-export",
                "Export a page",
                "Save a page as a file",
                vec![item("page", "page")],
                Effect::Read,
                "pages.export",
            ),
        ],
        routines: vec![
            routine(
                "pages.new-page-tour",
                "Make a page",
                "Show how to make a new page",
                vec![
                    go("pages.home"),
                    point("pages.new-page", "Start here."),
                    wait_click("pages.new-page"),
                    say("Type a title, then press Enter to start writing."),
                ],
            ),
            routine(
                "pages.share-tour",
                "Share a page",
                "Show how to share a page with someone",
                vec![
                    go("pages.page"),
                    point("pages.share-button", "Choose who can see or edit it here."),
                ],
            ),
            routine(
                "pages.publish-tour",
                "Publish a page",
                "Explain public links and show the publish button",
                vec![
                    go("pages.page"),
                    say("A public link lets anyone with the link read a copy of this page."),
                    point(
                        "pages.publish-button",
                        "Publishing asks first, and you choose when the link ends.",
                    ),
                ],
            ),
            routine(
                "pages.database-tour",
                "Use a database",
                "Show how to add a view to a database",
                vec![
                    go("pages.database"),
                    point(
                        "pages.add-view",
                        "Add a table, board or calendar view here.",
                    ),
                ],
            ),
            routine(
                "pages.import-tour",
                "Import pages",
                "Show where to bring pages in",
                vec![
                    go("pages.import"),
                    point("pages.import-button", "Choose the files here."),
                    say("Nothing is imported until you confirm."),
                ],
            ),
        ],
        index: IndexSpec {
            kinds: vec!["page".into(), "database".into(), "section".into()],
            // David, 2026-12-21: published to Monty by default
            default_on: true,
        },
        state: StateSchema {
            shares: true,
            fields: vec![
                field("title", Origin::Foreign, Share::Decide),
                field("section", Origin::Foreign, Share::Decide),
                field("can-edit", Origin::App, Share::Decide),
                field("published", Origin::App, Share::Decide),
            ],
        },
    }
}

pub struct PagesMonty {
    pub screen: Option<PagesScreen>,
    pub pages: Vec<Page>,
}

impl MontyApp for PagesMonty {
    fn manifest(&self) -> Manifest {
        manifest()
    }
    fn state(&self) -> Option<AppState> {
        self.screen.as_ref().map(|s| s.state())
    }
    fn index(&self) -> Option<&dyn IndexProvider> {
        Some(self)
    }
}

impl IndexProvider for PagesMonty {
    fn items(&self, space: &str) -> Vec<IndexItem> {
        data::items(&self.pages, space)
    }
}
