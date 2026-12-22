//! Namespaced ids: `files.move`, `settings.devices`. An app may publish only
//! ids that start with its own name and a dot.

use serde::{Deserialize, Serialize};

/// A dotted id of lowercase letters, digits and hyphens, at least two parts.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Id(String);

impl Id {
    pub fn new(s: &str) -> Result<Id, String> {
        if s.len() > 80 {
            return Err(format!("id too long: {s:?}"));
        }
        let parts: Vec<&str> = s.split('.').collect();
        if parts.len() < 2 {
            return Err(format!("id needs an app and a name: {s:?}"));
        }
        for p in &parts {
            let ok = !p.is_empty()
                && !p.starts_with('-')
                && !p.ends_with('-')
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !ok {
                return Err(format!("bad id part {p:?} in {s:?}"));
            }
        }
        Ok(Id(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The app part: everything before the first dot.
    pub fn app(&self) -> &str {
        self.0.split('.').next().unwrap_or("")
    }

    pub fn is_in_app(&self, app: &str) -> bool {
        self.app() == app
    }
}

impl TryFrom<String> for Id {
    type Error = String;
    fn try_from(s: String) -> Result<Id, String> {
        Id::new(&s)
    }
}

impl From<Id> for String {
    fn from(i: Id) -> String {
        i.0
    }
}

impl std::fmt::Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
