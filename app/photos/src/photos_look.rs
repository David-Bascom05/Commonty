//! The editor's picture as its tools leave it, drawn here and not by the page
//! (photos.md, Adjust: the spec): the same stages the export runs
//! (photos-render, stages.rs), on the picture the screen shows. The page asks
//! with the edit, is answered a number, and shows the picture at that number's
//! address; only the last one asked for is held.
use crate::photos_zoom::Zoomed;
use commonty_photos_core::recipe::Recipe;
use commonty_photos_render::{adjust::graph, Photo};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, MutexGuard};

type Id = [u8; 32];

#[derive(Default)]
pub struct Looks {
    // the photo the editor is open on, in linear light
    photo: Zoomed<Photo>,
    // how many were drawn, and the last one: whose, and its file
    last: Mutex<Last>,
}
/// What is laid over the picture while it is asked for: where detail is lost,
/// or where one of the masks is
#[derive(Clone, Copy)]
pub enum Over { Nothing, Lost, Mask(usize) }
type Last = (u64, Option<(Id, Arc<Vec<u8>>)>);

impl Looks {
    fn last(&self) -> MutexGuard<'_, Last> { self.last.lock().unwrap_or_else(|e| e.into_inner()) }

    /// This photo with the tools of `recipe`, as a number for its address.
    /// `make` and `still` are as `Zoomed::of` takes them.
    /// `over`: what is laid over it.
    pub fn draw(&self, id: &Id, recipe: &Recipe, over: Over, make: impl FnOnce() -> Result<Photo, String>, still: impl Fn() -> bool) -> Result<u64, String> {
        recipe.check()?;
        let photo = self.photo.of(id, make, &still)?;
        let mut drawn = photo.draw(recipe)?;
        match over {
            Over::Nothing => {}
            Over::Lost => graph::painted(&mut drawn),
            Over::Mask(n) => photo.masked(&mut drawn, recipe, n)?,
        }
        let file = bmp(&drawn);
        let mut last = self.last();
        // Hidden closed, or the editor left, while it was drawn
        if !still() || self.photo.held(id).is_none() { return Err("no longer shown".into()); }
        last.0 += 1;
        last.1 = Some((*id, Arc::new(file)));
        Ok(last.0)
    }

    /// What the window asks while the editor is open: a picture (`look`), the
    /// graph of its light (`graph`), or what Auto sets (`auto`).
    pub fn ask(&self, what: &str, id: &Id, recipe: &Recipe, action: &Value, make: impl FnOnce() -> Result<Photo, String>, still: impl Fn() -> bool) -> Result<Value, String> {
        match what {
            "graph" => {
                recipe.check()?;
                let g = graph::Graph::of(&self.photo.of(id, make, &still)?.draw(recipe)?);
                let mut said = g.said();
                said["levels"] = json!(g.levels.iter().map(|l| l.to_vec()).collect::<Vec<_>>());
                Ok(said)
            }
            "auto" => {
                let much = action["much"].as_f64().filter(|m| (0.0..=100.0).contains(m)).ok_or("from 0 to 100")?;
                Ok(self.photo.of(id, make, &still)?.auto(much as f32 / 100.0).iter().map(|(n, v)| ((*n).to_string(), commonty_photos_core::tools::tidy(json!(v)))).collect::<serde_json::Map<_, _>>().into())
            }
            _ => {
                let over = match action["mask"].as_u64() { Some(n) => Over::Mask(n as usize), None if action["lost"] == true => Over::Lost, None => Over::Nothing };
                Ok(json!({ "n": self.draw(id, recipe, over, make, still)? }))
            }
        }
    }

    /// The picture of that number, if it is the last one and of this photo
    pub fn file(&self, id: &Id, n: u64) -> Option<Arc<Vec<u8>>> {
        let last = self.last();
        last.1.as_ref().filter(|(i, _)| last.0 == n && i == id).map(|(_, f)| f.clone())
    }

    /// The editor left it: its memory is let go
    pub fn leave(&self, id: &Id) {
        self.photo.leave(id);
        let mut last = self.last();
        if last.1.as_ref().is_some_and(|(i, _)| i == id) { last.1 = None; }
    }

    /// Whichever it is, let go
    pub fn clear(&self) {
        self.photo.clear();
        self.last().1 = None;
    }
}

impl crate::photos_parts::Part for Looks {
    fn locked(&self) { self.clear(); }
    fn hidden_closed(&self) { self.clear(); }
    #[cfg(test)]
    fn holds(&self, id: &Id) -> bool { self.photo.held(id).is_some() || self.last().1.as_ref().is_some_and(|(i, _)| i == id) }
}

