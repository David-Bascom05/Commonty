//! What a collage is, as it is kept. Places and lengths are fractions, so the
//! same collage is drawn on a phone and printed: an area's place is of the
//! page's width and height, gaps, corners and borders of its shorter side.
//! What a later version adds is kept as it came.
use crate::size::Size;
use commonty_photos_core::recipe::{Recipe, Rect};
use commonty_photos_pieces::{colour, Piece, Place};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Collage {
    #[serde(default)]
    pub title: String,
    pub size: Size,
    pub pages: Vec<Page>,
    /// when it was made and last changed
    #[serde(default)]
    pub made: i64,
    #[serde(default)]
    pub changed: i64,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: String,
    /// its photos lie loose (`Tile::at`); its areas wait for the way back
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
    /// the template it was made from; none for a plain grid
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    pub areas: Vec<Area>,
    #[serde(default)]
    pub tiles: Vec<Tile>,
    #[serde(default)]
    pub pieces: Vec<Piece>,
    #[serde(default)]
    pub ground: Ground,
    /// between photos
    #[serde(default)]
    pub gap: f32,
    /// from the page's edge
    #[serde(default)]
    pub edge: f32,
    /// the photos' corners
    #[serde(default)]
    pub round: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<Border>,
    /// the person moved its lines: a photo more or less changes no more than
    /// the place it goes to or leaves
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hand: bool,
    /// the arrangement it has: Shuffle takes the next
    #[serde(default)]
    pub seed: u64,
    /// the lines each other way had, by its template's name or "": going back
    /// finds them as they were
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub was: BTreeMap<String, Vec<Area>>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// A part of the page that photos share.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub at: Rect,
    /// degrees clockwise about its middle
    #[serde(default, skip_serializing_if = "none")]
    pub turn: f32,
    /// how its photos share it; none has none yet
    #[serde(default)]
    pub tree: Option<Node>,
    /// each photo in it turned a little, this many degrees at most
    #[serde(default, skip_serializing_if = "none")]
    pub askew: f32,
    /// photos it takes at most, 0 for any number
    #[serde(default, skip_serializing_if = "zero")]
    pub most: u32,
    /// photos in it stand in order, not where they fit best: "even" in equal
    /// places, "rows" and "columns" in one line of them, "down" and "across"
    /// in a line with each in its own shape
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<String>,
    /// its own, over the page's
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
}
fn none(v: &f32) -> bool { *v == 0.0 }
fn zero(v: &u32) -> bool { *v == 0 }

/// A photo's place by its tile's id, or a place divided: side by side
/// (`across`) or one over another, each part with its share.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Node {
    Tile(String),
    Split { across: bool, parts: Vec<Part> },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part { pub share: f32, pub node: Node }

/// A photo on a page: the library's own, used and not copied.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tile {
    pub id: String,
    /// the photo's entry, in hex
    pub photo: String,
    /// how it is edited here: the photo's own edit when it came, until the
    /// person takes over a later one or changes it here
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<Recipe>,
    /// its size as edited, for its shape
    pub w: u32,
    pub h: u32,
    /// where the eye goes: the middle of it when nobody moved it
    #[serde(default = "middle")]
    pub focus: (f32, f32),
    /// what must not be cut: faces, in fractions of it
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<Rect>,
    /// how good a picture it is, about 1: the better are larger
    #[serde(default = "plain", skip_serializing_if = "is_plain")]
    pub score: f32,
    /// its colour on the whole: what goes beside it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// how the person moved it within its place
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<View>,
    /// the person put it where it is: Shuffle leaves it there
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub placed: bool,
    /// where it lies on a free page
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Place>,
    #[serde(default, skip_serializing_if = "none")]
    pub z: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
    /// the photo is gone from the library: the picture kept of it, by its
    /// hash. It was drawn with the edit it had, and `edit` is what was done since
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}
fn middle() -> (f32, f32) { (0.5, 0.5) }
fn plain() -> f32 { 1.0 }
fn is_plain(v: &f32) -> bool { *v == 1.0 }

/// The part of a photo that is shown: its middle there, and how much larger
/// than what just fills the place. Under 1 it is shown smaller, whole at least.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Border { pub width: f32, pub color: String }

/// What goes round a photo: its width on three sides, and below.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub color: String,
    pub width: f32,
    /// below the photo, where an instant picture has more; 0 is as the sides
    #[serde(default, skip_serializing_if = "none")]
    pub foot: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shadow: bool,
}

