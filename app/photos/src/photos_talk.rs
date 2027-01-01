//! Likes and comments in a shared album, on this device (photos-shared-albums.md, Likes and
//! comments; the core is commonty_photos_store::talk). What the album has is
//! kept sealed beside the library and shown from there. What the person does
//! is written down here first and is shown at once; it goes into the album
//! behind the window, and after the next unlock or sync when no box answers.
use crate::prelude::*;
use commonty_accounts::Users;
use commonty_accounts_core::access::{allows, Rung, Service, Where};
use commonty_accounts_core::log::Key;
use commonty_accounts_keys::content::Content;
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::orgs::Checker;
use commonty_app_device::device::{now, Device};
use commonty_photos_store::talk::{self, Act, Kept, Place};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;

// what is done here and not in its album yet, by album
const WAITS: &str = "shared/talk-waits";
// so many tries while other devices write in the same album
const TRIES: usize = 4;

/// An album's comments as this device has them, and what the person may do
#[derive(Clone, Default, Serialize, Deserialize)]
struct Known {
    #[serde(default)]
    kept: Kept,
    // each account that says something, as it is called here
    #[serde(default)]
    names: BTreeMap<String, String>,
    #[serde(default)]
    say: bool,
    #[serde(default)]
    manage: bool,
    // how many comments the album did not take, until the person was told
    #[serde(default)]
    unsaid: usize,
}

struct In<'c, 'a>(&'c mut Content<'a>);
impl Place for In<'_, '_> {
    fn files(&self) -> Vec<(String, u64)> { self.0.entries().into_iter().map(|e| (e.name, e.size)).collect() }
    fn version(&self, name: &str) -> Option<String> { self.0.version(name) }
    fn signed(&self, name: &str) -> Option<(Key, u64)> { self.0.signed(name).ok().flatten() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.get(name) }
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.put(name, bytes, now()) }
}

pub(crate) fn named(ns: &Namespace) -> String { format!("{}{}", ns.record, ns.thing) }
fn record(album: &str) -> String { format!("shared/talk/{album}") }
fn whose(ns: &Namespace) -> Result<Where, String> { Ok(Where::Thing(Service::Photos, commonty_accounts::users::hex32(&ns.thing)?)) }

// whether `who` might manage the album when its access record had `len` changes
fn managed(users: &Users, ns: &Namespace, who: &Key, len: u64) -> Result<bool, String> {
    let (id, at) = (commonty_accounts::users::hex32(&ns.record)?, whose(ns)?);
    let changes = users.access_held().into_iter().find(|(k, _)| *k == id).ok_or("the access record was not read")?.1;
    let names = users.records();
    let mut check = Checker::new(&users.owner(), Some(users.admins()), &id).attested_by(Some(users.pinned_names_key()?));
    for c in changes.iter().take(usize::try_from(len).unwrap_or(usize::MAX)) { check.feed(&names, c, now()).map_err(|e| e.message())?; }
    Ok(check.len() == len && check.access().is_some_and(|a| allows(a, who, &at, Rung::Manage)))
}

pub(crate) fn load<T: Default + for<'a> Deserialize<'a>>(d: &Device, name: &str) -> Result<T, String> {
    match crate::photos::library_of(d)?.read().local(name)? {
        Some(b) => serde_json::from_slice(&b).map_err(|e| format!("{name} does not read: {e}")),
        None => Ok(T::default()),
    }
}
// one record read, changed and written back, no other change of it between
pub(crate) fn change<T: Default + Serialize + for<'a> Deserialize<'a>, R>(d: &Device, name: &str, f: impl FnOnce(&mut T) -> R) -> Result<R, String> {
    let p = crate::photos::library_of(d)?;
    let lib = p.read();
    let _turn = lib.local_turn();
    let mut v: T = match lib.local(name)? {
        Some(b) => serde_json::from_slice(&b).map_err(|e| format!("{name} does not read: {e}"))?,
        None => T::default(),
    };
    let r = f(&mut v);
    lib.put_local(name, &serde_json::to_vec(&v).map_err(|e| e.to_string())?)?;
    Ok(r)
}

// a comment's time: in milliseconds, so that two written in one second keep
// their order
pub(crate) fn millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| i64::try_from(t.as_millis()).unwrap_or(i64::MAX))
}

