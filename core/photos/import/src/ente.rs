//! The old system's Ente library (photos.md, Import). Without its key:
//! each file's title, dates and content hash, from the check that rescued
//! the originals (`results.jsonl`), matched to the files by their bytes.
//! With the owner's master key, given by the person in the import screen
//! and never kept: albums and their members, favourites, captions and
//! places too, opened from the database dump with libsodium's boxes.
use crate::secretstream;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use crypto_secretbox::aead::{Aead, KeyInit};
use crypto_secretbox::XSalsa20Poly1305;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

/// One file as the rescue's check recorded it.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub file_id: String,
    pub owner: String,
    pub title: String,
    // seconds
    pub taken: Option<i64>,
    pub modified: Option<i64>,
    pub sha256: String,
}

#[derive(Deserialize)]
struct Raw {
    file_id: String,
    #[serde(default)]
    owner: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(rename = "creationTime", default)]
    creation: Option<i64>,
    #[serde(rename = "modificationTime", default)]
    modification: Option<i64>,
    #[serde(default)]
    file_sha256: Option<String>,
}

/// The rescue's records by content hash (sha256, hex). A line that does
/// not read is an error, not a gap.
pub fn manifest(jsonl: &[u8]) -> Result<BTreeMap<String, Record>, String> {
    let mut out = BTreeMap::new();
    for (n, line) in jsonl.split(|b| *b == b'\n').enumerate() {
        if line.iter().all(u8::is_ascii_whitespace) { continue; }
        let r: Raw = serde_json::from_slice(line).map_err(|e| format!("line {}: {e}", n + 1))?;
        let Some(sha) = r.file_sha256.map(|s| s.to_ascii_lowercase()) else { continue };
        out.insert(sha.clone(), Record {
            file_id: r.file_id, owner: r.owner, title: r.title.unwrap_or_default(),
            taken: r.creation.map(|us| us.div_euclid(1_000_000)), modified: r.modification.map(|us| us.div_euclid(1_000_000)), sha256: sha,
        });
    }
    Ok(out)
}

/// What the key opens, by Ente's file id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opened {
    pub albums: BTreeMap<String, Vec<String>>,
    pub favourites: BTreeSet<String>,
    pub details: BTreeMap<String, Details>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    pub title: Option<String>,
    pub taken: Option<i64>,
    pub modified: Option<i64>,
    pub place: Option<(f64, f64)>,
    pub caption: Option<String>,
}

// a table of the dump: its columns, then its rows
type Table = (Vec<String>, Vec<Vec<Option<String>>>);

