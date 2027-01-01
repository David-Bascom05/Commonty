//! Links for people without Commonty (docs/design/links.md), as the apps make
//! them: what each link shows, its options, and the work behind the window
//! that seals, sends and ends. An app says what a link of its shows (`shows`);
//! nothing else here knows whose it is.
//!
//! What a person does (`act`) is only written down, in the account's own
//! storage, so every device of theirs has the same links. `look` then brings
//! the boxes to what is written, in steps that hold the client briefly, and
//! goes on after a lock or on another device.
//!
//! Under `.commonty/links/`: `space` (where the packs lie), `index` (the last
//! index ordered, and the one before), and for each link `<id>/link` (what the
//! person chose), `<id>/shown` (what a stranger is shown now) and `<id>/making`
//! (a long pack not whole yet) and `<id>/adding` (the key to what others add,
//! and how much came: `added.rs`).
mod added;

use crate::device::{now, Device};
use crate::signin::{fleet, Speak};
use crate::sitting::{OfSitting, Sitting};
use commonty_accounts_core::access::Kind;
use commonty_accounts_keys::content::Content;
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::orgs::record_id;
use commonty_links::added::Adds;
use commonty_links::index::{digest, Entry, Index, Parts};
use commonty_links::link::{Keys, Link};
pub use commonty_links::seal::WHOLE;
use commonty_links::seal::{Item, Layout, List, Sealed};
use commonty_links_boxes::{current, more_pack, pack_there, packs_there, parts, put_pack, remove_packs, renewed, sign, Next};
use commonty_storage::client::Client;
use commonty_storage::reader::FileReader;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const DIR: &str = ".commonty/links/";
const MIB: u64 = 1 << 20;
/// Files one link shows at most: its list stays one a browser reads.
const MOST_FILES: usize = 20_000;
/// Smaller files go into a pack together, up to so much.
const SMALL: u64 = 4 * MIB;
const TOGETHER: u64 = 16 * MIB;
/// A pack longer than this is gone on with after a lock.
const LONG: u64 = if cfg!(test) { 2 * MIB } else { 64 * MIB };
/// How much is sent while the client is held: more while that is quick.
const LEAST: u64 = MIB;
const MOST: u64 = 32 * MIB;
/// What is there already is shown while the rest is sent, so often.
const SHOW: Duration = Duration::from_secs(60);
/// What went away is kept so long: another device's change may come in halves.
const GRACE: Duration = Duration::from_secs(if cfg!(any(test, feature = "testing")) { 2 } else { 120 });
/// That a link was opened is told for so long, in seconds.
const TOLD_FOR: u64 = 30 * 86_400;
/// A pack nothing names is let go of once it is so old, in seconds.
const ORPHAN: u64 = 86_400;
/// How often it is looked whether something changed, and the first and the
/// longest wait after something failed.
const LOOK: Duration = Duration::from_secs(60);
/// How long one that was found not to be over is left alone.
const ENDS: Duration = Duration::from_secs(3600);
const SOON: Duration = Duration::from_secs(15);
const LONGEST: Duration = Duration::from_secs(1800);
/// How often the site is asked whether it still has the index.
const SITE: Duration = Duration::from_secs(600);

/// How long each step takes more, for the tests of what happens meanwhile.
#[cfg(test)]
pub static SLOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What the screens ask.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    /// All links; asked again while the screen is open.
    List {},
    /// Whether a link made now would open: the site is there and answers.
    On {},
    /// A link to `from`, by the names the app shows, or the one there is.
    /// `opens`: how many may open it, each once; 0 for any number. That and the
    /// end it has from the start. `pin`: for what asks for the device PIN each
    /// time it is given.
    Make {
        app: String,
        from: Vec<String>,
        #[serde(default)]
        opens: u32,
        #[serde(default)]
        until: u64,
        #[serde(default)]
        pin: Option<Zeroizing<String>>,
    },
    /// `until`: seconds since 1970, 0 for no end. `password`: in Unicode's NFC
    /// form, none for none. `adds`: whoever opens it may add files.
    Set {
        id: String,
        until: u64,
        password: Option<String>,
        #[serde(default)]
        adds: bool,
    },
    End { id: String },
}

/// One thing a link is to show. What has the same `version` is the same for
/// good, down to the byte: it is sealed once.
pub struct Want {
    pub name: String,
    pub version: String,
    /// What every version of this one thing begins with, where its name does
    /// not say which it is: two photos of one second. None: its name says it.
    pub thing: Option<String>,
    /// Of the whole; about, for one that is made.
    pub size: u64,
    /// What the page shows it by: a size, a length.
    pub about: Value,
    pub from: From,
}

impl Want {
    /// Whether this is an older version of it, shown until the newer is there.
    fn was(&self, o: &One) -> bool {
        self.name == o.name && self.thing.as_ref().is_none_or(|t| o.version.starts_with(t.as_str()))
    }
}

/// By what each is for (`seal::Item::parts`), [`WHOLE`] first.
pub type Made = Vec<(String, Vec<u8>)>;
type Makes = Box<dyn Fn(&Device) -> Result<Made, String> + Send>;
type Reads = Box<dyn Fn(&Device, u64, u64) -> Result<Vec<u8>, String> + Send>;

/// Where its bytes are.
pub enum From {
    /// A file in storage, as it is.
    Stored(String),
    /// Made by its app when it is sent, all of it in memory: at most some
    /// tens of MB.
    Made(Makes),
    /// Read by its app, from one byte to another, of `size`; and what is shown
    /// before that, made.
    Read(Reads, Makes),
}

/// Files in storage as a link gives them: each by its path there, and the name
/// it is given by. One that is not there is left out.
pub fn stored(d: &Device, files: &[(String, String)]) -> Result<Vec<Want>, String> {
    let c = d.read_copy()?;
    let sizes: BTreeMap<String, u64> = c.list().into_iter().map(|l| (l.path, l.size)).collect();
    let want = |(path, name): &(String, String)| {
        let v = c.resolve(path).ok()?;
        Some(Want { name: name.clone(), version: crate::files::version_said(v.id), thing: None, size: *sizes.get(path)?, about: Value::Null, from: From::Stored(path.clone()) })
    };
    Ok(files.iter().filter_map(want).collect())
}

/// The storage as it is now, listed once for all links.
struct Seen {
    c: Arc<Client>,
    /// What is under `DIR`: by its path, the names it is kept by, newest last
    /// (more than one when two devices wrote it at once).
    kept: BTreeMap<String, Vec<(u64, commonty_storage::VersionId, String)>>,
    files: OnceCell<crate::files::Linkable>,
}

impl Seen {
    /// What a link of `app` shows now, and what it is headed with.
    fn shows(&self, d: &Device, app: &str, from: &[String]) -> Result<(String, Vec<Want>), String> {
        if app == "files" {
            return Ok(self.files.get_or_init(|| crate::files::Linkable::new(&self.c)).linked(from));
        }
        crate::hooks::linked(d, app, from)
    }

    /// Whether more is kept of a link than what the person chose.
    fn has_more(&self, id: &str) -> bool {
        let at = path(id, "");
        self.kept.range(at.clone()..).take_while(|(p, _)| p.starts_with(&at)).any(|(p, _)| !["link", "adding"].contains(&&p[at.len()..]))
    }

    fn of(&self, d: &Device, r: &Record, shown: &Shown) -> Result<(String, Vec<Want>), String> {
        // what opens so many times is what it was as the link was made: whoever
        // got the link was given that, also once its app is locked or it changed.
        // And what an app looks after changes when the app says so
        if (r.opens > 0 || r.edition > 0) && shown.edition == r.edition && !shown.items.is_empty() && shown.coming == 0 {
            let same = |i: &One| Want { name: i.name.clone(), version: i.version.clone(), thing: None, size: i.sealed.size, about: i.about.clone(), from: From::Made(Box::new(|_| Err("it is not made again".into()))) };
            return Ok((shown.title.clone(), shown.items.iter().map(same).collect()));
        }
        self.shows(d, &r.app, &r.from)
    }
}

fn no_count(n: &u32) -> bool {
    *n == 0
}

/// What the person chose.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Record {
    app: String,
    from: Vec<String>,
    address: String,
    made: u64,
    #[serde(default)]
    until: u64,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    adds: bool,
    /// How many may open it, each once; 0 for any number.
    #[serde(default, skip_serializing_if = "no_count")]
    opens: u32,
    /// How often its app said what it is to show (`link_keep`), and only then
    /// is the app asked; 0 for a link the person made.
    #[serde(default, skip_serializing_if = "no_count")]
    edition: u32,
    /// Opened as often as it may be: when, and what it was headed with. It has
    /// ended, and the person is told so until they take it out of the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opened: Option<(u64, String)>,
    /// Kept for good, with nothing else of it: what a device that was away
    /// did to the link meanwhile does not bring it back.
    #[serde(default)]
    ended: bool,
    /// Ended everywhere, and its sealed copy is gone.
    #[serde(default)]
    gone: bool,
    /// The device that sends it. Another does only once this one does not, and
    /// says so here; whoever is not named here stops.
    by: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct One {
    name: String,
    version: String,
    sealed: Sealed,
    /// What its app shows it by, and the smaller parts of it.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    about: Value,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    more: BTreeMap<String, Sealed>,
}

