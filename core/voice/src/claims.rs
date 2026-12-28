//! Who transcribes a recording automatically (dictation.md, Recordings in
//! Files): the rule for which files, and a small claim record so two of the
//! member's computers do not both do one file.

use serde::{Deserialize, Serialize};

use crate::history::SKEW;

/// A claim older than this is taken over.
pub const STALE: u64 = 3600;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "folders", rename_all = "lowercase")]
pub enum Auto {
    /// Only on request (the default).
    #[default]
    Off,
    /// Recordings in these folders and below.
    Folders(Vec<String>),
    Everything,
}

const MEDIA: &[&str] = &[
    "mp3", "m4a", "aac", "wav", "flac", "ogg", "opus", "wma", "amr", "3gp", "mp4", "m4v", "mov", "mkv", "webm", "avi",
];

pub fn is_media(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => MEDIA.contains(&ext.to_ascii_lowercase().as_str()),
        _ => false,
    }
}

impl Auto {
    pub fn wants(&self, path: &str) -> bool {
        if !is_media(path) {
            return false;
        }
        match self {
            Auto::Off => false,
            Auto::Everything => true,
            Auto::Folders(fs) => fs.iter().any(|f| {
                let f = f.trim_matches('/');
                f.is_empty() || path.trim_start_matches('/').strip_prefix(f).is_some_and(|rest| rest.starts_with('/'))
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    pub file: String,
    pub device: String,
    pub at: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Nobody has it, or the claim went stale: write ours and start.
    Take,
    /// Ours already: carry on (and refresh it).
    Mine,
    /// Another device is on it.
    Leave,
}

pub fn decide(existing: Option<&Claim>, me: &str, now: u64) -> Decision {
    match existing {
        None => Decision::Take,
        Some(c) if c.device == me => Decision::Mine,
        Some(c) => {
            // a claim dated past the reader's clock and its allowance is not
            // believed: a device with a fast clock cannot pin a file
            if c.at > now + SKEW || now.saturating_sub(c.at) >= STALE {
                Decision::Take
            } else {
                Decision::Leave
            }
        }
    }
}

pub fn claim_path(file_id: &str) -> String {
    format!(".commonty/dictation/claims/{file_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        let f = Auto::Folders(vec!["Calls".into(), "/Lectures/2026/".into()]);
        assert!(f.wants("Calls/a.m4a"));
        assert!(f.wants("Lectures/2026/w1/talk.MP4"));
        assert!(!f.wants("Callsign/a.m4a"));
        assert!(!f.wants("Calls/notes.txt"));
        assert!(!f.wants("Calls/a.m4a.transcript.vtt"));
        assert!(Auto::Everything.wants("x/.hidden.mp3"));
        assert!(!is_media(".mp3"));
        assert!(!Auto::Off.wants("Calls/a.m4a"));
    }

    #[test]
    fn two_computers_one_winner_and_stale_takeover() {
        let c = Claim { file: "f".into(), device: "desk".into(), at: 1000 };
        assert_eq!(decide(None, "lap", 1000), Decision::Take);
        assert_eq!(decide(Some(&c), "desk", 1500), Decision::Mine);
        assert_eq!(decide(Some(&c), "lap", 1000 + STALE - 1), Decision::Leave);
        assert_eq!(decide(Some(&c), "lap", 1000 + STALE), Decision::Take);
        let soon = Claim { at: 1000 + SKEW, ..c.clone() };
        assert_eq!(decide(Some(&soon), "lap", 1000), Decision::Leave, "within the clock allowance");
        let future = Claim { at: 10_000_000, ..c };
        assert_eq!(decide(Some(&future), "lap", 1000), Decision::Take, "a far-future claim cannot pin the file");
    }

    #[test]
    fn rule_round_trips() {
        for a in [Auto::Off, Auto::Everything, Auto::Folders(vec!["Calls".into()])] {
            let j = serde_json::to_string(&a).unwrap();
            assert_eq!(serde_json::from_str::<Auto>(&j).unwrap(), a);
        }
    }
}
