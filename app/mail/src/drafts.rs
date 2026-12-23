//! Mail's drafts (docs/design/email.md, Drafts): one saved name a draft,
//! `mail/drafts/<id>`, holding who it is to, the subject, the text and the
//! list of attached files; each attached file is kept once, by the hash of
//! its bytes. A draft changed on two devices holds both texts until the
//! person removes one.
use crate::saves::{write_whole, NotSaved, Saves, Stamp};
use commonty_app_core::commands::{DraftFile, DraftText};
use commonty_app_core::message::{self, Attached};
use commonty_app_device::device::Device;
use commonty_storage::client::Client;
use commonty_storage::keys::seal_to;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const NAMES: &str = "mail/drafts/";
// the attached files in storage, and on this device
const STORED: &str = "mail/drafts-files/";

pub(crate) fn saves(app: &Path) -> Saves {
    Saves::new(app, "mail")
}

// a draft's and a file's names come from the window: nothing but these
fn hex_of(s: &str, len: usize) -> Result<&str, String> {
    (s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .then_some(s)
        .ok_or_else(|| "not a draft's".to_string())
}

fn name_of(id: &str) -> Result<String, String> {
    Ok(format!("{NAMES}{}", hex_of(id, 32)?))
}

fn decode(text: &str) -> Option<DraftText> {
    serde_json::from_str(text).ok()
}

fn empty(d: &DraftText) -> bool {
    d.to.trim().is_empty() && d.subject.trim().is_empty() && d.body.trim().is_empty() && d.files.is_empty()
}

fn local_file(app: &Path, hash: &str) -> PathBuf {
    app.join("saves").join("mail-files").join(format!("{hash}.sealed"))
}

/// Works locked, offline and during a sync: on this disk when it returns.
/// `on` is what the window typed it on
pub(crate) fn save(d: &Device, id: &str, text: &DraftText, on: Option<&Stamp>) -> Result<Value, String> {
    for f in &text.files {
        hex_of(&f.hash, 64)?;
    }
    let bytes = serde_json::to_vec(text).map_err(|e| e.to_string())?;
    // locked, the keys kept at the unlock serve
    let _ = d.with_client(|c| {
        crate::saves::keep_keys(&d.dir, c);
        Ok(())
    });
    match saves(&d.dir).save_now(&name_of(id)?, &bytes, on) {
        Ok(stamp) => Ok(json!({ "stamp": stamp })),
        // the window reads it again and shows both
        Err(NotSaved::Changed) => Ok(json!({ "changed": true })),
        Err(e) => Err(e.to_string()),
    }
}

/// Every draft, the newest first
pub(crate) fn list(d: &Device) -> Result<Vec<Value>, String> {
    let s = saves(&d.dir);
    let all = d.with_client(|c| {
        let mut all = Vec::new();
        for name in s.names(c, NAMES)? {
            // one that cannot be read now is left for a later look
            if let Ok(texts) = s.peek(c, &name) {
                all.push((name, texts));
            }
        }
        Ok(all)
    })?;
    let mut rows = Vec::new();
    for (name, texts) in all {
        let Some((text, stamp)) = texts.first() else { continue };
        let Some(t) = decode(text).filter(|t| !empty(t) || texts.len() > 1) else { continue };
        let at = stamp.values().max().copied().unwrap_or(0) / 1000;
        rows.push((at, json!({
            "id": name.strip_prefix(NAMES).unwrap_or_default(),
            "to": t.to, "subject": t.subject, "at": at, "files": t.files.len(), "versions": texts.len(),
        })));
    }
    rows.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    Ok(rows.into_iter().map(|r| r.1).collect())
}

// a text as the window shows it
fn shown(text: &str, stamp: &Stamp) -> Result<Value, String> {
    let t = decode(text).ok_or("this draft cannot be read by this version")?;
    Ok(json!({ "to": t.to, "subject": t.subject, "body": t.body, "files": t.files, "stamp": stamp }))
}

/// The draft as the window opens it, another device's text beside it; none
/// once it was sent or discarded
pub(crate) fn open(d: &Device, id: &str) -> Result<Value, String> {
    let name = name_of(id)?;
    let Some(read) = d.with_client(|c| saves(&d.dir).read(c, &name))? else { return Ok(Value::Null) };
    let mut out = shown(&read.text, &read.stamp)?;
    out["id"] = id.into();
    out["others"] = read
        .others
        .iter()
        .map(|o| {
            let mut v = shown(&o.text, &o.stamp)?;
            v["at"] = o.at.into();
            Ok(v)
        })
        .collect::<Result<Vec<_>, String>>()?
        .into();
    Ok(out)
}

/// Sent, discarded or one version let go, everywhere: what `stamp` stands
/// for; a newer save stays
pub(crate) fn remove(d: &Device, id: &str, stamp: &Stamp) -> Result<(), String> {
    let name = name_of(id)?;
    let s = saves(&d.dir);
    let files = |c: &Client, n: &str| -> Result<Vec<String>, String> { Ok(s.peek(c, n)?.iter().filter_map(|(t, _)| decode(t)).flat_map(|t| t.files).map(|f| f.hash).collect()) };
    let gone: BTreeSet<String> = d.with_client(|c| {
        let had = files(c, &name)?;
        s.remove(c, &name, stamp)?;
        // its files go too, unless another draft has them
        let mut kept = BTreeSet::new();
        for n in s.names(c, NAMES)? {
            kept.extend(files(c, &n)?);
        }
        Ok(had.into_iter().filter(|h| !kept.contains(h)).collect())
    })?;
    for hash in gone {
        let _ = std::fs::remove_file(local_file(&d.dir, &hash));
        let stored = format!("{STORED}{hash}");
        if d.file_exists(&stored)? {
            d.with_client_mut(|c| c.delete(&stored).map(drop).map_err(|e| e.to_string()))?;
        }
    }
    Ok(())
}

/// A picked file kept on this device, for a draft to name
pub(crate) fn keep_file(d: &Device, name: &str, bytes: &[u8]) -> Result<DraftFile, String> {
    let hash = blake3::hash(bytes).to_hex().to_string();
    let key = d.with_client(|c| Ok(c.device_key()))?;
    let sealed = seal_to(&key.seal_public(), bytes).map_err(|e| e.to_string())?;
    write_whole(&local_file(&d.dir, &hash), &sealed).map_err(|e| NotSaved::from(e).to_string())?;
    let name = message::safe_file_name(name);
    Ok(DraftFile { mime: message::mime_for(&name).into(), size: bytes.len() as u64, name, hash })
}

/// An attached file's bytes, from this device or storage
fn bytes_of(d: &Device, hash: &str) -> Result<Vec<u8>, String> {
    let hash = hex_of(hash, 64)?;
    let file = local_file(&d.dir, hash);
    let key = d.with_client(|c| Ok(c.device_key()))?;
    let bytes = match std::fs::read(&file).ok().and_then(|b| key.unseal(&b).ok()) {
        Some(b) => b,
        None => d.get_file(&format!("{STORED}{hash}")).map_err(|e| {
            eprintln!("mail: an attached file is not here: {e}");
            "an attached file has not reached this device yet".to_string()
        })?,
    };
    (blake3::hash(&bytes).to_hex().as_str() == hash).then_some(bytes).ok_or_else(|| "an attached file was changed".to_string())
}

/// A draft's files as they go into a message
pub(crate) fn attached(d: &Device, files: &[DraftFile]) -> Result<Vec<Attached>, String> {
    files
        .iter()
        .map(|f| {
            let name = message::safe_file_name(&f.name);
            Ok(Attached { mime: message::mime_for(&name).into(), name, bytes: bytes_of(d, &f.hash)? })
        })
        .collect()
}

/// What this device saved goes to storage, and what others saved comes in
pub(crate) fn push(app: &Path, c: &mut Client) -> Result<(), String> {
    crate::saves::keep_keys(app, c);
    let s = saves(app);
    // the files first: a draft names none that is not there
    let key = c.device_key();
    let mut put = false;
    for hash in s.texts_here(c).iter().filter_map(|t| decode(t)).flat_map(|t| t.files).map(|f| f.hash) {
        let stored = format!("{STORED}{hash}");
        if hex_of(&hash, 64).is_err() || c.resolve(&stored).is_ok() {
            continue;
        }
        let Some(bytes) = std::fs::read(local_file(app, &hash)).ok().and_then(|b| key.unseal(&b).ok()) else { continue };
        c.put(&stored, &bytes).map_err(|e| e.to_string())?;
        put = true;
    }
    if put {
        c.save().map_err(|e| e.to_string())?;
    }
    s.push(c)
}

/// The draft the window has open, and where in it: opened again after a lock
/// or a restart. None once the person leaves it
pub(crate) fn keep_open(app: &Path, open: Option<&Value>) -> Result<(), String> {
    let file = app.join("saves").join("mail-open.json");
    match open {
        Some(v) => write_whole(&file, v.to_string().as_bytes()).map_err(|e| NotSaved::from(e).to_string()),
        None => match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
    }
}

pub(crate) fn last_open(app: &Path) -> Value {
    std::fs::read(app.join("saves").join("mail-open.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}