type Waits = BTreeMap<String, Vec<Act>>;

/// What the album says now, read while it is open (photos_albums.rs,
/// `shared_sync`): kept if it is news here. `say`, `manage`: what the person
/// may do in it; `name_of`: what an account is called.
pub(crate) fn hear(d: &Device, ns: &Namespace, c: &mut Content<'_>, users: &Users, (say, manage): (bool, bool), name_of: &dyn Fn(&Key) -> String) {
    let album = named(ns);
    let known: Known = match load(d, &record(&album)) { Ok(k) => k, Err(e) => { eprintln!("photos: {e}"); Known::default() } };
    let mut kept = known.kept.clone();
    talk::read(&In(c), &mut kept, &mut |k, len| managed(users, ns, k, len).unwrap_or_else(|e| { eprintln!("photos: {e}"); false }));
    let names: BTreeMap<String, String> = kept.said.keys().filter_map(|k| Some((k.clone(), name_of(&commonty_accounts::users::hex32(k).ok()?)))).collect();
    if kept == known.kept && names == known.names && (say, manage) == (known.say, known.manage) { return; }
    // (what the person was not told yet may have changed meanwhile)
    let r = change(d, &record(&album), |k: &mut Known| { k.kept = kept; k.names = names; k.say = say; k.manage = manage; });
    if let Err(e) = r { eprintln!("photos: an album's comments not kept: {e}"); }
}

/// What photos_talk.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait PhotosTalkExt {
    fn photos_talk(&self, action: &Value) -> Result<Value, String>;
    fn photos_talk_send(&self);
}

impl PhotosTalkExt for Device {
    /// The window's requests about likes and comments
    fn photos_talk(&self, action: &Value) -> Result<Value, String> {
        let album = named(&crate::photos_albums::parse(action["album"].as_str().unwrap_or_default())?);
        let on = action["on"].as_str().unwrap_or_default();
        if !talk::target(on) { return Err("say which photo".into()); }
        match action["do"].as_str().unwrap_or_default() {
            "sharedTalk" => view(self, &album, on),
            "sharedTalkCounts" => counts(self, &album),
            "sharedTalkDo" => {
                does(self, &album, on, action)?;
                let out = view(self, &album, on);
                self.behind("photos", |s| s.device().photos_talk_send());
                out
            }
            _ => Err("not a Photos request".into()),
        }
    }

    /// Puts what waits into its albums, and back what somebody took away of
    /// the person's own words. Quiet when there is nothing.
    fn photos_talk_send(&self) {
        // one at a time: what was sent leaves the list from its front
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if self.photos_unlocked().is_err() || !crate::photos::used_here(self) { return; }
        let waits: Waits = match load(self, WAITS) { Ok(w) => w, Err(e) => return eprintln!("photos: {e}") };
        for (album, acts) in waits {
            if acts.is_empty() || self.photos_unlocked().is_err() { continue; }
            if let Err(e) = send(self, &album, &acts) { eprintln!("photos: comments wait for the next sync: {e}"); }
        }
    }
}

/// Puts the person's own file of an album back, if somebody took it away or
/// wrote over it (after `hear` said so)
pub(crate) fn mend(d: &Device, album: &str) {
    let lacks = || Ok::<_, String>({ let k: Known = load(d, &record(album))?; k.say && k.kept.lacks(&d.account_key()?) });
    if lacks().unwrap_or(false) {
        let album = album.to_string();
        d.behind("photos", move |s| if let Err(e) = send(s.device(), &album, &[]) { eprintln!("photos: {e}"); });
    }
}

