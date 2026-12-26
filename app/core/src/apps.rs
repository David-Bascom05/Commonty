//! Apps (docs/design/app.md, Apps): which apps the person has turned off.
//! Kept in the account's own storage, sealed like any file, so every device
//! of the account follows. Turning an app off hides it and stops its
//! background work; it never deletes anything
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Every app the window knows, in Home's order
pub const APPS: &[&str] = &["mail", "files", "photos", "movies", "music", "pages", "git", "projects", "games", "computers", "sites", "passwords", "translate"];

/// Those this build has: the others are listed once they are built
pub const BUILT: &[&str] = &[
    "mail", "files", "photos", "movies", "music", "pages", "git", "projects", "games", "computers", "passwords",
    // the translator listens on a phone only, so far
    #[cfg(target_os = "android")]
    "translate",
];


/// The least memory the translator needs, as a phone reports it: on one sold
/// as 12 GB the engine's 1.9 GB and the voice beside it only just fit
pub const TRANSLATE_MEMORY: u64 = 11_000_000_000;

/// Where the translator's model files are downloaded from, each by its name:
/// ends in a slash. Our own release, whose NOTICE.txt and licences lie beside
/// them; another version of the files gets another tag. Empty: no phone is
/// offered the translator
pub const TRANSLATE_FILES: &str = "https://github.com/David-Bascom05/Commonty/releases/download/translate-models-1/";

/// Whether a phone with this much memory, if it says, is offered `app`: the
/// translator only once its files can be had
pub fn fits(app: &str, memory: Option<u64>) -> bool {
    offered(app, memory, TRANSLATE_FILES)
}

fn offered(app: &str, memory: Option<u64>, files: &str) -> bool {
    app != "translate" || (!files.is_empty() && memory.is_none_or(|m| m >= TRANSLATE_MEMORY))
}

/// Where the choice is kept in the account's storage (Files hides the folder)
pub const FILE: &str = ".commonty/apps";
pub const FOLDER: &str = ".commonty/";

/// One app's choice and when it was made (seconds since 1970)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub on: bool,
    pub at: u64,
}

pub type Choices = BTreeMap<String, Choice>;

/// Whether a stored name is one Music or Projects gave a file of its own.
/// Those show in the app alone; everything else under `music/` and
/// `projects/` is the person's, who may have had such a folder before the
/// app came. A copy two devices left of an app's file is the app's too.
/// Kept to what core/music/core/src/names.rs and app/projects/src/log.rs
/// write: tests there hold them together
pub fn own_file(name: &str) -> bool {
    let name = match name.split_once(" (conflict from ") {
        Some((base, from)) if from.ends_with(')') => base,
        Some(_) => return false,
        None => name,
    };
    let hex = |s: &str, len: usize| s.len() == len && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));
    // an id the app made: never a word a person would name a file
    let made = |s: &str| (16..=128).contains(&s.len()) && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));
    let word = |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
    let month = |s: &str| s.len() == 7 && s.bytes().enumerate().all(|(i, c)| if i == 4 { c == b'-' } else { c.is_ascii_digit() });
    match name.split('/').collect::<Vec<_>>()[..] {
        ["music", "settings"] | ["projects", "you"] => true,
        ["music", "t" | "l" | "art" | "o" | "c" | "gone", id] => made(id),
        ["music", "m", id] => id.len() == 36 && id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-'),
        ["music", "p", "podcasts" | "servers" | "folders" | "saved" | "radio" | "settings" | "queue"] => true,
        ["music", "p", "pl", id] => made(id),
        ["music", "p", "marks", space] => word(space),
        ["music", "p", "h", device, m] => word(device) && month(m),
        // ids and numbers as Projects writes them, and no other way
        ["projects", "teams" | "money", team, peer, n] => hex(team, 32) && hex(peer, 16) && n.parse::<u64>().is_ok_and(|v| v.to_string() == n),
        _ => false,
    }
}

/// Whether Files leaves a name out: the inbox's files, the app's own
/// settings, and what Music and Projects keep for themselves
pub fn hidden_from_files(name: &str) -> bool {
    name.starts_with("mail/") || name.starts_with(FOLDER) || own_file(name)
}

pub fn known(app: &str) -> bool {
    APPS.contains(&app)
}

/// An app is on until someone turns it off
pub fn on(choices: &Choices, app: &str) -> bool {
    choices.get(app).is_none_or(|c| c.on)
}

/// How far ahead of this device's clock a choice's time may be: a device
/// whose clock runs fast cannot pin a choice past later ones
pub const SKEW: u64 = 300;

