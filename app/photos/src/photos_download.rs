//! Photos' part of "Download everything" (accounts.md, Closing an account):
//! every original as it was given, under its own name and date. A photo in an
//! album is in the album's folder, in each of them if it is in several; one
//! in none in its year's and month's; Hidden and Trash have their own. A
//! photo edited has its edited picture beside it. Shared albums have a folder
//! each. What the library says of them (captions, places, edits) goes with
//! the account's other files, as it is stored.
use crate::photos_albums::{extension, PhotosAlbumsExt};
use crate::photos::{library_of, Store};
use commonty_accounts_core::access::Service;
use commonty_accounts_core::log::Key;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::download::Out;
use commonty_app_device::signin::Speak;
use commonty_app_org::prelude::*;
use commonty_photos_core::library::Item;
use commonty_photos_store::library::{first_bytes, screen_name};
use commonty_photos_store::{Blobs, Photos};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

const ORIGINALS: &str = "photos/o/";

pub fn download(device: &Device, out: &mut Out) {
    let stored = match Store(device).list("photos/") {
        Ok(l) => l,
        Err(e) => return out.missing("Photos", &e),
    };
    let mut own = HashMap::new();
    if !stored.is_empty() {
        own = library(device, &stored, out);
    }
    shared(device, &own, out);
}

// the person's own library; where each photo is now, by its entry
fn library(device: &Device, stored: &[(String, String)], out: &mut Out) -> HashMap<Key, (String, PathBuf)> {
    let b = Store(device);
    let read = library_of(device).and_then(|p| {
        let mut lib = p.write().unwrap_or_else(|e| e.into_inner());
        let fresh = lib.refresh(&b);
        let l = lib.library();
        let albums: Vec<(String, Vec<Key>)> = l.albums.values().map(|a| (a.name.clone(), a.items.clone())).collect();
        Ok((l.items.values().cloned().collect::<Vec<Item>>(), albums, lib.unread(), fresh))
    });
    let (items, albums) = match read {
        Ok((items, albums, unread, fresh)) => {
            if let Err(e) = fresh { out.missing("What changed in Photos lately", &e); }
            if unread > 0 { out.missing("Photos", &format!("{unread} of its records could not be read: those photos are in Photos/Without a name")); }
            (items, albums)
        }
        Err(e) => {
            out.missing("The names, dates and albums of Photos", &e);
            (vec![], vec![])
        }
    };
    let mut at: HashMap<Key, (String, PathBuf)> = HashMap::new();
    let mut used = HashSet::new();
    for i in &items {
        used.insert(format!("{ORIGINALS}{}", i.content));
        let name = if i.name.trim().is_empty() { format!("{}.{}", hex::encode(&i.id[..6]), i.kind) } else { i.name.clone() };
        let (year, month) = month_of(i);
        let mut places: Vec<Vec<&str>> = match (i.trashed.is_some(), i.hidden) {
            (true, _) => vec![vec!["Photos", "Trash"]],
            (_, true) => vec![vec!["Photos", "Hidden"]],
            _ => albums.iter().filter(|(_, ids)| ids.contains(&i.id)).map(|(n, _)| vec!["Photos", "Albums", n.as_str()]).collect(),
        };
        if places.is_empty() { places.push(vec!["Photos", &year, &month]); }
        let first = places.remove(0);
        let Some(path) = out.file(&first, &name, Some(i.taken), &mut |w| Photos::original_to(&b, &i.content, w)) else {
            // the picture made from it for the screen may still read
            let less = format!("{} (smaller picture).jpg", stem(&name));
            if let Ok(jpeg) = b.get(&screen_name(&i.id)) { out.file(&first, &less, Some(i.taken), &mut |w| w.write_all(&jpeg).map_err(|e| e.to_string())); }
            continue;
        };
        for p in &places { out.also(&path, p, &name, Some(i.taken)); }
        if let Some(recipe) = i.edits.as_ref().filter(|r| !r.is_empty() && i.media != 1) {
            let edited = format!("{} (edited).jpg", stem(&name));
            let from = path.clone();
            let made = out.file(&first, &edited, Some(i.taken), &mut |w| {
                let original = std::fs::read(&from).map_err(|e| e.to_string())?;
                w.write_all(&commonty_photos_render::edited(&original, recipe)?).map_err(|e| e.to_string())
            });
            if let Some(made) = made { for p in &places { out.also(&made, p, &edited, Some(i.taken)); } }
        }
        at.insert(i.id, (name, path));
    }
    // originals no entry names: one whose record did not read, say
    for (n, _) in stored.iter().filter(|(n, _)| n.starts_with(ORIGINALS)) {
        out.done(n);
        if used.contains(n) { continue; }
        let content = &n[ORIGINALS.len()..];
        let ext = first_bytes(&mut |at, len| b.get_range(n, at, len)).map(|f| extension(&f)).unwrap_or("bin");
        out.file(&["Photos", "Without a name"], &format!("{content}.{ext}"), None, &mut |w| Photos::original_to(&b, content, w));
    }
    // tiles and pictures for the screen, made from the originals
    for made in ["photos/p/", "photos/s/", "photos/h/"] { out.made(made); }
    at
}

fn stem(name: &str) -> &str { name.rsplit_once('.').map_or(name, |(s, _)| if s.is_empty() { name } else { s }) }

fn month_of(i: &Item) -> (String, String) {
    let m = commonty_photos_core::library::entry(i).month();
    (format!("{:04}", m / 100), format!("{:04}-{:02}", m / 100, m % 100))
}

// every album of every organisation this account may read
fn shared(device: &Device, own: &HashMap<Key, (String, PathBuf)>, out: &mut Out) {
    let asked = (|| Ok::<_, String>((device.account_key()?, device.users()?, device.with_client(|c| Ok(c.device_key()))?, device.org(&Org::List)?)))();
    let (account, users, key, orgs) = match asked {
        Ok(a) => a,
        Err(e) => return out.missing("Shared albums", &e),
    };
    for o in orgs.as_array().into_iter().flatten() {
        let called = o["name"].as_str().unwrap_or("an organisation").to_string();
        let what = format!("Shared albums of {called}");
        let record = match (o["error"].as_str(), o["id"].as_str().map(commonty_accounts::users::hex32)) {
            (None, Some(Ok(r))) => r,
            (e, _) => { out.missing(&what, e.unwrap_or("its record does not read")); continue; }
        };
        match users.content_namespaces(&record, Service::Photos, &account, &Speak(key.as_ref())) {
            Ok(found) => for ns in found {
                if let Err(e) = device.shared_download(&ns, &|id| own.get(id).cloned(), out) {
                    // a device signed in after the close is given no shared keys
                    out.missing(&format!("A shared album of {called}"), &format!("{e}. A device of yours that has shown it before can save it"));
                }
            },
            Err(e) => out.missing(&what, &e.to_string()),
        }
    }
}
