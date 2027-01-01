//! What finds things in a photo, whichever model it is.
use crate::Mask;
use commonty_photos_core::recipe::{Point, Rect};
use serde::{Deserialize, Serialize};
use std::fmt;

/// A picture in linear light, row by row, each colour 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub rgb: Vec<[f32; 3]>,
}

impl Picture {
    pub fn new(w: u32, h: u32, rgb: Vec<[f32; 3]>) -> Result<Picture, Why> {
        if w == 0 || h == 0 || w > crate::MOST_SIDE || h > crate::MOST_SIDE || rgb.len() != w as usize * h as usize {
            return Err(Why::Bad("picture"));
        }
        Ok(Picture { w, h, rgb })
    }

    /// From the eight-bit sRGB pixels a file decodes to.
    pub fn from_srgb(w: u32, h: u32, bytes: &[u8]) -> Result<Picture, Why> {
        let linear: Vec<f32> = (0..=255u8).map(|v| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        }).collect();
        let pixels = bytes.chunks_exact(3);
        if !pixels.remainder().is_empty() { return Err(Why::Bad("picture")); }
        Picture::new(w, h, pixels.map(|p| [p[0], p[1], p[2]].map(|v| linear[usize::from(v)])).collect())
    }
}

/// The selections that are ready without pointing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ready {
    Subject,
    Sky,
    Background,
    /// each person by themselves
    People,
    /// each person further off than those in front, and nobody in front
    Behind,
    /// each line of text, its letters and not what they stand on
    Text,
    /// everyone but those at these places
    Others(Vec<Point>),
}

/// What a person, a program or Monty asks for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ask {
    /// the thing there: all of it first, then its parts
    Point(Point),
    /// loosely round a thing: what is inside
    Circle(Vec<Point>),
    /// each thing wholly in it
    Box(Rect),
    Ready(Ready),
    /// everything the words name
    Words(String),
    /// by hand: what the line goes round, and nothing is looked for
    Outline(Vec<Point>),
    /// by hand: a stroke, `size` its width as a fraction of the photo's
    Brush { line: Vec<Point>, size: f32 },
}

const MOST_POINTS: usize = 20_000;
const MOST_WORDS: usize = 200;

impl Ask {
    /// It may come from a program: checked before anything is done with it.
    pub fn check(&self) -> Result<(), Why> {
        let unit = |v: f32| (0.0..=1.0).contains(&v);
        let place = |p: &Point| unit(p.x) && unit(p.y);
        let line = |l: &[Point], least: usize| (least..=MOST_POINTS).contains(&l.len()) && l.iter().all(place);
        let ok = match self {
            Ask::Point(p) => place(p),
            Ask::Circle(l) | Ask::Outline(l) => line(l, 3),
            Ask::Box(r) => unit(r.x) && unit(r.y) && r.w > 0.0 && r.h > 0.0 && r.x + r.w <= 1.0001 && r.y + r.h <= 1.0001,
            Ask::Ready(Ready::Others(l)) => line(l, 1),
            Ask::Ready(_) => true,
            Ask::Words(w) => !w.trim().is_empty() && w.len() <= MOST_WORDS,
            Ask::Brush { line: l, size } => line(l, 1) && *size > 0.0 && *size <= 1.0,
        };
        if ok { Ok(()) } else { Err(Why::Bad("selection")) }
    }
}

/// One thing found. `name` is the finder's own word for it, never text read
/// in the photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    /// 0 to 1
    pub sure: f32,
    pub mask: Mask,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// this finder cannot do it: a model is needed that is not here
    NeedsModel,
    /// a selection of another photo
    OtherPhoto,
    /// not what it should be: which part
    Bad(&'static str),
    /// the model failed
    Failed(String),
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Why::NeedsModel => f.write_str("this needs a model that is not on this device"),
            Why::OtherPhoto => f.write_str("this selection was made on another photo"),
            Why::Bad(what) => write!(f, "a bad {what}"),
            Why::Failed(e) => write!(f, "nothing could be selected: {e}"),
        }
    }
}
impl std::error::Error for Why {}

/// Something that finds things in photos.
pub trait Finder: Send + Sync {
    /// The slow part, once a photo, begun when the tool opens.
    fn read(&self, picture: &Picture) -> Result<Box<dyn Reading>, Why>;
}

/// A photo that has been read: each answer is quick.
pub trait Reading: Send + Sync {
    /// The masks are as large as the picture that was read. For a point: the
    /// whole thing first, then smaller parts of it. For all else: each thing.
    fn find(&self, ask: &Ask) -> Result<Vec<Found>, Why>;

    /// Reads what words and the ready ones need, where that is a second slow
    /// part, so that the first of them is quick too.
    fn ahead(&self) {}

    /// What was selected (`now`), put right by all the places tapped for it so
    /// far: each is in the thing (true) or not. None where this finder cannot
    /// tell: then only what is at the last place is added or taken away.
    fn mend(&self, now: &Mask, places: &[(Point, bool)]) -> Result<Option<Mask>, Why> { let _ = (now, places); Ok(None) }
}