/// The file's bytes as choices, read at `now`: unknown apps left out, a
/// damaged file none, a time ahead of `now` + SKEW brought back to it
pub fn parse(bytes: &[u8], now: u64) -> Choices {
    let mut c: Choices = serde_json::from_slice(bytes).unwrap_or_default();
    c.retain(|k, _| known(k));
    for v in c.values_mut() {
        v.at = v.at.min(now.saturating_add(SKEW));
    }
    c
}

pub fn bytes(choices: &Choices) -> Vec<u8> {
    serde_json::to_vec(choices).unwrap_or_default()
}

/// Two devices' copies made one: for each app the later choice; at the
/// same moment on wins, so a tie never hides an app
pub fn merge(a: &Choices, b: &Choices) -> Choices {
    let mut out = a.clone();
    for (k, c) in b {
        let keep = match out.get(k) {
            None => true,
            Some(o) => c.at > o.at || (c.at == o.at && c.on && !o.on),
        };
        if keep {
            out.insert(k.clone(), *c);
        }
    }
    out
}

/// Home's order of the apps, the person's own: dragged there, kept in the
/// account's storage beside the choices, so every device draws Home the same
pub const ORDER_FILE: &str = ".commonty/home-order";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub keys: Vec<String>,
    pub at: u64,
}

/// An order as the window sends it: known apps only, each once
pub fn order_of(keys: &[String], at: u64) -> Order {
    let mut out: Vec<String> = Vec::new();
    for k in keys {
        if known(k) && !out.contains(k) {
            out.push(k.clone());
        }
    }
    Order { keys: out, at }
}

/// The file's bytes as an order, read at `now`: a damaged file none, unknown
/// apps left out, a time ahead of `now` + SKEW brought back to it
pub fn parse_order(bytes: &[u8], now: u64) -> Order {
    let o: Order = serde_json::from_slice(bytes).unwrap_or_default();
    order_of(&o.keys, o.at.min(now.saturating_add(SKEW)))
}

pub fn order_bytes(o: &Order) -> Vec<u8> {
    serde_json::to_vec(o).unwrap_or_default()
}

/// Two devices' orders made one: the later; at the same moment the one
/// whose list sorts first, so every device picks the same
pub fn merge_order(a: &Order, b: &Order) -> Order {
    if b.at > a.at || (b.at == a.at && b.keys < a.keys) {
        b.clone()
    } else {
        a.clone()
    }
}