/// Its pixels as they are, in the one kind of file every window reads that
/// takes no time to make: a slider waits for it
pub(crate) fn bmp(img: &commonty_photos_render::RgbImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let (line, head) = ((w as usize * 3).next_multiple_of(4), 54);
    let size = head + line * h as usize;
    let mut out = Vec::with_capacity(size);
    out.extend(b"BM");
    for v in [size as u32, 0, head as u32, 40, w, h, 1 | 24 << 16, 0, 0, 2835, 2835, 0, 0] { out.extend(v.to_le_bytes()); }
    // the lowest row first, blue before red
    for row in img.as_raw().chunks_exact((w as usize * 3).max(1)).rev() {
        out.extend(row.as_chunks::<3>().0.iter().flat_map(|p| [p[2], p[1], p[0]]));
        out.resize(head + (out.len() - head).next_multiple_of(4), 0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::tools::Tool;
    use image::{Rgb, RgbImage};

    fn photo() -> Result<Photo, String> { Ok(Photo::of(&RgbImage::from_pixel(5, 3, Rgb([90, 60, 30])), (5, 3))) }

    // as BMP has it: 24 bits, the lowest row first, rows of whole fours
    fn read(f: &[u8]) -> RgbImage {
        let n = |at: usize| u32::from_le_bytes(f[at..at + 4].try_into().unwrap());
        let (size, head, w, h) = (n(2), n(10), n(18), n(22));
        let line = (w * 3).next_multiple_of(4);
        assert!(&f[..2] == b"BM" && size as usize == f.len() && size == head + line * h && f[28] == 24);
        RgbImage::from_fn(w, h, |x, y| { let at = (head + (h - 1 - y) * line + x * 3) as usize; Rgb([f[at + 2], f[at + 1], f[at]]) })
    }

    #[test]
    fn the_file_is_the_pixels() {
        let img = RgbImage::from_fn(5, 3, |x, y| Rgb([x as u8 * 50, y as u8 * 90, 7]));
        assert_eq!(read(&bmp(&img)), img);
    }

    // what is lost is painted over, and only when it is asked; the graph and
    // Auto are of this photo, and of none that may not be shown
    #[test]
    fn what_is_asked_of_an_open_photo() {
        let burnt = || Ok(Photo::of(&RgbImage::from_fn(8, 4, |x, _| Rgb(if x < 2 { [255; 3] } else { [30, 30, 40] })), (8, 4)));
        let (l, a, r) = (Looks::default(), [1; 32], Recipe::default());
        let ask = |what: &str, with: Value, still: bool| l.ask(what, &a, &r, &with, burnt, || still);
        let n = |v: Value| v["n"].as_u64().unwrap();
        assert_eq!(read(&l.file(&a, n(ask("look", json!({}), true).unwrap())).unwrap()).get_pixel(0, 0).0, [255; 3]);
        assert_eq!(read(&l.file(&a, n(ask("look", json!({ "lost": true }), true).unwrap())).unwrap()).get_pixel(0, 0).0, [255, 40, 40]);
        let with: Recipe = serde_json::from_value(json!({ "tools": { "masks": { "v": 1, "list": [{ "shape": { "kind": "light", "from": 0.9, "to": 1 } }] } } })).unwrap();
        let at = l.ask("look", &a, &with, &json!({ "mask": 0 }), burnt, || true).map(n).unwrap();
        let img = read(&l.file(&a, at).unwrap());
        assert!(img.get_pixel(0, 0)[1] < 150 && img.get_pixel(5, 0).0 == [30, 30, 40], "{img:?}");
        assert!(l.ask("look", &a, &with, &json!({ "mask": 1 }), burnt, || true).is_err());
        let g = ask("graph", json!({}), true).unwrap();
        assert!(g["lost"]["bright"] == 25.0 && g["levels"][0][255] == 8 && g["levels"].as_array().unwrap().len() == 4, "{g}");
        let s = ask("auto", json!({ "much": 100 }), true).unwrap();
        assert!(s.as_object().unwrap().len() == 9 && s["exposure"].is_number(), "{s}");
        assert!(ask("auto", json!({ "much": 101 }), true).is_err());
        for what in ["look", "graph", "auto"] { assert!(ask(what, json!({ "much": 1 }), false).is_err(), "{what}"); }
    }

    // only the last one, of this photo, and none once it may not be shown
    #[test]
    fn the_last_look_is_the_one_held() {
        let (l, a, b) = (Looks::default(), [1; 32], [2; 32]);
        let mut r = Recipe::default();
        let first = l.draw(&a, &r, Over::Nothing, photo, || true).unwrap();
        r.set("exposure", Some(Tool::new(1, serde_json::json!({ "amount": 1.0 }))));
        let second = l.draw(&a, &r, Over::Nothing, photo, || true).unwrap();
        assert!(l.file(&a, first).is_none() && l.file(&b, second).is_none());
        let img = read(&l.file(&a, second).unwrap());
        assert!(img.get_pixel(0, 0)[0] > 110, "{:?}", img.get_pixel(0, 0));
        assert!(l.draw(&a, &r, Over::Nothing, photo, || false).is_err());
        l.leave(&b);
        l.clear();
        assert!(l.file(&a, second).is_none());
        let n = l.draw(&b, &r, Over::Nothing, photo, || true).unwrap();
        l.leave(&b);
        assert!(l.file(&b, n).is_none());
    }
}
