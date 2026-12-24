//! What is typed while edits wait for an object of this device's own
//! (`Pages::read_own_first`): kept in core's saves in the order it was made,
//! put into the pages when the wait is over, after a lock or a crash too. The
//! wait has an end: an object that cannot be had is given up and the person told
use crate::pages_boxes::Boxes;
use crate::pages::Objects;
use crate::Open;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const APP: &str = "pages";
// The wait ends once this many syncs that reached the boxes could not read
// the object, over at least this long: a box that is away is back by then
const TRIES: u32 = 10;
const LONG: u64 = 24 * 3600;
// the most that is kept of it, as JSON
const MOST: usize = 8 << 20;

#[derive(Serialize, Deserialize)]
struct Item { n: u64, page: String, edit: Value }

#[derive(Serialize, Deserialize, Default)]
pub struct Typed {
    items: Vec<Item>,
    // the first sync that could not read it (s), and how many could not
    since: Option<u64>,
    tries: u32,
    // the first number of what the window still has and sends itself
    #[serde(skip)]
    live: u64,
    // the file still has what is in the pages
    #[serde(skip)]
    stale: bool,
}

fn name(b: &Boxes) -> String {
    format!(".commonty/pages-typed/{}", b.device().iter().map(|x| format!("{x:02x}")).collect::<String>())
}

/// None: there is some, and it cannot be read now. Nothing is written then
pub fn load(b: &Boxes, done: u64) -> Option<Typed> {
    let mut t: Typed = match b.saves.read(b.client, APP, &name(b)) {
        Ok(None) => Typed::default(),
        Ok(Some(t)) => serde_json::from_slice(&t.bytes).map_err(|e| eprintln!("pages: what was typed while edits waited: {e}")).ok()?,
        Err(e) => { eprintln!("pages: what was typed while edits waited: {e}"); return None }
    };
    t.stale = t.items.iter().any(|i| i.n <= done);
    t.items.retain(|i| i.n > done);
    t.live = t.items.last().map_or(done, |i| i.n) + 1;
    Some(t)
}

impl Typed {
    fn any(&self) -> bool { self.stale || self.since.is_some() || !self.items.is_empty() }

    fn write(&self, b: &Boxes) -> Result<(), String> {
        let (path, on) = (name(b), b.saves.stamp(b.client, APP, &name(b))?);
        if !self.items.is_empty() || self.since.is_some() {
            let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
            return b.saves.save(APP, &path, &bytes, on).map(|_| ()).map_err(|e| e.to_string());
        }
        on.map_or(Ok(()), |on| b.saves.remove(APP, &path, on).map_err(|e| e.to_string()))
    }

}

/// All the window has not got into the pages, in its order, in place of what
/// it said before. Whether that is on the disk now
pub fn hold(o: &mut Open, b: &Boxes, edits: &Value) -> Result<Value, String> {
    let (true, Some(t)) = (o.pages.behind(), &mut o.typed) else { return Ok(json!({ "kept": false })) };
    let edits = edits.as_array().ok_or("no edits")?;
    let new: Vec<Item> = edits.iter().zip(t.live..).map(|(e, n)| Item { n, page: e["page"].as_str().unwrap_or_default().into(), edit: e["edit"].clone() }).collect();
    let was = t.items.iter().position(|i| i.n >= t.live).unwrap_or(t.items.len());
    // the window asks again every few seconds
    let same = t.items[was..].iter().map(|i| (&i.page, &i.edit)).eq(new.iter().map(|i| (&i.page, &i.edit)));
    if !same {
        let old = t.items.split_off(was);
        t.items.extend(new);
        let fits = serde_json::to_vec(&t.items).map_or(usize::MAX, |b| b.len()) <= MOST;
        if let Err(e) = if fits { t.write(b) } else { Err("too much to keep".into()) } {
            t.items.truncate(was);
            t.items.extend(old);
            return Err(e);
        }
    }
    Ok(json!({ "kept": true }))
}

/// Once edits are taken again: what was kept goes in before anything newer.
/// Each goes in once: the documents and how far they have it are one file.
/// Whether there was a wait
pub fn put_in(o: &mut Open, b: &mut Boxes) -> Result<bool, String> {
    let Some(t) = o.typed.as_mut().filter(|t| t.any()) else { return Ok(false) };
    if o.pages.behind() { return Ok(false); }
    let (mut lost, done) = (vec![], o.pages.typed_to);
    for i in t.items.iter().filter(|i| i.n < t.live && i.n > done) {
        let r = o.pages.handle(&json!({ "do": "edit", "page": i.page, "each": true, "edits": [i.edit] }));
        if r.map_or(true, |r| r["why"].is_string()) {
            lost.extend(i.edit["text"].as_str().or(i.edit["title"].as_str()).filter(|t| !t.is_empty()).map(str::to_string));
        }
    }
    if !lost.is_empty() { o.pages.say(&format!("This was typed on this device in a page that is no longer there: {}", lost.join("\n"))); }
    let to = t.live - 1;
    taken(o, b, to).map(|_| true)
}

/// The window's own edits went in, `n` of them
pub fn window_took(o: &mut Open, b: &mut Boxes, n: u64) -> Result<(), String> {
    let Some(t) = o.typed.as_mut().filter(|t| t.any()) else { return Ok(()) };
    t.live += n;
    let to = t.live - 1;
    taken(o, b, to)
}

fn taken(o: &mut Open, b: &mut Boxes, to: u64) -> Result<(), String> {
    o.pages.typed_to = o.pages.typed_to.max(to);
    o.pages.save(b, true)?;
    let Some(t) = &mut o.typed else { return Ok(()) };
    (t.since, t.tries) = (None, 0);
    t.items.retain(|i| i.n > to);
    t.stale = true;
    t.write(b)?;
    t.stale = false;
    o.pages.after_edit(b)
}

/// One more sync could not read it: since when, how many, and whether that is
/// enough. A clock set back begins anew
pub fn waited(since: Option<u64>, tries: u32, now: u64) -> (Option<u64>, u32, bool) {
    let (since, tries) = (since.map_or(now, |s| s.min(now)), tries.saturating_add(1));
    (Some(since), tries, tries >= TRIES && now - since >= LONG)
}

/// After a sync that reached the boxes. Whether the wait ended with it
pub fn after_sync(o: &mut Open, b: &mut Boxes, now: u64) -> Result<bool, String> {
    if o.pages.behind() && !o.pages.caught_up(b) {
        let Some(t) = &mut o.typed else { return Ok(false) };
        let over;
        (t.since, t.tries, over) = waited(t.since, t.tries, now);
        t.write(b)?;
        if !over || !o.pages.give_up(b) { return Ok(false); }
        o.pages.say("Something this device wrote in Pages could not be read from your boxes for a day, and Pages goes on without it. If a few words are missing in a page, that is why. You can change your pages again.");
    }
    put_in(o, b)
}
