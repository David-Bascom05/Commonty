//! What is put on a photo by hand besides drawn lines (photos.md, Markup: the
//! spec): words, stickers, a cover. An edit keeps each as it came; how words
//! and stickers look is photos-pieces', the same as in a collage, with its
//! sizes as fractions of the picture's width. A cover hides what is under it,
//! with a colour or with what is round it.
use crate::recipe::{Mark, Point, Rect};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Their kinds among the marks.
pub const KINDS: [&str; 3] = ["words", "sticker", "cover"];
// one is a few hundred letters; words may be 2000
const MOST: usize = 16 << 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Put { pub whole: Map<String, Value> }

/// What lies over a place so that nothing of it is left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cover {
    pub rect: Rect,
    /// "#RRGGBB"; without one it looks like what is round it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl Put {
    /// One of a kind that is put, if all every kind needs reads.
    pub(crate) fn of(whole: &Map<String, Value>) -> Option<Put> {
        let p = Put { whole: whole.clone() };
        if !KINDS.contains(&p.kind()) { return None; }
        (if p.hides() { p.cover().is_some() } else { p.at().is_some() }).then_some(p)
    }
    pub fn kind(&self) -> &str { self.whole.get("kind").and_then(Value::as_str).unwrap_or_default() }
    pub fn hides(&self) -> bool { self.kind() == "cover" }
    fn read<T: for<'d> Deserialize<'d>>(&self, key: &str) -> Option<T> { serde_json::from_value(self.whole.get(key)?.clone()).ok() }
    /// The middle of words or a sticker.
    pub fn at(&self) -> Option<Point> { self.read("at") }
    pub fn cover(&self) -> Option<Cover> {
        let color = match self.whole.get("color") { None | Some(Value::Null) => None, Some(c) => Some(c.as_str()?.to_string()) };
        self.hides().then(|| Some(Cover { rect: self.read("rect")?, color }))?
    }

    pub(crate) fn check(&self, place: &dyn Fn(f32, f32) -> bool) -> bool {
        let fits = serde_json::to_string(&self.whole).is_ok_and(|s| s.len() <= MOST);
        // (one that is off the picture hides nothing, and is kept as any other)
        fits && match self.cover() {
            Some(c) => place(c.rect.x, c.rect.y) && c.rect.w > 0.0 && c.rect.h > 0.0 && place(c.rect.x + c.rect.w, c.rect.y + c.rect.h) && c.color.as_deref().is_none_or(crate::recipe::colour),
            None => !self.hides() && self.at().is_some_and(|p| place(p.x, p.y)),
        }
    }

    /// As an entry keeps it: what has its middle in the picture; a cover is
    /// a solid one there, which every version draws (`Mark::kept`).
    pub(crate) fn kept(&self) -> Option<Mark> {
        match self.cover() {
            Some(c) => Mark::Blur { rect: c.rect, size: crate::recipe::LEAST_BLUR }.covered(),
            None => self.at().filter(|p| [p.x, p.y].iter().all(|v| (0.0..=1.0).contains(v))).map(|_| Mark::Put(self.clone())),
        }
    }
}

/// A mark that is only held where it is (`locked`) besides what this version
/// knows of it: nothing newer.
pub(crate) fn only_locked(whole: &Map<String, Value>, near: &Mark) -> bool {
    let Ok(Value::Object(known)) = serde_json::to_value(near) else { return false };
    whole.iter().all(|(k, v)| v.is_null() || known.contains_key(k) || (k == "locked" && v.is_boolean()))
}
