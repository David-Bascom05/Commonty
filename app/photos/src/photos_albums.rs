//! Shared albums on this device (photos.md, Sharing; the core is
//! commonty_photos_store::album). An album is a shared-content namespace of
//! an organisation the person is in: "photos", a random thing. Its entries
//! point at each adder's own copy; its tiles are its own small files.
//!
//! Instant by construction: every list and every album's entries are kept
//! in Photos' sealed disk cache (small records), answered from there at
//! once, and read again from the boxes behind it ("sharedSync"). Tiles,
//! screen pictures and videos' opening seconds are held in memory and in
//! Photos' recent cache, within the person's cap; one let go is read again.
//! A family library (photos.md, Sharing) is such an album too, one for each
//! organisation, its thing made from the record (`family`).
//! Members are the record's grants on the album (Settings' own rules and
//! PIN); a person added or taken out reaches the boxes through the key.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Speak;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::access::{allows, Access, Rung, Service, Where};
use commonty_accounts_core::log::Key;
use commonty_accounts_keys::content::{BoxStore, Content};
use commonty_accounts_worker::content::Namespace;
use commonty_app_core::org::Org;
use commonty_photos_core::library::Item;
use commonty_photos_core::pack::Size;
use commonty_photos_store::album::{self, Shared, Video, Which};
use commonty_storage::boxes::PieceStore;
use commonty_storage::shared::{Prefixed, RefReader};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use commonty_app_device::sitting::{OfSitting, Sitting};
use std::sync::Arc;

/// Photos for an album, and their grid tiles by id
pub(crate) type Pictures = (Vec<Item>, HashMap<Key, Vec<u8>>);
// the album's space, as album.rs asks for it
struct Space<'c, 'a> {
    c: &'c mut Content<'a>,
    users: &'c Users,
    account: Key,
    way: &'c dyn Speaker,
    // the entries this device has read before
    kept: &'c Entries,
}
// An album's entries as last read, each with the version of its file: one
// that has not changed is not asked of a box again
#[derive(Default)]
struct Entries { files: std::cell::RefCell<BTreeMap<String, (String, String)>>, read: std::cell::Cell<bool> }
impl Entries {
    fn load(d: &Device, album: &str) -> Entries {
        let files = d.shared_cache_get(&format!("e/{album}")).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        Entries { files: std::cell::RefCell::new(files), read: Default::default() }
    }
    fn save(self, d: &Device, album: &str) {
        if !self.read.get() { return; }
        if let Err(e) = d.shared_cache_put(&format!("e/{album}"), &json!(self.files.into_inner())) { eprintln!("photos: an album's entries not kept: {e}"); }
    }
}
impl album::Space for Space<'_, '_> {
    fn names(&self) -> Vec<String> { self.c.entries().into_iter().map(|e| e.name).collect() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        let Some(version) = self.c.version(name).filter(|_| name.starts_with("e/")) else { return self.c.get(name) };
        if let Some((v, text)) = self.kept.files.borrow().get(name) {
            if *v == version { return Ok(text.clone().into_bytes()); }
        }
        let bytes = self.c.get(name)?;
        if let Ok(text) = String::from_utf8(bytes.clone()) {
            self.kept.files.borrow_mut().insert(name.into(), (version, text));
            self.kept.read.set(true);
        }
        Ok(bytes)
    }
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> { self.c.put(name, bytes, commonty_app_device::device::now()) }
    fn remove(&mut self, name: &str) -> Result<(), String> { self.c.remove(name) }
    fn author(&self, name: &str) -> Option<Key> { self.c.author(name).ok().flatten() }
    fn commit(&mut self) -> Result<(), String> { self.c.commit().map(|_| ()) }
    fn grant(&self, bundles: &[Key]) -> Result<Key, String> {
        self.users.content_refs(self.c.namespace(), &self.account, self.way, bundles)
    }
    fn me(&self) -> Key { self.account }
}

// an album as the window names it: its record and thing, in hex
pub(crate) fn parse(album: &str) -> Result<Namespace, String> {
    let ok = album.len() == 128 && album.bytes().all(|c| c.is_ascii_hexdigit());
    if !ok { return Err("say which shared album".into()); }
    let ns = Namespace { record: album[..64].to_ascii_lowercase(), service: "photos".into(), thing: album[64..].to_ascii_lowercase() };
    ns.parsed().map_err(|e| e.message())?;
    Ok(ns)
}
// what of this account's an album's entries may be made from, and its readers
// granted: its photos that are not hidden, and what it drew for this album
fn granting(d: &Device, ns: &Namespace) -> Result<HashMap<Key, Item>, String> {
    let drawn = crate::photos_copies::of_album(d, ns)?;
    let lib = crate::photos::library_of(d)?;
    let l = lib.read();
    Ok(l.library().items.values().filter(|i| !i.hidden).map(|i| (i.id, i.clone())).chain(drawn).collect())
}
/// What the album's members may open of this account's, named anew from its
/// entries, its library and what it drew for the album
pub(crate) fn grant_again(d: &Device, ns: &Namespace) -> Result<(), String> {
    let mine = granting(d, ns)?;
    in_space(d, ns, |space, shared_of| album::refresh(space, &|id| mine.get(id).cloned(), shared_of))
}
/// The album to write, and this account's stored files as it shares them
pub(crate) fn in_space(d: &Device, ns: &Namespace, run: impl FnOnce(&mut dyn album::Space, album::SharedOf) -> Result<(), String>) -> Result<(), String> {
    let (account, users, kept) = (d.account_key()?, d.users()?, Entries::load(d, &named(ns)));
    d.with_shared_client(ns.clone(), true, |c, client, device| {
        let way = Speak(device.as_ref());
        run(&mut Space { c, users: &users, account, way: &way, kept: &kept }, &mut |n| client.shared_file(n).map_err(|e| e.to_string()))
    })
}
/// An organisation's family library: one per record, the same for everyone
/// in it, so nobody has to list namespaces to find it.
pub fn family(record: &str) -> Result<Namespace, String> {
    let r = key_of(record)?;
    Ok(Namespace { record: hex::encode(r), service: "photos".into(), thing: hex::encode(blake3::derive_key("commonty photos family library v1", &r)) })
}
pub(crate) fn is_family(ns: &Namespace) -> bool { family(&ns.record).is_ok_and(|f| f.thing == ns.thing) }
pub(crate) fn named(ns: &Namespace) -> String { format!("{}{}", ns.record, ns.thing) }
/// Parts of a file: from where, and how long
pub type Ranges = Box<dyn Fn(u64, u64) -> Result<Vec<u8>, String>>;
fn key_of(s: &str) -> Result<Key, String> { commonty_accounts::users::hex32(s) }

