//! What a contact is shown of a thing, the same for every app: its facts
//! (`decide::Thing::facts`) as the person's app writes them and the contact's
//! reads them.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The thing itself, among its files
pub const WHOLE: &str = "whole";
/// A picture of it of a screen's size
pub const SCREEN: &str = "screen";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facts {
    /// as the person sees it named, folders and all
    pub title: String,
    /// when it was made or taken, seconds since 1970
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    /// as MIME says it; empty: not known
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// its bytes, as the person's app counts them
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// what else there is to read of it: all of a thing that is a record
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub more: BTreeMap<String, String>,
}

impl Facts {
    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("plain values")
    }

    /// One that doesn't read is shown without a name, never left out
    pub fn read(bytes: &[u8]) -> Facts {
        serde_json::from_slice(bytes).unwrap_or_default()
    }

    /// A file name to save it under: nothing of a path, nothing hidden
    pub fn file_name(&self) -> String {
        let last = self.title.rsplit(['/', '\\']).next().unwrap_or_default();
        let plain: String = last.chars().map(|c| if c.is_control() || ":*?\"<>|".contains(c) { '_' } else { c }).collect();
        let plain = plain.trim().trim_start_matches(['.', '~']).trim_end_matches('.');
        if plain.is_empty() { "unnamed".into() } else { plain.chars().take(120).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_never_a_path_and_what_does_not_read_is_still_shown() {
        let f = |t: &str| Facts { title: t.into(), ..Default::default() }.file_name();
        for (title, name) in [("a/b.jpg", "b.jpg"), ("../../etc/passwd", "passwd"), ("..", "unnamed"), ("", "unnamed"), ("~x", "x"), ("a\\c:\n.txt", "c__.txt"), (".hidden", "hidden")] {
            assert_eq!(f(title), name, "{title}");
        }
        let all = Facts { title: "b".into(), at: Some(-5), kind: "image/jpeg".into(), size: Some(3), more: [("user".into(), "ann".into())].into() };
        assert_eq!(Facts::read(&all.encode()), all);
        assert_eq!(Facts::read(b"not that"), Facts::default());
    }
}