/// What lies under everything.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Ground {
    Color { color: String },
    /// from one colour to another, `turn` degrees from downwards
    Fade { from: String, to: String, #[serde(default)] turn: f32 },
    /// one of the page's photos, blurred; none is the first
    Photo { #[serde(default)] tile: Option<String>, #[serde(default)] dim: f32 },
    /// drawn here: "plain", "kraft", "dots", "lines", "squares", "film"
    Paper { paper: String, #[serde(default)] color: Option<String> },
}
impl Default for Ground { fn default() -> Self { Ground::Color { color: "#FFFFFF".into() } } }
pub(crate) const PAPERS: [&str; 6] = ["plain", "kraft", "dots", "lines", "squares", "film"];

pub(crate) fn an_id(id: &str) -> bool { (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') }
fn a_photo(id: &str) -> bool { id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) }

impl Node {
    /// Its photos' ids, in the order they are met.
    pub fn tiles(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.each(&mut |t| out.push(t));
        out
    }
    fn each<'a>(&'a self, f: &mut dyn FnMut(&'a str)) {
        match self { Node::Tile(t) => f(t), Node::Split { parts, .. } => for p in parts { p.node.each(f); } }
    }
    fn check(&self, deep: u32) -> bool {
        match self {
            Node::Tile(t) => an_id(t),
            Node::Split { parts, .. } => deep < 40 && (2..=crate::MOST_TILES).contains(&parts.len()) && parts.iter().all(|p| p.share.is_finite() && p.share > 0.0 && p.share <= 1e6 && p.node.check(deep + 1)),
        }
    }
    pub(crate) fn rename(&mut self, from: &str, to: &str) {
        match self { Node::Tile(t) => if t == from { *t = to.into(); }, Node::Split { parts, .. } => for p in parts { p.node.rename(from, to); } }
    }
    /// Without a photo: those beside it share its place. None if it was all.
    pub(crate) fn without(self, id: &str) -> Option<Node> {
        match self {
            Node::Tile(t) => (t != id).then_some(Node::Tile(t)),
            Node::Split { across, parts } => {
                let mut left: Vec<Part> = parts.into_iter().filter_map(|p| Some(Part { share: p.share, node: p.node.without(id)? })).collect();
                match left.len() { 0 => None, 1 => left.pop().map(|p| p.node), _ => Some(Node::Split { across, parts: left }) }
            }
        }
    }
}

impl Frame {
    pub(crate) fn check(&self) -> Result<(), String> {
        if colour(&self.color).is_none() || !(0.0..=0.3).contains(&self.width) || !(0.0..=0.6).contains(&self.foot) { return Err("a bad frame".into()); }
        Ok(())
    }
}

impl Ground {
    pub(crate) fn check(&self) -> Result<(), String> {
        let ok = match self {
            Ground::Color { color } => colour(color).is_some(),
            Ground::Fade { from, to, turn } => colour(from).is_some() && colour(to).is_some() && turn.is_finite(),
            Ground::Photo { tile, dim } => tile.as_ref().is_none_or(|t| an_id(t)) && (-1.0..=1.0).contains(dim),
            Ground::Paper { paper, color } => PAPERS.contains(&paper.as_str()) && color.as_ref().is_none_or(|c| colour(c).is_some()),
        };
        if ok { Ok(()) } else { Err("a bad background".into()) }
    }
}

impl Tile {
    /// Its shape as edited: its width for a height of 1.
    pub fn aspect(&self) -> f32 { self.w as f32 / self.h as f32 }
    pub(crate) fn check(&self) -> Result<(), String> {
        let bad = |w: &str| Err(format!("a photo with a bad {w}"));
        if !an_id(&self.id) || !a_photo(&self.photo) || self.kept.as_ref().is_some_and(|k| !a_photo(k)) { return bad("name"); }
        if self.w == 0 || self.h == 0 || self.w > 200_000 || self.h > 200_000 { return bad("size"); }
        let unit = |v: f32| (-0.001..=1.001).contains(&v);
        if !unit(self.focus.0) || !unit(self.focus.1) || self.faces.len() > 200 || !self.faces.iter().all(|f| [f.x, f.y, f.w, f.h, f.x + f.w, f.y + f.h].into_iter().all(unit)) { return bad("place to look at"); }
        if !(0.01..=100.0).contains(&self.score) || self.color.as_ref().is_some_and(|c| colour(c).is_none()) { return bad("look"); }
        if let Some(v) = self.view { if !unit(v.x) || !unit(v.y) || !(0.01..=50.0).contains(&v.zoom) { return bad("view"); } }
        if let Some(r) = &self.edit { r.check()?; }
        if let Some(a) = &self.at { a.check()?; if a.w <= 0.0 || a.h <= 0.0 { return bad("place"); } }
        if !self.z.is_finite() { return bad("place"); }
        self.frame.as_ref().map_or(Ok(()), Frame::check)
    }
}

impl Page {
    pub fn tile(&self, id: &str) -> Option<&Tile> { self.tiles.iter().find(|t| t.id == id) }
    pub fn tile_mut(&mut self, id: &str) -> Option<&mut Tile> { self.tiles.iter_mut().find(|t| t.id == id) }
    /// Which way it is shown: its template's name, "" for a plain grid.
    pub fn way(&self) -> &str { self.template.as_deref().unwrap_or("") }

    pub(crate) fn check(&self) -> Result<(), String> {
        if !an_id(&self.id) || self.template.as_ref().is_some_and(|t| !an_id(t)) { return Err("a page with a bad name".into()); }
        if self.tiles.len() > crate::MOST_TILES || self.pieces.len() > 500 || self.areas.len() > 100 || self.was.len() > 60 { return Err("too much on one page".into()); }
        let mut ids = BTreeSet::new();
        for t in &self.tiles { t.check()?; if !ids.insert(t.id.as_str()) { return Err("two photos of one name".into()); } }
        let mut named = BTreeSet::new();
        for p in &self.pieces { p.check()?; if !an_id(&p.id) || !named.insert(p.id.as_str()) { return Err("two things of one name".into()); } }
        for a in self.areas.iter().chain(self.was.values().flatten()) {
            let r = a.at;
            let ok = [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite() && v.abs() <= 4.0) && r.w > 0.0 && r.h > 0.0 && a.turn.is_finite() && (0.0..=45.0).contains(&a.askew) && a.form.as_ref().is_none_or(|f| ["even", "rows", "columns", "down", "across"].contains(&f.as_str())) && a.gap.is_none_or(length) && a.round.is_none_or(|r| (0.0..=0.5).contains(&r));
            if !ok || a.tree.as_ref().is_some_and(|t| !t.check(0)) { return Err("a page divided badly".into()); }
            if let Some(f) = &a.frame { f.check()?; }
        }
        // each photo has one place, and each place a photo that is there
        let mut seen = BTreeSet::new();
        for t in self.areas.iter().filter_map(|a| a.tree.as_ref()).flat_map(Node::tiles) {
            if !ids.contains(t) || !seen.insert(t) { return Err("a page divided badly".into()); }
        }
        if !length(self.gap) || !length(self.edge) || !(0.0..=0.5).contains(&self.round) { return Err("a page with bad spacing".into()); }
        if let Some(b) = &self.border { if !length(b.width) || colour(&b.color).is_none() { return Err("a bad border".into()); } }
        self.ground.check()
    }
}
fn length(v: f32) -> bool { (0.0..=0.25).contains(&v) }

impl Collage {
    /// Anything read, from a window, a program or another device, is checked
    /// before it is kept or drawn.
    pub fn check(&self) -> Result<(), String> {
        self.size.check()?;
        if self.title.chars().count() > 300 { return Err("a title is 300 letters at most".into()); }
        if self.pages.is_empty() || self.pages.len() > crate::MOST_PAGES { return Err(format!("a collage has 1 to {} pages", crate::MOST_PAGES)); }
        let mut ids = BTreeSet::new();
        for p in &self.pages { p.check()?; if !ids.insert(p.id.as_str()) { return Err("two pages of one name".into()); } }
        Ok(())
    }
    /// The pictures it keeps of photos that are gone.
    pub fn kept(&self) -> BTreeSet<String> { self.pages.iter().flat_map(|p| &p.tiles).filter_map(|t| t.kept.clone()).collect() }
    /// Every photo in it, each once.
    pub fn photos(&self) -> BTreeSet<&str> { self.pages.iter().flat_map(|p| &p.tiles).map(|t| t.photo.as_str()).collect() }
}