// What this device keeps of an album to show it at once: its name, its
// organisation, what the person may do, and each entry's details
fn entry_view(e: &Shared, by: &str) -> Value {
    json!({ "id": hex::encode(e.id), "tile": e.tile.as_deref().map(tile_tag), "taken": e.taken, "offset": e.offset_minutes, "sure": e.sure, "media": e.media, "duration": e.duration_ms,
        "width": e.width, "height": e.height, "by": by })
}
// a tile's name on this device and in the window: its entry and its hash,
// so a tile changed is a different picture, never the old one's place
fn tile_tag(hash: &str) -> String { hash.chars().take(16).collect() }
fn tile_key(id: &Key, hash: &str) -> String { format!("{}-{}", hex::encode(id), tile_tag(hash)) }

// The boxes' readers of each adder's space, per album, while unlocked: made
// when the album is read, so a picture asked for after reads at once
#[derive(Default)]
struct Albums(HashMap<String, Readers>);
impl OfSitting for Albums {
    const APP: &'static str = "photos";
}
struct Readers {
    token: String,
    boxes: Vec<BoxStore>,
    entries: HashMap<Key, Shared>,
    // each video played: where its file is, and its opening seconds
    videos: HashMap<Key, (Video, Arc<Vec<u8>>)>,
}
// shared albums' tiles near the screen, in memory: an album's grid draws
// from here even with nothing kept on disk
struct SharedTiles(commonty_photos_store::cache::Memory);
impl Default for SharedTiles {
    fn default() -> SharedTiles { SharedTiles(commonty_photos_store::cache::Memory::new(32 << 20)) }
}
impl OfSitting for SharedTiles {
    const APP: &'static str = "photos";
}

pub(crate) fn reader_of(boxes: &[BoxStore], ns: &Namespace, storage: &Key) -> RefReader {
    let prefix = format!("s/{}/{}/{}/ref/{}/", ns.record, ns.service, ns.thing, hex::encode(storage));
    RefReader::new(*storage, boxes.iter().map(|b| (commonty_storage_net::config::place_id(&b.disk),
        Arc::new(Prefixed::new(b.store.clone(), prefix.clone())) as Arc<dyn PieceStore>)).collect())
}

// A preview for the album's readers' phones (docs/design/feed.md,
// Notify-only key): how many were added, signed with this device's note key
// and sealed to the album's preview key, made from its current reader key,
// and stored as `notes/<hash>` on each of its boxes before the change itself,
// so a phone parked on any of them is woken carrying it. The boxes never open
// it. The note key's public half goes into the album as `note-keys/<id>`,
// signed in as this account's like every file, so readers name the author
// from the album's checked record, never from what a note says. A box that
// takes no notes yet, or a failure, costs the readers only the preview
pub(crate) fn note_readers(c: &mut Content<'_>, ns: &Namespace, seed: &[u8; 32], device: &dyn commonty_storage::keys::DeviceKey, note: &commonty_feed::notify::Note) {
    use commonty_feed::notify;
    let prefix = commonty_app_device::feed::shared_prefix(ns);
    let author = notify::author_secret(&device.sign(notify::AUTHOR_MESSAGE));
    let Some(author_public) = notify::public(&author) else { return };
    let key_file = note_key_file(&author_public);
    if !c.entries().iter().any(|e| e.name == key_file) {
        if let Err(e) = c.put(&key_file, hex::encode(author_public).as_bytes(), commonty_app_device::device::now()) {
            eprintln!("photos: the note key not put in the album: {e}");
            return;
        }
    }
    let secret = notify::preview_secret(seed, &prefix);
    let Some(public) = notify::public(&secret) else { return };
    let Some(sealed) = notify::seal_note(&public, &author, note) else { return };
    let name = format!("{prefix}notes/{}", blake3::hash(&sealed).to_hex());
    let stored = c.boxes().iter().filter(|b| b.store.put(&name, &sealed).is_ok()).count();
    if stored == 0 { eprintln!("photos: the album's preview was not stored"); }
}

