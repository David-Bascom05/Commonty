//! The index of the member's things: titles and descriptions, for finding and
//! going to things. Built and kept on the device only; this crate holds the
//! shapes and the provider trait. The sealed store and the shortlist are
//! W2's pull request 2.

use crate::state::Origin;
use serde::{Deserialize, Serialize};

/// What an app offers to index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexSpec {
    /// the kinds of item it provides (`folder`, `repo`, `album`, `thread`);
    /// empty means no index
    pub kinds: Vec<String>,
    /// Settings, Monty, "Monty knows this app's items". David's answer 2: on
    /// by default for Files, Git, Photos, Movies and Mail
    pub default_on: bool,
}

impl IndexSpec {
    pub fn none() -> IndexSpec {
        IndexSpec {
            kinds: vec![],
            default_on: false,
        }
    }
    pub fn offered(&self) -> bool {
        !self.kinds.is_empty()
    }
}

/// `{ id, kind, title, description, place, origin, updated }`. The
/// description is made by the service from what it already holds, never from
/// file or mail bodies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexItem {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub description: String,
    /// the Place that opens it
    pub place: String,
    /// a mail thread's subject is `Foreign`
    pub origin: Origin,
    /// seconds since the epoch
    pub updated: u64,
}

pub trait IndexProvider {
    /// Every item the member might want to go to or act on, in one space.
    fn items(&self, space: &str) -> Vec<IndexItem>;
}
