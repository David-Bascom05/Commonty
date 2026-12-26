//! The Help manifest: what the docs publish to Monty through W2's `commonty-monty-api` (monty.md, Docs
//! knowledge): a place for each folder of the guide ("go to Help: Files") and one `read` action,
//! `help.search`, which finds the pages. They are not places: a manifest is short enough to choose from,
//! and a guide has hundreds of pages. No state, no items, no routines: Help shows the member nothing of their own.

use crate::bundle::Bundle;
use commonty_monty_api::*;
use std::collections::BTreeSet;

/// The app's name: every id below starts with it.
pub const APP: &str = "help";
/// The request the `docs` action maps to. It is read-only and local (the index is on the device); it joins
/// agent.md's request list, in the three places agent.md names, in this workstream's second pull request.
pub const SEARCH_REQUEST: &str = "docs.search";

pub struct HelpApp<'a> {
    pub bundle: &'a Bundle,
}

/// The place that is the whole guide, and the one of a page in no folder.
const ROOT: &str = "docs";

/// `help.<folder>`; a place's id has no `/`.
fn folder_place(folder: &str) -> String {
    format!("{APP}.{}", folder.replace('/', "-"))
}

/// Every folder with a page in it or below it, by its path (`apps/files`), in order.
fn folders(bundle: &Bundle) -> BTreeSet<&str> {
    let above = |id| std::iter::successors(Some(id), |p: &&str| p.rsplit_once('/').map(|(f, _)| f)).skip(1);
    bundle.pages.iter().flat_map(|p| above(p.id.as_str())).collect()
}

/// The place a page is found in: its folder's, or Help itself. A folder's own page is that folder's place.
pub fn place_of(bundle: &Bundle, page: &str) -> String {
    let folders = folders(bundle);
    let folder = if folders.contains(page) { Some(page) } else { page.rsplit_once('/').map(|(f, _)| f) };
    folder_place(folder.unwrap_or(ROOT))
}

/// A folder without a page of its own is called by its name: `your-boxes` is "Your boxes".
fn name_of(folder: &str) -> String {
    let words = folder.rsplit('/').next().unwrap_or(folder).replace('-', " ");
    let mut c = words.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

impl MontyApp for HelpApp<'_> {
    fn manifest(&self) -> Manifest {
        let mut places = vec![Place {
            id: folder_place(ROOT),
            title: "Help".into(),
            description: "Commonty's help pages: how to install, sign in, and use each app".into(),
            say: vec!["help".into(), "docs".into(), "documentation".into(), "guide".into()],
            route: ScreenRoute { screen: "help".into() },
            params: vec![],
            needs: None,
        }];
        for folder in folders(self.bundle) {
            let page = self.bundle.page(folder);
            let title = page.map_or_else(|| name_of(folder), |p| p.title.clone());
            let said = page.map(|p| p.description.clone()).filter(|d| !d.is_empty());
            places.push(Place {
                id: folder_place(folder),
                title: format!("Help: {title}"),
                description: said.unwrap_or_else(|| format!("The help pages about {title}")),
                say: vec![],
                route: ScreenRoute { screen: format!("help/{folder}") },
                params: vec![],
                needs: None,
            });
        }
        Manifest {
            app: APP.into(),
            // Changes whenever the bundle does, so the decision model's cached prefix is rebuilt.
            version: u32::from_str_radix(&self.bundle.hash[..8], 16).unwrap_or(0),
            places,
            routines: vec![],
            controls: vec![],
            actions: vec![Action {
                id: format!("{APP}.search"),
                title: "Search the docs".into(),
                description: "Look up how Commonty itself works in its own documentation, for a question about the app".into(),
                params: vec![Param::new("query", ParamType::Text { max: 200 })],
                effect: Effect::Read,
                request: SEARCH_REQUEST.into(),
                undo: None,
                needs: None,
            }],
            index: IndexSpec::none(),
            state: StateSchema::none(),
        }
    }
    fn state(&self) -> Option<AppState> {
        None
    }
    fn index(&self) -> Option<&dyn IndexProvider> {
        None
    }
}

/// agent.md's requests plus `docs.search`, for the contract test and the registry checks until agent.md
/// lists it.
pub fn requests() -> RequestSet {
    RequestSet::agent().with(SEARCH_REQUEST, Effect::Read)
}