// where a member's note key is in an album
fn note_key_file(public: &commonty_feed::notify::Public) -> String {
    format!("note-keys/{}", hex::encode(commonty_feed::notify::key_id(public)))
}

// The album's members' note keys, each with its author's name as the
// album's checked record says who wrote the file; one whose file does not
// say its own key is no one's
fn note_keys(space: &Space<'_, '_>, name_of: &dyn Fn(&Key) -> String) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for n in album::Space::names(space).into_iter().filter(|n| n.starts_with("note-keys/")) {
        let (Some(by), Ok(bytes)) = (album::Space::author(space, &n), album::Space::get(space, &n)) else { continue };
        let Ok(text) = String::from_utf8(bytes) else { continue };
        let Some(public) = hex::decode(text.trim()).ok().and_then(|b| <commonty_feed::notify::Public>::try_from(b).ok()) else { continue };
        if note_key_file(&public) == n {
            out.insert(hex::encode(public), name_of(&by));
        }
    }
    out
}

/// What photos_albums.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait PhotosAlbumsExt {
    fn shared_cache_get(&self, name: &str) -> Option<Value>;
    fn shared_cache_put(&self, name: &str, v: &Value) -> Result<(), String>;
    fn shared_access(&self, ns: &Namespace) -> Result<(Access, Key, Key), String>;
    fn photos_shared(&self, action: &Value) -> Result<Value, String>;
    fn shared_space<T>(&self, album: &str, writing: bool, f: &mut dyn FnMut(&mut dyn album::Space) -> Result<T, String>) -> Result<T, String>;
    fn shared_card(&self, v: &Value) -> Value;
    fn after_change(&self, ns: &Namespace, before: u64, removed: &[Key]) -> Value;
    fn shared_family(&self, record: &str) -> Result<Value, String>;
    fn shared_refresh(&self) -> Result<Value, String>;
    fn shared_album_changed(&self, ns: &Namespace) -> Result<(), String>;
    fn shared_mine(&self) -> Result<std::collections::BTreeSet<Key>, String>;
    fn shared_sync(&self, ns: &Namespace) -> Result<Value, String>;
    fn shared_change(&self, ns: &Namespace, adding: bool, ids: &[Key]) -> Result<(), String>;
    fn shared_put(&self, ns: &Namespace, adding: bool, ids: &[Key], drawn: Option<Pictures>) -> Result<(), String>;
    fn shared_members(&self, ns: &Namespace) -> Result<Value, String>;
    fn shared_tile_local(&self, s: &Sitting, album: &str, key: &str) -> Option<Vec<u8>>;
    fn shared_tile_keep(&self, s: &Sitting, album: &str, key: &str, bytes: &[u8]);
    fn photo_shared_bytes(&self, rest: &str) -> Result<Vec<u8>, String>;
    fn shared_entry(&self, ns: &Namespace, id: &Key) -> Result<(Shared, Vec<BoxStore>), String>;
    fn shared_video(&self, rest: &str, start: u64, len: u64) -> Result<crate::photos::Played, String>;
    fn shared_original(&self, album: &str, id: &str) -> Result<(String, Vec<u8>), String>;
    fn shared_kept(&self, album: &str, id: &str) -> Result<Ranges, String>;
    fn shared_tile_keep_named(&self, name: &str, bytes: &[u8]);
}

impl PhotosAlbumsExt for Device {
    fn shared_cache_get(&self, name: &str) -> Option<Value> {
        let p = crate::photos::library_of(self).ok()?;
        let lib = p.read();
        lib.local(&format!("shared/{name}")).ok().flatten().and_then(|b| serde_json::from_slice(&b).ok())
    }
    fn shared_cache_put(&self, name: &str, v: &Value) -> Result<(), String> {
        let p = crate::photos::library_of(self)?;
        let lib = p.read();
        lib.put_local(&format!("shared/{name}"), &serde_json::to_vec(v).map_err(|e| e.to_string())?)
    }

    // the organisation's record as checked, and this account
    fn shared_access(&self, ns: &Namespace) -> Result<(Access, Key, Key), String> { self.thing_access(ns) }

    /// An album's space, for what else an album holds (photos_collage_together.rs).
    fn shared_space<T>(&self, album: &str, writing: bool, f: &mut dyn FnMut(&mut dyn album::Space) -> Result<T, String>) -> Result<T, String> {
        let (ns, account, users) = (parse(album)?, self.account_key()?, self.users()?);
        let kept = Entries::load(self, &named(&ns));
        self.with_shared_client(ns, writing, |c, _, device| f(&mut Space { c, users: &users, account, way: &Speak(device.as_ref()), kept: &kept }))
    }