fn send(d: &Device, album: &str, acts: &[Act]) -> Result<(), String> {
    let ns = crate::photos_albums::parse(album)?;
    let (access, me, _) = d.shared_access(&ns)?;
    let users = d.users()?;
    // by the checked record, never by an error alone: this one is for good
    if !allows(&access, &me, &whose(&ns)?, Rung::Write) {
        let lost = acts.iter().filter(|a| matches!(a, Act::Say { .. } | Act::Change { .. })).count();
        change(d, &record(album), |k: &mut Known| { k.say = false; k.manage = false; k.unsaid += lost; })?;
        return sent(d, album, acts.len());
    }
    // the readers' locked phones are told that somebody commented, not what,
    // and no more than once an hour from here (photos_news.rs)
    let mut tells = acts.iter().any(|a| matches!(a, Act::Say { .. })) && crate::photos_news::tell(d, album);
    let mut last = Ok(());
    for _ in 0..TRIES {
        last = d.with_shared_client(ns.clone(), true, |c, _, device| {
            let known: Known = load(d, &record(album))?;
            let mut kept = known.kept;
            let mut judge = |k: &Key, len| managed(&users, &ns, k, len).unwrap_or(false);
            talk::read(&In(c), &mut kept, &mut judge);
            if talk::send(&mut In(c), &kept, &me, acts)? {
                // (stored before the change, which is what wakes them)
                if let (true, Some(seed)) = (std::mem::take(&mut tells), d.feed.reader(&commonty_app_device::feed::shared_prefix(&ns))) {
                    crate::photos_albums::note_readers(c, &ns, &seed, device.as_ref(), &commonty_feed::notify::Note::photos_commented());
                }
                c.commit()?;
            }
            talk::read(&In(c), &mut kept, &mut judge);
            change(d, &record(album), |k: &mut Known| {
                k.names.entry(hex::encode(me)).or_insert_with(|| "You".into());
                k.kept = kept;
            })
        });
        if last.is_ok() { break; }
    }
    last?;
    sent(d, album, acts.len())
}

// the first `n` of an album's are in it, and wait no more
fn sent(d: &Device, album: &str, n: usize) -> Result<(), String> {
    if n == 0 { return Ok(()); }
    change(d, WAITS, |w: &mut Waits| {
        if let Some(l) = w.get_mut(album) {
            l.drain(..n.min(l.len()));
            if l.is_empty() { w.remove(album); }
        }
    })
}

// what the person did, checked and written down
fn does(d: &Device, album: &str, on: &str, action: &Value) -> Result<(), String> {
    let known: Known = load(d, &record(album))?;
    if !known.say { return Err("you may only look at this album".into()); }
    let me = d.account_key()?;
    let id = action["id"].as_str().unwrap_or_default().to_string();
    let text = || -> Result<String, String> {
        let t = action["text"].as_str().unwrap_or_default();
        if t.trim().chars().count() > talk::MOST_TEXT { return Err(format!("a comment has at most {} characters", talk::MOST_TEXT)); }
        let t = talk::words(t);
        if t.is_empty() { Err("write something first".into()) } else { Ok(t) }
    };
    change(d, WAITS, |w: &mut Waits| {
        let waits = w.entry(album.to_string()).or_default();
        let t = talk::talk(&known.kept, &me, waits, i64::MAX);
        let who = hex::encode(me);
        // after what it changes, by a clock that is behind too
        let now = millis();
        let mine = || t.lines.iter().find(|l| l.by == who && l.id == id).ok_or("this comment is not yours, or is gone");
        let act = match action["act"].as_str().unwrap_or_default() {
            "like" => {
                let was = known.kept.said.get(&who).and_then(|k| k.1.likes.get(on)).map_or(0, |l| l.at);
                let waiting = waits.iter().filter_map(|a| match a { Act::Like { on: o, at, .. } if o == on => Some(*at), _ => None }).max().unwrap_or(0);
                Act::Like { on: on.into(), yes: action["yes"] == true, at: now.max(was.saturating_add(1)).max(waiting.saturating_add(1)) }
            }
            "say" => {
                let mut id = [0u8; 16];
                getrandom::getrandom(&mut id).map_err(|e| e.to_string())?;
                // after what its writer sees there, by a clock that is behind too
                let last = t.lines.iter().filter(|l| l.on == on && l.at <= now).map(|l| l.at).max().unwrap_or(0);
                Act::Say { id: hex::encode(id), on: on.into(), text: text()?, at: now.max(last + 1) }
            }
            "change" => { let was = mine()?.last; Act::Change { id: id.clone(), text: text()?, at: now.max(was.saturating_add(1)) } }
            "back" => { mine()?; Act::Back { id: id.clone() } }
            "out" => {
                if !known.manage { return Err("only who manages the album can remove it".to_string()); }
                let by = action["by"].as_str().unwrap_or_default().to_string();
                if !t.lines.iter().any(|l| l.by == by && l.id == id) { return Err("this comment is gone".into()); }
                Act::Out { by, id: id.clone(), at: now }
            }
            _ => return Err("not a Photos request".into()),
        };
        waits.push(act);
        Ok(())
    })?
}

