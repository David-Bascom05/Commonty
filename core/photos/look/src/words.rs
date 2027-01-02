//! What words name in a photo, and the selections that are ready without
//! pointing: one model says where such things are (OWLv2, a box each), the
//! other where each of them ends (SAM 2.1).
use crate::{failed, Read};
use commonty_ai_engine::owl::{Owl, Pieces, Seen, Thing, LONG};
use commonty_ai_engine::sam::{Answer, Say, MASK};
use commonty_photos_core::recipe::Point;
use commonty_photos_select::{Found, Mask, Picture, Ready, Why};
use std::path::Path;

pub use commonty_ai_engine::owl::{PIECES_SHA256, PIECES_SIZE, PIECES_URL, SHA256, SIZE, URL};

pub struct Words { owl: Owl, pieces: Pieces }

impl Words {
    /// The model's file and its list of pieces, whose hashes the caller has
    /// checked.
    pub fn open(model: &Path, pieces: &Path, threads: usize) -> Result<Words, Why> {
        let list = std::fs::read_to_string(pieces).map_err(|e| Why::Failed(e.to_string()))?;
        Ok(Words { pieces: Pieces::new(&list).map_err(failed)?, owl: Owl::open(model, threads).map_err(failed)? })
    }

    fn line(&self, name: &str) -> Option<([i32; LONG], usize)> { self.pieces.line(&format!("a photo of {name}")).or_else(|| self.pieces.line(name)) }
}

/// How large the photo is to the model: as good as the 960 it was taught with,
/// in half the time.
const SIDE: f32 = 768.0;
/// How sure it is of a thing it says is there.
const SURE: f32 = 0.2;
/// Two boxes that share more than this are of one thing.
const SAME: f32 = 0.5;
const MOST: usize = 30;

/// The photo as it reads it: its pixels, and how many across and down.
pub(crate) type Small = (Vec<[f32; 3]>, usize, usize);
pub(crate) struct Looked(Seen);

pub(crate) fn small(p: &Picture) -> Small {
    let side = |n: u32| ((n as f32 / p.w.max(p.h) as f32 * SIDE).round() as usize).max(1);
    let (w, h) = (side(p.w), side(p.h));
    (crate::pressed(p, w, h), w, h)
}

/// A box from 0 to 1 of the photo, and how sure it is.
type At = ([f32; 4], f32);

