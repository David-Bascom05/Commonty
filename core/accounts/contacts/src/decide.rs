//! The one function that decides what a recovery contact may one day open.
//! Everything starts out. A thing goes in only when the person's switch for
//! the account is on, their switch for its app is on, the app can answer, and
//! the app said *in* of this very thing. No answer, an error, or an app that
//! doesn't know: out.
//!
//! An app joins by answering `App` for its own things, one at a time, by its
//! own names for them: a photo, a file, or a single login (which is a record
//! and no file, so a thing may have a small record and no files at all).
use crate::Key;
use commonty_storage::shared::SharedFile;
use std::collections::{BTreeMap, BTreeSet};

/// What an app says of one thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    In,
    /// hidden, in an album kept back, or whatever else the app keeps back
    Out,
}

/// One thing of an app's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Thing {
    /// what the contact's app shows of it, or all of it when it is a record
    pub facts: Vec<u8>,
    /// its files: what each is, and where it lies among the person's own
    pub files: Vec<(String, String)>,
}

/// What an app answers.
pub trait App {
    /// its name, as its switch has it
    fn name(&self) -> &str;
    /// whether it can say of each of its things whether it is kept back.
    /// false: its switch can't be turned on
    fn answers(&self) -> bool;
    /// the folders its files lie in, and files by their own names; a file
    /// anywhere else is refused
    fn folders(&self) -> Vec<String>;
    /// asked before the rest when the app is in, with time to work: what it
    /// has to make for a contact is made. Whether more is left for later;
    /// what isn't made yet it says out of
    fn prepare(&self) -> Result<bool, String> {
        Ok(false)
    }
    /// the app is not in, or there is no contact: what it made is deleted
    fn nobody(&self) -> Result<(), String> {
        Ok(())
    }
    /// every thing it has, by its own names
    fn things(&self) -> Result<Vec<String>, String>;
    /// whether this very thing may go in
    fn says(&self, thing: &str) -> Result<Answer, String>;
    fn thing(&self, thing: &str) -> Result<Thing, String>;
}

/// Where the person's own files are looked up.
pub trait Files {
    fn shared(&mut self, path: &str) -> Result<SharedFile, String>;
}

/// The person's switches. What is not here is out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Switches {
    pub account: bool,
    pub apps: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    AccountOff,
    AppOff,
    CantAnswer,
    /// the app said out, or failed to say
    KeptBack,
    /// it or one of its files couldn't be read
    Unread,
    /// a file outside the app's folders
    Elsewhere,
    /// a file that is another person's
    NotOwn,
    /// a file that more than one thing points at: small pictures packed
    /// together, which would show one thing with another
    Together,
    TooLarge,
}

pub const MOST_NAME: usize = 1024;
pub const MOST_FACTS: usize = 64 << 10;
pub const MOST_FILES: usize = 64;

/// A thing that may go in. Only `decide` makes one.
#[derive(Clone, Debug)]
pub struct Admitted {
    name: String,
    facts: Vec<u8>,
    files: Vec<(String, SharedFile)>,
}

impl Admitted {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn facts(&self) -> &[u8] {
        &self.facts
    }
    pub fn files(&self) -> &[(String, SharedFile)] {
        &self.files
    }
}

pub struct Decided {
    pub inside: BTreeMap<String, Admitted>,
    /// what stays out, and why: for the page and for tests, never for the contact
    pub out: BTreeMap<String, Why>,
}

/// Why the whole app is out, if it is.
pub fn app_out(on: &Switches, app: &dyn App) -> Option<Why> {
    if !on.account {
        Some(Why::AccountOff)
    } else if !on.apps.contains(app.name()) {
        Some(Why::AppOff)
    } else if !app.answers() {
        Some(Why::CantAnswer)
    } else {
        None
    }
}

