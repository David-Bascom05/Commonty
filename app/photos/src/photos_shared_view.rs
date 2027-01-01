//! One photo of a shared album as the library's own viewer shows it
//! (docs/design/photos-shared-albums.md, A shared photo): its details, its original's own
//! pixels for the zoom, and saved to the person's own Photos.
use crate::photos::{library_of, zoomed, Bring, PhotosExt};
use crate::photos_albums::{named, parse, PhotosAlbumsExt};
use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::Device;
use commonty_photos_store::album::Shared;
use commonty_photos_store::library::{Added, Given, Upload};
use serde_json::{json, Value};

type Key = [u8; 32];

fn id_of(action: &Value) -> Result<Key, String> {
    action["id"].as_str().and_then(commonty_photos_core::fingerprint::parse).ok_or_else(|| "no such picture".into())
}

// another photo than any of the library's, whatever its adder called it
fn under(album: &str, id: &Key) -> Key { *blake3::hash(&[b"shared album's photo".as_slice(), album.as_bytes(), id].concat()).as_bytes() }

/// What is shown of how it was taken: what the camera was set to, and
/// nothing of where (photos-shared-albums.md, A shared photo)
fn shown(e: &Shared, original: Option<&[u8]>) -> Value {
    let mut d = json!({ "taken": e.taken, "width": e.width, "height": e.height, "media": e.media });
    if let Some(o) = original {
        d["bytes"] = json!(o.len());
        d["camera"] = json!(commonty_photos_core::exif::read(o).camera);
        d["shot"] = json!(commonty_photos_core::exif::shot(o));
    }
    d
}

/// The window's requests for one shared photo (sharedphoto.js)
pub(crate) fn asked(d: &Device, action: &Value) -> Result<Value, String> {
    let ns = parse(action["album"].as_str().unwrap_or_default())?;
    let album = named(&ns);
    let id = id_of(action)?;
    match action["do"].as_str().unwrap_or_default() {
        // read from the original, so only once the details are looked at
        "sharedDetails" => {
            let (e, _) = d.shared_entry(&ns, &id)?;
            let original = if e.media == 1 { None } else { Some(d.shared_original(&album, &hex::encode(id))?.1) };
            Ok(shown(&e, original.as_deref()))
        }
        "sharedDeep" => {
            let deep = zoomed(d)?.of(&under(&album, &id),
                || commonty_photos_render::Deep::open(&d.shared_original(&album, &hex::encode(id))?.1),
                || d.photos_unlocked().is_ok())?;
            let (width, height) = deep.size();
            Ok(json!({ "width": width, "height": height }))
        }
        "sharedDeepDone" => {
            zoomed(d)?.leave(&under(&album, &id));
            Ok(json!({ "ok": true }))
        }
        "sharedSave" => save(d, &ns, &album, &id),
        _ => Err("not a Photos request".into()),
    }
}

/// A piece of the original zoomed into: "<level>/<column>-<row>/<id>"
pub(crate) fn piece(d: &Device, album: &str, rest: &str) -> Result<Vec<u8>, String> {
    let no = || "no such picture".to_string();
    let mut at = rest.splitn(3, '/');
    let level = at.next().and_then(|l| l.parse().ok()).ok_or_else(no)?;
    let (c, r) = at.next().and_then(|p| p.split_once('-')).and_then(|(c, r)| Some((c.parse().ok()?, r.parse().ok()?))).ok_or_else(no)?;
    let id = at.next().and_then(commonty_photos_core::fingerprint::parse).ok_or_else(no)?;
    zoomed(d)?.held(&under(album, &id)).ok_or_else(no)?.piece(level, c, r)
}

// A copy in the person's own library, byte for byte as its adder took it. Its
// id is made from the library's own key, so that saved twice, or on two
// devices, it is one photo, and no box sees that it came from the album
fn save(d: &Device, ns: &Namespace, album: &str, id: &Key) -> Result<Value, String> {
    let (e, _) = d.shared_entry(ns, id)?;
    let (name, bytes) = d.shared_original(album, &hex::encode(id))?;
    if cfg!(target_os = "android") && bytes.len() as u64 > crate::photos::MOST_ON_A_PHONE { return Err(crate::photos::TOO_LARGE_ON_A_PHONE.into()); }
    let own = *blake3::keyed_hash(&library_of(d)?.read().fp_key(), &under(album, id)).as_bytes();
    let given = Given { taken: Some(e.taken), id: Some(own), ..Default::default() };
    let up = Upload { name, bytes, from: Some("shared".into()), modified: e.taken, given };
    let (mut all, _) = d.photos_bring(vec![Bring::Whole(up)])?;
    match all.pop().ok_or("nothing saved")?.0 {
        // there already, in Trash perhaps: nothing is taken out of it unasked
        Added::Entry { id, .. } => {
            let trashed = library_of(d)?.read().get(&id, true).is_some_and(|i| i.trashed.is_some());
            Ok(json!({ "id": hex::encode(id), "trashed": trashed }))
        }
        Added::Failed(e) => Err(e),
    }
}
