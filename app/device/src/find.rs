//! One search (docs/design/search.md): each app that has something to find
//! gives a `Finder`, and Home, the header, the command line, programs and
//! Monty all ask it here. Each app is asked by itself, so that a slow one
//! holds up no other. Nothing is asked of a box: a search is the same without
//! a network, and nobody learns of it.
use crate::device::Device;
use crate::hooks;
use crate::sitting::Sitting;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// letters of one search, and chips beside them
const LONGEST: usize = 200;
const CHIPS: usize = 16;
/// results of one app
pub const MOST: usize = 200;

/// What an app narrows a search by: a place, a year, whom a mail is from
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chip {
    /// what it is of: "place", "album", "from"
    pub kind: String,
    /// which one, as the app knows it; what is shown, too
    pub value: String,
    /// how many results it leaves, where the app knows
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<usize>,
}

/// What is asked of one app
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Asked {
    pub app: String,
    pub words: String,
    pub chips: Vec<Chip>,
    /// one shared space's, by its id; empty: the person's own
    pub space: String,
    pub most: Option<usize>,
    /// Who asks, and the number of this search of theirs: one with a greater
    /// number ends those before it, in every app
    pub by: String,
    pub turn: u64,
}

/// A search as an app is given it
pub struct Ask {
    pub words: String,
    pub chips: Vec<Chip>,
    pub space: String,
    /// no more results than this are shown
    pub most: usize,
    until: Until,
}

/// How long a search is waited for, for what is deep inside an app's own
#[derive(Clone)]
pub struct Until {
    sitting: Sitting,
    newest: Arc<AtomicU64>,
    turn: u64,
}

impl Until {
    /// Whether nobody waits for it any more: typed on since, or locked. Long
    /// work asks between its steps, and gives up
    pub fn ended(&self) -> bool {
        self.newest.load(Ordering::Relaxed) > self.turn || !self.sitting.now()
    }
}

impl Ask {
    pub fn sitting(&self) -> &Sitting {
        &self.until.sitting
    }

    pub fn device(&self) -> &Device {
        self.until.sitting.device()
    }

    pub fn until(&self) -> &Until {
        &self.until
    }

    pub fn ended(&self) -> bool {
        self.until.ended()
    }

    /// The chips of one kind
    pub fn of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a str> {
        self.chips.iter().filter(move |c| c.kind == kind).map(|c| c.value.as_str())
    }

    /// Nothing was typed and nothing chosen: then nothing is found
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.chips.is_empty()
    }
}

/// Whether every word of `words` is somewhere in `text`, in large or small letters
pub fn says(words: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    words.split_whitespace().all(|w| text.contains(&w.to_lowercase()))
}

/// How near a name is to what is typed, the nearest first: it, what begins so, the rest
pub fn near(words: &str, name: &str) -> u8 {
    let (w, n) = (words.to_lowercase(), name.to_lowercase());
    if n == w { 0 } else if n.starts_with(&w) { 1 } else { 2 }
}

/// How a result came to be one, the best first
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// by what it is called, and what is known of it: a name, a day, a place
    Named,
    /// by what it says
    Said,
    /// by what it looks like
    Looks,
}

/// A line of a file or message with what was looked for, and where it is
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub line: String,
    pub number: Option<u64>,
    pub page: Option<u64>,
    pub sheet: Option<String>,
    pub row: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    /// what the app itself calls it
    pub id: String,
    pub title: String,
    /// said under it: whom a mail is from, the folder of a file
    pub under: String,
    /// seconds since 1970
    pub at: Option<i64>,
    pub how: How,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Line>,
    /// a picture of it, as the app's pages ask for one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// the page that opens it, and what that page is given
    pub open: (String, serde_json::Value),
}

/// What an app found
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    /// the best first
    pub hits: Vec<Hit>,
    /// how many there are in all, where the app knows; `more`: than are given
    pub n: Option<usize>,
    pub more: bool,
    /// what may narrow it
    pub chips: Vec<Chip>,
    /// how many things the app has still to read before it can find them
    pub left: usize,
    /// a newer search took its place: there is nothing in this one
    pub ended: bool,
}

/// An app's part in the one search (`hooks::Service::finder`)
pub trait Finder: Sync + Send {
    /// What the app finds for `ask`, `ask.most` results at most, from what is
    /// on this device alone. Never what the person hid in the app. It looks at
    /// `ask.ended` between its steps and then returns anything at all
    fn find(&self, ask: &Ask) -> Result<Found, String>;

