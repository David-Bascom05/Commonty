//! Edited photos in shared albums (docs/design/photos-shared-albums.md, An edited photo in
//! an album): an album takes a picture drawn with the edit, a file of its own,
//! and nothing of the original is in it or within its members' reach. The
//! record is commonty_photos_store::drawn.
use crate::photos::{library_of, whole_edit, PhotosExt, Sending, Store};
use crate::photos_albums::{named, parse, PhotosAlbumsExt};
use commonty_accounts_core::access::{allows, Rung, Service, Where};
use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::Device;
use commonty_photos_core::library::Item;
use commonty_photos_store::album::Shared;
use commonty_photos_store::drawn;
use commonty_storage::shared;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

type Key = [u8; 32];

/// What became of one: the edited photo in the library, its entry in the
/// album, and the album's entries of earlier pictures of the same photo, which
/// stay until somebody takes them out
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Saved { pub copy: Key, pub entry: Key, pub before: Vec<Key> }
impl Saved {
    pub fn json(&self) -> Value { json!({ "copy": hex::encode(self.copy), "id": hex::encode(self.entry), "before": self.before.iter().map(hex::encode).collect::<Vec<_>>() }) }
}

/// Save these edited photos of the library to a shared album. `picture` gives
/// each as its members get it: a JPEG drawn with the edit, whole size and
/// upright, asked for one at a time. What else is in the file is left out.
/// All of them are in the album when it returns, or none; the same picture
/// saved again is the same entry. Refused for who may not add there.
pub(crate) fn save(d: &Device, ns: &Namespace, copies: &[Key], picture: &dyn Fn(&Key) -> Result<Vec<u8>, String>) -> Result<Vec<Saved>, String> {
    let (access, account, _) = d.shared_access(ns)?;
    let thing = Where::Thing(Service::Photos, commonty_accounts::users::hex32(&ns.thing)?);
    if !allows(&access, &account, &thing, Rung::Write) { return Err("you may not add to this album".into()); }
    let album = named(ns);
    let (b, lib) = (Store(d), library_of(d)?);
    let (items, fp_key): (Vec<Item>, Key) = {
        let l = lib.read();
        (copies.iter().map(|i| l.get(i, false).filter(|i| i.trashed.is_none()).cloned().ok_or("no such photo")).collect::<Result<_, _>>()?, l.fp_key())
    };
    let earlier = drawn::all(&b, &album)?;
    // as the album was last read: what `before` names may be gone by now
    let there = d.shared_cache_get(&format!("a/{album}")).unwrap_or_default();
    let in_it = |id: &Key| there["entries"].as_array().into_iter().flatten().any(|e| e["id"] == hex::encode(id).as_str());
    let (mut new, mut tiles, mut out) = (Vec::new(), HashMap::new(), Vec::new());
    for copy in &items {
        d.photos_unlocked()?;
        let (item, tile) = drawn::keep(&Sending::new(d), &fp_key, &album, copy, &picture(&copy.id)?, commonty_app_device::device::now() as i64)?;
        let before = earlier.iter().filter(|e| e.copy == hex::encode(copy.id) && e.item.id != item.id && in_it(&e.item.id)).map(|e| e.item.id).collect();
        out.push(Saved { copy: copy.id, entry: item.id, before });
        tiles.insert(item.id, tile);
        new.push(item);
    }
    d.shared_put(ns, true, &[], Some((new, tiles)))?;
    Ok(out)
}

/// Which of these have an edit, and so go into an album only as `save` puts
/// them there; the rest go as they are. One whose edit does not read is an
/// error, never shared without it.
pub(crate) fn apart(d: &Device, ids: &[Key]) -> Result<(Vec<Key>, Vec<Key>), String> {
    let items: Vec<Item> = { let lib = library_of(d)?; let l = lib.read(); ids.iter().map(|i| l.get(i, false).cloned().ok_or("no such photo")).collect::<Result<_, _>>()? };
    let (mut edited, mut plain) = (Vec::new(), Vec::new());
    for i in &items { if whole_edit(d, i)?.is_some() { edited.push(i.id) } else { plain.push(i.id) } }
    Ok((edited, plain))
}

