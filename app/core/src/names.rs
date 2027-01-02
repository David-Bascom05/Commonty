//! Whose a file in the account's storage is, by its name, and how the
//! person's own names are kept apart from the apps' (docs/design/files.md,
//! Names). The apps and the person share one flat set of names, so:
//!
//! - an app writes only the names it says in [`KEEPS`], each of an exact
//!   shape: those are its own, and nothing else is;
//! - any other name is the person's, wherever it lies: a folder of theirs
//!   called `photos` or `music` is an ordinary folder;
//! - a person's file whose name would be an app's is kept under a reserved
//!   one, a `~` before it (`mail/a.txt` at `~mail/a.txt`), and shown without.

use std::collections::{BTreeMap, BTreeSet};

/// Every name the apps keep in the account's storage: the one list of them.
/// An app that keeps files adds its lines here. In a line, `{n}` is a number,
/// `{hex32}` that many hex digits, `{made}` 16 to 128 of
/// them, `{mbid}` 36 hex digits and -, `{month}` like `2026-12`, `{id}` an id (letters, digits, - and _),
/// and `**` at the end everything below. `**` only for a folder no version
/// ever let a person write in: elsewhere it would take a person's files.
pub const KEEPS: &[(&str, &[&str])] = &[
    // (before the line that has all of the folder: a picture in a text is Projects')
    ("projects", &[".commonty/projects/{hex32}/f/{hex32}", ".commonty/projects/{hex32}/s/{hex16}/{n}", ".commonty/projects/{hex32}/g/{hex32}/{hex16}/{n}"]),
    ("commonty", &[".commonty/**"]),
    ("mail", &["mail/**"]),
    ("git", &["git/**"]),
    (
        "photos",
        // (a, ad, e, gone, marks, settings and state are of apps before its
        // records: read by nothing now, and still its own, not a person's files)
        &[
            "photos/state",
            "photos/settings",
            "photos/colours",
            "photos/switches",
            "photos/memories-away",
            "photos/memories-seen",
            "photos/looks",
            "photos/collages/d/{hex32}",
            "photos/collages/h/{hex64}",
            "photos/collages/p/{hex64}",
            "photos/a/{hex32}",
            "photos/ad/{hex32}",
            "photos/drawn/{hex32}/{hex64}",
            "photos/e/{hex64}",
            "photos/given/{hex32}/{n}",
            "photos/giving/{hex32}",
            "photos/faces/model",
            "photos/faces/{hex64}/{n}",
            "photos/gone/{hex64}",
            "photos/gone/{hex64}-{n}",
            "photos/h/{hex64}",
            "photos/looked/{hex32}",
            "photos/marks/{hex64}",
            "photos/o/{hex64}",
            "photos/o/{hex64}-{n}",
            "photos/p/{id}/{n}-{n}",
            "photos/people/{hex32}",
            "photos/s/{hex64}",
            "photos/stickers",
            "photos/stickers/{hex64}",
            "photos/vh/{hex64}",
            "photos/words/{n}",
        ],
    ),
    (
        "movies",
        &[
            "movies/state",
            "movies/trash",
            "movies/prefs",
            "movies/marks",
            "movies/art/{hex24}",
            "movies/h/{hex32}-{n}",
            "movies/m/{hex32}",
            "movies/o/{hex32}",
            "movies/p/{id}/{hex32}",
            "movies/s/{hex32}/{n}",
            "movies/s/{hex32}/{hex24}-made",
            "movies/t/{hex32}",
            "movies/v/{hex32}",
        ],
    ),
    (
        "music",
        &[
            "music/settings",
            "music/t/{made}",
            "music/l/{made}",
            "music/art/{made}",
            "music/o/{made}",
            "music/c/{made}",
            "music/gone/{made}",
            "music/m/{mbid}",
            "music/p/podcasts",
            "music/p/servers",
            "music/p/folders",
            "music/p/saved",
            "music/p/free",
            "music/p/radio",
            "music/p/settings",
            "music/p/queue",
            "music/p/pl/{made}",
            "music/p/marks/{id}",
            "music/p/h/{id}/{month}",
        ],
    ),
    // provider keys are among these: no program that may read files reaches them either
    (
        "ai",
        &[
            "ai/settings",
            "ai/monty",
            "ai/keys",
            "ai/apps",
            "ai/drafts/{made}",
            "ai/gone/{made}",
            "ai/salts/{made}",
            "ai/chats/{made}/meta",
            "ai/chats/{made}/{made}",
            "ai/projects/{made}/about",
            "ai/projects/{made}/{made}",
            "ai/writing/{hex16}",
            "ai/programs/{hex16}",
            "ai/chatgpt/{hex16}",
        ],
    ),
    ("monty", &["monty/memory.json", "monty/corrections.json"]),
    ("projects", &["projects/you", "projects/teams/{hex32}/{hex16}/{n}", "projects/money/{hex32}/{hex16}/{n}"]),
];

