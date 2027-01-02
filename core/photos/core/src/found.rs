//! What was found of the people in a photo, as it is kept with the edit, so
//! that the photo looks the same on every device (photos.md, Portrait). Places
//! only, in fractions of the upright photo: nothing here says who somebody is,
//! and nothing can be compared with another photo's. People go by place, from
//! the left.
use base64::{engine::general_purpose::STANDARD_NO_PAD as B64, Engine};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Points to a face: 468 on its surface, then five to each iris.
pub const POINTS: usize = 478;
/// Points to a body, from the nose to the feet.
pub const JOINTS: usize = 33;
/// Most people in one photo.
pub const MOST_PEOPLE: usize = 32;
/// How far outside the photo a point may be, in its sides: a face cut by the edge.
const FAR: f32 = 1.0;

/// A place, in fractions of the photo's width and height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct At { pub x: f32, pub y: f32 }

/// What a part of the photo is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part { Hair, Body, Face, Clothes, Other }
pub const PARTS: [Part; 5] = [Part::Hair, Part::Body, Part::Face, Part::Clothes, Part::Other];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    /// which way of finding made it: a later one never changes an edit that has one
    pub v: u32,
    pub people: Vec<Person>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<Face>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Body>,
}

/// A face: its points, and what the photo is round it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Face {
    #[serde(serialize_with = "points_to", deserialize_with = "points_from")]
    pub at: Vec<At>,
    pub round: Area,
}

/// A body: its points, how well each is seen (0 to 1), and the person's outline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Body {
    #[serde(serialize_with = "points_to", deserialize_with = "points_from")]
    pub at: Vec<At>,
    pub seen: Vec<f32>,
    pub round: Area,
}

/// A square of the photo, perhaps turned, and how much of each part is in
/// each of its cells, 0 to 15.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    /// its middle, half its width as a fraction of the photo's width, its turn in radians
    pub mid: At,
    pub half: f32,
    pub turn: f32,
    /// cells to a side
    pub side: usize,
    /// a byte a cell and part, in `PARTS`' order, one part after the other
    pub parts: Vec<u8>,
}

/// Cells to an area's side, at most.
pub const MOST_SIDE: usize = 256;

impl Area {
    /// A part's amount in each cell, 0 to 1.
    pub fn part(&self, p: Part) -> Vec<f32> {
        let n = self.side * self.side;
        self.parts[p as usize * n..][..n].iter().map(|&v| f32::from(v) / 15.0).collect()
    }

    /// Where a place of the photo is in it, 0 to 1 within; `aspect` is the
    /// photo's height by its width.
    pub fn within(&self, p: At, aspect: f32) -> At {
        let (dx, dy) = (p.x - self.mid.x, (p.y - self.mid.y) * aspect);
        let (s, c) = self.turn.sin_cos();
        At { x: (dx * c + dy * s) / self.half * 0.5 + 0.5, y: (dy * c - dx * s) / self.half * 0.5 + 0.5 }
    }

    fn check(&self) -> Result<(), String> {
        let near = |v: f32| v.is_finite() && (-FAR..=1.0 + FAR).contains(&v);
        let sound = near(self.mid.x) && near(self.mid.y) && self.half.is_finite() && self.half > 0.0 && self.half <= 4.0 && self.turn.is_finite() && self.turn.abs() <= 7.0;
        if !sound || !(1..=MOST_SIDE).contains(&self.side) || self.parts.len() != self.side * self.side * PARTS.len() || self.parts.iter().any(|&v| v > 15) { return Err("a found person with a bad outline".into()); }
        Ok(())
    }
}

impl Found {
    /// What a device or a program says was found is checked before it is kept or drawn.
    pub fn check(&self) -> Result<(), String> {
        let bad = |what: &str| Err(format!("a found person with a bad {what}"));
        if self.people.len() > MOST_PEOPLE { return bad("number"); }
        let near = |a: &[At]| a.iter().all(|p| [p.x, p.y].iter().all(|v| v.is_finite() && (-FAR..=1.0 + FAR).contains(v)));
        for p in &self.people {
            if p.face.is_none() && p.body.is_none() { return bad("nothing"); }
            if let Some(f) = &p.face { if f.at.len() != POINTS || !near(&f.at) { return bad("face"); } f.round.check()?; }
            if let Some(b) = &p.body {
                if b.at.len() != JOINTS || !near(&b.at) || b.seen.len() != JOINTS || b.seen.iter().any(|v| !(0.0..=1.0).contains(v)) { return bad("body"); }
                b.round.check()?;
            }
        }
        Ok(())
    }
}

// a place in two bytes: 1/16384 of a side, finer than a pixel of a 16,000 wide photo
const FINE: f32 = 16384.0;

/// A place as it is kept, to the step it is kept in: found and read back are the same.
pub fn step(v: f32) -> f32 { (v.clamp(-FAR, 1.0 + FAR - 1.0 / FINE) * FINE).round() / FINE }