// The one way a picture is drawn for others: #2462's, with no library held
fn picture(d: &Device, id: &Key) -> Result<Vec<u8>, String> {
    let item = library_of(d)?.read().get(id, false).cloned().ok_or("no such photo")?;
    Ok(commonty_photos_store::copies::drawn(&library_of(d)?.read(), &Store(d), d, &item)?.ok_or("this photo has no edit")?.file)
}

/// "Add photos" and the like: each as the person sees it, so an edited one is
/// drawn with its edit
pub(crate) fn add(d: &Device, ns: &Namespace, ids: &[Key]) -> Result<Vec<Saved>, String> {
    let (edited, plain) = apart(d, ids)?;
    let out = if edited.is_empty() { Vec::new() } else { save(d, ns, &edited, &|id| picture(d, id))? };
    if !plain.is_empty() { d.shared_change(ns, true, &plain)?; }
    Ok(out)
}

/// Save's question: the shared albums this photo is in, its own or as a picture
/// drawn of it, where the person may add. As they were last read: nothing is
/// asked of a box
pub(crate) fn albums_of(d: &Device, id: &Key) -> Vec<Value> {
    let (list, id) = (d.shared_cache_get("albums").unwrap_or_default(), hex::encode(id));
    let is_in = |album: &str, v: &Value| {
        let there = |i: &str| v["entries"].as_array().into_iter().flatten().any(|e| e["id"] == i);
        there(&id) || drawn::all(&Store(d), album).unwrap_or_default().iter().any(|p| p.copy == id && there(&hex::encode(p.item.id)))
    };
    list.as_array().into_iter().flatten().filter_map(|a| {
        let album = a["album"].as_str()?;
        let v = d.shared_cache_get(&format!("a/{album}"))?;
        if v["canAdd"] != true || !is_in(album, &v) { return None; }
        let (name, org) = (v["name"].as_str()?, v["orgName"].as_str().unwrap_or_default());
        Some(json!({ "id": album, "name": if v["family"] == true { format!("the {org} library") } else { format!("{name}, with {org}") }, "shared": true }))
    }).collect()
}

/// Which of the albums Save names are shared ones; the rest are the library's
pub(crate) fn shared_of(albums: &Value) -> (Vec<Namespace>, Vec<Value>) {
    let (mut theirs, mut own) = (Vec::new(), Vec::new());
    for a in albums.as_array().into_iter().flatten() {
        match a.as_str().and_then(|a| parse(a).ok()) { Some(ns) => theirs.push(ns), None => own.push(a.clone()) }
    }
    (theirs, own)
}

/// A copy just saved, `said` of it, into these shared albums too. Where one
/// does not take it the copy is in the library all the same, and `unfiled`
/// says why, as for the library's albums
pub(crate) fn file(d: &Device, albums: &[Namespace], said: &mut Value) {
    let Some(id) = said["id"].as_str().and_then(commonty_photos_core::fingerprint::parse) else { return };
    for ns in albums {
        if let Err(e) = save(d, ns, &[id], &|i| picture(d, i)).and_then(|_| d.shared_sync(ns)) { said["unfiled"] = json!(e); }
    }
}

/// The pictures drawn for this album as its entries are made from them, but
/// for those of a photo the person has hidden
pub(crate) fn of_album(d: &Device, ns: &Namespace) -> Result<Vec<(Key, Item)>, String> {
    let hidden = hidden(d, &named(ns))?;
    Ok(drawn::all(&Store(d), &named(ns))?.into_iter().filter(|p| !hidden.contains(&p.item.id)).map(|p| (p.item.id, p.item)).collect())
}

