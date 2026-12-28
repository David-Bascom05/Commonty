//! Movies on the person's TVs (docs/design/tv.md, Writing it): after a sync,
//! behind it, each TV gets the films it was given. Nothing a person does waits
//! for this: the library is held a title at a time, and never while a box is
//! asked.
use crate::movies::{fetch_art, opened, refresh, mem, send_unsent, MoviesExt, ME};
use commonty_app_device::device::Device;
use commonty_app_device::tvs::Record;
use commonty_movies_store::tv::{Given, Making, Shelf, Stopped};
use commonty_movies_store::Blobs;
use commonty_storage::client::Client;
use commonty_storage::shelf::ShelfKey;
use commonty_storage_net::tv_give::Brought;
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

/// What was read of storage for the title at hand, and what it lacked: asked
/// of storage once the library is let go
#[derive(Default)]
struct Read(Mutex<Got>);
#[derive(Default)]
struct Got {
    files: HashMap<String, Option<Vec<u8>>>,
    lacks: BTreeSet<String>,
}

impl Blobs for Read {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        let mut r = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = r.files.get(name) {
            return b.clone().ok_or_else(|| "not read".into());
        }
        r.lacks.insert(name.to_string());
        Err("not read yet".into())
    }
    fn put(&self, _: &str, _: &[u8]) -> Result<(), String> { Err("only read".into()) }
    fn delete(&self, _: &str) -> Result<(), String> { Err("only read".into()) }
    fn list(&self, _: &str) -> Result<Vec<(String, String)>, String> { Err("only read".into()) }
    fn age(&self) -> Option<i64> { None }
}

// what a TV's shelf is made of, as it is now: where it is the same as at the
// last whole round, there is nothing to do
fn made_of(c: &Client, record: &Record) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    let mut part = |b: &[u8]| {
        h.update(&(b.len() as u64).to_be_bytes());
        h.update(b);
    };
    part(&record.tv.key);
    part(record.given.get("movies").map(|g| g.to_string()).unwrap_or_default().as_bytes());
    part(&record.lock.as_ref().map(|l| l.salt).unwrap_or_default());
    c.cat.boxes.iter().for_each(|b| part(&b.place.to_be_bytes()));
    for l in c.list_under("movies/") {
        part(l.name.as_bytes());
        part(format!("{}.{}", l.version.device, l.version.seq).as_bytes());
    }
    *h.finalize().as_bytes()
}

/// Every TV that was given films gets them as they are now
pub(crate) fn give(device: &Device) {
    let Some(giving) = mem(device, |m| m.giving.clone()) else { return };
    let Ok(_one) = giving.try_lock() else { return };
    let tvs = match device.tvs() {
        Ok(tvs) => tvs,
        Err(_) => return,
    };
    for record in tvs {
        if let Err(e) = take_places(device, &record) {
            eprintln!("movies: where films were stopped on a TV not taken in: {e}");
        }
        if let Err(e) = give_one(device, &record) {
            // the next sync brings it again
            eprintln!("movies: a TV's films not brought: {e}");
        }
    }
}

// where films were stopped on this TV, into the person's own places
fn take_places(device: &Device, record: &Record) -> Result<(), String> {
    let Some(given) = record.given.get("movies") else { return Ok(()) };
    let given: Given = serde_json::from_value(given.clone()).map_err(|e| e.to_string())?;
    let said: Vec<Stopped> = device.tv_notes(record, "movies")?.into_iter().filter_map(|n| serde_json::from_value(n).ok()).collect();
    if said.is_empty() {
        return Ok(());
    }
    let o = opened(device, ME)?;
    let mut any = false;
    for s in &said {
        any |= o.lib.write().unwrap_or_else(|e| e.into_inner()).stopped_on_tv(&given, &record.name, s, commonty_app_device::device::now() as i64)?;
    }
    if any {
        device.with_movies(ME, false, |_, mine| send_unsent(&o, mine))?;
    }
    Ok(())
}

fn give_one(device: &Device, record: &Record) -> Result<(), String> {
    let Some(given) = record.given.get("movies") else { return Ok(()) };
    let given: Given = serde_json::from_value(given.clone()).map_err(|e| e.to_string())?;
    let now = device.with_client(|c| Ok(made_of(c, record)))?;
    if mem(device, |m| m.tvs.get(&record.tv.key) == Some(&now)).ok_or("locked")? {
        return Ok(());
    }
    let mut whole = true;
    let brought = device.give_tv(record, |giving| {
        let o = opened(device, ME)?;
        device.with_movies(ME, false, |b, mine| {
            refresh(&o, b, mine)?;
            fetch_art(&o, b);
            Ok(())
        })?;
        let titles: Vec<String> = {
            let lib = o.lib.read().unwrap_or_else(|e| e.into_inner());
            // a title this device could not read would be taken back
            if lib.unread() > 0 {
                return Err("some titles were not read".into());
            }
            lib.library().titles().map(|t| t.id.clone()).filter(|t| given.has(t)).collect()
        };
        let key = giving.key();
        let mut all = Shelf::default();
        for title in titles {
            let (shelf, items) = one_title(device, &o, &key, &title, &mut whole)?;
            for item in items {
                giving.put(item)?;
            }
            all.list.titles.extend(shelf.list.titles);
            all.items.extend(shelf.items);
            all.objects.extend(shelf.objects);
            whole &= shelf.waiting.is_empty();
        }
        let list = serde_json::to_value(&all.list).map_err(|e| e.to_string())?;
        Ok(([("movies".to_string(), list)].into(), all.items, all.objects))
    })?;
    if whole && brought == Some(Brought::Whole) {
        mem(device, |m| m.tvs.insert(record.tv.key, now));
    }
    Ok(())
}

type Items = Vec<commonty_storage::shelf::Item>;

// one title's part of the shelf, its items not put yet
fn one_title(device: &Device, o: &crate::movies::Opened, key: &ShelfKey, title: &str, whole: &mut bool) -> Result<(Shelf, Items), String> {
    let read = Read::default();
    let given = Given::Titles([title.to_string()].into());
    loop {
        let mut items = Items::new();
        let shelf = device.with_client(|c| {
            o.lib.read().unwrap_or_else(|e| e.into_inner()).tv_shelf(&given, &mut Making {
                key,
                from: &read,
                keys: &mut |n| c.keyed_file(n),
                put: &mut |i| { items.push(i); Ok(()) },
            })
        })?;
        let lacks = std::mem::take(&mut read.0.lock().unwrap_or_else(|e| e.into_inner()).lacks);
        if lacks.is_empty() {
            return Ok((shelf, items));
        }
        // each is asked for once, so this ends
        for name in lacks {
            let got = device.with_movies(ME, false, |b, _| b.get(&name)).ok();
            *whole &= got.is_some();
            read.0.lock().unwrap_or_else(|e| e.into_inner()).files.insert(name, got);
        }
    }
}