impl One {
    fn packs(&self) -> impl Iterator<Item = u32> + '_ {
        self.more.values().chain([&self.sealed]).map(|s| s.pack)
    }
}

/// What a stranger is shown, and what it was made with.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Shown {
    title: String,
    items: Vec<One>,
    coming: u64,
    password: Option<String>,
    lock: Option<String>,
    #[serde(default)]
    adds: Option<Adds>,
    parts: Option<Parts>,
    next: u32,
    /// What the ordered index says of it.
    ordered: Option<Entry>,
    /// The record's edition this was made by.
    #[serde(default, skip_serializing_if = "no_count")]
    edition: u32,
}

/// A link its app looks after itself, as the app is told of it.
pub struct Kept {
    pub id: String,
    pub from: String,
    pub address: String,
    pub until: u64,
    pub password: bool,
}

/// One part of a pack that is being made.
struct Unit {
    /// Which of the group it is of.
    of: usize,
    what: String,
    size: u64,
    made: Option<Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
struct Making {
    version: String,
    pack: u32,
    layout: Vec<Sealed>,
}

/// Why a pack was not made.
enum Stop {
    /// These of the group cannot be read: the rest can be sent without them.
    Unread(Vec<(usize, String)>),
    All(String),
}

impl std::convert::From<String> for Stop {
    fn from(e: String) -> Stop {
        Stop::All(e)
    }
}

/// One thing that could not be read for a link, and when it is tried again.
struct Unread {
    name: String,
    /// The link shows it as it was before.
    earlier: bool,
    why: String,
    next: Instant,
    wait: Duration,
}

/// How a link stands, for the screen.
#[derive(Clone, Default)]
struct Said {
    sent: u64,
    of: u64,
    failed: Option<String>,
}

#[derive(Default)]
struct Looking {
    said: BTreeMap<String, Said>,
    /// Since when something shown is gone, or another device's work not done.
    since: BTreeMap<String, Instant>,
    next: Option<Instant>,
    wait: Duration,
    /// Something was asked for since the work that goes on began.
    again: bool,
    /// The account's recovery key and what was taken out of its ways in, as
    /// the openers were last looked at; when the site was last sent the index.
    gone: Option<([u8; 32], Vec<[u8; 32]>)>,
    /// When a link past its end by this device's clock was found not to be over.
    ends: Option<Instant>,
    site: Option<Instant>,
    /// Whether the site answered, and when it was asked.
    answers: Option<(Instant, bool)>,
    /// What could not be read for a link, by the link and the version.
    unread: BTreeMap<(String, String), Unread>,
    /// Why what was added through a link is not here yet.
    stuck: BTreeMap<String, String>,
    /// What was written and must be sent before something else is done: the
    /// storage's count of writes as it was first asked for, and when that was.
    written: BTreeMap<String, (u64, Instant)>,
    /// What was added and opened with none of so many keys, and when.
    closed: BTreeMap<String, (usize, Instant)>,
}

impl OfSitting for Looking {
    const APP: &'static str = "files";
}

impl Looking {
    /// What of a link could not be read, in words.
    fn unread_of(&self, id: &str) -> Option<String> {
        let mut all: Vec<&Unread> = self.unread.iter().filter(|((link, _), _)| link == id).map(|(_, u)| u).collect();
        // first those of which others still see what may have been changed for a reason
        all.sort_by_key(|u| !u.earlier);
        let first = all.first()?;
        let more = |n: usize| match n { 1 => String::new(), n => format!(" and {} more", n - 1) };
        let shows = match all.iter().filter(|u| u.earlier).count() {
            0 => String::new(),
            1 if all.len() == 1 => ". The link still shows its earlier version".into(),
            n => format!(". The link still shows the earlier version of “{}”{}", first.name, more(n)),
        };
        Some(format!("“{}”{} could not be read: {}{shows}", first.name, more(all.len()), first.why.trim_end_matches('.')))
    }
}

fn path(id: &str, what: &str) -> String {
    format!("{DIR}{id}/{what}")
}

fn unhex(text: &str) -> Result<[u8; 32], String> {
    let mut out = [0; 32];
    hex::decode_to_slice(text, &mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The links site (fleet.json `linksUrl`), once `links` there is true. Else
/// there is none, and the app offers no links; a test's own is on this machine.
fn site() -> String {
    let fleet = fleet();
    let site = fleet["linksUrl"].as_str().unwrap_or_default();
    let on = fleet["links"] == true || site.starts_with("http://127.0.0.1:");
    if on { site.trim_end_matches('/').to_string() } else { String::new() }
}

fn link_of(r: &Record) -> Result<Link, String> {
    Link::read(&r.address).ok_or_else(|| "made by a newer Commonty".into())
}

impl Device {
    /// What the screens ask. A change is written down, and the work it takes
    /// goes on behind the window.
    pub fn links(&self, action: &Action) -> Result<Value, String> {
        self.unlocked_here()?;
        if let Action::On {} = action {
            let any = self.link_records(&self.links_seen()?)?.values().any(|r| !r.ended);
            return Ok(json!({ "on": self.links_on(), "any": any }));
        }
        let mut made = None;
        match action {
            Action::List {} | Action::On {} => {}
            Action::Make { app, from, opens, until, pin } => {
                if *opens > commonty_links::opens::MOST_OPENS || *until > 0 && *until <= now() {
                    return Err("A link cannot be made so".into());
                }
                let seen = self.links_seen()?;
                let (_, wants) = seen.shows(self, app, from)?;
                // what is secret is never given a link that stays open
                if *opens == 0 && crate::hooks::links_open_so_often(app) {
                    return Err("A link to this opens once".into());
                }
                if from.is_empty() || wants.is_empty() {
                    let leaves = crate::hooks::link_leaves(self, app, from).map(|l| format!(". {l}")).unwrap_or_default();
                    return Err(format!("There is nothing in it to share{leaves}"));
                }
                if wants.len() > MOST_FILES {
                    return Err(format!("A link shows at most {MOST_FILES} files"));
                }
                if crate::hooks::link_asks(self, app, from)? {
                    self.ask_again(pin)?;
                }
                let there = self.link_records(&seen)?;
                // one that opens once is for one person: the next gets its own
                let old = there.iter().filter(|_| *opens == 0).find(|(_, r)| r.app == *app && r.from == *from && r.opens == 0 && r.edition == 0 && !r.ended && !past(r));
                made = Some(match old {
                    Some((id, _)) => id.clone(),
                    None => {
                        let (id, mut r) = self.link_new(&there, app, from.clone())?;
                        (r.until, r.opens) = (*until, *opens);
                        self.keep_link(&path(&id, "link"), &r)?;
                        id
                    }
                });
            }
            Action::Set { id, until, password, adds } => {
                if *until > 0 && *until <= now() {
                    return Err("That day is over".into());
                }
                let seen = self.links_seen()?;
                let mut r = self.link_record(&seen, id)?.filter(|r| !r.ended).ok_or("This link has ended")?;
                // its app says when it goes, and would not know of another day
                if r.edition > 0 && *until != r.until {
                    return Err("Its last day is changed where it was made".into());
                }
                if *adds && (r.opens > 0 || r.edition > 0 || !crate::hooks::link_takes(&r.app, &r.from)) {
                    return Err("Nothing is added through this link".into());
                }
                if *adds && !r.adds {
                    self.link_takes(&seen, id, &r)?;
                }
                (r.until, r.password, r.adds) = (*until, password.clone().filter(|p| !p.is_empty()), *adds);
                r.by = self.link_device()?;
                self.keep_link(&path(id, "link"), &r)?;
            }
            Action::End { id } => {
                if let Some(mut r) = self.link_record(&self.links_seen()?, id)? {
                    (r.ended, r.opened) = (true, None);
                    self.keep_link(&path(id, "link"), &r)?;
                }
            }
        }
        if !matches!(action, Action::List {}) {
            self.links_now();
        }
        let links = self.links_said()?;
        Ok(json!({ "links": links, "made": made }))
    }

    /// One more link, not written down yet.
    fn link_new(&self, there: &BTreeMap<String, Record>, app: &str, from: Vec<String>) -> Result<(String, Record), String> {
        if there.values().filter(|r| !r.ended).count() >= commonty_links::index::MOST_LINKS {
            return Err("These are as many links as one can have. End one first.".into());
        }
        let link = Link::new()?;
        let host = site().split_once("://").map(|(_, h)| h.to_string()).unwrap_or_default();
        let address = link.address(&host).to_string();
        let r = Record { app: app.into(), from, address, made: now(), until: 0, password: None, adds: false, opens: 0, edition: 0, opened: None, ended: false, gone: false, by: self.link_device()? };
        Ok((hex::encode(link.id()), r))
    }

    /// Whether there are links at all. Asks nobody.
    pub fn links_there(&self) -> bool {
        !site().is_empty()
    }

    /// A link its app looks after itself, to `from`: made, or changed to this.
    /// Only written down: the app, which may hold its own things while it says
    /// so, is asked behind the window what the link shows, once for each time
    /// this is said. `password`: None leaves it, "" takes it off.
    pub fn link_keep(&self, app: &str, from: &str, until: u64, opens: u32, password: Option<&str>) -> Result<(), String> {
        self.unlocked_here()?;
        if opens > commonty_links::opens::MOST_OPENS || until > 0 && until <= now() {
            return Err("A link cannot be made so".into());
        }
        let there = self.link_records(&self.links_seen()?)?;
        let old = there.iter().find(|(_, r)| kept(r, app) && r.from == [from]);
        let (id, mut r) = match old {
            Some((id, r)) => (id.clone(), r.clone()),
            None => self.link_new(&there, app, vec![from.into()])?,
        };
        (r.until, r.opens, r.edition, r.by) = (until, opens, r.edition + 1, self.link_device()?);
        if let Some(p) = password {
            r.password = Some(p.to_string()).filter(|p| !p.is_empty());
        }
        self.keep_link(&path(&id, "link"), &r)?;
        self.links_now();
        Ok(())
    }

    /// Ends what `link_keep` made, if it has not ended.
    pub fn link_let_go(&self, app: &str, from: &str) -> Result<(), String> {
        let all = self.link_records(&self.links_seen()?)?;
        for (id, r) in all.into_iter().filter(|(_, r)| kept(r, app) && r.from == [from]) {
            self.keep_link(&path(&id, "link"), &Record { ended: true, opened: None, ..r })?;
        }
        self.links_now();
        Ok(())
    }

    /// The links an app looks after that still open. Asks no app anything.
    pub fn links_kept(&self, app: &str) -> Result<Vec<Kept>, String> {
        let all = self.link_records(&self.links_seen()?)?;
        Ok(all.into_iter().filter(|(_, r)| kept(r, app) && !past(r)).map(|(id, r)| Kept { id, from: r.from.concat(), address: r.address, until: r.until, password: r.password.is_some() }).collect())
    }

    /// Nobody is given a way to make a link that opens nowhere. What was found
    /// counts for a while, less long if there was no answer.
    fn links_on(&self) -> bool {
        let Some(s) = self.this_sitting().filter(|_| !site().is_empty()) else { return false };
        let known = s.memory(|l: &mut Looking| l.answers).flatten();
        if let Some((_, on)) = known.filter(|(at, on)| at.elapsed() < if *on { SITE } else { SOON }) {
            return on;
        }
        // its own page, by its rules: not a tunnel that says nobody is there
        let on = ask("GET", "/", &[], &[]).is_ok_and(|(status, page)| status == 200 && String::from_utf8_lossy(&page).contains("\"/_/v-"));
        s.memory(|l: &mut Looking| l.answers = Some((Instant::now(), on)));
        on
    }

    /// Looks at once, whatever is waited for.
    pub fn links_now(&self) {
        if let Some(s) = self.this_sitting() {
            s.memory(|l: &mut Looking| {
                (l.next, l.wait, l.again) = (None, Duration::ZERO, true);
                l.unread.values_mut().for_each(|u| u.next = Instant::now());
            });
        }
        self.links_look();
    }

    /// Asked every few seconds while the app runs: brings the boxes to what is
    /// written, behind the window. One at a time, but for ending, which waits
    /// for nothing that is sent.
    pub fn links_look(&self) {
        let Some(s) = self.this_sitting() else { return };
        let due = s.memory(|l: &mut Looking| {
            let due = l.next.is_none_or(|n| n <= Instant::now());
            if due {
                l.next = Some(Instant::now() + LOOK);
            }
            due
        });
        if due == Some(true) {
            self.behind("files", |s| s.device().link_work(s));
            // a large file that comes keeps nothing that goes waiting
            self.behind("files", |s| s.device().link_collect(s));
        }
    }

    fn link_work(&self, s: &Sitting) {
        let went = self.link_works(s);
        s.memory(|l: &mut Looking| {
            l.wait = if went.is_ok() { Duration::ZERO } else { (l.wait * 2).clamp(SOON, LONGEST) };
            if went.is_err() {
                l.next = Some(Instant::now() + l.wait);
            }
        });
        if let Err(e) = went {
            if s.now() {
                eprintln!("links: {e}");
            }
        }
    }

    fn link_works(&self, s: &Sitting) -> Result<(), String> {
        let seen = self.links_seen()?;
        if seen.kept.is_empty() {
            return Ok(());
        }
        let all = self.link_records(&seen)?;
        let mut wrong = self.link_ends(s, &seen, &all).err();
        // the one that sends goes on, and looks again once something is asked for
        let Ok(_one) = self.linking.try_lock() else { return wrong.map_or(Ok(()), Err) };
        wrong = self.link_tend(s, &seen, &all).err().or(wrong);
        loop {
            s.memory(|l: &mut Looking| l.again = false);
            wrong = self.links_send(s, None).err().or(wrong);
            if s.memory(|l: &mut Looking| l.again) != Some(true) {
                return wrong.map_or(Ok(()), Err);
            }
        }
    }

    /// Every link brought to what it is to show. `beside`: the one whose long
    /// file is being sent, between two steps of which the short ones go.
    fn links_send(&self, s: &Sitting, beside: Option<&str>) -> Result<(), String> {
        let seen = self.links_seen()?;
        let all = self.link_records(&seen)?;
        let mut wrong = self.link_ends(s, &seen, &all).err();
        for (id, r) in all.iter().filter(|(id, r)| !r.ended && !past(r) && beside != Some(id)) {
            if !s.now() {
                return Err("locked".into());
            }
            let sent = self.link_send(s, &seen, id, r, beside.is_some());
            s.memory(|l: &mut Looking| l.said.entry(id.clone()).or_default().failed = sent.as_ref().map_or_else(|e| Some(e.clone()), |said| said.clone().or(l.unread_of(id))));
            wrong = sent.err().or(wrong);
        }
        wrong.map_or(Ok(()), Err)
    }

    // --- what is kept

    fn link_device(&self) -> Result<String, String> {
        self.with_client(|c| Ok(hex::encode(c.device_key().public())))
    }

    fn links_seen(&self) -> Result<Seen, String> {
        let c = self.read_copy()?;
        let mut kept: BTreeMap<String, Vec<_>> = BTreeMap::new();
        for l in c.list() {
            if l.path.starts_with(DIR) {
                kept.entry(l.path).or_default().push((l.time, l.version, l.name));
            }
        }
        kept.values_mut().for_each(|v| v.sort());
        Ok(Seen { c, kept, files: OnceCell::new() })
    }

    /// Every link there is, by its id.
    fn link_records(&self, seen: &Seen) -> Result<BTreeMap<String, Record>, String> {
        let ids = seen.kept.keys().filter_map(|p| p.strip_prefix(DIR)?.strip_suffix("/link"));
        ids.filter_map(|id| Some((id, self.link_record(seen, id).transpose()?))).map(|(id, r)| Ok((id.to_string(), r?))).collect()
    }

    /// One link. Two devices changed it at once: ended is ended, else the
    /// newer stands.
    fn link_record(&self, seen: &Seen, id: &str) -> Result<Option<Record>, String> {
        unhex(id)?;
        let mut all: Vec<Record> = self.link_kept(seen, &path(id, "link"))?;
        let (ended, gone) = (all.iter().any(|r| r.ended), all.iter().all(|r| r.gone));
        Ok(all.pop().map(|r| Record { ended, gone, ..r }))
    }

    /// What is kept under a name, the newest last.
    fn link_kept<T: DeserializeOwned>(&self, seen: &Seen, path: &str) -> Result<Vec<T>, String> {
        // one a newer version wrote is left as it is, and not taken for none
        let read = |(_, _, name): &(_, _, String)| serde_json::from_slice(&self.get_file(name)?).map_err(|e| format!("{path}: {e}"));
        seen.kept.get(path).into_iter().flatten().map(read).collect()
    }

    fn link_shown(&self, seen: &Seen, id: &str) -> Result<Option<Shown>, String> {
        Ok(self.link_kept(seen, &path(id, "shown"))?.pop())
    }

    fn keep_link<T: Serialize>(&self, name: &str, what: &T) -> Result<(), String> {
        let bytes = serde_json::to_vec(what).map_err(|e| e.to_string())?;
        self.with_client_mut_bg(|c| {
            for old in c.list().into_iter().filter(|l| l.path == name && l.conflict) {
                c.delete(&old.name).map_err(|e| e.to_string())?;
            }
            c.put(name, &bytes).map(|_| ()).map_err(|e| self.write_failed(e))
        })
    }

    fn forget_links(&self, gone: &dyn Fn(&str) -> bool) -> Result<(), String> {
        self.with_client_mut_bg(|c| {
            let names: Vec<String> = c.list().into_iter().filter(|l| l.path.starts_with(DIR) && gone(&l.path)).map(|l| l.name).collect();
            if names.is_empty() { Ok(()) } else { c.delete_all(&names).map(|_| ()).map_err(|e| e.to_string()) }
        })
    }

    fn links_said(&self) -> Result<Vec<Value>, String> {
        let s = self.this_sitting().ok_or("locked")?;
        let seen = self.links_seen()?;
        let said = s.memory(|l: &mut Looking| l.said.clone()).ok_or("locked")?;
        let mut all: Vec<(String, Record)> = self.link_records(&seen)?.into_iter().filter(|(_, r)| r.ended || !past(r)).collect();
        all.sort_by_key(|(_, r)| std::cmp::Reverse(r.made));
        let mut out = Vec::new();
        for (id, r) in all {
            if let Some((at, title)) = &r.opened {
                if at + TOLD_FOR < now() {
                    continue;
                }
                out.push(json!({ "id": id, "app": r.app, "from": [], "title": title, "files": 1, "size": 0, "address": "", "made": r.made, "until": 0, "opens": false, "holds": true, "state": "opened", "openedAt": at }));
                continue;
            }
            let shown = self.link_shown(&seen, &id)?;
            // ended for everyone: only its room is still to be given back
            if r.ended && shown.is_none() {
                continue;
            }
            let shown = shown.unwrap_or_default();
            let mut how = said.get(&id).cloned().unwrap_or_default();
            let of = seen.of(self, &r, &shown);
            // its app cannot be read now: the link is said as it was sent, and can be ended
            if let Err(e) = &of {
                how.failed = Some(e.clone());
            }
            let known = of.is_ok();
            let (title, wants) = of.unwrap_or_else(|_| (shown.title.clone(), Vec::new()));
            let (files, size) = if known { (wants.len(), wants.iter().map(|w| w.size).sum::<u64>()) } else { (shown.items.len(), shown.items.iter().map(|i| i.sealed.size).sum()) };
            let there: BTreeSet<&str> = shown.items.iter().map(|i| i.version.as_str()).collect();
            let whole = wants.iter().all(|w| there.contains(w.version.as_str()));
            let as_chosen = shown.edition == r.edition && shown.password == r.password && shown.adds == self.link_adds(&seen, &id, &r)? && shown.ordered.as_ref().is_some_and(|e| e.until == r.until && e.lock == shown.lock);
            let state = match () {
                _ if r.ended => "ending",
                _ if !known => "sending",
                _ if wants.is_empty() => "gone",
                _ if whole && as_chosen && shown.coming == 0 => "ready",
                _ => "sending",
            };
            out.push(json!({ "id": id, "app": r.app, "from": r.from, "title": title, "files": files, "size": size,
                "address": r.address, "made": r.made, "until": r.until, "password": r.password, "times": r.opens, "own": r.edition > 0, "adds": r.adds, "takes": r.adds || crate::hooks::link_takes(&r.app, &r.from), "added": self.link_added(&s, &seen, &id)?, "state": state,
                "opens": shown.ordered.is_some(), "holds": shown.ordered.is_none() || as_chosen, "sent": how.sent, "of": how.of, "failed": how.failed.filter(|_| state != "ready"),
                "leaves": crate::hooks::link_leaves(self, &r.app, &r.from) }));
        }
        Ok(out)
    }

    // --- the index: which links there are, for every box

    /// Has the users service order the next index: `change` is made to the one
    /// that holds. A link that was in it and is no more was ended elsewhere.
    fn link_order(&self, change: &dyn Fn(&mut BTreeMap<String, Entry>)) -> Result<BTreeMap<String, Entry>, String> {
        let _one = self.ordering_links.lock().unwrap_or_else(|p| p.into_inner());
        let (users, account) = (self.users()?, self.account_key()?);
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let way = Speak(key.as_ref());
        let (holds, _) = users.read_list(&account, &commonty_links_boxes::list_id(&account))?;
        let base = match &holds {
            None => None,
            Some(o) => Some(self.link_index(o.number, &o.digest, &account, &way)?),
        };
        let mut links = base.as_ref().map(|b| b.links.clone()).unwrap_or_default();
        let before = links.clone();
        change(&mut links);
        if links == before {
            return Ok(links);
        }
        let fewer = links.iter().all(|(id, e)| before.get(id) == Some(e));
        let next = Next::new(&users, &account, base.as_ref(), links)?;
        // kept before it is ordered: the next one can only be made from it
        self.keep_link(&format!("{DIR}index"), &base.iter().chain([next.index()]).collect::<Vec<_>>())?;
        // given to the site ahead of its order, so that no link stops
        // meanwhile. An end is ordered whether the site answers or not
        let given = self.link_give(next.index(), &account, &way);
        if !fewer {
            given.as_ref().map_err(|e| e.clone())?;
        }
        next.order(&users, &account, &way)?;
        // the site is given it again soon: what is left waits for that
        if let (Err(_), Some(s)) = (given, self.this_sitting()) {
            s.memory(|l: &mut Looking| l.site = None);
        }
        Ok(next.index().links.clone())
    }

    /// The index the users service says holds, from this account's storage or
    /// the site: known by its digest.
    fn link_index(&self, number: u64, holds: &[u8; 32], account: &[u8; 32], way: &Speak<'_>) -> Result<Index, String> {
        let is = |i: &Index| digest(&i.bytes()) == *holds;
        let none = Index { number, links: BTreeMap::new() };
        if is(&none) {
            return Ok(none);
        }
        let kept = self.link_kept::<Vec<Index>>(&self.links_seen()?, &format!("{DIR}index"))?.into_iter().flatten().find(is);
        if let Some(i) = kept {
            return Ok(i);
        }
        let signature = hex::encode(sign(&*self.users()?, account, way, holds));
        let (status, bytes) = ask("GET", &format!("/v1/index/{}/{}", hex::encode(account), hex::encode(holds)), &[("link-by", hex::encode(commonty_accounts::Speaker::public(way))), ("link-signature", signature)], &[])?;
        Index::read(&bytes).filter(|i| status == 200 && is(i)).ok_or_else(|| "another device changed the links, and its list is not here yet".into())
    }

    fn link_give(&self, index: &Index, account: &[u8; 32], way: &Speak<'_>) -> Result<(), String> {
        let (bytes, account_hex) = (index.bytes(), hex::encode(account));
        let signature = hex::encode(sign(&*self.users()?, account, way, &digest(&bytes)));
        let by = [("link-by", hex::encode(commonty_accounts::Speaker::public(way))), ("link-signature", signature)];
        let (status, missing) = ask("PUT", &format!("/v1/index/{account_hex}/{}", hex::encode(digest(&bytes))), &by, &bytes)?;
        // it has a newer one
        if status == 409 {
            return Ok(());
        }
        // a box learns of a new device within a minute
        if status != 200 {
            return Err(format!("the links site answered {status}"));
        }
        let missing: Vec<String> = serde_json::from_slice(&missing).map_err(|e| e.to_string())?;
        for name in missing {
            let bytes = self.link_parts(&name).ok_or("what a link shows is not here yet")?;
            let (status, _) = ask("PUT", &format!("/v1/parts/{account_hex}/{name}"), &[], &bytes)?;
            if status != 204 {
                return Err(format!("the links site answered {status}"));
            }
        }
        Ok(())
    }

    /// The parts with this digest, of whichever link.
    fn link_parts(&self, name: &str) -> Option<Vec<u8>> {
        let seen = self.links_seen().ok()?;
        seen.kept.keys().filter(|p| p.ends_with("/shown")).find_map(|p| {
            let shown = self.link_kept::<Shown>(&seen, p).ok()?;
            shown.into_iter().filter_map(|s| s.parts).map(|p| p.bytes()).find(|b| hex::encode(digest(b)) == name)
        })
    }

    // --- ending

    /// Takes out what the person ended and what is past its end: first the
    /// order, which every box goes by, then the packs, then what is kept.
    /// This device's clock alone ends nothing (`over`).
    fn link_ends(&self, s: &Sitting, seen: &Seen, all: &BTreeMap<String, Record>) -> Result<(), String> {
        // one that was found not to be over is looked at again in an hour
        let looked = s.memory(|l: &mut Looking| l.ends).ok_or("locked")?.is_some_and(|t| t.elapsed() < ENDS);
        let maybe: Vec<(&String, &Record)> = all.iter().filter(|(id, r)| if r.ended { !r.gone || seen.has_more(id) } else { past(r) && !looked }).collect();
        if maybe.is_empty() {
            return Ok(());
        }
        let at = if maybe.iter().all(|(_, r)| r.ended) { 0 } else { self.users()?.read_list(&self.account_key()?, &commonty_links_boxes::list_id(&self.account_key()?))?.1 };
        let found = RefCell::new(Vec::new());
        self.link_order(&|links| {
            *found.borrow_mut() = maybe.iter().filter(|(id, r)| over(r, links.get(*id), at)).map(|(id, _)| *id).collect();
            links.retain(|id, _| !found.borrow().contains(&id));
        })?;
        let over = found.into_inner();
        if over.len() < maybe.len() {
            s.memory(|l: &mut Looking| l.ends = Some(Instant::now()));
        }
        if over.is_empty() {
            return Ok(());
        }
        // nobody can open it now, and the person is shown so
        self.forget_links(&|p| over.iter().any(|id| p == path(id, "shown") || p == path(id, "making")))?;
        // what is being sent for one of them stops at its next step
        let Ok(_one) = self.linking_packs.lock() else { return Err("links: a thread broke off".into()) };
        if let Some(space) = self.link_space(false)? {
            self.with_shared(space, true, |content| {
                let mut any = false;
                for id in &over {
                    any |= remove_packs(content, &unhex(id)?, &BTreeSet::new())?;
                }
                if any { content.commit().map(|_| ()) } else { Ok(()) }
            })?;
        }
        self.forget_links(&|p| over.iter().any(|id| p.starts_with(&path(id, "")) && p != path(id, "link") && p != path(id, "adding")))?;
        for id in &over {
            let r = all.get(*id).ok_or("no such link")?;
            // that it ended, and no more of it
            self.keep_link(&path(id, "link"), &Record { from: Vec::new(), address: String::new(), password: None, adds: false, ended: true, gone: true, ..r.clone() })?;
        }
        s.memory(|l: &mut Looking| over.iter().for_each(|id| drop(l.said.remove(*id))));
        Ok(())
    }

    /// The openers a door has stop when one of the account's devices goes: made
    /// again at an unlock and once the users service's record, which is read
    /// for other things and only looked at here, has another way in taken out
    /// (a removal asked for may wait a day). No chunk is
    /// read for it. And a site that lost the index is given it again.
    fn link_tend(&self, s: &Sitting, seen: &Seen, all: &BTreeMap<String, Record>) -> Result<(), String> {
        let (state, account) = (self.users()?.display_state().0, self.account_key()?);
        let gone = state.signin.accounts.iter().find(|a| a.account == account).map(|a| (a.root, a.removed.clone()));
        let known = s.memory(|l: &mut Looking| (gone.is_some() && l.gone == gone, l.site)).ok_or("locked")?;
        if !known.0 {
            let mut shown = BTreeMap::new();
            for id in all.iter().filter(|(_, r)| !r.ended && !past(r)).map(|(id, _)| id) {
                shown.extend(self.link_shown(seen, id)?.filter(|x| x.parts.is_some()).map(|x| (id.clone(), x)));
            }
            // one another device changed since is that one's to renew, or this
            // one's once it has the change: it is looked at again then
            let asked = shown.len();
            if !shown.is_empty() {
                let holds = self.link_order(&|_| {})?;
                shown.retain(|id, x| x.ordered.as_ref() == holds.get(id));
            }
            if let Some(space) = self.link_space(false)?.filter(|_| !shown.is_empty()) {
                let new = self.with_shared(space, false, |content| {
                    let mut new = Vec::new();
                    for (id, x) in &shown {
                        let (key, Some(parts)) = (unhex(id)?, &x.parts) else { continue };
                        if !current(content, &key, parts)? {
                            new.push((id.clone(), renewed(content, &key, parts)?));
                        }
                    }
                    Ok(new)
                })?;
                for (id, parts) in &new {
                    let x = shown.get_mut(id).ok_or("no such link")?;
                    x.parts = Some(parts.clone());
                    self.keep_link(&path(id, "shown"), x)?;
                }
                let entry = |id: &str, e: &Entry| new.iter().find(|n| n.0 == id).map(|n| Entry { until: e.until, lock: e.lock.clone(), adds: e.adds, opens: e.opens, ..n.1.entry(0, None) });
                let after = self.link_order(&|links| links.iter_mut().for_each(|(id, e)| if let Some(n) = entry(id, e) { *e = n }))?;
                for (id, _) in &new {
                    let x = shown.get_mut(id).ok_or("no such link")?;
                    x.ordered = after.get(id).cloned();
                    self.keep_link(&path(id, "shown"), x)?;
                }
            }
            if shown.len() == asked {
                s.memory(|l: &mut Looking| l.gone = gone);
            }
        }
        if known.1.is_none_or(|t| t.elapsed() >= SITE) {
            if let Some(last) = self.link_kept::<Vec<Index>>(&self.links_seen()?, &format!("{DIR}index"))?.into_iter().flatten().max_by_key(|i| i.number).filter(|i| !i.links.is_empty()) {
                let key = self.with_client(|c| Ok(c.device_key()))?;
                self.link_give(&last, &account, &Speak(key.as_ref()))?;
            }
            s.memory(|l: &mut Looking| l.site = Some(Instant::now()));
        }
        Ok(())
    }

    // --- sending

    /// Where the packs of all links lie: a shared space of the account's own.
    fn link_space(&self, make: bool) -> Result<Option<Namespace>, String> {
        let account = self.account_key()?;
        let users = self.users()?;
        let record = record_id(&users.owner(), &account);
        let name = format!("{DIR}space");
        if let Some(thing) = self.link_kept::<String>(&self.links_seen()?, &name)?.pop() {
            return Ok(Some(Namespace { record: hex::encode(record), service: "files".into(), thing }));
        }
        if !make {
            return Ok(None);
        }
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let way = Speak(key.as_ref());
        if users.access_read(&record, &account, &way).is_err() {
            users.access_create(&account, &way, &account, Kind::Personal)?;
        }
        let space = self.create_shared_namespace(&hex::encode(record), "files")?;
        // the space exists once something is committed to it
        self.with_shared(space.clone(), true, |content| content.commit().map(|_| ()))?;
        self.keep_link(&name, &space.thing)?;
        Ok(Some(space))
    }

    /// Brings one link to what it is to show. What cannot be read is passed
    /// over, named to the person and tried again later: the rest goes on, and
    /// what is no more to be shown goes first. Given back: what else is said.
    fn link_send(&self, s: &Sitting, seen: &Seen, id: &str, r: &Record, beside: bool) -> Result<Option<String>, String> {
        let mut shown = self.link_shown(seen, id)?.unwrap_or_default();
        let (title, mut wants) = seen.of(self, r, &shown)?;
        let was_ordered = shown.ordered.is_some();
        let here: BTreeMap<String, One> = shown.items.iter().map(|i| (i.version.clone(), i.clone())).collect();
        let mut more = None;
        if wants.len() > MOST_FILES {
            more = Some(format!("A link shows at most {MOST_FILES} files"));
            if !was_ordered {
                return more.map_or(Ok(None), Err);
            }
            // nothing more comes, and what is gone still goes
            wants.retain(|w| here.contains_key(&w.version));
        }
        let asked: BTreeMap<&str, &Want> = wants.iter().map(|w| (w.version.as_str(), w)).collect();
        let mut missing: Vec<&Want> = wants.iter().filter(|w| !here.contains_key(&w.version)).collect();
        // those that could not be read wait for their time, and go last
        let all = missing.len();
        let unread = s.memory(|l: &mut Looking| {
            l.unread.retain(|(link, version), _| link != id || asked.contains_key(version.as_str()) && !here.contains_key(version));
            let known = |w: &Want| l.unread.get(&(id.to_string(), w.version.clone()));
            missing.retain(|w| known(w).is_none_or(|u| u.next <= Instant::now()));
            missing.iter().filter(|w| known(w).is_some()).map(|w| w.version.clone()).collect::<BTreeSet<String>>()
        }).ok_or("locked")?;
        let waiting = (all - missing.len()) as u64;
        if missing.is_empty() && waiting > 0 && !was_ordered && here.is_empty() {
            return Ok(more);
        }
        let names: BTreeMap<&str, &Want> = wants.iter().map(|w| (w.name.as_str(), w)).collect();
        let left: Vec<One> = shown.items.iter().filter(|i| !asked.contains_key(i.version.as_str()) && !names.get(i.name.as_str()).is_some_and(|w| w.was(i))).cloned().collect();
        let renamed = shown.items.iter().any(|i| asked.get(i.version.as_str()).is_some_and(|w| w.name != i.name));
        let adds = self.link_adds_now(s, seen, id, r, shown.adds.as_ref())?;
        let chosen = shown.edition == r.edition && shown.password == r.password && shown.adds == adds && shown.ordered.as_ref().is_some_and(|e| e.until == r.until);
        let same = missing.is_empty() && left.is_empty() && !renamed && shown.coming == waiting && shown.title == title && !wants.is_empty() && shown.ordered.as_ref().is_none_or(|e| e.opens == r.opens);
        let ordered = shown.parts.as_ref().zip(shown.ordered.as_ref()).is_some_and(|(p, e)| hex::encode(digest(&p.bytes())) == e.parts);
        if same && chosen && ordered || wants.is_empty() && shown.items.is_empty() && ordered {
            s.memory(|l: &mut Looking| l.since.remove(id));
            return Ok(more);
        }
        // another device's to do, unless it does not
        let since = s.memory(|l: &mut Looking| l.since.entry(id.to_string()).or_insert_with(Instant::now).elapsed()).ok_or("locked")?;
        let me = self.link_device()?;
        let mine = r.by == me;
        if !mine && since < GRACE * 5 {
            return Ok(more);
        }
        // what an app looks after is what the app said, whole
        let keep_left = !left.is_empty() && since < GRACE && r.edition == 0;
        if keep_left && missing.is_empty() && !renamed && chosen && ordered && shown.coming == waiting {
            return Ok(more);
        }

        let total: u64 = missing.iter().map(|w| w.size).sum();
        if beside && total > LONG {
            return Ok(more);
        }
        if !self.link_newest(seen, id, &mut shown)? {
            s.memory(|l: &mut Looking| l.again = true);
            return Ok(more);
        }
        if !mine {
            self.keep_link(&path(id, "link"), &Record { by: me, ..r.clone() })?;
        }
        s.memory(|l: &mut Looking| *l.said.entry(id.to_string()).or_default() = Said { sent: 0, of: total, failed: None });
        // made and not ordered yet, or only its end was changed
        if same && shown.password == r.password && shown.adds == adds && shown.parts.is_some() {
            shown.edition = r.edition;
            return self.link_ordered(s, id, r, &mut shown).map(|_| more);
        }
        // one that was made and whose order failed is ordered first: packs go
        // only when a list in force names them no more
        // (but never with another password than the one chosen now)
        if shown.parts.is_some() && !ordered && shown.password == r.password {
            self.link_ordered(s, id, r, &mut shown)?;
        }
        let space = self.link_space(true)?.ok_or("the links have no space")?;
        let job = Job { s, id, link: link_of(r)?, key: unhex(id)?, space, c: &seen.c, beside, keys: RefCell::default() };
        let mut new: BTreeMap<String, One> = here;
        // what is to be shown now: a file whose newer version is not there yet
        // is shown as it was
        let view = |new: &BTreeMap<String, One>, old: &[One]| -> (Vec<One>, u64) {
            let mut items = Vec::new();
            let mut coming = 0;
            for w in &wants {
                match new.get(&w.version) {
                    Some(o) => items.push(One { name: w.name.clone(), about: w.about.clone(), ..o.clone() }),
                    None => {
                        coming += 1;
                        items.extend(old.iter().find(|o| w.was(o)).cloned());
                    }
                }
            }
            if keep_left {
                // but for one whose name is another's by now
                items.extend(left.iter().filter(|o| !names.contains_key(o.name.as_str())).cloned());
            }
            (items, coming)
        };
        let old = shown.items.clone();
        let show = |shown: &mut Shown, new: &BTreeMap<String, One>| -> Result<(), String> {
            let (items, coming) = view(new, &old);
            (shown.items, shown.coming, shown.title, shown.edition) = (items, coming, title.clone(), r.edition);
            self.link_show(&job, shown)
        };
        // with much to send, the link opens at once and says more is coming
        // and what is gone goes before anything is read
        let gone = was_ordered && !keep_left && !left.is_empty() && !missing.is_empty();
        if total > TOGETHER && !was_ordered && unread.len() < missing.len() || gone {
            show(&mut shown, &new)?;
        }
        let mut last = Instant::now();
        let mut failing: Option<Instant> = None;
        missing.sort_by_key(|w| (unread.contains(&w.version), w.size > SMALL));
        while !missing.is_empty() {
            let mut size = 0;
            let most = missing.iter().take_while(|w| { size += w.size; size <= TOGETHER }).count().max(1);
            let group: Vec<&Want> = missing.drain(..most).collect();
            // what the person changes meanwhile does not wait for the rest
            let mut meanwhile = |r: &Record, shown: &mut Shown| match &shown.ordered {
                Some(_) if shown.password != r.password || shown.adds != self.link_adds_now(s, &self.links_seen()?, id, r, shown.adds.as_ref())? => show(shown, &new),
                Some(e) if e.until != r.until => self.link_ordered(s, id, r, shown),
                _ => Ok(()),
            };
            let packed = match self.link_pack(&job, &group, &mut shown, &mut meanwhile) {
                Ok(packed) => packed,
                Err(Stop::All(e)) => return Err(e),
                Err(Stop::Unread(bad)) => {
                    // locked or ended meanwhile, it is not the file's fault
                    self.link_stands(s, id)?;
                    let began = *failing.get_or_insert_with(Instant::now);
                    s.memory(|l: &mut Looking| {
                        for (of, why) in &bad {
                            let w = group[*of];
                            let u = l.unread.entry((id.to_string(), w.version.clone())).or_insert_with(|| Unread { name: w.name.clone(), earlier: false, why: String::new(), next: Instant::now(), wait: Duration::ZERO });
                            u.earlier = old.iter().any(|o| w.was(o));
                            u.wait = (u.wait * 2).clamp(SOON, LONGEST);
                            (u.why, u.next) = (why.clone(), Instant::now() + u.wait);
                        }
                    });
                    // nothing can be read, for a minute now: the next look goes on
                    if began.elapsed() >= SHOW {
                        break;
                    }
                    missing.splice(0..0, group.iter().enumerate().filter(|(i, _)| bad.iter().all(|(of, _)| of != i)).map(|(_, w)| *w));
                    continue;
                }
            };
            failing = None;
            s.memory(|l: &mut Looking| packed.iter().for_each(|o| { l.unread.remove(&(id.to_string(), o.version.clone())); }));
            new.extend(packed.into_iter().map(|o| (o.version.clone(), o)));
            if !missing.is_empty() && last.elapsed() >= SHOW {
                show(&mut shown, &new)?;
                last = Instant::now();
            }
        }
        let still = wants.iter().any(|w| !new.contains_key(&w.version));
        // a link that would show nothing yet is not made: one may open only once
        if still && new.is_empty() && !was_ordered {
            return Ok(more);
        }
        let (items, coming) = view(&new, &old);
        let the = |items: &[One]| items.iter().map(|i| (i.name.clone(), i.version.clone())).collect::<Vec<_>>();
        if !(chosen && shown.ordered.is_some() && shown.title == title && shown.coming == coming && the(&shown.items) == the(&items)) || !ordered {
            show(&mut shown, &new)?;
        }
        // a long one that is half there goes on from where it was
        if !still {
            self.forget_links(&|p| p == path(id, "making"))?;
        }
        if !keep_left {
            s.memory(|l: &mut Looking| l.since.remove(id));
        }
        Ok(more)
    }

    /// What the person has chosen by now, if the link still is one and this
    /// device's to send.
    fn link_stands(&self, s: &Sitting, id: &str) -> Result<Record, String> {
        if !s.now() {
            return Err("locked".into());
        }
        let r = self.link_record(&self.links_seen()?, id)?.filter(|r| !r.ended && !past(r)).ok_or("it has ended")?;
        if r.by != self.link_device()? { Err("another device sends it now".into()) } else { Ok(r) }
    }

    /// Whether what this device knows of a link is what the index in force has.
    /// If not, another device changed it, and nothing is made from the old: it
    /// would be shown again, and what the other one sent would be taken away.
    /// False: it was put right, to be begun with again.
    fn link_newest(&self, seen: &Seen, id: &str, shown: &mut Shown) -> Result<bool, String> {
        let holds = self.link_order(&|_| {})?.remove(id);
        let is = |x: &Shown| {
            let made = || x.parts.as_ref().map(|p| hex::encode(digest(&p.bytes())));
            x.ordered == holds || holds.as_ref().is_some_and(|e| made().as_ref() == Some(&e.parts))
        };
        if is(shown) {
            // it may have been ordered here, and not written down before a lock
            shown.ordered = holds;
            return Ok(true);
        }
        // two devices wrote it at once: the one that was ordered stands
        if let Some(x) = self.link_kept::<Shown>(seen, &path(id, "shown"))?.into_iter().find(is) {
            self.keep_link(&path(id, "shown"), &x)?;
            return Ok(false);
        }
        Err(if holds.is_none() { "it has ended" } else { "another device changed this link, and that is not here yet" }.into())
    }

    /// Seals and stores some files as one pack, step by step: read and sealed
    /// first, and the client held only while it is sent.
    fn link_pack(&self, job: &Job<'_>, group: &[&Want], shown: &mut Shown, meanwhile: &mut dyn FnMut(&Record, &mut Shown) -> Result<(), String>) -> Result<Vec<One>, Stop> {
        // what is made is made now, and is in memory till the pack is sent
        let mut units: Vec<Unit> = Vec::new();
        let (mut small, mut unread) = (BTreeMap::new(), Vec::new());
        for (of, w) in group.iter().enumerate() {
            let made = match &w.from {
                From::Made(make) => make(self).map(|made| units.extend(made.into_iter().map(|(what, bytes)| Unit { of, what, size: bytes.len() as u64, made: Some(bytes) }))),
                From::Read(_, make) => make(self).map(|made| {
                    small.insert(of, made);
                    units.push(Unit { of, what: WHOLE.into(), size: w.size, made: None });
                }),
                From::Stored(_) => {
                    units.push(Unit { of, what: WHOLE.into(), size: w.size, made: None });
                    Ok(())
                }
            };
            unread.extend(made.err().map(|e| (of, e)));
        }
        if !unread.is_empty() {
            return Err(Stop::Unread(unread));
        }
        let sizes: Vec<u64> = units.iter().map(|u| u.size).collect();
        let mut plan = Layout::plan(0, &sizes).map_err(|e| e.to_string())?;
        let (mut at, mut pack) = (0, None);
        // one that is made again after a lock might differ: it begins anew
        let long = group.len() == 1 && units.len() == 1 && units[0].made.is_none() && sizes[0] > LONG;
        if long {
            let making = self.link_kept::<Making>(&self.links_seen()?, &path(job.id, "making"))?.pop().filter(|m| m.version == group[0].version);
            if let Some(m) = making {
                let there = self.with_shared(job.space.clone(), false, |content| Ok(pack_there(content, &job.key, m.pack)))?;
                if let Some((size, _)) = there.filter(|(n, _)| n.is_multiple_of(MIB) || *n == Layout(&m.layout).len()) {
                    (at, pack, plan) = (size, Some(m.pack), m.layout);
                }
            }
        }
        let len = Layout(&plan).len();
        let mut open: Option<(usize, FileReader<'_>)> = None;
        let mut step = 4 * MIB;
        let mut told = at;
        while pack.is_none() || at < len {
            meanwhile(&self.link_stands(job.s, job.id)?, shown)?;
            // what was asked for meanwhile does not wait for a long film
            if !job.beside && job.s.memory(|l: &mut Looking| std::mem::take(&mut l.again)) == Some(true) {
                let _ = self.links_send(job.s, Some(job.id));
            }
            let to = (at + step).min(len);
            let reads = std::cell::Cell::new(None);
            let mut read = |which: usize, from: u64, to: u64| -> std::io::Result<Vec<u8>> {
                reads.set(Some(units[which].of));
                let w = group[units[which].of];
                let stored = match (&units[which].made, &w.from) {
                    (Some(made), _) => return Ok(made[from as usize..to as usize].to_vec()),
                    (_, From::Read(read, _)) => {
                        let got = read(self, from, to).map_err(std::io::Error::other)?;
                        return if got.len() as u64 == to - from { Ok(got) } else { Err(std::io::Error::other("it is cut short")) };
                    }
                    (_, From::Stored(stored)) => stored,
                    (_, From::Made(_)) => return Err(std::io::Error::other("it is not made")),
                };
                if open.as_ref().is_none_or(|o| o.0 != which) {
                    let v = job.c.resolve(stored).map_err(|e| std::io::Error::other(e.to_string()))?;
                    if crate::files::version_said(v.id) != w.version {
                        return Err(std::io::Error::other("it changed meanwhile"));
                    }
                    open = Some((which, FileReader::new(job.c, v).map_err(|e| std::io::Error::other(e.to_string()))?));
                }
                let mut out = vec![0; (to - from) as usize];
                if let Some((_, f)) = &mut open {
                    f.seek(SeekFrom::Start(from))?;
                    f.read_exact(&mut out)?;
                }
                Ok(out)
            };
            let bytes = Layout(&plan).stretch(at, to, &mut read).map_err(|e| match reads.get() {
                Some(of) => Stop::Unread(vec![(of, e.to_string())]),
                None => Stop::All(e.to_string()),
            })?;
            let _one = self.linking_packs.lock().unwrap_or_else(|p| p.into_inner());
            // ended while it was sealed: its packs are gone already
            self.link_stands(job.s, job.id)?;
            let began = Instant::now();
            #[cfg(test)]
            std::thread::sleep(Duration::from_millis(SLOW.load(std::sync::atomic::Ordering::SeqCst)));
            let got = self.with_shared(job.space.clone(), true, |content| {
                let got = match pack {
                    None => put_pack(content, &job.key, &mut shown.next, &mut bytes.as_slice(), now())?,
                    Some(n) => {
                        more_pack(content, &job.key, n, at, &mut bytes.as_slice(), now())?;
                        n
                    }
                };
                content.commit().map(|_| got)
            })?;
            if pack.is_none() {
                plan.iter_mut().for_each(|p| p.pack = got);
                pack = Some(got);
                if long {
                    self.keep_link(&path(job.id, "making"), &Making { version: group[0].version.clone(), pack: got, layout: plan.clone() })?;
                }
            }
            at = to;
            // so long that whoever waits for the client waits briefly, and so
            // large that a long film asks the users service few times
            step = match began.elapsed().as_secs() {
                0..=1 => (step * 2).min(MOST),
                2..=5 => step,
                _ => (step / 2).max(LEAST),
            };
            job.s.memory(|l: &mut Looking| {
                let said = l.said.entry(job.id.to_string()).or_default();
                // the sealed bytes are a little more than the files'
                said.sent = (said.sent + (at - told)).min(said.of);
            });
            told = at;
        }
        let mut out: Vec<One> = Vec::new();
        for (i, w) in group.iter().enumerate() {
            let mut parts: BTreeMap<String, Sealed> = units.iter().zip(&plan).filter(|(u, _)| u.of == i).map(|(u, s)| (u.what.clone(), s.clone())).collect();
            if let Some(made) = small.remove(&i) {
                parts.extend(self.link_beside(job, made, shown)?);
            }
            let sealed = parts.remove(WHOLE).ok_or_else(|| Stop::Unread(vec![(i, "nothing of it was made".into())]))?;
            out.push(One { name: w.name.clone(), version: w.version.clone(), sealed, about: w.about.clone(), more: parts });
        }
        Ok(out)
    }

    /// The small parts of a long one, in a pack of their own.
    fn link_beside(&self, job: &Job<'_>, made: Made, shown: &mut Shown) -> Result<Vec<(String, Sealed)>, String> {
        if made.is_empty() {
            return Ok(Vec::new());
        }
        let sizes: Vec<u64> = made.iter().map(|(_, b)| b.len() as u64).collect();
        let mut plan = Layout::plan(0, &sizes).map_err(|e| e.to_string())?;
        let mut read = |which: usize, from: u64, to: u64| Ok(made[which].1[from as usize..to as usize].to_vec());
        let bytes = Layout(&plan).stretch(0, Layout(&plan).len(), &mut read).map_err(|e| e.to_string())?;
        let _one = self.linking_packs.lock().unwrap_or_else(|p| p.into_inner());
        self.link_stands(job.s, job.id)?;
        let pack = self.with_shared(job.space.clone(), true, |content| {
            let n = put_pack(content, &job.key, &mut shown.next, &mut bytes.as_slice(), now())?;
            content.commit().map(|_| n)
        })?;
        plan.iter_mut().for_each(|p| p.pack = pack);
        Ok(made.into_iter().map(|(what, _)| what).zip(plan).collect())
    }

    /// Seals the list of what is there, and has it shown.
    fn link_show(&self, job: &Job<'_>, shown: &mut Shown) -> Result<(), String> {
        // as it is chosen now, not when the work began
        let r = &self.link_stands(job.s, job.id)?;
        let mut keys = job.keys.borrow_mut();
        if keys.as_ref().is_none_or(|(p, _)| *p != r.password) {
            *keys = Some((r.password.clone(), job.link.keys(r.password.as_deref())));
        }
        let Some((_, keys)) = &*keys else { return Err("no keys".into()) };
        (shown.password, shown.lock) = (r.password.clone(), keys.lock().map(hex::encode));
        shown.adds = self.link_adds_now(job.s, &self.links_seen()?, job.id, r, shown.adds.as_ref())?;
        let item = |o: &One| Item {
            name: o.name.clone(),
            parts: o.more.iter().map(|(k, s)| (k.clone(), s.clone())).chain([(WHOLE.to_string(), o.sealed.clone())]).collect(),
            about: o.about.clone(),
        };
        let list = List { kind: r.app.clone(), title: shown.title.clone(), items: shown.items.iter().map(item).collect(), coming: shown.coming, adds: shown.adds.clone(), opens: r.opens };
        let sealed = list.seal(keys).map_err(|e| e.to_string())?;
        let packs: BTreeSet<u32> = shown.items.iter().flat_map(One::packs).collect();
        // what the index that holds may name, but its list, which is small
        let held: BTreeSet<u32> = shown.parts.iter().flat_map(|p| p.packs.keys().copied()).collect();
        let list_was = shown.parts.as_ref().map(|p| p.list);
        // a long one that is not whole yet, of this device or another
        let making: Vec<Making> = self.link_kept(&self.links_seen()?, &path(job.id, "making"))?;
        let stays = |content: &Content<'_>, keep: &mut BTreeSet<u32>| {
            keep.extend(making.iter().map(|m| m.pack));
            // one this device knows nothing of may be another's, just sent; an
            // old one was left by work that broke off
            keep.extend(packs_there(content, &job.key).into_iter().filter(|(n, at)| !held.contains(n) && at + ORPHAN > now()).map(|(n, _)| n));
        };
        let mut next = shown.next;
        let made = {
            let _one = self.linking_packs.lock().unwrap_or_else(|p| p.into_inner());
            self.link_stands(job.s, job.id)?;
            self.with_shared(job.space.clone(), true, |content| {
                let n = put_pack(content, &job.key, &mut next, &mut sealed.as_slice(), now())?;
                let mut keep: BTreeSet<u32> = packs.iter().chain(&held).copied().chain([n]).collect();
                stays(content, &mut keep);
                remove_packs(content, &job.key, &keep)?;
                content.commit()?;
                parts(content, &job.key, n, &packs, next, shown.parts.as_ref())
            })?
        };
        (shown.next, shown.parts) = (next, Some(made));
        self.keep_link(&path(job.id, "shown"), shown)?;
        self.link_ordered(job.s, job.id, r, shown)?;
        // the room of what is shown no more, given back
        if held.iter().any(|n| !packs.contains(n) && Some(*n) != list_was) {
            let mut keep: BTreeSet<u32> = shown.parts.iter().flat_map(|p| p.packs.keys().copied()).collect();
            let _one = self.linking_packs.lock().unwrap_or_else(|p| p.into_inner());
            self.with_shared(job.space.clone(), true, |content| {
                stays(content, &mut keep);
                if remove_packs(content, &job.key, &keep)? { content.commit().map(|_| ()) } else { Ok(()) }
            })?;
        }
        Ok(())
    }

    /// Has what was made of a link ordered, with its end.
    fn link_ordered(&self, s: &Sitting, id: &str, r: &Record, shown: &mut Shown) -> Result<(), String> {
        let made = shown.parts.as_ref().ok_or("nothing was made of it")?;
        let entry = Entry { lock: shown.lock.clone(), adds: shown.adds.is_some(), opens: r.opens, ..made.entry(r.until, None) };
        let known = shown.ordered.is_some();
        if r.opens > 0 && shown.ordered.as_ref().is_none_or(|e| e.opens == 0) {
            self.link_counts()?;
        }
        let after = self.link_order(&|links| {
            // ended on another device, which is not known here yet: it stays so
            let ended = known && !links.contains_key(id) || self.link_stands(s, id).is_err();
            // or it was changed there since this began
            let other = links.get(id).is_some_and(|e| Some(e) != shown.ordered.as_ref() && *e != entry);
            if !ended && !other {
                links.insert(id.to_string(), entry.clone());
            }
        })?;
        match after.get(id) {
            None => return Err("it has ended".into()),
            Some(e) if *e != entry => return Err("another device changed this link".into()),
            e => shown.ordered = e.cloned(),
        }
        self.keep_link(&path(id, "shown"), shown)
    }
}

#[cfg(all(test, unix))]
impl Device {
    /// A password written down, and nothing done about it: with no line.
    pub(crate) fn test_link_set(&self, id: &str, password: &str) {
        let r = self.link_record(&self.links_seen().unwrap(), id).unwrap().unwrap();
        self.keep_link(&path(id, "link"), &Record { password: Some(password.into()), ..r }).unwrap();
    }

    /// Nothing that was added is fetched while this is held.
    pub(crate) fn test_collect_none(&self) -> std::sync::MutexGuard<'_, ()> {
        self.collecting_links.lock().unwrap()
    }
}

#[cfg(any(test, feature = "testing"))]
impl Device {
    pub fn test_link_pack(&self, id: &str, pack: u32) -> Result<bool, String> {
        let space = self.link_space(false)?.ok_or("no space")?;
        self.with_shared(space, false, |content| Ok(pack_there(content, &unhex(id)?, pack).is_some()))
    }
}

/// One the app `app` looks after itself, and that has not ended.
fn kept(r: &Record, app: &str) -> bool {
    r.edition > 0 && r.app == app && !r.ended
}

/// Past its end by this device's clock: not worked on and not shown.
fn past(r: &Record) -> bool {
    r.until > 0 && r.until <= now()
}

/// Whether a link's sealed copy may go: the person ended it, or its end is past
/// by the users service's signed time `at`, and so is the end the index in
/// force gives it (another device may have moved it, which is not known here).
fn over(r: &Record, holds: Option<&Entry>, at: u64) -> bool {
    let gone = |until: u64| until > 0 && until <= at;
    r.ended || gone(r.until) && holds.is_none_or(|e| gone(e.until))
}

/// One link's work: whose packs, where they go, and what they are read from.
struct Job<'a> {
    s: &'a Sitting,
    id: &'a str,
    link: Link,
    key: [u8; 32],
    space: Namespace,
    c: &'a Client,
    /// Done between two steps of another's.
    beside: bool,
    /// The link's keys with the password they were last made with: slow to make.
    keys: RefCell<Option<(Option<String>, Keys)>>,
}

/// One request to the links site: over HTTPS, or to this machine in a test,
/// and without following anywhere.
fn ask(method: &str, at: &str, headers: &[(&str, String)], body: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let site = site();
    if site.is_empty() {
        return Err("there is no links site".into());
    }
    commonty_accounts::transport::safe_url(&site)?;
    let agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(120)))
        .http_status_as_error(false)
        .build()
        .new_agent();
    let url = format!("{site}{at}");
    let said = |e: ureq::Error| format!("the links site: {e}");
    let mut answer = match method {
        "PUT" => headers.iter().fold(agent.put(&url), |r, (k, v)| r.header(*k, v)).send(body),
        "DELETE" => headers.iter().fold(agent.delete(&url), |r, (k, v)| r.header(*k, v)).call(),
        _ => headers.iter().fold(agent.get(&url), |r, (k, v)| r.header(*k, v)).call(),
    }
    .map_err(said)?;
    let status = answer.status().as_u16();
    let bytes = answer.body_mut().with_config().limit(5 * MIB).read_to_vec().map_err(said)?;
    Ok((status, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_that_is_ahead_ends_no_link() {
        let r = |until, ended| Record { app: "files".into(), from: vec![], address: String::new(), made: 1, until, password: None, adds: false, opens: 0, edition: 0, opened: None, ended, gone: false, by: String::new() };
        let e = |until| Entry { until, lock: None, parts: String::new(), parts_len: 0, adds: false, opens: 0 };
        // the device thinks it is past, the signed time says not yet
        assert!(past(&r(1000, false)) && !over(&r(1000, false), Some(&e(1000)), 999));
        assert!(over(&r(1000, false), Some(&e(1000)), 1000));
        assert!(over(&r(1000, false), None, 1000), "it was never shown, or is out already");
        // moved on another device, or without an end now
        assert!(!over(&r(1000, false), Some(&e(5000)), 1000));
        assert!(!over(&r(1000, false), Some(&e(0)), 1000));
        assert!(!over(&r(0, false), Some(&e(0)), u64::MAX));
        // the person's own word needs no time
        assert!(over(&r(0, true), Some(&e(0)), 0));
    }
}