fn share(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let size = |b: &[f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let both = size(&[a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]);
    both / (size(a) + size(b) - both).max(1e-6)
}

impl Looked {
    pub(crate) fn new(words: &Words, (rgb, w, h): &Small) -> Result<Looked, Why> { Ok(Looked(words.owl.look(rgb, *w, *h).map_err(failed)?)) }

    // the surest first, each thing once
    fn each(&self, all: Vec<Thing>, sure: f32) -> Vec<At> {
        let mut all: Vec<At> = all.into_iter().filter(|t| t.sure >= sure && t.at[2] > t.at[0] && t.at[3] > t.at[1]).map(|t| (t.at, t.sure)).collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut out: Vec<At> = vec![];
        for a in all { if out.len() < MOST && out.iter().all(|o| share(&o.0, &a.0) < SAME) { out.push(a); } }
        out
    }

    // what any of the names is said of, each place by the one that fits it best
    fn named(&self, words: &Words, names: &[&str], sure: f32) -> Result<Vec<At>, Why> {
        let mut all: Vec<Thing> = vec![];
        for name in names {
            let (ids, last) = words.line(name).ok_or_else(|| Why::Failed("say it in fewer words".into()))?;
            let now = self.0.named(&words.owl.words(&ids, last).map_err(failed)?).map_err(failed)?;
            if all.is_empty() { all = now; } else { for (a, n) in all.iter_mut().zip(now) { a.sure = a.sure.max(n.sure); } }
        }
        Ok(self.each(all, sure))
    }
    // asked by one name many are missed
    fn people(&self, words: &Words) -> Result<Vec<At>, Why> { self.named(words, &["person", "man", "woman", "child"], 0.15) }
    fn sky(&self, words: &Words) -> Result<Vec<At>, Why> { self.named(words, &["sky"], 0.11) }
}

/// The names in what was typed: "the red car, every dog" is two.
fn names(said: &str) -> Vec<String> {
    said.split([',', ';', '，', '、', '；', '\n']).filter_map(|part| {
        let mut words: Vec<&str> = part.split_whitespace().collect();
        while words.len() > 1 && ["the", "a", "an", "all", "every", "each", "any", "of"].contains(&words[0].to_lowercase().as_str()) { words.remove(0); }
        (!words.is_empty()).then(|| words.join(" "))
    }).collect()
}

/// A person this much smaller than the nearest one, and standing further up
/// the picture, is behind.
const BEHIND: f32 = 0.6;

// Who is in front: the largest, and everyone nearly as large.
fn behind(all: &[At]) -> Vec<bool> {
    let high = |a: &At| a.0[3] - a.0[1];
    // one cut off by the photo's foot is nearer than what is seen of them says
    let near = |a: &At| high(a).max(if a.0[3] > 0.98 { (a.0[2] - a.0[0]) * 1.5 } else { 0.0 });
    let most = all.iter().map(near).fold(0.0, f32::max);
    let foot = all.iter().filter(|a| near(a) >= BEHIND * most).map(|a| a.0[3]).fold(1.0, f32::min);
    all.iter().map(|a| near(a) < BEHIND * most && a.0[3] <= foot + 0.02).collect()
}

impl Read {
    // what is in each box, in their order; one that lies in a surer one is that one again
    fn cuts(&self, name: &str, all: &[At]) -> Result<Vec<Found>, Why> {
        let mut cut: Vec<(&At, Answer)> = vec![];
        for at in all { if let Some(a) = self.edge(&at.0)? { cut.push((at, a)); } }
        let within = |a: &Answer, b: &Answer| a.mask.iter().zip(&b.mask).filter(|(&a, &b)| a > 0.0 && b > 0.0).count() as f32 > 0.7 * crate::size(a) as f32;
        let once = |i: usize| !cut.iter().enumerate().any(|(j, (at, a))| (at.1, i) > (cut[i].0.1, j) && within(&cut[i].1, a));
        (0..cut.len()).filter(|&i| once(i)).map(|i| Ok(Found { name: name.into(), sure: cut[i].0.1.clamp(0.0, 1.0), ..self.found(&cut[i].1)? })).collect()
    }

    // where the thing in a box ends: as the model says at once, unless another of its answers fills the box far better
    fn edge(&self, b: &[f32; 4]) -> Result<Option<Answer>, Why> {
        let all = self.ask(&[(b[0], b[1], Say::From), (b[2], b[3], Say::To)])?;
        let fills = |a: &Answer| {
            let (mut x, mut y) = ((MASK, 0), (MASK, 0));
            for (i, &v) in a.mask.iter().enumerate() { if v > 0.0 { x = (x.0.min(i % MASK), x.1.max(i % MASK + 1)); y = (y.0.min(i / MASK), y.1.max(i / MASK + 1)); } }
            if x.1 == 0 { 0.0 } else { share(b, &[x.0, y.0, x.1, y.1].map(|v| v as f32 / MASK as f32)) }
        };
        let least = fills(&all.one) + 0.2;
        let other = all.three.into_iter().map(|a| (fills(&a), a)).filter(|(f, _)| *f > least).max_by(|a, b| a.0.total_cmp(&b.0));
        let a = other.map_or(all.one, |(_, a)| a);
        Ok((crate::size(&a) > 0).then_some(a))
    }

    pub(crate) fn words(&self, said: &str) -> Result<Vec<Found>, Why> {
        let (words, looked) = self.looked()?;
        let mut out = vec![];
        for name in names(said) {
            let low = name.to_lowercase();
            let has = |all: &[&str]| low.split_whitespace().any(|w| all.contains(&w));
            // "the people behind us": where someone stands is not in the model's words
            if has(&["people", "persons", "everyone", "everybody", "strangers", "others"]) && has(&["behind", "background"]) { out.extend(self.ready(&Ready::Behind)?); continue; }
            if matches!(low.as_str(), "text" | "writing" | "letters") || low.starts_with("text on ") || low.starts_with("writing on ") { out.extend(self.ready(&Ready::Text)?); continue; }
            let all = match low.as_str() { "people" | "persons" | "person" | "everyone" | "everybody" => looked.people(words)?, "sky" => looked.sky(words)?, _ => looked.named(words, &[&name], SURE)? };
            let cut = self.cuts(&name, &all)?;
            let (rgb, w, h) = &self.small;
            out.extend(match crate::colour::asked(&name) { Some(c) => crate::colour::of_colour(cut, c, rgb, *w, *h), None => cut });
        }
        Ok(out)
    }

    pub(crate) fn ready(&self, which: &Ready) -> Result<Vec<Found>, Why> {
        let (words, looked) = self.looked()?;
        let people = || looked.people(words);
        match which {
            Ready::People | Ready::Behind | Ready::Others(_) => {
                let mut all = people()?;
                all.sort_by(|a, b| (a.0[0] + a.0[2]).total_cmp(&(b.0[0] + b.0[2])));
                if *which == Ready::Behind {
                    let far = behind(&all);
                    let front: Vec<At> = all.iter().zip(&far).filter(|(_, f)| !**f).map(|(a, _)| *a).collect();
                    let back: Vec<At> = all.iter().zip(&far).filter(|(_, f)| **f).map(|(a, _)| *a).collect();
                    let (front, mut back) = (self.cuts("person", &front)?, self.cuts("person", &back)?);
                    // whatever the edges of the two say, nobody in front is touched
                    for b in &mut back { for f in &front { b.mask.take(&f.mask)?; } }
                    back.retain(|b| !b.mask.is_empty());
                    return Ok(back);
                }
                let mut found = self.cuts("person", &all)?;
                if let Ready::Others(but) = which { found.retain(|f| !but.iter().any(|p: &Point| f.mask.at(p.x, p.y) >= 0.5)); }
                Ok(found)
            }
            // where its lines are is for a reader of text to say (`letters`): this model knows blocks at most
            Ready::Text => Err(Why::NeedsModel),
            Ready::Sky => self.cuts("sky", &looked.sky(words)?),
            Ready::Subject => self.subject(words, looked),
            Ready::Background => {
                let front = self.subject(words, looked)?;
                if front.is_empty() { return Ok(vec![]); }
                let mut m = Mask::none(self.w, self.h)?;
                for f in &front { m.add(&f.mask)?; }
                m.invert();
                Ok(vec![Found { name: "background".into(), sure: front[0].sure, mask: m }])
            }
        }
    }

    // who or what the photo is of: the people in front; with none, the animals; else the thing that is large, near the middle
    // and surely a thing
    fn subject(&self, words: &Words, looked: &Looked) -> Result<Vec<Found>, Why> {
        let size = |b: &[f32; 4]| (b[2] - b[0]) * (b[3] - b[1]);
        for living in [looked.people(words)?, looked.named(words, &["animal", "dog", "cat", "bird", "horse"], SURE)?] {
            let far = behind(&living);
            let front: Vec<At> = living.into_iter().zip(far).filter(|(a, f)| !f && size(&a.0) >= 0.02).map(|(a, _)| a).collect();
            if !front.is_empty() { return self.cuts("subject", &front); }
        }
        let much = |a: &At| a.1 * size(&a.0).sqrt() * (1.0 - ((a.0[0] + a.0[2]) / 2.0 - 0.5).hypot((a.0[1] + a.0[3]) / 2.0 - 0.5));
        // (one that is nearly all of the photo is the place, and not a thing in it)
        let best = looked.each(looked.0.things(), 0.1).into_iter().filter(|a| size(&a.0) < 0.9).max_by(|a, b| much(a).total_cmp(&much(b)));
        best.map_or(Ok(vec![]), |b| self.cuts("subject", &[b]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_typed_is_taken_as_names() {
        assert_eq!(names("The red car"), ["red car"]);
        assert_eq!(names("all the people,  every dog , "), ["people", "dog"]);
        assert_eq!(names("the"), ["the"]);
        assert!(names(" , ").is_empty());
    }
    #[test]
    fn nobody_in_front_is_behind() {
        let at = |x: f32, y: f32, w: f32, h: f32| ([x, y, x + w, y + h], 0.9);
        // two near ones, one far, one far but lower than their feet (a child in front of them)
        assert_eq!(behind(&[at(0.2, 0.2, 0.2, 0.7), at(0.5, 0.25, 0.2, 0.65), at(0.8, 0.4, 0.05, 0.2), at(0.0, 0.7, 0.1, 0.28)]), [false, false, true, false]);
        // a face near the camera, cut off by the foot, and someone standing far off
        assert_eq!(behind(&[at(0.2, 0.55, 0.4, 0.45), at(0.7, 0.3, 0.08, 0.3)]), [false, true]);
        assert!(behind(&[]).is_empty());
    }
}