// PostgreSQL's COPY text: tab-separated, \N for nothing, backslash escapes
fn unescape(field: &str) -> Option<String> {
    if field == "\\N" { return None; }
    let mut out = String::with_capacity(field.len());
    let mut it = field.chars();
    while let Some(c) = it.next() {
        if c != '\\' { out.push(c); continue; }
        match it.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('v') => out.push('\u{b}'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    Some(out)
}

fn tables(dump: &str, want: &[&str]) -> BTreeMap<String, Table> {
    let mut out: BTreeMap<String, Table> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in dump.lines() {
        if let Some(name) = &current {
            if line == "\\." { current = None; continue; }
            let row = line.split('\t').map(unescape).collect();
            if let Some(t) = out.get_mut(name) { t.1.push(row); }
            continue;
        }
        let Some(rest) = line.strip_prefix("COPY public.") else { continue };
        let Some((name, cols)) = rest.split_once(" (") else { continue };
        if !want.contains(&name) { continue; }
        let Some((cols, _)) = cols.split_once(')') else { continue };
        out.insert(name.to_string(), (cols.split(", ").map(str::to_string).collect(), Vec::new()));
        current = Some(name.to_string());
    }
    out
}

fn rows<'a>(t: Option<&'a Table>) -> impl Iterator<Item = BTreeMap<&'a str, Option<&'a str>>> {
    t.into_iter().flat_map(|(cols, rows)| rows.iter().map(move |r| cols.iter().map(String::as_str).zip(r.iter().map(|v| v.as_deref())).collect()))
}

fn b64(v: Option<&str>) -> Result<Vec<u8>, String> { B64.decode(v.ok_or("a missing field")?).map_err(|e| e.to_string()) }

// libsodium's crypto_secretbox_open
fn open_box(sealed: &[u8], nonce: &[u8], key: &[u8; 32]) -> Result<Zeroizing<Vec<u8>>, String> {
    let nonce: &[u8; 24] = nonce.try_into().map_err(|_| "a box nonce is 24 bytes")?;
    XSalsa20Poly1305::new(key.into()).decrypt(nonce.into(), sealed).map(Zeroizing::new).map_err(|_| "a box that does not open with this key".to_string())
}

fn key32(k: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
    Ok(Zeroizing::new(k.try_into().map_err(|_| "a key is 32 bytes")?))
}

#[derive(Deserialize)]
struct Sealed { data: String, header: String }
#[derive(Deserialize)]
struct Meta {
    title: Option<String>,
    #[serde(rename = "creationTime")]
    creation: Option<i64>,
    #[serde(rename = "modificationTime")]
    modification: Option<i64>,
    latitude: Option<f64>,
    longitude: Option<f64>,
}
#[derive(Deserialize, Default)]
struct PublicMagic {
    caption: Option<String>,
    #[serde(rename = "editedName")]
    edited_name: Option<String>,
    lat: Option<f64>,
    long: Option<f64>,
}

fn place(lat: Option<f64>, lon: Option<f64>) -> Option<(f64, f64)> {
    match (lat, lon) {
        // Ente writes 0, 0 for none
        (Some(a), Some(o)) if (a, o) != (0.0, 0.0) && (-90.0..=90.0).contains(&a) && (-180.0..=180.0).contains(&o) => Some((a, o)),
        _ => None,
    }
}

/// Open the dump (zstd-compressed or plain) with `owner`'s master key: the
/// owner's own albums (deleted ones left out), favourites, and each file's
/// details. A key that opens none of the owner's albums is refused, so a
/// wrong key never reads as an empty library.
pub fn open(dump: &[u8], owner: &str, master_key: &[u8]) -> Result<Opened, String> {
    let master = key32(master_key)?;
    let plain = if dump.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Zeroizing::new(zstd::stream::decode_all(dump).map_err(|e| format!("the dump does not decompress: {e}"))?)
    } else {
        Zeroizing::new(dump.to_vec())
    };
    let text = std::str::from_utf8(&plain).map_err(|_| "the dump is not text")?;
    let t = tables(text, &["collections", "collection_files", "files"]);
    let mut keys: BTreeMap<String, (Zeroizing<[u8; 32]>, String, String)> = BTreeMap::new();
    let (mut tried, mut opened_any) = (0, false);
    for c in rows(t.get("collections")) {
        if c.get("owner_id").copied().flatten() != Some(owner) || c.get("is_deleted").copied().flatten() == Some("t") { continue; }
        tried += 1;
        let Ok(k) = open_box(&b64(c.get("encrypted_key").copied().flatten())?, &b64(c.get("key_decryption_nonce").copied().flatten())?, &master) else { continue };
        opened_any = true;
        let k = key32(&k)?;
        let name = match (c.get("encrypted_name").copied().flatten(), c.get("name_decryption_nonce").copied().flatten()) {
            (Some(n), Some(nonce)) => String::from_utf8_lossy(&open_box(&b64(Some(n))?, &b64(Some(nonce))?, &k)?).into_owned(),
            _ => c.get("name").copied().flatten().unwrap_or_default().to_string(),
        };
        let kind = c.get("type").copied().flatten().unwrap_or_default().to_string();
        keys.insert(c.get("collection_id").copied().flatten().unwrap_or_default().to_string(), (k, kind, name));
    }
    if tried > 0 && !opened_any { return Err("that key opens none of this library's albums: is it the master key?".into()); }
    let mut out = Opened::default();
    let mut file_keys: BTreeMap<String, Zeroizing<[u8; 32]>> = BTreeMap::new();
    for cf in rows(t.get("collection_files")) {
        if cf.get("is_deleted").copied().flatten() == Some("t") { continue; }
        let Some((ck, kind, name)) = cf.get("collection_id").copied().flatten().and_then(|c| keys.get(c)) else { continue };
        let fid = cf.get("file_id").copied().flatten().unwrap_or_default().to_string();
        let fk = key32(&open_box(&b64(cf.get("encrypted_key").copied().flatten())?, &b64(cf.get("key_decryption_nonce").copied().flatten())?, ck)?)?;
        match kind.as_str() {
            "favorites" => { out.favourites.insert(fid.clone()); }
            "album" => out.albums.entry(name.clone()).or_default().push(fid.clone()),
            _ => {}
        }
        file_keys.insert(fid, fk);
    }
    for f in rows(t.get("files")) {
        let fid = f.get("file_id").copied().flatten().unwrap_or_default().to_string();
        let Some(fk) = file_keys.get(&fid) else { continue };
        let mut d = Details::default();
        if let (Some(h), Some(m)) = (f.get("metadata_decryption_header").copied().flatten(), f.get("encrypted_metadata").copied().flatten()) {
            let meta: Meta = serde_json::from_slice(&secretstream::open_one(fk, &b64(Some(h))?, &b64(Some(m))?)?).map_err(|e| format!("file {fid}'s details: {e}"))?;
            d.title = meta.title;
            d.taken = meta.creation.map(|us| us.div_euclid(1_000_000));
            d.modified = meta.modification.map(|us| us.div_euclid(1_000_000));
            d.place = place(meta.latitude, meta.longitude);
        }
        if let Some(p) = f.get("pub_magic_metadata").copied().flatten() {
            let s: Sealed = serde_json::from_str(p).map_err(|e| format!("file {fid}'s public details: {e}"))?;
            let m: PublicMagic = serde_json::from_slice(&secretstream::open_one(fk, &b64(Some(&s.header))?, &b64(Some(&s.data))?)?).unwrap_or_default();
            d.caption = m.caption.filter(|c| !c.trim().is_empty());
            if let Some(n) = m.edited_name { d.title = Some(n); }
            if let Some(pl) = place(m.lat, m.long) { d.place = Some(pl); }
        }
        out.details.insert(fid, d);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = include_str!("../tests/ente-dump.sql");
    const OWNER: &str = "1000000000000001";

    #[test]
    fn the_key_opens_albums_favourites_captions_and_places() {
        let o = open(DUMP.as_bytes(), OWNER, &[9; 32]).unwrap();
        assert_eq!(o.albums, BTreeMap::from([("Birthday 90".to_string(), vec!["5001".to_string(), "5002".to_string()])]), "the deleted album and another's are left out");
        assert_eq!(o.favourites, BTreeSet::from(["5001".to_string()]));
        let d = &o.details["5001"];
        assert_eq!(d.title.as_deref(), Some("IMG_0001.JPG"));
        assert_eq!((d.taken, d.modified), (Some(1_665_117_712), Some(1_665_126_724)));
        assert_eq!(d.place, Some((10.5, 20.25)));
        assert_eq!(d.caption.as_deref(), Some("The long walk\twith a tab"));
        let v = &o.details["5002"];
        assert_eq!((v.title.as_deref(), v.place, v.caption.as_deref()), (Some("clip.mp4"), None, None));
        // compressed as Ente's dump is
        let z = zstd::stream::encode_all(DUMP.as_bytes(), 3).unwrap();
        assert_eq!(open(&z, OWNER, &[9; 32]).unwrap(), o);
    }

    #[test]
    fn a_wrong_key_is_refused_not_an_empty_library() {
        assert!(open(DUMP.as_bytes(), OWNER, &[8; 32]).unwrap_err().contains("master key"));
        assert!(open(DUMP.as_bytes(), OWNER, &[9; 31]).is_err());
        // another owner's library: nothing of theirs opens, nothing of ours shows
        let other = open(DUMP.as_bytes(), "2000000000000002", &[9; 32]).unwrap();
        assert!(other.albums.values().all(|v| v.is_empty()) && other.details.is_empty());
    }

    #[test]
    fn the_rescue_records_read_without_any_key() {
        let m = manifest(include_bytes!("../tests/ente-results.jsonl")).unwrap();
        assert_eq!(m.len(), 2);
        let r = m.values().find(|r| r.file_id == "5001").unwrap();
        assert_eq!((r.title.as_str(), r.taken, r.modified), ("IMG_0001.JPG", Some(1_665_117_712), Some(1_665_126_724)));
        assert!(manifest(b"{not json").is_err());
    }

    #[test]
    fn copy_fields_unescape() {
        assert_eq!(unescape("\\N"), None);
        assert_eq!(unescape("a\\tb\\\\c\\nd").as_deref(), Some("a\tb\\c\nd"));
    }
}