const MARK: char = '~';

fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

// one part of a name against one part of a line
fn part(said: &str, is: &str) -> bool {
    let Some(rest) = said.strip_prefix('{') else { return said == is };
    let Some((kind, after)) = rest.split_once('}') else { return false };
    let (this, next) = match after.strip_prefix('-') {
        Some(next) => match is.split_once('-') {
            Some((this, following)) => (this, part(next, following)),
            None => return false,
        },
        None => (is, true),
    };
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    next && match kind {
        "made" => (16..=128).contains(&this.len()) && hex(this, this.len()),
        "mbid" => this.len() == 36 && this.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'),
        "month" => this.split_once('-').is_some_and(|(y, m)| y.len() == 4 && m.len() == 2 && digits(y) && digits(m)),
        "n" => this.parse::<u64>().is_ok_and(|v| v.to_string() == this),
        "id" => !this.is_empty() && this.len() <= 64 && this.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        _ => kind.strip_prefix("hex").and_then(|n| n.parse().ok()).is_some_and(|n| hex(this, n)),
    }
}

fn matches(line: &str, name: &str) -> bool {
    if let Some(folder) = line.strip_suffix("**") {
        return name.starts_with(folder);
    }
    line.split('/').count() == name.split('/').count() && line.split('/').zip(name.split('/')).all(|(l, n)| part(l, n))
}

/// The app a stored file belongs to; None: it is the person's. A copy that
/// two devices left of an app's file is the app's too
pub fn keeper(name: &str) -> Option<&'static str> {
    let of = |n: &str| KEEPS.iter().find(|(_, lines)| lines.iter().any(|l| matches(l, n))).map(|(app, _)| *app);
    of(name).or_else(|| {
        let (base, from) = name.split_once(" (conflict from ")?;
        // a device's name may hold a / and brackets of its own
        let (_, end) = from.rsplit_once(')')?;
        // the mark stands before the ending: "a (conflict from desk).json"
        if end.is_empty() || (end.starts_with('.') && !end.contains('/')) { of(&format!("{base}{end}")) } else { None }
    })
}

// a name that is an app's once the marks before it are gone
fn meets(name: &str) -> bool {
    keeper(name.trim_start_matches(MARK)).is_some()
}

/// Where a person's new file is kept: as it is called, or at its reserved
/// name where that would be an app's
pub fn place(shown: &str) -> String {
    if meets(shown) { format!("{MARK}{shown}") } else { shown.to_string() }
}

/// "a/cat.jpg" as "a/cat (2).jpg"
pub fn numbered(name: &str, n: usize) -> String {
    let at = name.rfind('/').map_or(0, |i| i + 1);
    match name[at..].rfind('.').filter(|i| *i > 0) {
        Some(dot) => format!("{} ({n}){}", &name[..at + dot], &name[at + dot..]),
        None => format!("{name} ({n})"),
    }
}

/// One folder's or file's name out of words a person typed or a file came
/// with: no slash, nothing unprintable; None where nothing is left
pub fn one_name(words: &str) -> Option<String> {
    let name: String = words.chars().filter(|c| !c.is_control()).map(|c| if c == '/' || c == '\\' { '-' } else { c }).collect();
    let name = name.trim();
    (!name.trim_matches('.').is_empty()).then(|| name.to_string())
}

