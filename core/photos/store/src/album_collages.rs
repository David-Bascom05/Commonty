//! Collages a shared album's people make together (photos.md, Collages: the
//! spec). In the album's space (album.rs):
//!   c/<collage>/<account>   that person's book of it (commonty-photos-
//!                           collage's together.rs), which they alone write
//!   cs/<hash>               a picture used as a sticker in one
//! A collage is all its books together, so that two who save at once never
//! write the same file. A book signed by anyone but the account in its name
//! is not read.
use crate::album::{self, Space};
use commonty_photos_collage::{Book, Collage};
use std::collections::{BTreeMap, BTreeSet};

/// How many an album holds.
pub const MOST: usize = 200;

fn an_id(id: &str) -> bool { id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) }
fn sticker_name(of: &str) -> Option<String> {
    let hash = of.strip_prefix("pic:")?;
    (hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then(|| format!("cs/{hash}"))
}

// the books that are who they say they are, by collage
fn books(space: &dyn Space, only: Option<&str>, now: i64) -> BTreeMap<String, Book> {
    let mut all: BTreeMap<String, Book> = BTreeMap::new();
    for n in space.names() {
        let Some((id, by)) = n.strip_prefix("c/").and_then(|r| r.split_once('/')) else { continue };
        if !an_id(id) || only.is_some_and(|o| o != id) || space.author(&n).map(hex::encode).as_deref() != Some(by) { continue; }
        let Ok(book) = space.get(&n).and_then(|b| Book::read(&b, now)) else { continue };
        all.entry(id.into()).or_default().join(&book);
    }
    all
}
fn shown(space: &dyn Space) -> BTreeSet<String> { album::entries(space).iter().map(|e| hex::encode(e.id)).collect() }

/// Every one of them, the last changed first. What is no collage is left out.
pub fn all(space: &dyn Space, now: i64) -> Vec<(String, Collage)> {
    let there = shown(space);
    let mut out: Vec<(String, Collage)> = books(space, None, now).into_iter().filter_map(|(id, b)| Some((id, b.collage(&|p| there.contains(p)).ok()?))).collect();
    out.sort_by(|a, b| b.1.changed.cmp(&a.1.changed).then(a.0.cmp(&b.0)));
    out.truncate(MOST);
    out
}

pub fn read(space: &dyn Space, id: &str, now: i64) -> Result<Collage, String> {
    let there = shown(space);
    books(space, Some(id), now).remove(id).ok_or("no such collage")?.collage(&|p| there.contains(p)).map_err(|_| "no such collage".into())
}

/// What `hand`, one of this account's, made of `was`, and the pictures of its
/// stickers; the collage as it is then. Only photos of the album are in one.
pub fn save(space: &mut dyn Space, id: &str, was: Option<&Collage>, to: &Collage, hand: &str, stickers: &BTreeMap<String, Vec<u8>>, now: i64) -> Result<Collage, String> {
    if !an_id(id) { return Err("no such collage".into()); }
    let there = shown(space);
    if to.photos().iter().any(|p| !there.contains(*p)) || !to.kept().is_empty() { return Err("a photo in this collage is not in the album".into()); }
    let mut book = books(space, Some(id), now).remove(id);
    // taken out of the album by somebody meanwhile, or new
    if book.is_none() && was.is_none() && books(space, None, now).len() >= MOST { return Err(format!("an album holds {MOST} collages at most")); }
    let was = if book.is_some() { was } else { None };
    let mut all = book.take().unwrap_or_default();
    if all.set(was, to, hand, now)? {
        for (of, png) in stickers {
            let name = sticker_name(of).filter(|_| format!("pic:{}", blake3::hash(png).to_hex()) == *of).ok_or("no such sticker")?;
            if sticker(space, of).is_none() { space.put(&name, png)?; }
        }
        let name = format!("c/{id}/{}", hex::encode(space.me()));
        space.put(&name, &all.bytes()?)?;
        space.commit()?;
    }
    all.collage(&|p| there.contains(p))
}

/// Out of the album for everyone, and the stickers no other one has.
pub fn remove(space: &mut dyn Space, id: &str, now: i64) -> Result<(), String> {
    if !an_id(id) { return Err("no such collage".into()); }
    let used: BTreeSet<String> = books(space, None, now).into_iter().filter(|(k, _)| k != id).filter_map(|(_, b)| b.bytes().ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).collect();
    let prefix = format!("c/{id}/");
    for n in space.names() {
        let unused = n.strip_prefix("cs/").is_some_and(|h| !used.iter().any(|u| u.contains(h)));
        if n.starts_with(&prefix) || unused { space.remove(&n)?; }
    }
    space.commit()
}

/// A sticker's picture, if it is the one its name says.
pub fn sticker(space: &dyn Space, of: &str) -> Option<Vec<u8>> {
    let bytes = space.get(&sticker_name(of)?).ok()?;
    (format!("pic:{}", blake3::hash(&bytes).to_hex()) == of).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_collage::{Change, Fresh, Seen, Size};
    use std::cell::Cell;

    // an album's space held here: who wrote a file is who was writing
    #[derive(Default)]
    struct Here { files: BTreeMap<String, (Vec<u8>, [u8; 32])>, me: [u8; 32], puts: Cell<usize> }
    impl Space for Here {
        fn names(&self) -> Vec<String> { self.files.keys().cloned().collect() }
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.files.get(n).map(|f| f.0.clone()).ok_or_else(|| "none".into()) }
        fn put(&mut self, n: &str, b: &[u8]) -> Result<(), String> { self.puts.set(self.puts.get() + 1); self.files.insert(n.into(), (b.to_vec(), self.me)); Ok(()) }
        fn remove(&mut self, n: &str) -> Result<(), String> { self.files.remove(n); Ok(()) }
        fn author(&self, n: &str) -> Option<[u8; 32]> { self.files.get(n).map(|f| f.1) }
        fn commit(&mut self) -> Result<(), String> { Ok(()) }
        fn grant(&self, _: &[[u8; 32]]) -> Result<[u8; 32], String> { Ok([0; 32]) }
        fn me(&self) -> [u8; 32] { self.me }
    }
    const ANN: [u8; 32] = [1; 32];
    const RAVI: [u8; 32] = [2; 32];
    fn photo(n: u8) -> Fresh { Fresh { photo: hex::encode([n; 32]), w: 400, h: 300, seen: Seen { score: 1.0, color: "#336699".into(), focus: (0.5, 0.5) }, ..Fresh::default() } }
    fn album_with(ids: &[u8]) -> Here {
        let mut s = Here { me: ANN, ..Here::default() };
        for n in ids {
            let id = hex::encode([*n; 32]);
            let e = serde_json::json!({ "id": id, "by": hex::encode(ANN), "storage": hex::encode([0u8; 32]), "taken": 5, "width": 400, "height": 300, "media": 0, "kind": "jpeg", "original": "", "screen": "" });
            s.put(&format!("e/{id}"), e.to_string().as_bytes()).unwrap();
        }
        s
    }

    #[test]
    fn each_writes_their_own_book_and_another_s_is_not_taken_from_them() {
        let mut s = album_with(&[7, 8, 9]);
        let id = "ab".repeat(16);
        let none = BTreeMap::new();
        let c = save(&mut s, &id, None, &Collage::new("Us", Size::px(100.0, 100.0), None, &[photo(7), photo(8)], 10).unwrap(), "ann-1", &none, 10).unwrap();
        s.me = RAVI;
        let mut to = c.clone();
        to.change(&Change::Add { page: c.pages[0].id.clone() }, &[photo(9)], None, 20).unwrap();
        let now = save(&mut s, &id, Some(&c), &to, "ravi-1", &none, 20).unwrap();
        assert_eq!(now.photos().len(), 3);
        assert_eq!(s.names().iter().filter(|n| n.starts_with("c/")).count(), 2);
        // nothing changed: nothing written
        let puts = s.puts.get();
        save(&mut s, &id, Some(&now), &now, "ravi-1", &none, 21).unwrap();
        assert_eq!(s.puts.get(), puts);
        // ravi writes ann's: it is as if it were not there, and his own has it all
        let theirs = Book::read(&s.get(&format!("c/{id}/{}", hex::encode(ANN))).unwrap(), 30).unwrap();
        let mut forged = theirs.clone();
        let mut bad = c.clone();
        bad.title = "Not hers".into();
        forged.set(Some(&c), &bad, "ann-1", 30).unwrap();
        s.put(&format!("c/{id}/{}", hex::encode(ANN)), &forged.bytes().unwrap()).unwrap();
        assert_eq!(read(&s, &id, 30).unwrap().title, "Us");
        // a photo taken out of the album is in none; one never there goes in none
        s.remove(&format!("e/{}", hex::encode([8; 32]))).unwrap();
        assert_eq!(all(&s, 30)[0].1.photos().len(), 2);
        let mut to = read(&s, &id, 30).unwrap();
        let page = to.pages[0].id.clone();
        to.change(&Change::Add { page }, &[photo(99)], None, 30).unwrap();
        assert!(save(&mut s, &id, Some(&now), &to, "ravi-1", &none, 31).is_err());
        remove(&mut s, &id, 40).unwrap();
        assert!(all(&s, 40).is_empty() && read(&s, &id, 40).is_err() && !s.names().iter().any(|n| n.starts_with("c/")));
    }

    #[test]
    fn a_sticker_comes_along_and_only_as_the_picture_its_name_says() {
        let mut s = album_with(&[7]);
        let id = "cd".repeat(16);
        let of = format!("pic:{}", blake3::hash(b"png").to_hex());
        let c = Collage::new("", Size::px(100.0, 100.0), None, &[photo(7)], 10).unwrap();
        assert!(save(&mut s, &id, None, &c, "a", &BTreeMap::from([(of.clone(), b"another".to_vec())]), 10).is_err());
        save(&mut s, &id, None, &c, "a", &BTreeMap::from([(of.clone(), b"png".to_vec())]), 10).unwrap();
        assert_eq!(sticker(&s, &of).unwrap(), b"png");
        s.put(&sticker_name(&of).unwrap(), b"another").unwrap();
        assert!(sticker(&s, &of).is_none() && sticker(&s, "pic:../name").is_none() && sticker(&s, "name").is_none());
    }
}