    /// The window's shared-album requests (photos.js, Albums and a shared album).
    fn photos_shared(&self, action: &Value) -> Result<Value, String> {
        self.photos_unlocked()?;
        let text = |k: &str| action[k].as_str().unwrap_or_default().to_string();
        match action["do"].as_str().unwrap_or_default() {
            // what was last seen, at once
            "sharedList" => Ok(crate::photos_looked::cards(self, self.shared_cache_get("albums").unwrap_or_else(|| json!([])))),
            "sharedOpen" => {
                let ns = parse(&text("album"))?;
                Ok(self.shared_cache_get(&format!("a/{}", named(&ns))).unwrap_or(Value::Null))
            }
            // a space's family library, as last seen and as it is now
            "sharedFamily" => {
                let ns = family(&text("org"))?;
                Ok(json!({ "album": named(&ns), "view": self.shared_cache_get(&format!("a/{}", named(&ns))) }))
            }
            "sharedFamilySync" => self.shared_family(&text("org")),
            // read again from the users service and the boxes
            "sharedRefresh" => Ok(crate::photos_looked::cards(self, self.shared_refresh()?)),
            "sharedSync" => self.shared_sync(&parse(&text("album"))?),
            "sharedNew" => {
                let record = key_of(&text("org"))?;
                let name: String = text("name").trim().chars().take(200).collect();
                if name.is_empty() { return Err("give the album a name".into()); }
                let mut nonce = [0u8; 32];
                getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
                let account = self.account_key()?;
                let before = self.shared_unkept();
                // the album's thing, made from this account: its name is taken from it
                let (thing, nonce) = album::make_thing(&account, nonce);
                let ns = Namespace { record: hex::encode(record), service: "photos".into(), thing: hex::encode(thing) };
                self.shared_space(&named(&ns), true, &mut |space| {
                    album::put_name(space, &name, Some(nonce))?;
                    space.commit()
                })?;
                let mut v = self.after_change(&ns, before, &[]);
                if v["name"].is_null() { v["name"] = json!(name); }
                let mut list = self.shared_cache_get("albums").and_then(|l| l.as_array().cloned()).unwrap_or_default();
                list.retain(|a| a["album"] != v["album"]);
                list.insert(0, self.shared_card(&v));
                if let Err(e) = self.shared_cache_put("albums", &json!(list)) { v["unkept"] = json!(e); }
                Ok(v)
            }
            "sharedAdd" | "sharedRemove" => {
                let ns = parse(&text("album"))?;
                let ids: Vec<Key> = action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().and_then(commonty_photos_core::fingerprint::parse)).collect()).unwrap_or_default();
                if action["ids"].as_array().is_none_or(|a| a.is_empty() || a.len() != ids.len() || a.len() > 1000) { return Err("say which photos".into()); }
                let before = self.shared_unkept();
                // an edited one goes in drawn with its edit (photos_copies.rs)
                if action["do"] == "sharedAdd" {
                    let copies = crate::photos_copies::add(self, &ns, &ids)?;
                    let mut v = self.after_change(&ns, before, &[]);
                    v["copies"] = copies.iter().map(crate::photos_copies::Saved::json).collect();
                    return Ok(v);
                }
                crate::photos_giving::out(self, &ns, &ids);
                self.shared_change(&ns, false, &ids)?;
                Ok(self.after_change(&ns, before, &ids))
            }
            "sharedMembers" => self.shared_members(&parse(&text("album"))?),
            "sharedInvite" | "sharedUninvite" => {
                let ns = parse(&text("album"))?;
                let pin = action["pin"].as_str().map(|p| zeroize::Zeroizing::new(p.to_string()));
                let rung = text("rung");
                self.thing_share(&ns, &text("person"), (action["do"] == "sharedInvite").then_some(rung.as_str()), pin)
            }
            w if w.starts_with("sharedTalk") => self.photos_talk(action),
            "sharedLooked" | "sharedFresh" | "sharedNews" | "sharedNewsSet" => crate::photos_news::asked(self, action),
            "sharedGiving" | "sharedGivingWould" | "sharedGivingSet" => crate::photos_giving::asked(self, action),
            "sharedDetails" | "sharedDeep" | "sharedDeepDone" | "sharedSave" => crate::photos_shared_view::asked(self, action),
            _ => Err("not a Photos request".into()),
        }
    }

    // A shared album after a change this device made, which its members see
    // already: read again, else what was last kept (without what was taken
    // out), and said when this device could not keep its copy
    fn after_change(&self, ns: &Namespace, before: u64, removed: &[Key]) -> Value {
        let (mut v, mut why) = match self.shared_sync(ns) {
            Ok(v) => (v, None),
            Err(e) => {
                let mut v = self.shared_cache_get(&format!("a/{}", named(ns))).unwrap_or_else(|| json!({ "album": named(ns), "entries": [] }));
                if let Some(entries) = v["entries"].as_array_mut() {
                    entries.retain(|x| !removed.iter().any(|id| x["id"].as_str() == Some(hex::encode(id).as_str())));
                }
                (v, Some(e))
            }
        };
        if why.is_none() && self.shared_unkept() != before { why = Some("it has no room for it".to_string()); }
        if let Some(e) = why { v["unkept"] = json!(e); }
        v
    }

    // an album as its card in the list
    fn shared_card(&self, v: &Value) -> Value {
        json!({ "album": v["album"], "name": v["name"], "org": v["org"], "orgName": v["orgName"],
            "family": v["family"], "count": v["entries"].as_array().map_or(0, |e| e.len()), "cover": v["entries"][0]["id"], "coverTile": v["entries"][0]["tile"] })
    }

    // A family library as it is now. One nobody has added to yet has no
    // namespace: it is empty, and the first photo makes it
    fn shared_family(&self, record: &str) -> Result<Value, String> {
        let ns = family(record)?;
        let (access, account, whose) = self.shared_access(&ns)?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let there = self.users()?.content_namespaces(&key_of(&ns.record)?, Service::Photos, &account, &Speak(device.as_ref()))?;
        if there.contains(&ns) { return self.shared_sync(&ns); }
        let thing = Where::Thing(Service::Photos, key_of(&ns.thing)?);
        let org_name = self.fresh_state()?.username(&whose).unwrap_or_default();
        Ok(json!({ "album": named(&ns), "family": true, "name": org_name, "org": ns.record, "orgName": org_name, "entries": [],
            "canAdd": allows(&access, &account, &thing, Rung::Write), "canManage": allows(&access, &account, &thing, Rung::Manage) }))
    }

    // every album of every organisation this account may read
    fn shared_refresh(&self) -> Result<Value, String> {
        let account = self.account_key()?;
        let users = self.users()?;
        let device = self.with_client(|c| Ok(c.device_key()))?;
        let orgs = self.org(&Org::List)?;
        let mut cards = Vec::new();
        for o in orgs.as_array().into_iter().flatten().filter(|o| o["error"].is_null()) {
            let Some(record) = o["id"].as_str().and_then(|r| key_of(r).ok()) else { continue };
            let found = users.content_namespaces(&record, Service::Photos, &account, &Speak(device.as_ref())).unwrap_or_default();
            for ns in found {
                match self.shared_sync(&ns) {
                    Ok(v) => cards.push(self.shared_card(&v)),
                    Err(e) => eprintln!("photos: a shared album did not read: {e}"),
                }
            }
        }
        let list = json!(cards);
        self.shared_cache_put("albums", &list)?;
        Ok(list)
    }

    /// The photos of this account that are in a shared album or a family
    /// library: their members read the original where it lies. An error, where
    /// one album cannot be read now: what is not known is never let go
    fn shared_mine(&self) -> Result<std::collections::BTreeSet<Key>, String> {
        let mut mine = std::collections::BTreeSet::new();
        // nobody is shared with from a device of no account
        if self.bound().is_none() { return Ok(mine); }
        let (account, users) = (self.account_key()?, self.users()?);
        let device = self.with_client(|c| Ok(c.device_key()))?;
        for o in self.org(&Org::List)?.as_array().ok_or("the organisations were not read")? {
            if let Some(e) = o["error"].as_str() { return Err(format!("an organisation was not read: {e}")); }
            let record = key_of(o["id"].as_str().ok_or("an organisation was not read")?)?;
            for ns in users.content_namespaces(&record, Service::Photos, &account, &Speak(device.as_ref()))? {
                self.with_shared_device(ns, false, |c, _| {
                    for e in c.entries() {
                        let Some(id) = e.name.strip_prefix("e/") else { continue };
                        // who wrote it says whose it is; where nothing does, it may be
                        if c.author(&e.name)?.is_some_and(|by| by != account) { continue; }
                        mine.insert(commonty_photos_core::fingerprint::parse(id).ok_or("an album's entry has no photo's name")?);
                    }
                    Ok(())
                })?;
            }
        }
        Ok(mine)
    }

    /// An album the live change feed says changed (feed.rs): read again,
    /// and its card in the kept list with it
    fn shared_album_changed(&self, ns: &Namespace) -> Result<(), String> {
        let v = self.shared_sync(ns)?;
        let mut list = self.shared_cache_get("albums").and_then(|l| l.as_array().cloned()).unwrap_or_default();
        if let Some(card) = list.iter_mut().find(|a| a["album"] == v["album"]) {
            *card = self.shared_card(&v);
        } else {
            list.insert(0, self.shared_card(&v));
        }
        self.shared_cache_put("albums", &json!(list))
    }

    // An album read from the boxes: its name, entries and the tiles not yet
    // kept; kept, and its readers made for the pictures asked for next
    fn shared_sync(&self, ns: &Namespace) -> Result<Value, String> {
        let s = self.this_sitting().ok_or("locked")?;
        let (access, account, whose) = self.shared_access(ns)?;
        let thing = Where::Thing(Service::Photos, key_of(&ns.thing)?);
        let st = self.fresh_state()?;
        let name_of = |k: &Key| if *k == account { "You".to_string() } else { st.username(k).unwrap_or_else(|| hex::encode(&k[..4])) };
        let org_name = st.username(&whose).unwrap_or_default();
        let album = named(ns);
        let token = crate::photos::session_token(self)?;
        let users = self.users()?;
        let mut kept_tiles: Vec<(String, Vec<u8>)> = Vec::new();
        let have = |k: &str| self.shared_tile_local(&s, &album, k).is_some();
        let thing_key = key_of(&ns.thing)?;
        let may_manage = |k: &Key| allows(&access, k, &thing, Rung::Manage);
        let kept = Entries::load(self, &album);
        let (name, entries, boxes, authors) = self.with_shared_device(ns.clone(), false, |c, device| {
            let way = Speak(device.as_ref());
            // likes and comments (photos_talk.rs)
            crate::photos_talk::hear(self, ns, c, &users, (allows(&access, &account, &thing, Rung::Write), may_manage(&account)), &name_of);
            let space = Space { c, users: &users, account, way: &way, kept: &kept };
            let entries = album::entries(&space);
            // what left the album is not kept
            let names: std::collections::HashSet<String> = album::Space::names(&space).into_iter().collect();
            let before = kept.files.borrow().len();
            kept.files.borrow_mut().retain(|n, _| names.contains(n));
            if kept.files.borrow().len() != before { kept.read.set(true); }
            for e in &entries {
                let Some(h) = &e.tile else { continue };
                if !have(&tile_key(&e.id, h)) {
                    if let Some(t) = album::tile(&space, e) { kept_tiles.push((tile_key(&e.id, h), t)); }
                }
            }
            let authors = note_keys(&space, &name_of);
            Ok((album::name(&space, &thing_key, &may_manage).unwrap_or_else(|| "Album".into()), entries, space.c.boxes().to_vec(), authors))
        })?;
        kept.save(self, &album);
        crate::photos_talk::mend(self, &album);
        let name = if is_family(ns) { org_name.clone() } else { name };
        crate::photos_news::heard(self, ns, &name, &account, &entries, &name_of);
        // what a locked phone names in this album's previews (notify.rs)
        #[cfg(target_os = "android")]
        {
            commonty_app_device::notify::set_names(commonty_app_device::feed::shared_prefix(ns), commonty_app_device::notify::Names { name: name.clone(), authors: authors.clone() });
            commonty_app_device::notify::again(&self.settings(), &self.feed.readers());
        }
        #[cfg(not(target_os = "android"))]
        let _ = &authors;
        for (k, t) in &kept_tiles { self.shared_tile_keep(&s, &album, k, t); }
        let v = json!({
            "album": album, "name": name, "org": ns.record, "orgName": org_name, "family": is_family(ns),
            "canAdd": allows(&access, &account, &thing, Rung::Write),
            "canManage": allows(&access, &account, &thing, Rung::Manage),
            "entries": entries.iter().map(|e| entry_view(e, &name_of(&e.by))).collect::<Vec<_>>(),
        });
        self.shared_cache_put(&format!("a/{album}"), &v)?;
        crate::photos_looked::count(self, &album);
        if v["canAdd"] == true { crate::photos_copies::heard(self, ns, &account, &entries); crate::photos_dates_shared::heard(self, ns, &account, &entries); }
        let r = Readers { token, boxes, entries: entries.into_iter().map(|e| (e.id, e)).collect(), videos: HashMap::new() };
        s.memory(|a: &mut Albums| a.0.insert(album, r)).ok_or("locked")?;
        Ok(v)
    }

    // add or take out photos of this account's library
    fn shared_change(&self, ns: &Namespace, adding: bool, ids: &[Key]) -> Result<(), String> {
        // an edited one's original is not for the album (photos_copies.rs)
        if adding && !crate::photos_copies::apart(self, ids)?.0.is_empty() { return Err("an edited photo goes into an album as it was drawn".into()); }
        self.shared_put(ns, adding, ids, None)?;
        if !adding { crate::photos_copies::let_go(self, ns, ids); }
        Ok(())
    }

    // the same, or pictures `drawn` for the album put into it
    fn shared_put(&self, ns: &Namespace, adding: bool, ids: &[Key], drawn: Option<Pictures>) -> Result<(), String> {
        let s = self.this_sitting().ok_or("locked")?;
        let lib = crate::photos::library_of(self)?;
        let account = self.account_key()?;
        let users = self.users()?;
        // what is added must be in the library and shown (never a hidden photo)
        let (items, tiles): (Vec<Item>, HashMap<Key, Vec<u8>>) = if let Some(d) = drawn { d } else {
            let l = lib.read();
            let items: Vec<Item> = if adding {
                ids.iter().map(|i| l.get(i, false).cloned().ok_or("no such photo")).collect::<Result<_, _>>()?
            } else { Vec::new() };
            let tiles = items.iter().filter_map(|i| l.image(&crate::photos::Store(self), Size::Grid2x, &i.id, false).ok().map(|t| (i.id, t))).collect();
            (items, tiles)
        };
        // this account's own photos and what it drew for this album, as the
        // grant is worked out from them
        let mine = granting(self, ns)?;
        let library = |id: &Key| mine.get(id).cloned();
        // files from before chunk keys get them first, the client held only
        // between the steps, one change of an album at a time; a photo without
        // a half has nothing to send
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        for i in &items {
            for n in album::files(i) {
                let mut sent = std::collections::HashSet::new();
                let mut next = || self.with_client(|c| match c.own_keys(&n, &mut sent) {
                    Err(commonty_storage::Error::NotFound(_)) => Ok(None),
                    up => up.map_err(|e| e.to_string()),
                });
                while let Some(up) = next()? { crate::photos::send(self, up)?; }
            }
        }
        drop(one);
        let kept = Entries::load(self, &named(ns));
        // an app from before family libraries shows one as an album: by a
        // name that counts there, from someone who may give it
        let name_it = adding && is_family(ns) && {
            let (access, account, _) = self.shared_access(ns)?;
            allows(&access, &account, &Where::Thing(Service::Photos, key_of(&ns.thing)?), Rung::Manage)
        };
        self.with_shared_client(ns.clone(), true, |c, client, device| {
            let way = Speak(device.as_ref());
            // the readers' phones told how many were added, signed by this
            // device's note key; the reader key the users Worker names now,
            // as opening the album gave it the feed
            // (once an hour at most: a backup adds them one by one)
            if let (true, Some(seed)) = (adding && !items.is_empty() && crate::photos_news::tell(self, &format!("{}/photos", named(ns))), self.feed.reader(&commonty_app_device::feed::shared_prefix(ns))) {
                note_readers(c, ns, &seed, device.as_ref(), &commonty_feed::notify::Note::photos_added(u32::try_from(items.len()).unwrap_or(u32::MAX)));
            }
            let mut space = Space { c, users: &users, account, way: &way, kept: &kept };
            if name_it && !album::Space::names(&space).iter().any(|n| n == "name") { album::put_name(&mut space, "Family library", None)?; }
            let mut shared_of = |n: &str| client.shared_file(n).map_err(|e| e.to_string());
            if adding {
                let refs: Vec<&Item> = items.iter().collect();
                album::add(&mut space, &library, &refs, &|id| tiles.get(id).cloned(), &mut shared_of)
            } else {
                album::remove(&mut space, &library, ids, &mut shared_of)
            }
        })?;
        let album = named(ns);
        for (id, t) in &tiles { self.shared_tile_keep(&s, &album, &tile_key(id, &blake3::hash(t).to_hex()), t); }
        Ok(())
    }

    // who sees the album, and who may be added: from the checked record
    fn shared_members(&self, ns: &Namespace) -> Result<Value, String> { self.thing_people(ns) }

    // a tile held here, by its entry and hash (tile_key): in memory, else
    // in Photos' recent cache, within the person's cap
    fn shared_tile_local(&self, s: &Sitting, album: &str, key: &str) -> Option<Vec<u8>> {
        let name = format!("photos/sa/t/{album}/{key}");
        if let Some(t) = s.memory(|t: &mut SharedTiles| t.0.get(&name))? { return Some(t.to_vec()); }
        let p = crate::photos::library_of(self).ok()?;
        let t = p.read().recent_get(&name)?;
        s.memory(|m: &mut SharedTiles| m.0.put(&name, Arc::new(t.clone())));
        Some(t)
    }
    fn shared_tile_keep(&self, s: &Sitting, album: &str, key: &str, bytes: &[u8]) {
        let name = format!("photos/sa/t/{album}/{key}");
        if s.memory(|m: &mut SharedTiles| m.0.put(&name, Arc::new(bytes.to_vec()))).is_some() {
            self.shared_tile_keep_named(&name, bytes);
        }
    }

    /// A shared album's picture for the `photo:` scheme: "<album>/t/<id>"
    /// (its tile) or "<album>/s/<id>" (its screen picture, read from the
    /// adder's copy through the album's grant), kept once read.
    fn photo_shared_bytes(&self, rest: &str) -> Result<Vec<u8>, String> {
        let s = self.this_sitting().ok_or("locked")?;
        let mut parts = rest.splitn(3, '/');
        let (album, kind, id) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let ns = parse(album)?;
        let album = named(&ns);
        if kind == "t" {
            // "<id>-<hash>", as the entry the window was given names it
            let (i, h) = id.split_once('-').ok_or("no such picture")?;
            let ok = commonty_photos_core::fingerprint::parse(i).is_some() && h.len() == 16 && h.bytes().all(|c| c.is_ascii_hexdigit());
            if !ok { return Err("no such picture".into()); }
            if let Some(t) = self.shared_tile_local(&s, &album, id) { return Ok(t); }
            // let go since (the recent cache's cap): the album read again
            self.shared_sync(&ns)?;
            return self.shared_tile_local(&s, &album, id).ok_or_else(|| "no such picture".into());
        }
        // a piece of the one zoomed into (photos_shared_view.rs)
        if kind == "d" { return crate::photos_shared_view::piece(self, &album, id); }
        let id = commonty_photos_core::fingerprint::parse(id).ok_or("no such picture")?;
        match kind {
            "s" | "o" => {
                let local = format!("photos/sa/{kind}/{album}/{}", hex::encode(id));
                if kind == "s" {
                    if let Some(p) = crate::photos::library_of(self).ok().and_then(|p| p.read().recent_get(&local)) { return Ok(p); }
                }
                let (e, boxes) = self.shared_entry(&ns, &id)?;
                let bytes = album::read(&e, if kind == "s" { Which::Screen } else { Which::Original }, &reader_of(&boxes, &ns, &e.storage))?;
                if kind == "s" { self.shared_tile_keep_named(&local, &bytes); }
                Ok(bytes)
            }
            _ => Err("no such picture".into()),
        }
    }
    // an entry of an album being read, and the boxes it reads from: read
    // again first when this opening has not read the album yet
    fn shared_entry(&self, ns: &Namespace, id: &Key) -> Result<(Shared, Vec<BoxStore>), String> {
        let album = named(ns);
        let s = self.this_sitting().ok_or("locked")?;
        let token = crate::photos::session_token(self)?;
        let fresh = s.memory(|a: &mut Albums| a.0.get(&album).is_some_and(|r| r.token == token && r.entries.contains_key(id))).ok_or("locked")?;
        if !fresh { self.shared_sync(ns)?; }
        s.memory(|a: &mut Albums| {
            let r = a.0.get(&album)?;
            Some((r.entries.get(id).cloned()?, r.boxes.clone()))
        }).ok_or("locked")?.ok_or_else(|| "no such picture".into())
    }

    /// Part of a shared album's video for the `photo:` scheme:
    /// "<album>/m/<id>", read from its adder's copy through the album's grant,
    /// only the chunks covering the range (photos.md, Browsing). Its opening
    /// seconds are read once and kept on this device, sealed, like a
    /// library video's.
    fn shared_video(&self, rest: &str, start: u64, len: u64) -> Result<crate::photos::Played, String> {
        let mut parts = rest.splitn(3, '/');
        let (album, kind, id) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        if kind != "m" { return Err("no such video".into()); }
        let ns = parse(album)?;
        let album = named(&ns);
        let id = commonty_photos_core::fingerprint::parse(id).ok_or("no such video")?;
        let s = self.this_sitting().ok_or("locked")?;
        let (e, boxes) = self.shared_entry(&ns, &id)?;
        let reader = reader_of(&boxes, &ns, &e.storage);
        let known = s.memory(|a: &mut Albums| a.0.get(&album).and_then(|r| r.videos.get(&id).cloned())).ok_or("locked")?;
        let (video, head) = match known {
            Some(v) => v,
            None => {
                let video = album::video(&e, &reader)?;
                let local = format!("photos/sa/m/{album}/{}", hex::encode(id));
                let opening = commonty_photos_store::library::head_len(video.total, u64::from(e.duration_ms));
                let kept = crate::photos::library_of(self).ok().and_then(|p| p.read().recent_get(&local))
                    .filter(|h| h.len() as u64 == opening);
                let head = match kept {
                    Some(h) => h,
                    None => {
                        let mut h = Vec::with_capacity(opening as usize);
                        while (h.len() as u64) < opening {
                            let part = video.range(&reader, h.len() as u64, opening - h.len() as u64)?;
                            if part.is_empty() { return Err("a damaged shared video".into()); }
                            h.extend_from_slice(&part);
                        }
                        self.shared_tile_keep_named(&local, &h);
                        h
                    }
                };
                let v = (video, Arc::new(head));
                s.memory(|a: &mut Albums| if let Some(r) = a.0.get_mut(&album) { r.videos.insert(id, v.clone()); });
                v
            }
        };
        if start >= video.total { return Err("past the video's end".into()); }
        let bytes = match usize::try_from(start).ok().filter(|s| *s < head.len()) {
            Some(s) => head[s..usize::try_from(start.saturating_add(len)).unwrap_or(usize::MAX).min(head.len())].to_vec(),
            None => video.range(&reader, start, len)?,
        };
        if bytes.is_empty() { return Err("nothing there".into()); }
        Ok(crate::photos::Played { bytes, start, total: video.total })
    }

    /// A shared album's original, as its adder took it (a video this window
    /// cannot play, saved where the person picks): its name and bytes.
    fn shared_original(&self, album: &str, id: &str) -> Result<(String, Vec<u8>), String> {
        self.photos_unlocked()?;
        let ns = parse(album)?;
        let id = commonty_photos_core::fingerprint::parse(id).ok_or("no such picture")?;
        let (e, boxes) = self.shared_entry(&ns, &id)?;
        let bytes = album::read(&e, Which::Original, &reader_of(&boxes, &ns, &e.storage))?;
        Ok((format!("{}.{}", hex::encode(&id[..6]), extension(&bytes)), bytes))
    }

    /// The same in its kept form, read in parts (photos_export.rs).
    fn shared_kept(&self, album: &str, id: &str) -> Result<Ranges, String> {
        self.photos_unlocked()?;
        let ns = parse(album)?;
        let id = commonty_photos_core::fingerprint::parse(id).ok_or("no such picture")?;
        let (e, boxes) = self.shared_entry(&ns, &id)?;
        let reader = reader_of(&boxes, &ns, &e.storage);
        Ok(Box::new(move |from, len| album::kept_range(&e, &reader, from, len)))
    }

    // kept in Photos' recent cache, within the person's cap
    fn shared_tile_keep_named(&self, name: &str, bytes: &[u8]) {
        if let Ok(p) = crate::photos::library_of(self) {
            p.read().recent_put(name, bytes);
        }
    }
}