/// A comment of somebody else's: who wrote it, as they are called here
pub(crate) struct Theirs { pub id: String, pub on: String, pub by: String, pub text: String }

/// The comments of everybody else in an album
pub(crate) fn of_others(d: &Device, album: &str) -> Result<Vec<Theirs>, String> {
    let known: Known = load(d, &record(album))?;
    let me = d.account_key()?;
    let who = hex::encode(me);
    let called = |k: &String| known.names.get(k).cloned().unwrap_or_else(|| k[..8].to_string());
    Ok(talk::talk(&known.kept, &me, &[], i64::MAX).lines.into_iter().filter(|l| l.by != who).map(|l| Theirs { id: format!("{}/{}", l.by, l.id), by: called(&l.by), on: l.on, text: l.text }).collect())
}

fn about(act: &Act, line: &talk::Line) -> bool {
    match act { Act::Say { id, .. } | Act::Change { id, .. } => *id == line.id, _ => false }
}

// one photo's likes and comments, or the album's own ("")
fn view(d: &Device, album: &str, on: &str) -> Result<Value, String> {
    let known: Known = load(d, &record(album))?;
    let waits = load::<Waits>(d, WAITS)?.remove(album).unwrap_or_default();
    let me = d.account_key()?;
    let who = hex::encode(me);
    let t = talk::talk(&known.kept, &me, &waits, millis());
    let called = |k: &String| if *k == who { "You".to_string() } else { known.names.get(k).cloned().unwrap_or_else(|| k[..8].to_string()) };
    let likes = t.likes.get(on);
    let mut names: Vec<(i64, String)> = likes.into_iter().flatten().map(|(k, at)| (*at, called(k))).collect();
    names.sort();
    let lines: Vec<Value> = t.lines.iter().filter(|l| l.on == on).map(|l| {
        let mine = l.by == who;
        json!({ "id": l.id, "by": l.by, "name": called(&l.by), "text": l.text, "at": l.at / 1000, "edited": l.edited, "mine": mine,
            "remove": known.say && (mine || known.manage), "waiting": mine && waits.iter().any(|a| about(a, l)) })
    }).collect();
    let unsaid = known.unsaid;
    if unsaid > 0 { change(d, &record(album), |k: &mut Known| k.unsaid = 0)?; }
    Ok(json!({ "likes": names.into_iter().map(|(_, n)| n).collect::<Vec<_>>(), "liked": likes.is_some_and(|l| l.contains_key(&who)),
        "lines": lines, "say": known.say, "unsaid": unsaid }))
}

// how many like and comment on each photo that has any: [likes, comments]
fn counts(d: &Device, album: &str) -> Result<Value, String> {
    let known: Known = load(d, &record(album))?;
    let waits = load::<Waits>(d, WAITS)?.remove(album).unwrap_or_default();
    let t = talk::talk(&known.kept, &d.account_key()?, &waits, millis());
    let mut all: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (on, l) in &t.likes { all.entry(on).or_default().0 = l.len(); }
    for l in &t.lines { all.entry(&l.on).or_default().1 += 1; }
    Ok(json!(all))
}

/// An album in which `members` each like 250 photos and, together, wrote
/// `comments`: for the speed test alone
#[cfg(all(test, unix))]
pub(crate) fn fill(d: &Device, album: &str, photos: &[String], members: usize, comments: usize) {
    change(d, &record(album), |k: &mut Known| {
        k.say = true;
        for m in 0..members {
            let who = format!("{:064x}", m + 1);
            k.names.insert(who.clone(), format!("Member {m}"));
            let likes: serde_json::Map<String, Value> = (0..250).map(|i| (photos[(i * 20 + m) % photos.len()].clone(), json!({ "at": i }))).collect();
            let notes: serde_json::Map<String, Value> = (0..comments).filter(|i| i % members == m)
                .map(|i| (format!("{i:032x}"), json!({ "on": photos[i * 7 % photos.len()], "text": "What a day that was, we should go there again", "at": i }))).collect();
            k.kept.said.insert(who, ("1".into(), serde_json::from_value(json!({ "likes": likes, "notes": notes })).unwrap()));
        }
    }).unwrap();
}
