//! Organisations in the window (docs/design/accounts.md, Access and
//! Organisations): what the window may ask through the one `org` command,
//! and the checks every name, key, rung and place passes at the window's
//! edge before the app turns it into a signed change. Who may do what is
//! never the window's word: the app works it out from the checked record
use serde::Deserialize;
use zeroize::Zeroizing;

/// Where a grant lands, in the users Worker's own forms: "everything",
/// {"service": "git"}, {"thing": ["git", "<hex>"]}
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum At {
    Everything,
    Service(String),
    Thing(String, String),
}

/// Whom a grant is to: {"person": "<hex>"} or {"team": 3}
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Who {
    Person(String),
    Team(u64),
}

/// One thing the window asks. `id` is an access record's id, `person` an
/// account's key, both hex; people new to the organisation are named by
/// username and found in the checked names log. Those with `pin` ask again
/// (accounts.md: sharing private data with someone new, removing people)
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Org {
    /// the organisations this account belongs to
    List,
    /// the spaces to switch between: the person's own, then each
    /// organisation with the services they reach there; and the current one
    Spaces,
    Read { id: String },
    /// a new organisation: its name in the names log, then its record
    Found { name: String, kind: String },
    /// a person in: a role for everything, or a grant somewhere
    Add {
        id: String,
        username: String,
        #[serde(default)]
        role: Option<String>,
        #[serde(default)]
        rung: Option<String>,
        #[serde(default)]
        at: Option<At>,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    SetRole {
        id: String,
        person: String,
        role: String,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    Grant {
        id: String,
        who: Who,
        rung: String,
        at: At,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    Ungrant {
        id: String,
        who: Who,
        at: At,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    Remove {
        id: String,
        person: String,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    Leave { id: String },
    /// this person's answer to the invitation that was `shown` (its
    /// inviter's signature)
    Answer { id: String, shown: String, yes: bool },
    /// an invitation taken back
    Withdraw { id: String, person: String },
    /// a team, its people and one grant, made together
    AddTeam {
        id: String,
        name: String,
        #[serde(default)]
        people: Vec<String>,
        #[serde(default)]
        rung: Option<String>,
        #[serde(default)]
        at: Option<At>,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    DropTeam {
        id: String,
        team: u64,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    /// people into a team, asked again once for all of them
    Join {
        id: String,
        team: u64,
        usernames: Vec<String>,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    Part {
        id: String,
        team: u64,
        person: String,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    /// a team changed at once, asked again once: people in and out (by
    /// username and by key), its grant taken back and one given
    EditTeam {
        id: String,
        team: u64,
        #[serde(default)]
        join: Vec<String>,
        #[serde(default)]
        part: Vec<String>,
        #[serde(default)]
        ungrant: Option<At>,
        #[serde(default)]
        rung: Option<String>,
        #[serde(default)]
        at: Option<At>,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    /// storage and a leaver's things; who may remove stays as it is
    Configure { id: String, storage: String, leaving: String },
    /// the apps hidden in the organisation's space, all of them (Settings,
    /// Apps; docs/design/app.md, Apps)
    Hide { id: String, apps: Vec<String> },
    /// a service added after the organisation was made gets its keys (its
    /// first library: Movies), by anyone who may write there
    Open { id: String, service: String },
}

/// Most people a team is made with at once (accounts-core's MAX_TEAM_PEOPLE)
pub const MOST_PEOPLE: usize = 256;
/// Most bytes in a team's name (accounts-core's TEAM_NAME)
pub const TEAM_NAME: usize = 64;

/// 64 lowercase hex digits: a record's id, an account's key, a thing's id
pub fn key_ok(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A username or an organisation's name, in the shape the names log takes:
/// 2 to 39 of a-z, 0-9 and single hyphens, not at either end
pub fn name_ok(s: &str) -> bool {
    let b = s.as_bytes();
    (2..=39).contains(&b.len())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
        && !s.contains("--")
}

pub fn role_ok(s: &str) -> bool {
    matches!(s, "owner" | "admin" | "member" | "guest")
}

/// What a grant may give: Owner comes only with the owner role
pub fn rung_ok(s: &str) -> bool {
    matches!(s, "read" | "comment" | "write" | "manage")
}

/// The apps an organisation may hide in its space (the users Worker's
/// orgs.rs HIDEABLE): its services and the others shared there, never Mail
pub const HIDEABLE: [&str; 8] = ["files", "photos", "git", "games", "computers", "sites", "movies", "pages"];

/// Passwords' shared folders in an organisation's record: the first kind after
/// the four with names of their own (docs/design/accounts.md, The access
/// record), so every version since then folds it, with this name for good
pub const PASSWORDS: &str = "kind-4";

pub fn service_ok(s: &str) -> bool {
    matches!(s, "files" | "git" | "photos" | PASSWORDS)
}

/// A team's name: 1 to 64 bytes, not only spaces, no control characters
pub fn team_name_ok(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= TEAM_NAME && !s.chars().any(char::is_control)
}

impl At {
    fn check(&self) -> Result<(), String> {
        match self {
            At::Everything => Ok(()),
            At::Service(s) if service_ok(s) => Ok(()),
            At::Thing(s, t) if service_ok(s) && key_ok(t) => Ok(()),
            _ => Err("not a place in an organisation".into()),
        }
    }
}

impl Who {
    fn check(&self) -> Result<(), String> {
        match self {
            Who::Person(k) if key_ok(k) => Ok(()),
            Who::Team(_) => Ok(()),
            _ => Err("not a person or a team".into()),
        }
    }
}

impl Org {
    /// Every key, name, rung and place is one the pages make; Err says which is not
    pub fn check(&self) -> Result<(), String> {
        let id = |s: &str| if key_ok(s) { Ok(()) } else { Err("not an organisation's record".to_string()) };
        let person = |s: &str| if key_ok(s) { Ok(()) } else { Err("not a person".to_string()) };
        let user = |s: &str| if name_ok(s) { Ok(()) } else { Err(format!("{s} is not a username")) };
        let role = |s: &str| if role_ok(s) { Ok(()) } else { Err("not a role".to_string()) };
        let rung = |s: &str| if rung_ok(s) { Ok(()) } else { Err("not a rung".to_string()) };
        // a grant names how much and where, both or neither
        let grant = |r: &Option<String>, a: &Option<At>| match (r, a) {
            (Some(r), Some(a)) => rung(r).and(a.check()),
            (None, None) => Ok(()),
            _ => Err("a grant needs how much and where".to_string()),
        };
        match self {
            Org::List | Org::Spaces => Ok(()),
            Org::Read { id: i } | Org::Leave { id: i } | Org::Answer { id: i, .. } | Org::DropTeam { id: i, .. } => id(i),
            Org::Found { name, kind } => {
                if !name_ok(name) {
                    return Err(format!("{name} is not a name an organisation can have"));
                }
                if !matches!(kind.as_str(), "family" | "work") {
                    return Err("an organisation is a family or work".into());
                }
                Ok(())
            }
            Org::Add { id: i, username, role: r, rung: g, at, .. } => {
                id(i)?;
                user(username)?;
                match (r, g, at) {
                    (Some(r), None, None) => role(r),
                    (None, Some(_), Some(_)) => grant(g, at),
                    _ => Err("a role, or a grant somewhere".into()),
                }
            }
            Org::SetRole { id: i, person: p, role: r, .. } => id(i).and(person(p)).and(role(r)),
            Org::Grant { id: i, who, rung: r, at, .. } => id(i).and(who.check()).and(rung(r)).and(at.check()),
            Org::Ungrant { id: i, who, at, .. } => id(i).and(who.check()).and(at.check()),
            Org::EditTeam { id: i, join, part, ungrant, rung: r, at, .. } => {
                id(i)?;
                if join.len() > MOST_PEOPLE || part.len() > MOST_PEOPLE {
                    return Err("too many people for one team".into());
                }
                join.iter().try_for_each(|u| user(u))?;
                part.iter().try_for_each(|p| person(p))?;
                if let Some(a) = ungrant {
                    a.check()?;
                }
                grant(r, at)
            }
            Org::Withdraw { id: i, person: p } | Org::Remove { id: i, person: p, .. } | Org::Part { id: i, person: p, .. } => id(i).and(person(p)),
            Org::AddTeam { id: i, name, people, rung: r, at, .. } => {
                id(i)?;
                if !team_name_ok(name) {
                    return Err("a team's name is 1 to 64 letters".into());
                }
                if people.len() > MOST_PEOPLE {
                    return Err("too many people for one team".into());
                }
                for (n, p) in people.iter().enumerate() {
                    user(p)?;
                    if people[..n].contains(p) {
                        return Err(format!("{p} is named twice"));
                    }
                }
                grant(r, at)
            }
            Org::Join { id: i, usernames, .. } => {
                id(i)?;
                if usernames.is_empty() || usernames.len() > MOST_PEOPLE {
                    return Err("who joins?".into());
                }
                usernames.iter().try_for_each(|u| user(u))
            }
            Org::Configure { id: i, storage, leaving } => {
                id(i)?;
                if !matches!(storage.as_str(), "shared" | "owners") || !matches!(leaving.as_str(), "go" | "stay") {
                    return Err("not a setting".into());
                }
                Ok(())
            }
            Org::Open { id: i, service } => {
                id(i)?;
                if !matches!(service.as_str(), "movies" | PASSWORDS | "kind-5") { return Err("not a service an organisation opens".into()); }
                Ok(())
            }
            Org::Hide { id: i, apps } => {
                id(i)?;
                if apps.len() > HIDEABLE.len() || !apps.iter().all(|a| HIDEABLE.contains(&a.as_str())) {
                    return Err("not an app an organisation hides".into());
                }
                Ok(())
            }
        }
    }

    /// Whether this asks again (the key store's own check): every change to
    /// who reaches what does, widening it (a role, a rung, a place, a team's
    /// grant), handing over ownership, or taking any of it back. Only the
    /// organisation's settings, leaving it oneself and founding one do not
    pub fn asks_again(&self) -> bool {
        !matches!(self, Org::List | Org::Spaces | Org::Read { .. } | Org::Found { .. } | Org::Configure { .. } | Org::Hide { .. } | Org::Open { .. } | Org::Leave { .. } | Org::Answer { .. } | Org::Withdraw { .. })
    }

    /// The device PIN the window sent with a change that asks again
    pub fn pin(&self) -> Option<&Zeroizing<String>> {
        match self {
            Org::Add { pin, .. }
            | Org::SetRole { pin, .. }
            | Org::Grant { pin, .. }
            | Org::Ungrant { pin, .. }
            | Org::Remove { pin, .. }
            | Org::AddTeam { pin, .. }
            | Org::DropTeam { pin, .. }
            | Org::Join { pin, .. }
            | Org::Part { pin, .. }
            | Org::EditTeam { pin, .. } => pin.as_ref(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn parse(j: &str) -> Org {
        serde_json::from_str(j).unwrap()
    }

    fn check(j: &str) -> Result<(), String> {
        parse(&j.replace("$K", K)).check()
    }

    #[test]
    fn actions_parse_as_the_page_sends_them() {
        assert_eq!(parse(r#"{"do":"list"}"#), Org::List);
        let a = parse(&format!(r#"{{"do":"add","id":"{K}","username":"ravi","rung":"write","at":{{"service":"git"}},"pin":"123456"}}"#));
        assert!(matches!(&a, Org::Add { at: Some(At::Service(s)), pin: Some(p), .. } if s == "git" && p.as_str() == "123456"));
        let g = parse(&format!(r#"{{"do":"grant","id":"{K}","who":{{"team":3}},"rung":"read","at":"everything"}}"#));
        assert!(matches!(g, Org::Grant { who: Who::Team(3), at: At::Everything, pin: None, .. }));
        let t = parse(&format!(r#"{{"do":"ungrant","id":"{K}","who":{{"person":"{K}"}},"at":{{"thing":["git","{K}"]}}}}"#));
        assert!(matches!(t, Org::Ungrant { at: At::Thing(..), .. }));
        assert!(serde_json::from_str::<Org>(r#"{"do":"close","id":"x"}"#).is_err());
        assert!(serde_json::from_str::<Org>(r#"{"do":"succeed","id":"x"}"#).is_err());
    }

    #[test]
    fn names_and_keys() {
        assert!(key_ok(K) && !key_ok(&K.to_uppercase()) && !key_ok(&K[1..]) && !key_ok(&format!("{}g", &K[1..])));
        assert!(name_ok("acme") && name_ok("ravi-k") && name_ok("a1"));
        for bad in ["", "a", "Acme", "-a", "a-", "a--b", "a b", "a.b", &"a".repeat(40), "ünï"] {
            assert!(!name_ok(bad), "{bad}");
        }
        assert!(team_name_ok("Design") && team_name_ok("Front end, 2027"));
        for bad in ["", "   ", "a\nb", "\u{7}", &"a".repeat(65)] {
            assert!(!team_name_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_windows_edge_refuses_what_the_pages_never_send() {
        assert!(check(r#"{"do":"read","id":"$K"}"#).is_ok());
        assert!(check(r#"{"do":"read","id":"../x"}"#).is_err());
        assert!(check(r#"{"do":"found","name":"acme","kind":"work"}"#).is_ok());
        assert!(check(r#"{"do":"found","name":"acme","kind":"personal"}"#).is_err());
        assert!(check(r#"{"do":"found","name":"Acme Corp","kind":"work"}"#).is_err());
        assert!(check(r#"{"do":"add","id":"$K","username":"ravi","role":"member"}"#).is_ok());
        // a role or a grant, never both or half of one
        assert!(check(r#"{"do":"add","id":"$K","username":"ravi","role":"member","rung":"read","at":"everything"}"#).is_err());
        assert!(check(r#"{"do":"add","id":"$K","username":"ravi","rung":"read"}"#).is_err());
        assert!(check(r#"{"do":"add","id":"$K","username":"ravi"}"#).is_err());
        assert!(check(r#"{"do":"add","id":"$K","username":"ravi","role":"boss"}"#).is_err());
        assert!(check(r#"{"do":"add","id":"$K","username":"Ravi","role":"member"}"#).is_err());
        // Owner comes only with the owner role, never as a grant
        assert!(check(r#"{"do":"grant","id":"$K","who":{"person":"$K"},"rung":"owner","at":"everything"}"#).is_err());
        assert!(check(r#"{"do":"grant","id":"$K","who":{"person":"$K"},"rung":"manage","at":{"service":"mail"}}"#).is_err());
        assert!(check(r#"{"do":"grant","id":"$K","who":{"person":"$K"},"rung":"write","at":{"thing":["git","xyz"]}}"#).is_err());
        assert!(check(r#"{"do":"grant","id":"$K","who":{"person":"ab"},"rung":"write","at":"everything"}"#).is_err());
        assert!(check(r#"{"do":"setRole","id":"$K","person":"$K","role":"admin"}"#).is_ok());
        assert!(check(r#"{"do":"remove","id":"$K","person":"david"}"#).is_err());
        assert!(check(r#"{"do":"addTeam","id":"$K","name":"Design","people":["lingyun","sam"],"rung":"write","at":{"service":"files"}}"#).is_ok());
        assert!(check(r#"{"do":"addTeam","id":"$K","name":"Design","people":["sam","sam"]}"#).is_err());
        assert!(check(r#"{"do":"addTeam","id":"$K","name":"","people":[]}"#).is_err());
        assert!(check(r#"{"do":"addTeam","id":"$K","name":"Design","rung":"write"}"#).is_err());
        let many: Vec<String> = (0..257).map(|i| format!("p{i}")).collect();
        let j = serde_json::json!({ "do": "addTeam", "id": K, "name": "All", "people": many }).to_string();
        assert!(serde_json::from_str::<Org>(&j).unwrap().check().is_err());
        assert!(check(r#"{"do":"configure","id":"$K","storage":"shared","leaving":"go"}"#).is_ok());
        assert!(check(r#"{"do":"configure","id":"$K","storage":"mine","leaving":"go"}"#).is_err());
        assert!(check(r#"{"do":"hide","id":"$K","apps":["git","photos"]}"#).is_ok());
        assert!(check(r#"{"do":"hide","id":"$K","apps":[]}"#).is_ok());
        assert!(check(r#"{"do":"hide","id":"$K","apps":["pages"]}"#).is_ok());
        assert!(check(r#"{"do":"hide","id":"$K","apps":["mail"]}"#).is_err());
    }

    #[test]
    fn sharing_and_removing_ask_again() {
        let add = parse(&format!(r#"{{"do":"add","id":"{K}","username":"ravi","role":"guest"}}"#));
        let remove = parse(&format!(r#"{{"do":"remove","id":"{K}","person":"{K}"}}"#));
        let set = parse(&format!(r#"{{"do":"setRole","id":"{K}","person":"{K}","role":"guest"}}"#));
        assert!(add.asks_again() && remove.asks_again() && set.asks_again());
        // every change to who reaches what: widening, handing over, taking back
        for j in [
            r#"{"do":"setRole","id":"$K","person":"$K","role":"owner"}"#,
            r#"{"do":"grant","id":"$K","who":{"team":1},"rung":"read","at":"everything"}"#,
            r#"{"do":"grant","id":"$K","who":{"person":"$K"},"rung":"manage","at":"everything"}"#,
            r#"{"do":"ungrant","id":"$K","who":{"person":"$K"},"at":"everything"}"#,
            r#"{"do":"dropTeam","id":"$K","team":1}"#,
            r#"{"do":"part","id":"$K","team":1,"person":"$K"}"#,
            r#"{"do":"editTeam","id":"$K","team":1,"part":["$K"]}"#,
        ] {
            assert!(parse(&j.replace("$K", K)).asks_again(), "{j}");
        }
        for j in [r#"{"do":"configure","id":"$K","storage":"shared","leaving":"go"}"#, r#"{"do":"leave","id":"$K"}"#, r#"{"do":"read","id":"$K"}"#] {
            assert!(!parse(&j.replace("$K", K)).asks_again(), "{j}");
        }
        let p = parse(&format!(r#"{{"do":"dropTeam","id":"{K}","team":1,"pin":"123456"}}"#));
        assert_eq!(p.pin().map(|p| p.as_str()), Some("123456"));
    }
}
