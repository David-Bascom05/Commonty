//! The person's own stickers and text styles (photos.md, Markup: the spec),
//! the same on all their devices and for collages and Markup alike. One small
//! record, `photos/stickers`; each sticker's picture is a file named by its
//! hash, `photos/stickers/<hash>`, so one that changed is not read.
use crate::Blobs;
use commonty_photos_collage::merged;
use commonty_photos_pieces::{check_picture, Words};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const NAME: &str = "photos/stickers";
/// How many of each the person can keep.
pub const MOST: usize = 500;
const LONGEST_NAME: usize = 60;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// the last kept first
    #[serde(default)]
    pub stickers: Vec<Own>,
    #[serde(default)]
    pub styles: Vec<Style>,
    // what a later version keeps here
    #[serde(flatten)]
    other: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Own {
    /// its name as a sticker: "pic:<hash>"
    pub id: String,
    /// its height for a width of 1
    pub tall: f32,
    /// the photo it was cut out of: it is seen where that one is
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// that photo was Hidden when it left for good
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// How words look, without what they say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub id: String,
    pub name: String,
    pub words: Words,
    #[serde(flatten)]
    other: Map<String, Value>,
}

fn file(of: &str) -> Option<String> {
    let hash = of.strip_prefix("pic:")?;
    (hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then(|| format!("{NAME}/{hash}"))
}

pub fn read(b: &dyn Blobs) -> Kept { b.get(NAME).ok().and_then(|x| serde_json::from_slice(&x).ok()).unwrap_or_default() }

/// A sticker's picture, if it is the one its name says.
pub fn picture(b: &dyn Blobs, of: &str) -> Option<Vec<u8>> {
    let bytes = b.get(&file(of)?).ok()?;
    (format!("pic:{}", blake3::hash(&bytes).to_hex()) == of).then_some(bytes)
}

/// What is put on a photo or a collage reads from here: the person's own
/// pictures, and the fonts of `shelf`.
pub struct On<'a> { pub b: &'a dyn Blobs, pub shelf: &'a dyn commonty_photos_pieces::Shelf }
impl commonty_photos_pieces::Shelf for On<'_> { fn read(&self, id: &str, file: &str) -> Option<std::sync::Arc<[u8]>> { self.shelf.read(id, file) } }
impl commonty_photos_pieces::Kept for On<'_> { fn sticker(&self, of: &str) -> Option<std::sync::Arc<[u8]>> { picture(self.b, of).map(Into::into) } }

/// Kept as one of the person's own; its name. A picture kept before is that one.
pub fn keep(b: &dyn Blobs, picture: &[u8]) -> Result<Own, String> { keep_of(b, picture, None) }

/// The same, cut out of the photo `from`.
pub fn keep_of(b: &dyn Blobs, picture: &[u8], from: Option<String>) -> Result<Own, String> {
    let img = check_picture(picture)?;
    let own = Own { id: format!("pic:{}", blake3::hash(picture).to_hex()), tall: img.height() as f32 / img.width() as f32, from, hidden: false, other: Map::new() };
    b.put(&file(&own.id).ok_or("no such sticker")?, picture)?;
    change(b, &mut |k| {
        k.stickers.retain(|s| s.id != own.id);
        if k.stickers.len() >= MOST { return Err(format!("{MOST} stickers are kept already; remove one first")); }
        k.stickers.insert(0, own.clone());
        Ok(())
    })?;
    Ok(own)
}

/// Before Hidden photos leave for good: what was cut out of them stays Hidden.
pub(crate) fn leaving(b: &dyn Blobs, hidden: &[String]) -> Result<(), String> {
    let of = |s: &Own| !s.hidden && s.from.as_ref().is_some_and(|f| hidden.contains(f));
    if hidden.is_empty() || !read(b).stickers.iter().any(of) { return Ok(()); }
    change(b, &mut |k| { for s in k.stickers.iter_mut() { if of(s) { s.hidden = true; } } Ok(()) }).map(|_| ())
}

/// Not among them any more. Its picture stays: a collage may have it.
pub fn forget(b: &dyn Blobs, id: &str) -> Result<Kept, String> { change(b, &mut |k| { k.stickers.retain(|s| s.id != id); k.styles.retain(|s| s.id != id); Ok(()) }) }

/// A text style, by its name: one of that name is it from now on.
pub fn keep_style(b: &dyn Blobs, name: &str, words: &Words) -> Result<Kept, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > LONGEST_NAME { return Err("a style's name is 1 to 60 letters".into()); }
    let words = Words { text: String::new(), ..words.clone() };
    Words { text: "a".into(), ..words.clone() }.check()?;
    let id = format!("style-{}", &blake3::hash(name.as_bytes()).to_hex()[..24]);
    change(b, &mut |k| {
        let new = Style { id: id.clone(), name: name.into(), words: words.clone(), other: Map::new() };
        let full = k.styles.len() >= MOST;
        match k.styles.iter_mut().find(|s| s.id == id) {
            Some(s) => s.words = new.words,
            None if full => return Err(format!("{MOST} styles are kept already; remove one first")),
            None => k.styles.push(new),
        }
        Ok(())
    })
}

fn change(b: &dyn Blobs, f: &mut dyn FnMut(&mut Kept) -> Result<(), String>) -> Result<Kept, String> {
    let wrote = b.update(NAME, join, &mut |now| {
        let mut k: Kept = match now {
            Some(x) => serde_json::from_slice(x).map_err(|_| "the stickers' list does not read, so it is left as it is")?,
            None => Kept::default(),
        };
        f(&mut k)?;
        serde_json::to_vec(&k).map(Some).map_err(|e| e.to_string())
    })?;
    Ok(wrote.and_then(|x| serde_json::from_slice(&x).ok()).unwrap_or_else(|| read(b)))
}

// two devices' lists: what either added is there, what either took out is not
fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let read = |x: &[u8]| serde_json::from_slice::<Kept>(x).ok().and_then(|_| serde_json::from_slice::<Value>(x).ok());
    let (a, b) = (read(a)?, read(b)?);
    let (first, second) = if format!("{a}") >= format!("{b}") { (a, b) } else { (b, a) };
    serde_json::to_vec(&merged(base.and_then(read).as_ref(), &first, &second)).ok()
}
