//! Portrait on a film (photos.md: it works on a video, without flicker): one
//! set of settings for all of it, made on its first picture. Each picture is
//! drawn by itself, with everybody where they are in it (photos-portrait,
//! follow.rs). What was set by a tap or a brush goes along on the face.
use super::{ask, before::Before, whole_of};
use crate::{ask::Seen, light::Picture};
use commonty_photos_core::{found::{At, Face, Person}, portrait::{One, Portrait, Spot}, recipe::Recipe};
use image::RgbImage;
use serde_json::{json, Value};

/// What is set for a film: on those in its first picture by their number, and
/// on whoever comes later if it was asked for everybody.
pub struct Film { set: Portrait, rest: Option<One>, before: Vec<Before>, last: Vec<u32> }

struct First<'a> { img: &'a RgbImage, people: &'a [Person], others: &'a dyn Seen }
impl Seen for First<'_> {
    fn picture(&self) -> Result<&RgbImage, String> { Ok(self.img) }
    fn people(&self) -> Result<Vec<Person>, String> { Ok(self.people.to_vec()) }
    fn other(&self, id: &str) -> Result<RgbImage, String> { self.others.other(id) }
    fn people_of(&self, id: &str) -> Result<Vec<Person>, String> { self.others.people_of(id) }
}

impl Film {
    /// As `photos.edit { portrait }` asks for a photo, and what that answers.
    /// `others` is what else the one who asks may see. A place in the picture
    /// that stays, and a push, are a photo's alone.
    pub fn of(asked: &Value, first: &RgbImage, people: &[Person], others: &dyn Seen) -> Result<(Film, Value), String> {
        let list = asked.as_array().filter(|a| !a.is_empty()).ok_or("takes a list: [{ person: 1, skin: { smooth: 30 } }]")?;
        if let Some(k) = ["hold", "push"].into_iter().find(|k| list.iter().any(|o| o.get(k).is_some())) { return Err(format!("{k} works on photos, not on a video")); }
        let read = |v: &Value, people: &[Person]| -> Result<(Portrait, Value), String> {
            let mut r = Recipe::default();
            let said = ask::portrait(&mut r, v, &First { img: first, people, others })?;
            Ok((r.tool("portrait").map(Portrait::of).transpose()?.unwrap_or_default(), said))
        };
        let (set, said) = read(asked, people)?;
        // for who comes later: what was asked for everybody, without what was found of anyone
        let all: Vec<Value> = list.iter().filter(|o| o["person"] == "all").map(|o| { let mut o = o.clone(); o["person"] = json!(1); if let Some(o) = o.as_object_mut() { o.remove("spots"); o.remove("conceal"); o.remove("dye"); } o }).collect();
        let rest = match people.first() { Some(p) if !all.is_empty() => read(&json!(all), std::slice::from_ref(p))?.0.people.into_iter().next().map(|mut o| { o.marks.clear(); o }), _ => None };
        if set.people.is_empty() { return Err("nothing was set".into()); }
        Ok((Film { set, rest, before: vec![], last: vec![] }, said))
    }

    /// One picture of it: who is in it, each with their number and how surely.
    pub fn draw(&mut self, img: &RgbImage, here: &[(u32, Person, f32)]) -> RgbImage {
        let aspect = img.height() as f32 / img.width().max(1) as f32;
        let people: Vec<One> = here.iter().filter_map(|(number, now, sure)| {
            let one = self.set.people.iter().find(|o| o.person == *number).or(self.rest.as_ref())?;
            let mut to = one.on(*number, now.clone(), *sure);
            match (&one.found.face, &now.face) {
                (Some(was), Some(now)) => {
                    for s in to.spots.iter_mut().chain(&mut to.marks) { let (p, k) = along(was, now, At { x: s.x, y: s.y }, aspect); *s = Spot { x: p.x, y: p.y, r: s.r * k, ..*s }; }
                    for l in to.conceal.iter_mut().chain(to.dye.iter_mut().map(|d| &mut d.line)) { let mut wide = l.r; for q in &mut l.at { let (p, k) = along(was, now, At { x: q[0], y: q[1] }, aspect); *q = [p.x, p.y]; wide = l.r * k; } l.r = wide; }
                }
                // on a face that is turned away there is nowhere to put them
                _ => { to.spots.clear(); to.marks.clear(); to.conceal.clear(); to.dye.clear(); }
            }
            Some(to)
        }).collect();
        if people.is_empty() { return img.clone(); }
        // (what is behind them is kept for each, by their place in the list)
        let who: Vec<u32> = people.iter().map(|o| o.person).collect();
        if who != self.last { self.before.clear(); self.last = who; }
        let mut p = Picture::of(img);
        whole_of(&mut p, &Portrait { people, hold: vec![] }, Some(&mut self.before));
        p.shown()
    }
}

/// One of its pictures alone, as a JPEG.
pub fn still(img: &RgbImage) -> Result<Vec<u8>, String> { crate::jpeg(img, 90) }

// where a place beside some of a face's points is once the face has moved, and
// how much larger all is there
fn along(was: &Face, now: &Face, p: At, aspect: f32) -> (At, f32) {
    let y = |a: &At| a.y * aspect;
    let mut near: Vec<(f32, usize)> = was.at.iter().take(468).enumerate().map(|(i, a)| ((a.x - p.x).hypot(y(a) - y(&p)), i)).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(12);
    let wide = near.last().map_or(1.0, |n| n.0).max(1e-6);
    let all: Vec<(f32, &At, &At)> = near.iter().map(|(d, i)| ((1.0 - d / wide).powi(2) + 0.02, &was.at[*i], &now.at[*i])).collect();
    let sum: f32 = all.iter().map(|a| a.0).sum();
    let mid = |f: &dyn Fn(&(f32, &At, &At)) -> f32| all.iter().map(|a| a.0 * f(a)).sum::<f32>() / sum;
    let (ax, ay, bx, by) = (mid(&|a| a.1.x), mid(&|a| y(a.1)), mid(&|a| a.2.x), mid(&|a| y(a.2)));
    let (mut c, mut s, mut l) = (0.0, 0.0, 1e-12);
    for (w, a, b) in &all { let (u, v) = ((a.x - ax, y(a) - ay), (b.x - bx, y(b) - by)); c += w * (u.0 * v.0 + u.1 * v.1); s += w * (u.0 * v.1 - u.1 * v.0); l += w * (u.0 * u.0 + u.1 * u.1); }
    let (c, s) = (c / l, s / l);
    let d = (p.x - ax, y(&p) - ay);
    (At { x: bx + d.0 * c - d.1 * s, y: (by + d.0 * s + d.1 * c) / aspect.max(1e-6) }, c.hypot(s).clamp(0.2, 5.0))
}