/// The album's entries whose photo the person has hidden since
pub(crate) fn hidden(d: &Device, album: &str) -> Result<Vec<Key>, String> {
    let all = drawn::all(&Store(d), album)?;
    let lib = library_of(d)?;
    let l = lib.read();
    Ok(all.into_iter().filter(|p| commonty_photos_core::fingerprint::parse(&p.copy).and_then(|c| l.library().get(&c)).is_some_and(|i| i.hidden)).map(|p| p.item.id).collect())
}

/// Taken out of the album: what was drawn for it goes with them
pub(crate) fn let_go(d: &Device, ns: &Namespace, ids: &[Key]) {
    for id in ids {
        if let Err(e) = drawn::let_go(&Store(d), &named(ns), id) { eprintln!("photos: a picture drawn for an album is still kept: {e}"); }
    }
}

/// An album was read, `entries` of it. An app from before `photos/drawn/` that
/// changes the album names what members may open without the pictures drawn for
/// it; they are named again, behind the window
pub(crate) fn heard(d: &Device, ns: &Namespace, me: &Key, entries: &[Shared]) {
    match of_album(d, ns) {
        Ok(drawn) if drawn.iter().any(|(id, _)| entries.iter().any(|e| e.id == *id && e.by == *me)) => {}
        Ok(_) => return,
        Err(e) => return eprintln!("photos: what was drawn for an album does not read: {e}"),
    }
    let (ns, mine) = (ns.clone(), entries.iter().filter(|e| e.by == *me).cloned().collect::<Vec<_>>());
    d.behind("photos", move |s| if let Err(e) = open_again(s.device(), &ns, &mine) { eprintln!("photos: whether members can open the edited photos is not known: {e}"); });
}

// where an entry's files are, as the album says it
#[derive(serde::Deserialize)]
struct Files { original: String, screen: String, half: Option<String> }
fn bundles(e: &Shared) -> Result<BTreeSet<Key>, String> {
    let f: Files = serde_json::to_value(e).and_then(serde_json::from_value).map_err(|e| e.to_string())?;
    let mut all = BTreeSet::new();
    for file in [Some(f.original), Some(f.screen), f.half].into_iter().flatten() {
        let file = hex::decode(file).map_err(|e| e.to_string())?;
        all.extend(shared::bundles(&shared::decode(&file).map_err(|e| e.to_string())?.chunks));
    }
    Ok(all)
}

/// The same now, of this account's entries `mine`: whether any was missing. One
/// is asked about, the last drawn: an app that knows of none leaves out all, one
/// that is behind the last
pub(crate) fn open_again(d: &Device, ns: &Namespace, mine: &[Shared]) -> Result<bool, String> {
    // what this device was last told may lack what another of the person's drew
    if !d.view_age().is_some_and(|a| a <= crate::photos_giving::FRESH) { return Ok(false); }
    let (hidden, all) = (hidden(d, &named(ns))?, drawn::all(&Store(d), &named(ns))?);
    let when: HashMap<Key, i64> = all.iter().map(|p| (p.item.id, p.at)).collect();
    let (mut drawn, plain): (Vec<&Shared>, Vec<&Shared>) = mine.iter().partition(|e| when.contains_key(&e.id));
    drawn.retain(|e| !hidden.contains(&e.id));
    drawn.sort_by_key(|e| std::cmp::Reverse(when[&e.id]));
    // a bundle only a drawn picture is in: one a photo of the album is in too
    // is named for that photo, by any app
    let mut others = BTreeSet::new();
    for e in plain { others.extend(bundles(e)?); }
    for e in drawn {
        let Some(one) = bundles(e)?.difference(&others).next().copied() else { continue };
        if d.users()?.content_granted(ns, &e.storage, &one)? { return Ok(false); }
        crate::photos_albums::grant_again(d, ns)?;
        return Ok(true);
    }
    Ok(false)
}