/// `names` in their order, those of one name told apart by a number, the
/// first keeping the plain one; whatever the case, as a computer's folders
/// may not know one from the other
pub fn told_apart(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let (mut taken, mut next) = (BTreeSet::new(), BTreeMap::new());
    names.into_iter().map(|plain| {
        let mut name = plain.clone();
        let n = next.entry(plain.to_lowercase()).or_insert(2);
        while !taken.insert(name.to_lowercase()) {
            name = numbered(&plain, *n);
            *n += 1;
        }
        name
    }).collect()
}

/// The name a person's file at `stored` is shown under
pub fn shown(stored: &str) -> String {
    match stored.strip_prefix(MARK) {
        Some(name) if meets(name) => name.to_string(),
        _ => stored.to_string(),
    }
}

/// The stored name of the person's file shown as `name`, or None where there
/// is none. `path`: the path of the file stored under a name. Never an app's
pub fn find(name: &str, path: impl Fn(&str) -> Option<String>) -> Option<String> {
    Some(place(name)).filter(|at| path(at).is_some_and(|p| keeper(&p).is_none()))
}

/// The person's files among those stored, each with the name it is shown
/// under: `files` as (stored name, path)
pub fn persons<'a, T: Iterator<Item = (&'a str, &'a str)>>(files: T) -> impl Iterator<Item = Option<String>> + use<'a, T> {
    files.map(|(name, path)| keeper(path).is_none().then(|| shown(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_are_the_same_are_told_apart() {
        let of = |n: &[&str]| told_apart(n.iter().map(|n| n.to_string()));
        assert_eq!(of(&["a/x.mp3", "a/X.mp3", "b/x.mp3", "a/x.mp3"]), ["a/x.mp3", "a/X (2).mp3", "b/x.mp3", "a/x (3).mp3"]);
        // one is called as another's number would be
        assert_eq!(of(&["x (2).mp3", "x.mp3", "x.mp3"]), ["x (2).mp3", "x.mp3", "x (3).mp3"]);
        assert_eq!(one_name(" Face/Off\n").as_deref(), Some("Face-Off"));
        assert_eq!([one_name(".."), one_name(" "), one_name("")], [None, None, None]);
    }

    fn all(stored: &[&str]) -> Vec<Option<String>> {
        persons(stored.iter().map(|n| (*n, *n))).collect()
    }

    fn found(stored: &[&str], name: &str) -> Option<String> {
        find(name, |n| stored.contains(&n).then(|| n.to_string()))
    }

    // the folder is an ordinary one, but for the very names an app writes
    #[test]
    fn a_folder_called_like_any_app_is_the_persons() {
        for f in ["photos", "movies", "music", "projects", "monty", "games"] {
            for rest in ["cat.jpg", "2026/a.jpg", "index.json", "e/x", "o/holiday", "t/notes.txt", "gone/list"] {
                let name = format!("{f}/{rest}");
                assert_eq!((place(&name), keeper(&name)), (name.clone(), None));
                assert_eq!(found(&[&name], &name), Some(name));
            }
        }
        let id = "a".repeat(64);
        for name in ["photos/state", "movies/marks", "music/settings", "mail/a.txt", "git/a/b", ".commonty/x", &format!("photos/o/{id}"), &format!("music/t/{id}")] {
            let at = place(name);
            assert_eq!((at.as_str(), keeper(&at)), (format!("~{name}").as_str(), None));
            assert_eq!(all(&[&at]), [Some(name.to_string())]);
            assert_eq!(found(&[name, &at], name), Some(at), "never the app's");
        }
    }

    #[test]
    fn every_name_comes_back_as_it_was_given() {
        for name in ["notes.txt", "photos/state", "~photos/state", "~~mail/a", "~mail", "photos", "Photos/a.jpg", "~photos/a", "~~git/a", "~a/b", "~", "a/photos/b", "photos/", "my photos/a", "photosx/a"] {
            assert_eq!(all(&[&place(name)]), [Some(name.to_string())], "{name}");
        }
        // two names never share a place
        let names = ["mail/a", "~mail/a", "~~mail/a"];
        assert_eq!(names.iter().map(|n| place(n)).collect::<BTreeSet<_>>().len(), 3);
    }

    #[test]
    fn an_apps_own_names_are_not_the_persons() {
        let (h24, h32, h64) = ("c".repeat(24), "a".repeat(32), "0".repeat(64));
        let own = [
            "photos/state".into(), "photos/colours".into(), "photos/switches".into(), "photos/memories-away".into(), "photos/memories-seen".into(), "photos/looks".into(), "photos/stickers".into(), format!("photos/stickers/{h64}"), format!("photos/collages/d/{h32}"), format!("photos/collages/h/{h64}"), format!("photos/collages/p/{h64}"), format!("photos/marks/{h64}"), format!("photos/looked/{h32}"), format!("photos/giving/{h32}"), format!("photos/drawn/{h32}/{h64}"), format!("photos/given/{h32}/15"), format!("photos/a/{h32}"), format!("photos/ad/{h32}"), format!("photos/o/{h64}"), format!("photos/o/{h64}-1"), format!("photos/gone/{h64}-12"), "photos/p/g2/202512-0".into(), "photos/words/202512".into(),
            "movies/marks".into(), format!("movies/art/{h24}"), format!("movies/h/{h32}-0"), format!("movies/s/{h32}/12"), format!("movies/s/{h32}/{h24}-made"), format!("movies/p/me/{h32}"),
            "music/settings".into(), format!("music/t/{h32}"), format!("music/art/{h24}"), "music/m/01234567-89ab-cdef-0123-456789abcdef".into(),
            "music/p/h/desk/2026-12".into(), "music/p/marks/me".into(), format!("music/t/{h32} (conflict from desk)"),
            "mail/index.json".into(), "git/notes/tips/x".into(), ".commonty/apps".to_string(),
            "projects/you".into(), format!("projects/teams/{h32}/0123456789abcdef/0"), format!("projects/money/{h32}/0123456789abcdef/12"), "projects/you (conflict from desk)".into(), "projects/you (conflict from Ann's a/b (old))".into(),
            "monty/memory.json".into(), "monty/corrections.json".into(), "monty/memory (conflict from desk).json".into(),
        ];
        for n in &own {
            assert!(keeper(n).is_some(), "{n}");
            assert_eq!(found(&[n], n), None, "{n}");
        }
    }

    #[test]
    fn a_file_an_earlier_version_put_in_an_apps_folder_is_the_persons() {
        for n in ["photos/2026/a.jpg", "photos/a/x.jpg", "photos/o/holiday", "photos/e/ABCDEF", "movies/film.mkv", "movies/o/film.mkv", "movies/s/a/1", "games/a.txt", "photos/p/g/a-b",
            "music/song.mp3", "music/t/notes.txt", "music/t/live/a.mp3", "music/gone/foo", "music/p/pl/party", "music/p/song.mp3", "music/art/cover", "music/settings.txt",
            "music/song (conflict from desk).mp3", "music/p/h/desk/2026-123",
            "projects/house/plan.pdf", "projects/teams/notes", "projects/teams/house/0123456789abcdef/3", "projects/you (conflict from desk).d/a", "projects/teams/house/a/b/3", "projects/you.txt",
            "monty/notes.txt", "monty/memory.txt", "monty/a/memory.json", "Monty/memory.json"] {
            assert_eq!(keeper(n), None, "{n}");
            assert_eq!(all(&[n]), [Some(n.to_string())]);
            assert_eq!(found(&[n], n).as_deref(), Some(n));
        }
    }

    // an app's conflict copy is shown under a name of its own; its path says whose it is
    #[test]
    fn a_conflict_copy_of_an_apps_file_is_the_apps() {
        let path = format!("photos/e/{}", "a".repeat(64));
        let copy = format!("{path} (conflict from desk)");
        assert_eq!(persons([(copy.as_str(), path.as_str())].into_iter()).collect::<Vec<_>>(), [None]);
        assert_eq!(find(&copy, |n| (n == copy).then(|| path.clone())), None);
    }
}