/// Every app in Home's order: the person's first, then the rest as they come
pub fn arranged(o: &Order) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = o.keys.iter().filter_map(|k| APPS.iter().find(|a| *a == k).copied()).collect();
    for a in APPS {
        if !out.contains(a) {
            out.push(a);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(on: bool, at: u64) -> Choice {
        Choice { on, at }
    }

    #[test]
    fn a_persons_own_folder_named_projects_stays_theirs() {
        let id = "0123456789abcdef0123456789abcdef";
        let file = format!("projects/teams/{id}/0123456789abcdef/0");
        for own in [
            "projects/you".into(), "projects/you (conflict from desk)".into(), "projects/you (conflict from Ann's a/b (old))".into(),
            file.clone(), format!("{file} (conflict from desk)"), format!("projects/money/{id}/0123456789abcdef/12"),
        ] {
            assert!(own_file(&own) && hidden_from_files(&own), "{own}");
        }
        for theirs in [
            "projects", "projects/house/plan.pdf", "projects/teams", "projects/teams/notes", "projects/teams/house/plan/3",
            "projects/teams/house/0123456789abcdef/3", "projects/you.txt", "projects/you/a.txt", "projects/you (conflict from desk", "projects/house (conflict from desk).pdf",
            "Projects/you", "photos/1",
        ].map(String::from).into_iter().chain([
            format!("{file}.pdf"), format!("{file}/a"), format!("projects/teams/{id}/0123456789abcdef/03"), format!("projects/teams/{id}/0123456789abcdef/+3"),
            format!("projects/teams/{id}/0123456789ABCDEF/3"), format!("projects/teams/{id}/3/3"), format!("projects/plans/{id}/0123456789abcdef/3"),
        ]) {
            assert!(!own_file(&theirs) && !hidden_from_files(&theirs), "{theirs}");
        }
        assert!(hidden_from_files("mail/index.json") && hidden_from_files(FILE));
    }

    #[test]
    fn a_persons_own_folders_named_music_and_projects_stay_theirs() {
        let id = "0123456789abcdef0123456789abcdef";
        for own in [
            format!("music/t/{id}"), format!("music/o/{id}"), format!("music/gone/{id}"), format!("music/art/{}", &id[..24]),
            format!("music/t/{id} (conflict from desk)"), format!("music/p/pl/{id}"), "music/p/h/desk/2026-12".into(), "music/p/marks/me".into(),
            "music/p/settings".into(), "music/p/folders".into(), "music/p/saved".into(), "music/settings".into(), "projects/you".into(), "projects/you (conflict from desk)".into(),
            format!("projects/teams/{id}/0123456789abcdef/0"), format!("projects/money/{id}/0123456789abcdef/12"),
        ] {
            assert!(own_file(&own) && hidden_from_files(&own), "{own}");
        }
        for theirs in [
            "music", "projects", "music/song.mp3", "music/t/notes.txt", "music/t/notes", "music/t/live/a.mp3", "music/gone/foo", "music/p/pl/party", "music/p/song.mp3",
            "music/art/cover", "music/settings.txt", "projects/house/plan.pdf", "projects/teams/notes", "projects/teams/house/plan/3",
            "projects/teams/house/0123456789abcdef/03", "projects/you.txt", "projects/you/a.txt", "music/song (conflict from desk).mp3", "Music/t/x", "photos/1",
        ] {
            assert!(!own_file(theirs) && !hidden_from_files(theirs), "{theirs}");
        }
        assert!(!own_file(&format!("music/t/{id}/a")) && !own_file(&format!("music/t/{id}.mp3")));
        assert!(hidden_from_files("mail/index.json") && hidden_from_files(FILE));
    }

    #[test]
    fn everything_on_by_default() {
        let none = Choices::new();
        assert!(APPS.iter().all(|a| on(&none, a)));
        assert!(BUILT.iter().all(|a| known(a)));
    }

    #[test]
    fn the_later_choice_wins_per_app() {
        let phone: Choices = [("git".into(), c(false, 10)), ("mail".into(), c(true, 30))].into();
        let laptop: Choices = [("git".into(), c(true, 20)), ("mail".into(), c(false, 5)), ("files".into(), c(false, 7))].into();
        let m = merge(&phone, &laptop);
        assert!(on(&m, "git") && on(&m, "mail") && !on(&m, "files"));
        assert_eq!(m, merge(&laptop, &phone), "either order");
        // a tie keeps the app on
        let off: Choices = [("git".into(), c(false, 9))].into();
        let back: Choices = [("git".into(), c(true, 9))].into();
        assert!(on(&merge(&off, &back), "git") && on(&merge(&back, &off), "git"));
    }

    #[test]
    fn a_damaged_or_strange_file_is_no_choices() {
        assert!(parse(b"not json", 10).is_empty());
        let p = parse(br#"{"git":{"on":false,"at":3},"../x":{"on":false,"at":3}}"#, 10);
        assert_eq!(p.len(), 1);
        assert!(!on(&p, "git"));
        assert_eq!(parse(&bytes(&p), 10), p);
    }

    #[test]
    fn home_s_order_is_the_later_one_and_every_app_has_a_place() {
        let mine = order_of(&["git".into(), "mail".into(), "git".into(), "../x".into()], 10);
        assert_eq!(mine.keys, vec!["git", "mail"]);
        assert_eq!(arranged(&mine), vec!["git", "mail", "files", "photos", "movies", "music", "pages", "projects", "games", "computers", "sites", "passwords", "translate"]);
        let later = order_of(&["photos".into()], 20);
        assert_eq!(merge_order(&mine, &later), later);
        assert_eq!(merge_order(&later, &mine), later, "either way round");
        let tie = order_of(&["files".into()], 10);
        assert_eq!(merge_order(&mine, &tie), merge_order(&tie, &mine));
        assert_eq!(parse_order(b"damaged", 5), Order::default());
        assert_eq!(parse_order(&order_bytes(&mine), 100), mine);
        assert_eq!(parse_order(br#"{"keys":["mail"],"at":99999999999}"#, 1000).at, 1000 + SKEW);
    }

    #[test]
    fn a_choice_from_the_future_cannot_pin_itself() {
        let far = parse(br#"{"git":{"on":false,"at":99999999999}}"#, 1000);
        assert_eq!(far["git"].at, 1000 + SKEW);
        let later: Choices = [("git".into(), c(true, 1000 + SKEW + 1))].into();
        assert!(on(&merge(&far, &later), "git"));
    }

    #[test]
    fn translate_is_offered_only_where_it_fits() {
        let files = "https://files.invalid/";
        assert!(offered("translate", Some(TRANSLATE_MEMORY), files) && offered("translate", None, files));
        assert!(!offered("translate", Some(8_000_000_000), files));
        // no files to be had: no tile
        assert!(!offered("translate", Some(TRANSLATE_MEMORY), "") && offered("mail", None, ""));
        assert!(fits("mail", Some(1)));
    }
}