// a saved original's extension, from its first bytes
fn extension(b: &[u8]) -> &'static str {
    use commonty_photos_core::kept::{sniff, Kind};
    match sniff(b) {
        Kind::Jpeg => "jpg",
        Kind::Png => "png",
        Kind::Heic => "heic",
        Kind::Avif => "avif",
        Kind::Webp => "webp",
        Kind::Gif => "gif",
        Kind::RawTiff | Kind::Tiff => "tif",
        Kind::Jxl => "jxl",
        Kind::Cr3 => "cr3",
        Kind::Raf => "raf",
        Kind::Video if b.get(8..12) == Some(b"qt  ") => "mov",
        Kind::Video if b.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) => "mkv",
        Kind::Video if b.starts_with(b"RIFF") => "avi",
        Kind::Video => "mp4",
        Kind::Other => "bin",
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_app_core::lock::Why;

    // a locked app holds no picture of a shared album, and a slow reader of
    // the last sitting puts none into the next one
    #[test]
    fn shared_tiles_go_at_a_lock() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = commonty_app_device::testing::alone(tmp.path());
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        let s = d.this_sitting().unwrap();
        d.shared_tile_keep(&s, "album", "tile", b"a picture");
        assert_eq!(d.shared_tile_local(&s, "album", "tile").as_deref(), Some(&b"a picture"[..]));
        d.lock(Why::Asked);
        assert_eq!(d.shared_tile_local(&s, "album", "tile"), None);
        d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
        d.shared_tile_keep(&s, "album", "late", b"a picture");
        let now = d.this_sitting().unwrap();
        assert_eq!(d.shared_tile_local(&now, "album", "late"), None, "from the last sitting");
        d.lock(Why::Asked);
    }
}
