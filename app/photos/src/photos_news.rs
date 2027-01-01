//! News of shared albums on this device (docs/design/photos-shared-albums.md, News; the
//! core is commonty_photos_store::news): what others added or wrote, gathered
//! and said through the app's own notices (app/device/src/notes.rs).
use crate::photos_talk::load;
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::{now, Device};
use commonty_app_device::feed::{shared_prefix, space_id};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_photos_store::album::Shared;
use commonty_photos_store::news::{mark, Item, News, What, APART};
use commonty_shared_notify::Note;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const APP: &str = "photos";

/// Whether a thread of this sitting waits to say what is due, and when the
/// readers' phones were last told of a comment from here, by album
#[derive(Default)]
struct Waiting(bool, BTreeMap<String, i64>);
impl OfSitting for Waiting {
    const APP: &'static str = APP;
}

/// An album's news, and what it is called here: a record each, as a large
/// album's is large
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    name: String,
    #[serde(default)]
    news: News,
}
// the albums of which something waits
const WAIT: &str = "shared/news";
fn record(album: &str) -> String { format!("shared/news/{album}") }

// one album's read, changed and, if that changed anything, written back
fn change<R>(d: &Device, album: &str, f: impl FnOnce(&mut Kept) -> R) -> Result<R, String> {
    let was: Kept = load(d, &record(album))?;
    let mut k = was.clone();
    let r = f(&mut k);
    if k == was { return Ok(r); }
    crate::photos_talk::change(d, &record(album), |x: &mut Kept| *x = k.clone())?;
    let waits = k.news.due(0).is_some();
    if load::<BTreeSet<String>>(d, WAIT)?.contains(album) != waits {
        crate::photos_talk::change(d, WAIT, |w: &mut BTreeSet<String>| if waits { w.insert(album.to_string()); } else { w.remove(album); })?;
    }
    Ok(r)
}
// one change of them at a time
fn turn() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}
fn space(ns: &Namespace) -> String { hex::encode(space_id(&shared_prefix(ns))) }
fn on(d: &Device, ns: &Namespace) -> bool { d.settings().says_of(APP, &space(ns)) }

/// Whether the locked phones of an album's readers are to be told of a comment
/// now: once an hour at most
pub(crate) fn tell(d: &Device, album: &str) -> bool {
    let now = now() as i64;
    d.this_sitting().and_then(|s| s.memory(|w: &mut Waiting| {
        let due = w.1.get(album).is_none_or(|t| (now - t).abs() >= APART);
        if due { w.1.insert(album.to_string(), now); }
        due
    })).unwrap_or(false)
}

/// What an album has now, as it was just read (photos_albums.rs,
/// `shared_sync`)
pub(crate) fn heard(d: &Device, ns: &Namespace, name: &str, me: &Key, entries: &[Shared], name_of: &dyn Fn(&Key) -> String) {
    let album = crate::photos_talk::named(ns);
    let mut there: BTreeMap<String, Item> = entries.iter().filter(|e| e.by != *me)
        .map(|e| (mark(What::Photo, &hex::encode(e.id)), Item { by: name_of(&e.by), what: What::Photo, text: String::new() })).collect();
    match crate::photos_talk::of_others(d, &album) {
        Ok(lines) => there.extend(lines.into_iter().map(|l| (mark(What::Comment, &l.id), Item { by: l.by, what: What::Comment, text: l.text }))),
        Err(e) => return eprintln!("photos: an album's news not gathered: {e}"),
    }
    let _one = turn();
    let r = change(d, &album, |k| {
        k.name = name.to_string();
        k.news.heard(now() as i64, there);
        k.news.due(now() as i64).is_some()
    });
    match r {
        Ok(true) => wait(d),
        Ok(false) => {}
        Err(e) => eprintln!("photos: an album's news not kept: {e}"),
    }
}

/// The albums with news that is due at `now`, said; when the next is
pub(crate) fn round(d: &Device, now: i64) -> Option<i64> {
    let _one = turn();
    let waits: BTreeSet<String> = load(d, WAIT).map_err(|e| eprintln!("photos: the news that waits not read: {e}")).ok()?;
    let (mut said, mut next) = (Vec::new(), None::<i64>);
    for album in waits {
        match change(d, &album, |k| (k.news.say(now, &k.name), k.news.due(now))) {
            Ok((words, due)) => {
                if let Some((title, text)) = words { said.push((album, title, text)); }
                next = next.into_iter().chain(due).min();
            }
            Err(e) => eprintln!("photos: an album's news not said: {e}"),
        }
    }
    // (one turned off is done with too: turned on again, it begins anew)
    let notes: Vec<Note> = said.into_iter()
        .filter(|(album, ..)| crate::photos_albums::parse(album).is_ok_and(|ns| on(d, &ns)))
        .map(|(album, title, text)| Note { app: APP, kind: "album", id: album.clone(), title, text, place: json!({ "album": album }) }).collect();
    if !notes.is_empty() { d.say(notes); }
    next
}

/// Says what waits when it is due, on one thread of the sitting; what a lock
/// leaves is said after the next unlock
pub(crate) fn wait(d: &Device) {
    let begun = |s: &Sitting| s.memory(|w: &mut Waiting| !std::mem::replace(&mut w.0, true)).unwrap_or(false);
    if !d.this_sitting().is_some_and(|s| begun(&s)) { return; }
    d.behind(APP, move |s| {
        while s.now() {
            let Some(next) = round(s.device(), now() as i64) else {
                s.memory(|w: &mut Waiting| w.0 = false);
                // one that came in between found this thread still there
                if round(s.device(), now() as i64).is_none() || !begun(s) { return; }
                continue;
            };
            let end = next;
            while s.now() && (now() as i64) < end { std::thread::sleep(Duration::from_secs(2)); }
        }
    });
}

/// Nothing is said by itself on this device: a test asks for each round
#[cfg(all(test, unix))]
pub(crate) fn hold(d: &Device) { d.this_sitting().unwrap().memory(|w: &mut Waiting| w.0 = true).unwrap(); }

/// The window's requests: an album was looked at, and its switch
pub(crate) fn asked(d: &Device, action: &Value) -> Result<Value, String> {
    let ns = crate::photos_albums::parse(action["album"].as_str().unwrap_or_default())?;
    let album = crate::photos_talk::named(&ns);
    match action["do"].as_str().unwrap_or_default() {
        "sharedLooked" => {
            {
                let _one = turn();
                change(d, &album, |k| k.news.looked())?;
            }
            d.unsay(APP, &[album]);
            // and on the person's other devices (photos_looked.rs)
            crate::photos_looked::looked(d, &ns, &action["marks"])?;
            Ok(Value::Null)
        }
        "sharedFresh" => crate::photos_looked::new(d, &ns),
        "sharedNews" => Ok(json!({ "on": on(d, &ns) })),
        "sharedNewsSet" => {
            let yes = action["on"].as_bool().ok_or("on or off")?;
            d.set_setting("notes", &json!({ format!("{APP}:{}", &space(&ns)[..32]): yes }))?;
            Ok(json!({ "on": on(d, &ns) }))
        }
        _ => Err("not a Photos request".into()),
    }
}
