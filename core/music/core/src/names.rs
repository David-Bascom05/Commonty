//! The names of Music's objects in storage (music.md, The library). A
//! library's objects and a person's own records are different types, so a
//! person's playlists, history, stars and subscriptions can only be named
//! for their own storage (proofs/model/Music/Private.lean).

/// An id we made (a track's, a playlist's, a device's): letters, digits,
/// `-` and `_`, at most 64.
pub fn ok_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// A content name (a fingerprint storage made, in hex).
pub fn ok_content(s: &str) -> bool {
    (16..=128).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_hexdigit())
}

/// An object of a library: its own songs, pictures and look-ups, in the
/// space the library belongs to (the person's own or a family's).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Library(String);

impl Library {
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn track(id: &str) -> Option<Library> {
        ok_id(id).then(|| Library(format!("music/t/{id}")))
    }
    pub fn lyrics(track: &str) -> Option<Library> {
        ok_id(track).then(|| Library(format!("music/l/{track}")))
    }
    pub fn looked_up(mbid: &str) -> Option<Library> {
        (mbid.len() == 36 && mbid.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')).then(|| Library(format!("music/m/{mbid}")))
    }
    pub fn art(name: &str) -> Option<Library> {
        ok_id(name).then(|| Library(format!("music/art/{name}")))
    }
    pub fn original(content: &str) -> Option<Library> {
        ok_content(content).then(|| Library(format!("music/o/{content}")))
    }
    pub fn small(content: &str) -> Option<Library> {
        ok_content(content).then(|| Library(format!("music/c/{content}")))
    }
    /// A mark that a track in Trash is due to be freed (music/gone/<id>): the
    /// clean-up marks first and frees a week on, read again (music.md, Trash)
    pub fn gone(id: &str) -> Option<Library> {
        ok_id(id).then(|| Library(format!("music/gone/{id}")))
    }
    /// The library's settings (whether small copies are made).
    pub fn settings() -> Library {
        Library("music/settings".into())
    }
    /// What kind of library object a stored name is, for a listing; a name
    /// under `music/p/` is never one.
    pub fn parse(name: &str) -> Option<(Kind, &str)> {
        let rest = name.strip_prefix("music/")?;
        let (dir, id) = rest.split_once('/')?;
        let kind = match dir {
            "t" => Kind::Track,
            "l" => Kind::Lyrics,
            "m" => Kind::LookedUp,
            "art" => Kind::Art,
            "o" => Kind::Original,
            "c" => Kind::Small,
            "gone" => Kind::Gone,
            _ => return None,
        };
        let ok = match kind {
            Kind::Original | Kind::Small => ok_content(id),
            Kind::LookedUp => id.len() == 36,
            _ => ok_id(id),
        };
        ok.then_some((kind, id))
    }
}

/// What storage keeps when two devices changed one object at once: both
/// versions, the second under "<name> (conflict from <device>)". This is
/// `parse` of the name it is a copy of, and whether it is a copy.
pub fn parse_copy(name: &str) -> Option<(Kind, &str, bool)> {
    match name.split_once(" (conflict from ") {
        Some((base, rest)) => {
            let device = rest.strip_suffix(')')?;
            if device.is_empty() || device.len() > 128 || device.chars().any(|c| c.is_control()) { return None; }
            let (kind, id) = Library::parse(base)?;
            Some((kind, id, true))
        }
        None => Library::parse(name).map(|(k, id)| (k, id, false)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Track,
    Lyrics,
    LookedUp,
    Art,
    Original,
    Small,
    Gone,
}

/// A record of the person's own, in their own storage whichever library
/// its songs are in. Only the functions here make one, and the store writes
/// it only to the person's own storage.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Personal(String);

pub const PERSONAL_PREFIX: &str = "music/p/";

impl Personal {
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn playlist(id: &str) -> Option<Personal> {
        ok_id(id).then(|| Personal(format!("music/p/pl/{id}")))
    }
    /// Stars and ratings, one object per library space.
    pub fn marks(space: &str) -> Option<Personal> {
        ok_id(space).then(|| Personal(format!("music/p/marks/{space}")))
    }
    /// One device's plays in one month ("2026-12").
    pub fn history(device: &str, month: &str) -> Option<Personal> {
        (ok_id(device) && ok_month(month)).then(|| Personal(format!("music/p/h/{device}/{month}")))
    }
    pub fn podcasts() -> Personal {
        Personal("music/p/podcasts".into())
    }
    /// Other Subsonic servers the person added (their passwords sealed with the rest of their own records).
    pub fn servers() -> Personal {
        Personal("music/p/servers".into())
    }
    /// The folders the person's playlists are in.
    pub fn folders() -> Personal {
        Personal("music/p/folders".into())
    }
    /// The records of a catalogue the person saved.
    pub fn saved() -> Personal {
        Personal("music/p/saved".into())
    }
    /// The songs of catalogues' records that are in the person's playlists.
    pub fn free() -> Personal {
        Personal("music/p/free".into())
    }
    pub fn stations() -> Personal {
        Personal("music/p/radio".into())
    }
    /// Whether covers are looked up: apart from the settings, which an app from before the question writes without it.
    pub fn covers() -> Personal {
        Personal("music/p/covers".into())
    }
    pub fn settings() -> Personal {
        Personal("music/p/settings".into())
    }
    /// The queue, shuffle, repeat and place, so another device carries on.
    pub fn queue() -> Personal {
        Personal("music/p/queue".into())
    }
}

/// "2026-12".
pub fn ok_month(m: &str) -> bool {
    let b = m.as_bytes();
    b.len() == 7 && b[4] == b'-' && b[..4].iter().chain(&b[5..]).all(u8::is_ascii_digit) && matches!(&m[5..], "01" | "02" | "03" | "04" | "05" | "06" | "07" | "08" | "09" | "10" | "11" | "12")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_names_never_personal() {
        for n in [Library::track("a").unwrap(), Library::art("x").unwrap(), Library::settings()] {
            assert!(!n.as_str().starts_with(PERSONAL_PREFIX));
        }
        assert!(Library::parse("music/p/pl/x").is_none());
        assert_eq!(Library::parse("music/t/abc"), Some((Kind::Track, "abc")));
        assert!(Library::track("../x").is_none());
        assert!(Library::original("zz").is_none());
    }

    #[test]
    fn personal_names() {
        assert_eq!(Personal::history("dev1", "2026-12").unwrap().as_str(), "music/p/h/dev1/2026-12");
        assert!(Personal::history("dev1", "2026-13").is_none());
        assert!(Personal::playlist("a/b").is_none());
        assert!(Personal::marks("me").unwrap().as_str().starts_with(PERSONAL_PREFIX));
    }
}
