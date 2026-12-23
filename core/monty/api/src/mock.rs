//! A mock app for tests: it publishes a manifest, returns the state and items
//! it is given, and counts what it was asked.

use crate::index::{IndexItem, IndexProvider};
use crate::manifest::Manifest;
use crate::state::AppState;
use crate::MontyApp;
use std::cell::Cell;

pub struct MockApp {
    pub manifest: Manifest,
    pub state: Option<AppState>,
    pub items: Vec<IndexItem>,
    /// how many times the shell asked for the state: never on a timer, so a
    /// test can hold it to one per message
    pub state_calls: Cell<u32>,
}

impl MockApp {
    pub fn new(manifest: Manifest) -> MockApp {
        MockApp {
            manifest,
            state: None,
            items: vec![],
            state_calls: Cell::new(0),
        }
    }
    pub fn with_state(mut self, s: AppState) -> MockApp {
        self.state = Some(s);
        self
    }
    pub fn with_items(mut self, items: Vec<IndexItem>) -> MockApp {
        self.items = items;
        self
    }
}

impl MontyApp for MockApp {
    fn manifest(&self) -> Manifest {
        self.manifest.clone()
    }
    fn state(&self) -> Option<AppState> {
        self.state_calls.set(self.state_calls.get() + 1);
        self.state.clone()
    }
    fn index(&self) -> Option<&dyn IndexProvider> {
        self.manifest
            .index
            .offered()
            .then_some(self as &dyn IndexProvider)
    }
}

impl IndexProvider for MockApp {
    fn items(&self, _space: &str) -> Vec<IndexItem> {
        self.items.clone()
    }
}
