//! Whose a file in the account's storage is, by its name, and how the
//! person's own names are kept apart from the apps' (docs/design/files.md,
//! Names). The apps and the person share one flat set of names, so:
//!
//! - an app writes only under its own folder, and only the names it says in
//!   [`KEEPS`];
//! - a person's folder called like an app's is kept under a reserved name, a
//!   `~` before it (`photos/cat.jpg` at `~photos/cat.jpg`), and shown without;
//! - a file under an app's plain folder that is none of the app's names is
//!   the person's: a device of an earlier version wrote it there. It is shown,
//!   and stays where it lies, one file for every device.
use crate::apps;
use std::collections::BTreeSet;

/// Every name the apps keep in the account's storage: the one list of them.
/// An app that keeps files adds its lines here. In a line, `{n}` is a number,
/// `{hex32}` that many hex digits, `{id}` an id (letters, digits, - and _),
/// and `**` at the end everything below. `**` only for a folder no version
/// ever let a person write in: elsewhere it would take a person's files.
pub const KEEPS: &[(&str, &[&str])] = &[
    ("commonty", &[".commonty/**"]),
    ("mail", &["mail/**"]),
    ("git", &["git/**"]),
    (
        "photos",
        &[
            "photos/state",
            "photos/settings",
            "photos/a/{hex32}",
            "photos/e/{hex64}",
            "photos/gone/{hex64}",
            "photos/h/{hex64}",
            "photos/o/{hex64}",
            "photos/p/{id}/{n}-{n}",
            "photos/s/{hex64}",
            "photos/vh/{hex64}",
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
            "movies/t/{hex32}",
            "movies/v/{hex32}",
        ],
    ),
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
    next && match kind {
        "n" => !this.is_empty() && this.len() <= 20 && this.bytes().all(|b| b.is_ascii_digit()),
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

/// The app a stored file belongs to; None: it is the person's. By its path,
/// never by the name a conflict copy is shown under
pub fn keeper(path: &str) -> Option<&'static str> {
    KEEPS.iter().find(|(_, lines)| lines.iter().any(|l| matches(l, path))).map(|(app, _)| *app)
}

// a folder at the top that is an app's: any app's, whether it keeps files or not
fn an_apps(folder: &str) -> bool {
    apps::known(folder) || KEEPS.iter().any(|(app, lines)| *app == folder || lines.iter().any(|l| l.split('/').next() == Some(folder)))
}

// the first folder without the marks before it, if it is an app's
fn first(name: &str) -> Option<&str> {
    name.split_once('/').map(|(f, _)| f).filter(|f| an_apps(f.trim_start_matches(MARK)))
}

/// Where a person's new file is kept: a folder called like an app's at its
/// reserved name, anything else as it is called
pub fn place(shown: &str) -> String {
    match first(shown) {
        Some(_) => format!("{MARK}{shown}"),
        None => shown.to_string(),
    }
}

/// "a/cat.jpg" as "a/cat (2).jpg"
pub fn numbered(name: &str, n: usize) -> String {
    let at = name.rfind('/').map_or(0, |i| i + 1);
    match name[at..].rfind('.').filter(|i| *i > 0) {
        Some(dot) => format!("{} ({n}){}", &name[..at + dot], &name[at + dot..]),
        None => format!("{name} ({n})"),
    }
}

// the name `numbered` made `name` of
fn unnumbered(name: &str) -> Option<String> {
    let at = name.rfind('/').map_or(0, |i| i + 1);
    let dot = name[at..].rfind('.').filter(|i| *i > 0).map_or(name.len(), |i| at + i);
    let (stem, n) = name[..dot].strip_suffix(')')?.rsplit_once(" (")?;
    n.parse::<usize>().ok().filter(|n| *n > 1)?;
    Some(format!("{stem}{}", &name[dot..]))
}

/// The name a person's file at `stored` is shown under. `there`: whether a
/// file is stored under a name. One left at an app's plain folder while
/// another is at the reserved place is "name (2)": both are shown
pub fn shown(stored: &str, there: impl Fn(&str) -> bool) -> String {
    match first(stored) {
        Some(f) if f.starts_with(MARK) => stored[MARK.len_utf8()..].to_string(),
        Some(_) if there(&place(stored)) => {
            (2..).map(|n| numbered(stored, n)).find(|c| !there(c) && !there(&place(c))).unwrap_or_else(|| stored.to_string())
        }
        _ => stored.to_string(),
    }
}

/// The stored name of the person's file shown as `name`, or None where there
/// is none. `path`: the path of the file stored under a name. Never an app's
pub fn find(name: &str, path: impl Fn(&str) -> Option<String>) -> Option<String> {
    let persons = |stored: &str| path(stored).is_some_and(|p| keeper(&p).is_none());
    let at = place(name);
    if persons(&at) {
        return Some(at);
    }
    if persons(name) && first(name).is_none_or(|f| !f.starts_with(MARK)) {
        return Some(name.to_string());
    }
    let plain = unnumbered(name)?;
    (first(&plain).is_some_and(|f| !f.starts_with(MARK)) && persons(&plain) && shown(&plain, |n| path(n).is_some()) == name).then_some(plain)
}

/// The person's files among those stored, each with the name it is shown
/// under: `files` as (stored name, path)
pub fn persons<'a, T: Iterator<Item = (&'a str, &'a str)> + Clone>(files: T) -> impl Iterator<Item = Option<String>> + use<'a, T> {
    // only names in an app's folder can meet another
    let there: BTreeSet<&str> = files.clone().map(|(n, _)| n).filter(|n| first(n).is_some()).collect();
    files.map(move |(name, path)| keeper(path).is_none().then(|| shown(name, |n| there.contains(n))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(stored: &[&str]) -> Vec<Option<String>> {
        persons(stored.iter().map(|n| (*n, *n))).collect()
    }

    fn found(stored: &[&str], name: &str) -> Option<String> {
        find(name, |n| stored.contains(&n).then(|| n.to_string()))
    }

    #[test]
    fn a_folder_called_like_any_app_is_never_that_apps() {
        let mut folders: Vec<&str> = apps::APPS.to_vec();
        folders.extend(KEEPS.iter().flat_map(|(app, lines)| [*app, lines[0].split('/').next().unwrap()]));
        for f in folders {
            // also the very names an app writes
            for rest in ["cat.jpg", "state", "index.json", "e/x", &format!("o/{}", "a".repeat(64))] {
                let name = format!("{f}/{rest}");
                let at = place(&name);
                assert_eq!(at, format!("~{name}"));
                assert_eq!(keeper(&at), None, "{at}");
                assert_eq!(all(&[&at]), [Some(name.clone())]);
                assert_eq!(found(&[&at], &name), Some(at));
            }
        }
    }

    #[test]
    fn every_name_comes_back_as_it_was_given() {
        for name in ["notes.txt", "photos", "Photos/a.jpg", "~photos/a", "~~git/a", "~a/b", "~", "a/photos/b", "photos/", "my photos/a", "photosx/a"] {
            assert_eq!(all(&[&place(name)]), [Some(name.to_string())], "{name}");
        }
        // two names never share a place
        let names = ["photos/a", "~photos/a", "~~photos/a"];
        assert_eq!(names.iter().map(|n| place(n)).collect::<BTreeSet<_>>().len(), 3);
    }

    #[test]
    fn an_apps_own_names_are_not_the_persons() {
        let (h24, h32, h64) = ("c".repeat(24), "a".repeat(32), "0".repeat(64));
        let own = [
            "photos/state".into(), format!("photos/a/{h32}"), format!("photos/o/{h64}"), "photos/p/g2/202512-0".into(),
            "movies/marks".into(), format!("movies/art/{h24}"), format!("movies/h/{h32}-0"), format!("movies/s/{h32}/12"), format!("movies/p/me/{h32}"),
            "mail/index.json".into(), "git/notes/tips/x".into(), ".commonty/apps".to_string(),
        ];
        for n in &own {
            assert!(keeper(n).is_some(), "{n}");
            assert_eq!(found(&[n], n), None, "{n}");
        }
    }

    #[test]
    fn a_file_an_earlier_version_put_in_an_apps_folder_is_the_persons() {
        for n in ["photos/2026/a.jpg", "photos/a/x.jpg", "photos/o/holiday", "photos/e/ABCDEF", "movies/film.mkv", "movies/o/film.mkv", "movies/s/a/1", "games/a.txt", "photos/p/g/a-b"] {
            assert_eq!(keeper(n), None, "{n}");
            assert_eq!(all(&[n]), [Some(n.to_string())]);
            assert_eq!(found(&[n], n).as_deref(), Some(n));
        }
    }

    #[test]
    fn one_at_each_place_are_both_shown_and_found() {
        let stored = ["photos/cat.jpg", "~photos/cat.jpg", "~photos/cat (2).jpg"];
        let shown: Vec<String> = all(&stored).into_iter().flatten().collect();
        assert_eq!(shown, ["photos/cat (3).jpg", "photos/cat.jpg", "photos/cat (2).jpg"]);
        for (at, name) in stored.iter().zip(&shown) {
            assert_eq!(found(&stored, name).as_deref(), Some(*at), "{name}");
        }
        assert_eq!(found(&stored, "photos/cat (4).jpg"), None);
        assert_eq!(found(&stored, "~photos/cat.jpg"), None, "a stored name is not a shown one");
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
