//! How much a program or a key may do without asking: the four levels David
//! chose (2026-12-15, docs/design/cli.md, Levels). One type for a program
//! known by its file and for one known by its key.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// asked each time, reads and changes alike
    Ask,
    /// reads; changes refused
    Read,
    /// reads and changes; risky steps asked every time
    #[default]
    Default,
    /// everything, risky steps too, never asked
    All,
}

impl Level {
    pub fn words(self) -> &'static str {
        match self {
            Level::Ask => "Ask every time",
            Level::Read => "Allow reads only",
            Level::Default => "Allow, ask before risky steps",
            Level::All => "Allow everything",
        }
    }

    pub fn parse(s: &str) -> Option<Level> {
        serde_json::from_value(serde_json::Value::String(s.into())).ok()
    }

    /// Whether it may be done at all: a change never at Read.
    pub fn permits(self, writes: bool) -> bool {
        !(writes && self == Level::Read)
    }

    /// Whether a risky step is put to the person.
    pub fn asks_step(self, risky: bool) -> bool {
        risky && self != Level::All
    }

    /// Whether one step is put to the person, for any reason.
    pub fn asks(self, risky: bool) -> bool {
        self == Level::Ask || self.asks_step(risky)
    }
}
