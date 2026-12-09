//! Apps (docs/design/app.md, Apps): which apps the person has turned off.
//! Kept in the account's own storage, sealed like any file, so every device
//! of the account follows; an organisation keeps the same file in its shared
//! space for the apps it hides there. Turning an app off hides it and stops
//! its background work; it never deletes anything
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Every app the window knows, in Home's order
pub const APPS: &[&str] = &["mail", "files", "photos", "git", "games", "computers", "sites"];

/// Those this build has: the others are listed once they are built
pub const BUILT: &[&str] = &["mail", "files", "photos", "git"];

/// Where the choice is kept: in the account's storage, and in an
/// organisation's shared space (Files hides the folder)
pub const FILE: &str = ".commonty/apps";
pub const FOLDER: &str = ".commonty/";

/// One app's choice and when it was made (seconds since 1970)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub on: bool,
    pub at: u64,
}

pub type Choices = BTreeMap<String, Choice>;

pub fn known(app: &str) -> bool {
    APPS.contains(&app)
}

/// An app is on until someone turns it off
pub fn on(choices: &Choices, app: &str) -> bool {
    choices.get(app).is_none_or(|c| c.on)
}

/// The file's bytes as choices: unknown apps left out, a damaged file none
pub fn parse(bytes: &[u8]) -> Choices {
    let mut c: Choices = serde_json::from_slice(bytes).unwrap_or_default();
    c.retain(|k, _| known(k));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn c(on: bool, at: u64) -> Choice {
        Choice { on, at }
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
        assert!(parse(b"not json").is_empty());
        let p = parse(br#"{"git":{"on":false,"at":3},"../x":{"on":false,"at":3}}"#);
        assert_eq!(p.len(), 1);
        assert!(!on(&p, "git"));
        assert_eq!(parse(&bytes(&p)), p);
    }
}