    /// A search is about to be typed: what takes long to open is opened now,
    /// behind the window
    fn ready(&self, _: &Device) {}
}

/// Every app that can be asked is told that a search is about to be typed
pub fn ready(d: &Device) {
    hooks::services().into_iter().filter(|(n, _)| d.app_on(n)).filter_map(|(_, s)| s.finder()).for_each(|f| f.ready(d));
}

// the newest search of each who asks
#[derive(Default)]
struct Turns(BTreeMap<String, Arc<AtomicU64>>);

/// The apps that can be asked and are on, in the order they were registered
pub fn apps(d: &Device) -> Vec<&'static str> {
    hooks::services().into_iter().filter(|(n, s)| s.finder().is_some() && d.app_on(n)).map(|(n, _)| n).collect()
}

/// One app asked. An app that is off, or has nothing to find, is an error
pub fn find(d: &Device, a: Asked) -> Result<Found, String> {
    let finder = hooks::services().into_iter().find(|(n, _)| *n == a.app).ok_or("no such app")?.1.finder().ok_or("nothing is found in this app")?;
    find_with(d, a, finder)
}

/// The same with a `Finder` of the app's own making: one that reaches only
/// what a program was given
pub fn find_with(d: &Device, a: Asked, finder: &dyn Finder) -> Result<Found, String> {
    let sitting = d.this_sitting().ok_or("locked")?;
    let name = a.app.as_str();
    if a.words.chars().count() > LONGEST || a.chips.len() > CHIPS || a.chips.iter().any(|c| c.kind.len() + c.value.len() > 4 * LONGEST) || a.by.len() > LONGEST {
        return Err("that search is too long".into());
    }
    if !d.app_on(name) {
        return Err("this app is turned off".into());
    }
    let newest = sitting.memory_of("find", |t: &mut Turns| t.0.entry(a.by.clone()).or_default().clone()).ok_or("locked")?;
    newest.fetch_max(a.turn, Ordering::Relaxed);
    let ask = Ask { words: a.words.split_whitespace().collect::<Vec<_>>().join(" "), chips: a.chips, space: a.space, most: a.most.unwrap_or(MOST).clamp(1, MOST), until: Until { sitting, newest, turn: a.turn } };
    if ask.is_empty() {
        return Ok(Found::default());
    }
    let ended = || Ok(Found { ended: true, ..Found::default() });
    if ask.ended() {
        return ended();
    }
    let mut found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| finder.find(&ask))).unwrap_or_else(|_| Err(format!("{name}: failed at a search, left out")));
    if !ask.sitting().now() {
        return Err("locked".into());
    }
    if ask.ended() {
        return ended();
    }
    if let Ok(f) = &mut found {
        // the order an app gives stands within each kind
        f.hits.sort_by_key(|h| h.how);
        f.more |= f.hits.len() > ask.most;
        f.hits.truncate(ask.most);
    }
    found
}

/// The same for a program (docs/design/cli.md), which was allowed the app its
/// request names. `finder`: one that keeps to what it was given there. How the
/// window opens a result is left out: no page is a program's
pub fn for_program(d: &Device, req: commonty_agent::proto::Request, finder: Option<&dyn Finder>) -> Result<serde_json::Value, String> {
    let commonty_agent::proto::Request::Find { app, words, chips, limit } = req else { return Err("not a search".into()) };
    let asked = Asked {
        app: app.name().to_lowercase(), words, most: limit.map(|l| l as usize), by: "programs".into(),
        chips: chips.into_iter().map(|c| Chip { kind: c.kind, value: c.value, n: None }).collect(), ..Asked::default()
    };
    let found = match finder { Some(f) => find_with(d, asked, f), None => find(d, asked) }?;
    if found.ended {
        return Err("locked".into());
    }
    let hits: Vec<_> = found.hits.iter().map(|h| serde_json::json!({ "id": h.id, "title": h.title, "under": h.under, "at": h.at, "how": h.how, "line": h.line })).collect();
    Ok(serde_json::json!({ "hits": hits, "n": found.n, "more": found.more, "chips": found.chips, "left": found.left }))
}

