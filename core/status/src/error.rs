//! One thing wrong with a service

use crate::{Kinds, Level};
use serde::{Deserialize, Serialize};

/// `Own` is a kind of the service's own; `Unreachable` is no answer at all;
/// `Unknown` is an error met with no kind for it, which still counts
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "of", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Error<Own> {
    Own(Own),
    Unreachable,
    Unknown,
}

impl<Own: Copy> Error<Own> {
    /// what it means: how bad, and which operations
    pub fn meaning<K: Kinds<Own = Own>>(&self) -> (Level, &'static [K::Op]) {
        match *self {
            Error::Own(own) => K::meaning(own),
            Error::Unreachable => (Level::Down, K::OPS),
            Error::Unknown => (Level::Slow, K::OPS),
        }
    }
}
