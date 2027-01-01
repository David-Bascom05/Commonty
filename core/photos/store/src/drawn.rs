//! The pictures a shared album has of edited photos (docs/design/photos-shared-albums.md, An
//! edited photo in an album). Each is a file of its own in the account's
//! storage, drawn with the edit, never the photo's original; its record,
//! `photos/drawn/<album>/<id>`, says which photo of the library it was drawn
//! from. That is the account's alone: no member is told. One never changes:
//! another edit is another picture, beside it.
use crate::library::{half_name, original, screen_name, CODECS};
use crate::Blobs;
use commonty_photos_core::library::Item;
use commonty_photos_core::{exif, fingerprint, kept};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::Cursor;

type Id = [u8; 32];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawn {
    // the edited photo in the person's library, by its id in hex
    pub copy: String,
    // the picture, as the album's entry is made from it
    pub item: Item,
    // when it was drawn
    pub at: i64,
    // what a later version keeps here
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

fn folder(album: &str) -> String { format!("photos/drawn/{}/", &blake3::hash(album.as_bytes()).to_hex()[..32]) }
fn name(album: &str, id: &Id) -> String { format!("{}{}", folder(album), hex::encode(id)) }

// The same picture of the same photo is one entry, however often it is saved.
// Made with a key no member and no box has, so it tells nobody that two
// albums have one photo
fn id_of(fp_key: &Id, album: &str, copy: &Id, picture: &[u8]) -> Id {
    *blake3::keyed_hash(fp_key, &[b"a shared album's drawn photo".as_slice(), album.as_bytes(), copy, blake3::hash(picture).as_bytes()].concat()).as_bytes()
}

/// A JPEG with its picture and colour profile alone: no place, no camera, no
/// small picture inside, no words, and nothing after its end.
pub fn bare(jpeg: &[u8]) -> Result<Vec<u8>, String> {
    let bad = || "not a JPEG that can be shared".to_string();
    if !jpeg.starts_with(&[0xff, 0xd8]) { return Err(bad()); }
    let (mut out, mut at) = (vec![0xff, 0xd8], 2);
    loop {
        if jpeg.get(at) != Some(&0xff) { return Err(bad()); }
        let m = *jpeg.get(at + 1).ok_or_else(bad)?;
        match m {
            0xff => { at += 1; continue; }
            0xd9 => { out.extend([0xff, 0xd9]); return Ok(out); }
            0x00 | 0x01 | 0xd0..=0xd8 => return Err(bad()),
            _ => {}
        }
        let len = jpeg.get(at + 2..at + 4).map(|l| usize::from(u16::from_be_bytes([l[0], l[1]]))).filter(|l| *l >= 2).ok_or_else(bad)?;
        let part = jpeg.get(at..at + 2 + len).ok_or_else(bad)?;
        let shows = match m {
            0xe2 => part[4..].starts_with(b"ICC_PROFILE\0"),
            0xee => part[4..].starts_with(b"Adobe"),
            0xe0..=0xef | 0xfe => false,
            _ => true,
        };
        if shows { out.extend(part); }
        at += 2 + len;
        if m == 0xda {
            // the picture's own data, to the next marker
            let from = at;
            while !(*jpeg.get(at).ok_or_else(bad)? == 0xff && !matches!(jpeg.get(at + 1), Some(0x00 | 0xd0..=0xd7))) { at += 1; }
            out.extend(&jpeg[from..at]);
        }
    }
}

/// Keep `picture`, a JPEG of `copy` drawn with its edit, whole size and
/// upright, for this album: its files first, then the record that names them.
/// The picture as the album takes it, with its grid tile. Kept already, nothing
/// is written.
pub fn keep(b: &dyn Blobs, fp_key: &Id, album: &str, copy: &Item, picture: &[u8], now: i64) -> Result<(Item, Vec<u8>), String> {
    if fingerprint::of(fp_key, picture) == copy.fp { return Err("that is the original, not a picture drawn with the edit".into()); }
    // dated as the photo is, so that it is beside its original
    let bytes = exif::with_taken(&bare(picture)?, copy.taken, copy.offset_minutes);
    let r = commonty_photos_render::make(&bytes)?;
    let id = id_of(fp_key, album, &copy.id, &bytes);
    if let Some(there) = read(b, album, &id)? { return Ok((there.item, r.grid2x)); }
    let item = Item {
        id, fp: fingerprint::of(fp_key, &bytes), content: hex::encode(id), taken: copy.taken, offset_minutes: copy.offset_minutes, bytes: bytes.len() as u64,
        width: r.width, height: r.height, media: 0, duration_ms: 0, name: String::new(), kind: "jpeg".into(), camera: None, place: None, caption: None,
        screenshot: false, favourite: false, hidden: false, trashed: None, edits: None, from: None, changed: now, dated: false, other: Map::new(),
    };
    let whole = kept::keep(&bytes, &[CODECS[0]]);
    for (name, file) in [(original(&item.content), &whole), (screen_name(&id), &r.screen), (half_name(&id), &r.half)] {
        b.put_source(&name, &mut Cursor::new(file), file.len() as u64)?;
    }
    b.sources_done()?;
    let d = Drawn { copy: hex::encode(copy.id), item, at: now, more: Map::new() };
    b.put(&name(album, &id), &serde_json::to_vec(&d).map_err(|e| e.to_string())?)?;
    Ok((d.item, r.grid2x))
}

fn parse(name: &str, bytes: &[u8]) -> Result<Drawn, String> { serde_json::from_slice(bytes).map_err(|e| format!("{name}: {e}")) }

fn read(b: &dyn Blobs, album: &str, id: &Id) -> Result<Option<Drawn>, String> {
    let n = name(album, id);
    if !b.list(&n)?.iter().any(|(there, _)| *there == n) { return Ok(None); }
    parse(&n, &b.get(&n)?).map(Some)
}

/// Every one this account has drawn for the album. One that does not read is
/// an error: what the album's readers may read is worked out from all of them.
pub fn all(b: &dyn Blobs, album: &str) -> Result<Vec<Drawn>, String> {
    b.list(&folder(album))?.into_iter().map(|(n, _)| parse(&n, &b.get(&n)?)).collect()
}

/// Out of the album: the picture drawn for it goes, the photo in the library
/// stays. The record first, so that none names files that are gone.
pub fn let_go(b: &dyn Blobs, album: &str, id: &Id) -> Result<(), String> {
    let Some(d) = read(b, album, id)? else { return Ok(()) };
    b.delete(&name(album, id))?;
    for n in [original(&d.item.content), screen_name(id), half_name(id)] { b.delete(&n)?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg() -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_fn(40, 30, |x, y| image::Rgb([x as u8 * 5, y as u8 * 7, 9]))).unwrap();
        out
    }
    fn part(marker: u8, body: &[u8]) -> Vec<u8> { [&[0xff, marker][..], &(body.len() as u16 + 2).to_be_bytes(), body].concat() }

    // what an editor might leave in a file (the place, the small picture as it
    // was before the edit, the recipe, a second picture behind the first) is
    // in nothing that is shared; the picture and its colours are
    #[test]
    fn a_shared_picture_says_nothing_but_the_picture() {
        let plain = jpeg();
        let secrets = [part(0xe1, b"Exif\0\0SECRET place"), part(0xe0, b"JFXX\0SECRET small"), part(0xed, b"SECRET"), part(0xfe, b"SECRET recipe"), part(0xe2, b"MPF\0SECRET")].concat();
        let profile = part(0xe2, b"ICC_PROFILE\0\x01\x01colours");
        let full = [&plain[..2], &secrets, &profile, &plain[2..], b"SECRET original behind it"].concat();
        let out = bare(&full).unwrap();
        assert!(!out.windows(6).any(|w| w == b"SECRET"));
        assert!(out.windows(7).any(|w| w == b"colours"));
        let pixels = |b: &[u8]| image::load_from_memory(b).unwrap().to_rgb8();
        assert_eq!(pixels(&out), pixels(&plain));
        // cut short or no JPEG at all: refused, never passed on as it is
        for bad in [&full[..full.len() / 2], &b"\x89PNG"[..], &[0xff, 0xd8], &[]] { assert!(bare(bad).is_err()); }
    }

    #[test]
    fn the_same_picture_is_one_entry_and_two_albums_cannot_tell_it_is_one_photo() {
        let (key, copy) = ([1; 32], [2; 32]);
        let id = id_of(&key, "a", &copy, b"picture");
        assert_eq!(id, id_of(&key, "a", &copy, b"picture"));
        for other in [id_of(&key, "b", &copy, b"picture"), id_of(&key, "a", &[3; 32], b"picture"), id_of(&key, "a", &copy, b"edited again"), id_of(&[9; 32], "a", &copy, b"picture")] {
            assert_ne!(id, other);
        }
    }

    #[test]
    fn what_a_later_version_keeps_with_a_drawn_picture_stays_and_damage_is_an_error() {
        let item = json_item();
        let text = serde_json::json!({ "copy": "ab", "item": item, "at": 5, "later": { "x": 1 } }).to_string();
        let d = parse("n", text.as_bytes()).unwrap();
        assert_eq!(serde_json::to_value(&d).unwrap()["later"]["x"], 1);
        assert!(parse("n", b"{").is_err());
    }
    fn json_item() -> Value {
        serde_json::json!({ "id": "11".repeat(32), "fp": "22".repeat(32), "content": "11".repeat(32), "taken": 1, "bytes": 2, "width": 3, "height": 4, "media": 0, "name": "", "kind": "jpeg" })
    }
}