/// The chips that leave fewer than the `total` found and more than none:
/// `all` names each result's kinds and values; `most` of each of `kinds`, the
/// most frequent first, and none that `chosen` has
pub fn narrowing(total: usize, all: impl Iterator<Item = (&'static str, String)>, kinds: &[&'static str], most: usize, chosen: &[Chip]) -> Vec<Chip> {
    let mut by: BTreeMap<(&'static str, String), usize> = BTreeMap::new();
    for of in all {
        *by.entry(of).or_default() += 1;
    }
    let mut all: Vec<_> = by.into_iter().filter(|((kind, value), n)| *n < total && !chosen.iter().any(|c| c.kind == *kind && c.value == *value)).collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    kinds.iter().flat_map(|k| all.iter().filter(move |((kind, _), _)| kind == k).take(most)).map(|((kind, value), n)| Chip { kind: kind.to_string(), value: value.clone(), n: Some(*n) }).collect()
}

/// The checks every app's `Finder` is held to, in the app's own tests
/// (docs/design/search.md, One search): `words` find at least two things, and
/// none whose title or id is in `hidden` is ever there.
#[cfg(any(test, feature = "testing"))]
pub fn held_to(d: &Device, app: &str, words: &str, hidden: &[&str]) {
    use std::sync::atomic::AtomicU64 as Number;
    static TURN: Number = Number::new(1);
    let ask = |words: &str, chips: &[Chip], most: usize, by: &str| {
        let turn = TURN.fetch_add(1, Ordering::Relaxed);
        find(d, Asked { app: app.into(), words: words.into(), chips: chips.into(), most: Some(most), by: by.into(), turn, ..Asked::default() })
    };
    let all = ask(words, &[], MOST, "a").unwrap();
    assert!(all.hits.len() > 1 && !all.ended, "{words:?} finds at least two: {all:?}");
    // the limit cuts the end off, and says so
    let one = ask(words, &[], 1, "a").unwrap();
    assert_eq!((one.hits.len(), one.more), (1, true), "one asked for");
    assert_eq!(one.hits[0].id, all.hits[0].id, "the same order, however many are asked for");
    assert!(all.hits.windows(2).all(|w| w[0].how <= w[1].how), "the best first");
    assert!(all.n.is_none_or(|n| n >= all.hits.len() && (n > all.hits.len()) == all.more), "{:?}", all.n);
    let mut ids: Vec<_> = all.hits.iter().map(|h| &h.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all.hits.len(), "each once");
    for h in &all.hits {
        assert!(!h.title.is_empty() && !h.open.0.is_empty() && h.open.1.is_object(), "it can be read and opened: {h:?}");
    }
    // nothing typed finds nothing, and what nobody has is no error
    assert!(ask("  ", &[], MOST, "a").unwrap().hits.is_empty());
    assert!(ask("zqxzqx jkwvjkwv", &[], MOST, "a").unwrap().hits.iter().all(|h| h.how == How::Looks));
    // hidden: by what it is called, and by what finds the others
    for h in hidden {
        for w in [*h, words] {
            let f = ask(w, &[], MOST, "a").unwrap();
            assert!(f.hits.iter().all(|x| x.title != *h && x.id != *h), "{h:?} is hidden, and {w:?} finds it");
        }
    }
    // a chip leaves as many as it said, and some of those without it
    for c in &all.chips {
        let f = ask(words, std::slice::from_ref(c), MOST, "a").unwrap();
        assert!(!f.hits.is_empty(), "{c:?} is offered and leaves nothing");
        assert!(c.n.is_none_or(|n| n == f.n.unwrap_or(f.hits.len())), "{c:?} leaves {:?}", f.n.unwrap_or(f.hits.len()));
    }
    // typed on: the one before ends with nothing; another who asks does not end it
    let old = TURN.fetch_add(1, Ordering::Relaxed);
    assert!(!ask(words, &[], MOST, "b").unwrap().hits.is_empty());
    let late = |by: &str| find(d, Asked { app: app.into(), words: words.into(), by: by.into(), turn: old, ..Asked::default() }).unwrap();
    assert!(late("b").ended && late("b").hits.is_empty(), "a newer one was asked");
    assert!(!late("c").ended);
    // and an app that is asked though it ended stops by itself
    let (_, service) = hooks::services().into_iter().find(|(n, _)| *n == app).unwrap();
    let ended = Ask { words: words.into(), chips: vec![], space: String::new(), most: MOST, until: Until { sitting: d.this_sitting().unwrap(), newest: Arc::new(AtomicU64::new(2)), turn: 1 } };
    assert!(service.finder().unwrap().find(&ended).is_ok_and(|f| f.hits.is_empty()), "it looks whether it has ended");
}

#[cfg(all(test, unix))]
mod tests;
