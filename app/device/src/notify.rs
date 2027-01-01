//! This phone's notify-only key (docs/design/feed.md, Notify-only key). Made
//! by the unlocked app for the device key it has now, and kept with the
//! preview keys of the shared spaces it follows in a store the keystore opens
//! without the person (Notify.kt), so a locked app can say "New mail from
//! Ann" or "Ann added 3 photos to Family". A new device key makes a new
//! notify key; a device taken out of its account forgets it. Settings, This
//! device, Lock screen turns each service's previews off: its keys leave the
//! store, and the phone says the topic alone.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]
use commonty_app_core::settings::{Settings, PREVIEW_SERVICES as SERVICES};
use commonty_feed::notify;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

/// preview keys kept at most: one a shared space
const MOST_PREVIEWS: usize = 512;

fn service_of(prefix: &str) -> Option<&str> {
    prefix.strip_prefix("s/")?.split('/').nth(1)
}

fn hex32(s: &str) -> Option<[u8; 32]> {
    hex::decode(s).ok()?.try_into().ok()
}

/// What the store holds: the notify key for `device`, the services with
/// previews on, and a preview key for each shared space of those services,
/// those from `shared` (as followed now) first, then those kept before (a
/// space not followed this run, its key unchanged); never one of a service
/// turned off
/// What a phone keeps of a shared space for its previews: the space's name
/// as shown here, and each member's note-signing key (hex) with their name,
/// as the space's signed entries say (photos_albums.rs)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub name: String,
    pub authors: BTreeMap<String, String>,
}

pub fn store(device: &[u8; 32], secret: &[u8; 32], settings: &Settings, shared: &BTreeMap<String, Zeroizing<[u8; 32]>>, names: &BTreeMap<String, Names>, kept: &Value) -> Value {
    let public = notify::public(secret).map(hex::encode).unwrap_or_default();
    let services: Vec<&str> = SERVICES.iter().copied().filter(|s| settings.preview_on(s)).collect();
    let mut previews: Vec<Value> = Vec::new();
    let mut spaces = std::collections::BTreeSet::new();
    for (prefix, seed) in shared {
        let Some(service) = service_of(prefix).filter(|s| services.contains(s)) else { continue };
        let p = notify::preview_secret(seed, prefix);
        let Some(pp) = notify::public(&p) else { continue };
        let space = hex::encode(crate::feed::space_id(prefix));
        spaces.insert(space.clone());
        // the names learned this run, else those kept for the space before
        let before = kept["previews"].as_array().into_iter().flatten().find(|x| x["space"].as_str() == Some(space.as_str()));
        let (name, authors) = match names.get(prefix) {
            Some(n) => (json!(n.name), json!(n.authors)),
            None => (before.map_or(json!(""), |b| b["name"].clone()), before.map_or(json!({}), |b| b["authors"].clone())),
        };
        previews.push(json!({ "space": space, "id": hex::encode(notify::key_id(&pp)), "secret": hex::encode(*p), "public": hex::encode(pp),
            "service": service, "name": name, "authors": authors }));
    }
    if kept["device"].as_str() == Some(hex::encode(device).as_str()) {
        for p in kept["previews"].as_array().into_iter().flatten() {
            let fresh = p["space"].as_str().is_some_and(|s| !spaces.contains(s));
            if fresh && p["service"].as_str().is_some_and(|s| services.contains(&s)) && previews.len() < MOST_PREVIEWS {
                previews.push(p.clone());
            }
        }
    }
    // a space whose news the person turned off says nothing (Notify.kt)
    for p in &mut previews {
        let says = match (p["service"].as_str(), p["space"].as_str()) { (Some(s), Some(space)) => settings.says_of(s, space), _ => true };
        p["quiet"] = json!(!says);
    }
    json!({ "device": hex::encode(device), "secret": hex::encode(secret), "public": public, "services": services, "previews": previews })
}

/// the notify secret kept for `device`, if any
pub fn kept_secret(device: &[u8; 32], kept: &Value) -> Option<Zeroizing<[u8; 32]>> {
    if kept["device"].as_str() != Some(hex::encode(device).as_str()) {
        return None;
    }
    let s = Zeroizing::new(hex32(kept["secret"].as_str()?)?);
    notify::public(&s).map(|_| s)
}

#[cfg(target_os = "android")]
mod phone {
    use super::*;
    use std::sync::Mutex;

    // the device key the store was last made for, and the notify key's public half
    static LAST: Mutex<Option<([u8; 32], String)>> = Mutex::new(None);
    // each shared space's names, as last read (set_names)
    static NAMES: Mutex<BTreeMap<String, Names>> = Mutex::new(BTreeMap::new());

    /// A space's name and its members' note keys, as an album was just read
    pub fn set_names(prefix: String, names: Names) {
        NAMES.lock().unwrap_or_else(|e| e.into_inner()).insert(prefix, names);
    }

