//! The Help manifest: what the docs publish to Monty through W2's `commonty-monty-api` (monty.md, Docs
//! knowledge): a place for every help page ("go to Help: Devices") and one `read` action, `docs`, which
//! searches the docs. No state, no items, no routines: Help shows the member nothing of their own.

use crate::bundle::Bundle;
use commonty_monty_api::*;

/// The app's name: every id below starts with it.
pub const APP: &str = "help";
/// The request the `docs` action maps to. It is read-only and local (the index is on the device); it joins
/// agent.md's request list, in the three places agent.md names, in this workstream's second pull request.
pub const SEARCH_REQUEST: &str = "docs.search";

pub struct HelpApp<'a> {
    pub bundle: &'a Bundle,
}

/// `help.<page>`; a place's id has no `/`.
pub fn place_id(page: &str) -> String {
    format!("{APP}.{}", page.replace('/', "-"))
}

impl MontyApp for HelpApp<'_> {
    fn manifest(&self) -> Manifest {
        let mut places = vec![Place {
            id: format!("{APP}.docs"),
            title: "Help".into(),
            description: "Commonty's help pages: how to install, sign in, and use each app".into(),
            say: vec!["help".into(), "docs".into(), "documentation".into(), "guide".into()],
            route: ScreenRoute { screen: "help".into() },
            params: vec![],
            needs: None,
        }];
        for p in &self.bundle.pages {
            // A page called "docs" would collide with the root place; the build refuses it (see `check`).
            places.push(Place {
                id: place_id(&p.id),
                title: format!("Help: {}", p.title),
                description: if p.description.is_empty() { p.title.clone() } else { p.description.clone() },
                say: vec![],
                route: ScreenRoute { screen: format!("help/{}", p.id) },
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