fn points_to<S: Serializer>(at: &[At], s: S) -> Result<S::Ok, S::Error> {
    let b: Vec<u8> = at.iter().flat_map(|p| [p.x, p.y]).flat_map(|v| ((step(v) * FINE) as i16).to_le_bytes()).collect();
    s.serialize_str(&B64.encode(b))
}
fn points_from<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<At>, D::Error> {
    let text = String::deserialize(d)?;
    if text.len() > POINTS * 4 * 4 / 3 + 4 { return Err(serde::de::Error::custom("too many points")); }
    let b = B64.decode(text).map_err(serde::de::Error::custom)?;
    let v = |c: &[u8]| f32::from(i16::from_le_bytes([c[0], c[1]])) / FINE;
    Ok(b.chunks_exact(4).map(|c| At { x: v(c), y: v(&c[2..]) }).collect())
}

#[derive(Serialize, Deserialize)]
struct Kept { at: [f32; 2], half: f32, turn: f32, side: usize, cells: String }

impl Serialize for Area {
    // in runs: how much, and how many cells of it, as most of a part is all or nothing
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut runs = Vec::new();
        let mut rest = &self.parts[..];
        while let Some(&v) = rest.first() {
            let n = rest.iter().take_while(|&&x| x == v).count();
            rest = &rest[n..];
            // up to 15 in the same byte; else 0 there, and the number in two after it
            let mut n = n;
            while n > 0 {
                if n < 16 { runs.push(v | (n as u8) << 4); break; }
                let some = n.min(65_535);
                runs.push(v);
                runs.extend((some as u16).to_le_bytes());
                n -= some;
            }
        }
        Kept { at: [self.mid.x, self.mid.y], half: self.half, turn: self.turn, side: self.side, cells: B64.encode(runs) }.serialize(s)
    }
}
impl<'de> Deserialize<'de> for Area {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let k = Kept::deserialize(d)?;
        let bad = || serde::de::Error::custom("an outline that does not add up");
        if k.side == 0 || k.side > MOST_SIDE { return Err(bad()); }
        let n = k.side * k.side * PARTS.len();
        let runs = B64.decode(k.cells).map_err(serde::de::Error::custom)?;
        let mut parts = Vec::with_capacity(n);
        let mut at = 0;
        while let Some(&b) = runs.get(at) {
            let (v, short) = (b & 15, usize::from(b >> 4));
            let many = if short > 0 { at += 1; short } else {
                let Some(c) = runs.get(at + 1..at + 3) else { return Err(bad()) };
                at += 3;
                usize::from(u16::from_le_bytes([c[0], c[1]]))
            };
            if many == 0 || parts.len() + many > n { return Err(bad()); }
            parts.resize(parts.len() + many, v);
        }
        if parts.len() != n { return Err(bad()); }
        Ok(Area { mid: At { x: k.at[0], y: k.at[1] }, half: k.half, turn: k.turn, side: k.side, parts })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(side: usize) -> Area {
        let n = side * side * PARTS.len();
        Area { mid: At { x: 0.5, y: 0.25 }, half: 0.2, turn: 0.1, side, parts: (0..n).map(|i| if i % 700 < 680 { (i / 9000 % 16) as u8 } else { (i % 16) as u8 }).collect() }
    }
    fn found() -> Found {
        let at = |n: usize| (0..n).map(|i| At { x: step(i as f32 / n as f32 * 1.2 - 0.1), y: step(0.3) }).collect::<Vec<_>>();
        Found { v: 1, people: vec![Person { face: Some(Face { at: at(POINTS), round: area(128) }), body: Some(Body { at: at(JOINTS), seen: vec![0.5; JOINTS], round: area(64) }) }] }
    }

    #[test]
    fn what_was_found_is_read_back_as_it_was() {
        let f = found();
        f.check().unwrap();
        let json = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<Found>(&json).unwrap(), f);
        assert!(json.len() < 40_000, "{}", json.len());
    }

    #[test]
    fn a_found_person_that_does_not_add_up_is_refused() {
        let with = |f: &dyn Fn(&mut Person)| { let mut x = found(); f(&mut x.people[0]); x.check() };
        assert!(with(&|_| ()).is_ok());
        assert!(with(&|p| { p.face.as_mut().unwrap().at.pop(); }).is_err());
        assert!(with(&|p| p.face.as_mut().unwrap().at[3].x = f32::NAN).is_err());
        assert!(with(&|p| p.face.as_mut().unwrap().at[3].y = 9.0).is_err());
        assert!(with(&|p| p.face.as_mut().unwrap().round.half = 0.0).is_err());
        assert!(with(&|p| p.face.as_mut().unwrap().round.parts[0] = 16).is_err());
        assert!(with(&|p| p.body.as_mut().unwrap().seen[0] = 2.0).is_err());
        assert!(with(&|p| { p.face = None; p.body = None; }).is_err());
        assert!(Found { v: 1, people: vec![found().people[0].clone(); MOST_PEOPLE + 1] }.check().is_err());
        // cells that say more than there are, fewer, or a size that would fill the memory
        for (side, cells) in [(1, "HwAA"), (2, "/w"), (100_000, "AP//"), (0, ""), (1, "AA"), (1, "AAAA")] {
            assert!(serde_json::from_str::<Area>(&format!(r#"{{"at":[0,0],"half":1,"turn":0,"side":{side},"cells":"{cells}"}}"#)).is_err(), "{side} {cells}");
        }
    }
}