    /// The store brought up to date for `device`: a notify key made when
    /// there is none for it, the preview keys of `shared` for the services
    /// turned on. The notify key's public half, hex, as the Workers take it
    pub fn refresh(device: &[u8; 32], settings: &Settings, shared: &BTreeMap<String, Zeroizing<[u8; 32]>>) -> Option<String> {
        let kept = crate::android::notify_read();
        let secret = kept_secret(device, &kept).unwrap_or_else(|| notify::generate().0);
        let names = NAMES.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let want = store(device, &secret, settings, shared, &names, &kept);
        if want != kept {
            if let Err(e) = crate::android::notify_keep(&want.to_string()) {
                eprintln!("notify: not kept: {e}");
                return None;
            }
        }
        let public = want["public"].as_str()?.to_string();
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((*device, public.clone()));
        Some(public)
    }

    /// The same for the device the store was last made for (a setting or
    /// the shared spaces changed); nothing before the first refresh
    pub fn again(settings: &Settings, shared: &BTreeMap<String, Zeroizing<[u8; 32]>>) {
        let last = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some((device, _)) = last {
            refresh(&device, settings, shared);
        }
    }

    /// The notify key's public half, for a service whose previews are on
    pub fn public_for(service: &str, on: &dyn Fn(&str) -> bool) -> Option<String> {
        on(service).then(|| LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, p)| p.clone())).flatten()
    }

    /// The device left its account: the notify key and every preview key go
    pub fn forget() {
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Err(e) = crate::android::notify_keep("") {
            eprintln!("notify: not forgotten: {e}");
        }
    }
}

#[cfg(target_os = "android")]
pub use phone::{again, forget, public_for, refresh, set_names};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_store_keeps_preview_keys_only_for_services_turned_on() {
        let device = [1u8; 32];
        let (secret, public) = notify::generate();
        let album = format!("s/{}/photos/{}/", "ab".repeat(32), "cd".repeat(32));
        let files = format!("s/{}/files/{}/", "ab".repeat(32), "ef".repeat(32));
        let shared: BTreeMap<_, _> = [(album.clone(), Zeroizing::new([7u8; 32])), (files, Zeroizing::new([8u8; 32]))].into();
        let names: BTreeMap<_, _> = [(album.clone(), Names { name: "Family".into(), authors: [("04ab".to_string(), "ann".to_string())].into() })].into();
        let all = store(&device, &secret, &Settings::default(), &shared, &names, &Value::Null);
        assert_eq!(all["public"], hex::encode(public));
        assert_eq!(all["services"], json!(["mail", "photos"]));
        let previews = all["previews"].as_array().unwrap();
        assert_eq!(previews.len(), 1, "files sends no previews yet");
        // the key a member's app seals to is the one kept
        let p = notify::preview_secret(&[7u8; 32], &album);
        assert_eq!(previews[0]["secret"], hex::encode(*p));
        assert_eq!(previews[0]["id"], hex::encode(notify::key_id(&notify::public(&p).unwrap())));
        assert_eq!(kept_secret(&device, &all).as_deref(), Some(&*secret));
        assert!(kept_secret(&[2u8; 32], &all).is_none(), "a new device key, a new notify key");
        let mut no_photos = Settings::default();
        no_photos.set("previews", &json!({ "photos": false })).unwrap();
        // photos off: no photo keys; a space not followed this run is kept
        let off = store(&device, &secret, &no_photos, &shared, &names, &all);
        assert_eq!(off["services"], json!(["mail"]));
        assert!(off["previews"].as_array().unwrap().is_empty());
        let kept = store(&device, &secret, &Settings::default(), &BTreeMap::new(), &BTreeMap::new(), &all);
        assert_eq!(kept["previews"], all["previews"]);
        // a new epoch's key for the same space takes the old one's place
        let moved: BTreeMap<_, _> = [(album.clone(), Zeroizing::new([9u8; 32]))].into();
        let next = store(&device, &secret, &Settings::default(), &moved, &BTreeMap::new(), &all);
        let previews = next["previews"].as_array().unwrap();
        assert_eq!(previews.len(), 1);
        assert_eq!(previews[0]["secret"], hex::encode(*notify::preview_secret(&[9u8; 32], &album)));
        // the names stay with the space when nothing new was read of it
        assert_eq!(previews[0]["name"], "Family");
        assert_eq!(previews[0]["authors"]["04ab"], "ann");
        // an album whose news is turned off is quiet, also one not followed
        // this run; the others are not
        let mut muted = Settings::default();
        muted.set("notes", &json!({ format!("photos:{}", &all["previews"][0]["space"].as_str().unwrap()[..32]): false })).unwrap();
        assert_eq!(all["previews"][0]["quiet"], false);
        for shared in [&shared, &BTreeMap::new()] {
            assert_eq!(store(&device, &secret, &muted, shared, &names, &all)["previews"][0]["quiet"], true);
        }
        // another device's store keeps nothing of the old one
        let other = store(&[2u8; 32], &secret, &Settings::default(), &BTreeMap::new(), &BTreeMap::new(), &all);
        assert!(other["previews"].as_array().unwrap().is_empty());
    }
}
