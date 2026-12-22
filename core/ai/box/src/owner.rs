//! The box owner's AI settings (docs/design/ai.md, The box owner's view):
//! one file the owner edits. No file means the default, sharing on with all
//! of it; a file that cannot be read means sharing off, never more than the
//! owner may have meant.
use crate::queue::Cap;
use serde::Deserialize;

const MAX_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Owner {
    #[serde(default = "all")]
    pub share: Cap,
}

fn all() -> Cap {
    Cap::All
}

impl Default for Owner {
    fn default() -> Owner {
        Owner { share: Cap::All }
    }
}

/// The settings from the file's bytes, `None` when there is no file
pub fn load(file: Option<&[u8]>) -> Owner {
    let Some(bytes) = file else { return Owner::default() };
    if bytes.len() > MAX_BYTES {
        return Owner { share: Cap::Off };
    }
    serde_json::from_slice(bytes).unwrap_or(Owner { share: Cap::Off })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_file_shares_all_and_an_empty_one_too() {
        assert_eq!(load(None).share, Cap::All);
        assert_eq!(load(Some(b"{}")).share, Cap::All);
    }

    #[test]
    fn the_owner_can_cap_or_turn_sharing_off() {
        assert_eq!(load(Some(br#"{"share":"half"}"#)).share, Cap::Half);
        assert_eq!(load(Some(br#"{"share":"night"}"#)).share, Cap::Night);
        assert_eq!(load(Some(br#"{"share":"off"}"#)).share, Cap::Off);
    }

    #[test]
    fn a_file_that_cannot_be_read_turns_sharing_off() {
        for bad in [&b"not json"[..], br#"{"share":"most"}"#, br#"{"share":"all","extra":1}"#, &[b' '; 5000][..]] {
            assert_eq!(load(Some(bad)).share, Cap::Off);
        }
    }
}