fn within(path: &str, folders: &[String]) -> bool {
    let plain = path.split('/').all(|p| !p.is_empty() && p != "." && p != "..");
    plain && folders.iter().any(|f| !f.is_empty() && path.strip_prefix(f.trim_end_matches('/')).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
}

/// What of `app`'s goes in, of the person whose storage is `owner`.
/// An error is the app failing to say what it has: then nothing is changed,
/// and nothing new goes in.
pub fn decide(on: &Switches, owner: &Key, app: &dyn App, files: &mut dyn Files) -> Result<Decided, String> {
    let mut d = Decided { inside: BTreeMap::new(), out: BTreeMap::new() };
    if let Some(why) = app_out(on, app) {
        for t in app.things().unwrap_or_default() {
            d.out.insert(t, why);
        }
        return Ok(d);
    }
    let folders = app.folders();
    let mut offered: BTreeMap<String, Thing> = BTreeMap::new();
    // how many things point at each file, those kept back counted too
    let mut claims: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for t in app.things()? {
        let said = app.says(&t);
        let thing = app.thing(&t);
        if let Ok(x) = &thing {
            for (_, path) in &x.files {
                claims.entry(path.clone()).or_default().insert(t.clone());
            }
        }
        match (said, thing) {
            (Ok(Answer::In), Ok(x)) => {
                offered.insert(t, x);
            }
            (Ok(Answer::In), Err(_)) => {
                d.out.insert(t, Why::Unread);
            }
            _ => {
                d.out.insert(t, Why::KeptBack);
            }
        }
    }
    for (name, t) in offered {
        match admit(&name, t, owner, &folders, &claims, files) {
            Ok(a) => d.inside.insert(name, a).map(|_| ()),
            Err(why) => d.out.insert(name, why).map(|_| ()),
        };
    }
    Ok(d)
}

fn admit(name: &str, t: Thing, owner: &Key, folders: &[String], claims: &BTreeMap<String, BTreeSet<String>>, files: &mut dyn Files) -> Result<Admitted, Why> {
    if name.is_empty() || name.len() > MOST_NAME || t.facts.len() > MOST_FACTS || t.files.len() > MOST_FILES || t.files.iter().any(|f| f.0.len() > MOST_NAME) {
        return Err(Why::TooLarge);
    }
    let mut found = Vec::with_capacity(t.files.len());
    for (role, path) in t.files {
        if !within(&path, folders) {
            return Err(Why::Elsewhere);
        }
        if claims.get(&path).is_some_and(|c| c.len() > 1) {
            return Err(Why::Together);
        }
        let f = files.shared(&path).map_err(|_| Why::Unread)?;
        if f.signers.owner != *owner {
            return Err(Why::NotOwn);
        }
        found.push((role, f));
    }
    Ok(Admitted { name: name.into(), facts: t.facts, files: found })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::space::tests::file;

    pub(crate) const ANN: Key = [1; 32];

    // an app with made-up things: what it says of each, and its files
    #[derive(Default)]
    pub(crate) struct Made {
        pub(crate) things: BTreeMap<String, (Option<Answer>, Thing)>,
        pub(crate) cant: bool,
        pub(crate) broken: bool,
    }

    impl App for Made {
        fn name(&self) -> &str {
            "photos"
        }
        fn answers(&self) -> bool {
            !self.cant
        }
        fn folders(&self) -> Vec<String> {
            vec!["Photos".into()]
        }
        fn things(&self) -> Result<Vec<String>, String> {
            if self.broken {
                return Err("the library can't be read".into());
            }
            Ok(self.things.keys().cloned().collect())
        }
        fn says(&self, t: &str) -> Result<Answer, String> {
            self.things[t].0.ok_or_else(|| "don't know".into())
        }
        fn thing(&self, t: &str) -> Result<Thing, String> {
            Ok(self.things[t].1.clone())
        }
    }

    impl Made {
        pub(crate) fn with(mut self, name: &str, said: Option<Answer>, files: &[&str]) -> Self {
            let files = files.iter().map(|f| ("original".to_string(), f.to_string())).collect();
            self.things.insert(name.into(), (said, Thing { facts: name.as_bytes().to_vec(), files }));
            self
        }
    }

    // files of ann's; one that starts with "Photos/bob" is bob's
    pub(crate) struct Own;
    impl Files for Own {
        fn shared(&mut self, path: &str) -> Result<SharedFile, String> {
            if path.contains("gone") {
                return Err("no such file".into());
            }
            let owner = if path.starts_with("Photos/bob") { [2; 32] } else { ANN };
            Ok(file(owner, path.as_bytes(), 2))
        }
    }

    pub(crate) fn on() -> Switches {
        Switches { account: true, apps: ["photos".to_string()].into() }
    }

    fn why(on: &Switches, app: &Made, t: &str) -> Option<Why> {
        let d = decide(on, &ANN, app, &mut Own).unwrap();
        assert_ne!(d.inside.contains_key(t), d.out.contains_key(t), "either in or out");
        d.out.get(t).copied()
    }

    #[test]
    fn in_only_when_every_switch_and_the_app_say_so() {
        let app = || Made::default().with("a", Some(Answer::In), &["Photos/a"]);
        assert_eq!(why(&on(), &app(), "a"), None);
        assert_eq!(why(&Switches::default(), &app(), "a"), Some(Why::AccountOff));
        assert_eq!(why(&Switches { account: false, ..on() }, &app(), "a"), Some(Why::AccountOff));
        assert_eq!(why(&Switches { account: true, apps: ["files".to_string()].into() }, &app(), "a"), Some(Why::AppOff));
        assert_eq!(why(&on(), &Made { cant: true, ..app() }, "a"), Some(Why::CantAnswer));
    }

    #[test]
    fn hidden_and_unknown_stay_out() {
        let app = Made::default().with("hidden", Some(Answer::Out), &["Photos/h"]).with("unknown", None, &["Photos/u"]);
        assert_eq!(why(&on(), &app, "hidden"), Some(Why::KeptBack));
        assert_eq!(why(&on(), &app, "unknown"), Some(Why::KeptBack));
        assert!(decide(&on(), &ANN, &Made { broken: true, ..app }, &mut Own).is_err());
    }

    #[test]
    fn never_somebody_else_s_file_a_pack_or_another_app_s() {
        let app = Made::default()
            .with("bob's", Some(Answer::In), &["Photos/bob/1"])
            .with("login", Some(Answer::In), &["Passwords/vault"])
            .with("dots", Some(Answer::In), &["Photos/../Passwords/vault"])
            .with("like", Some(Answer::In), &["PhotosOther/x"])
            .with("gone", Some(Answer::In), &["Photos/gone"])
            // a pack that also holds a hidden one's small picture
            .with("seen", Some(Answer::In), &["Photos/s", "Photos/pack"])
            .with("hidden", Some(Answer::Out), &["Photos/pack"]);
        assert_eq!(why(&on(), &app, "bob's"), Some(Why::NotOwn));
        for t in ["login", "dots", "like"] {
            assert_eq!(why(&on(), &app, t), Some(Why::Elsewhere), "{t}");
        }
        assert_eq!(why(&on(), &app, "gone"), Some(Why::Unread));
        assert_eq!(why(&on(), &app, "seen"), Some(Why::Together));
    }

    #[test]
    fn a_login_is_a_record_without_a_file() {
        let app = Made::default().with("one", Some(Answer::In), &[]).with("two", Some(Answer::Out), &[]);
        let d = decide(&on(), &ANN, &app, &mut Own).unwrap();
        assert_eq!(d.inside["one"].facts(), b"one");
        assert_eq!(d.out.get("two"), Some(&Why::KeptBack));
    }
}
