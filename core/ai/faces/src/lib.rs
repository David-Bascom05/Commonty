//! Faces in a picture (docs/design/photos.md, People: the spec): where each
//! is, and numbers that are near each other for two pictures of one person.
//! Nothing here knows who anybody is, and nothing is kept: a picture goes in,
//! places and numbers come out.
//!
//! The model that makes the numbers can be exchanged: one of Commonty's list
//! (`models`), or a file of the person's own (`own`). Whoever asks knows only
//! `Faces`. Numbers of two models say nothing to each other, so they are
//! never kept without `Faces::id`.
mod find;
pub mod models;
pub mod own;
mod picture;

pub use find::{At, Finder, Found, Points, Ready};
pub use picture::Picture;
use serde::{Deserialize, Serialize};

/// Where something is in a picture, in parts of its width and height
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Place {
    /// How much of the two together is in both, 0 to 1
    pub fn shared(&self, o: &Place) -> f32 {
        let along = |a: f32, aw: f32, b: f32, bw: f32| ((a + aw).min(b + bw) - a.max(b)).max(0.0);
        let both = along(self.x, self.w, o.x, o.w) * along(self.y, self.h, o.y, o.h);
        let all = self.w * self.h + o.w * o.h - both;
        if all > 0.0 { both / all } else { 0.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Face {
    pub place: Place,
    /// how sure the finder is that it is a face, 0 to 1
    pub sure: f32,
    /// how well it can be told apart, 0 to 1: its size in the picture, and
    /// how far it is turned away
    pub clear: f32,
    /// of length one: two faces are as like as the sum of their products
    pub numbers: Vec<f32>,
}

/// At what likeness two faces are one person, which differs for each model
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Likeness {
    /// from here on they surely are
    pub surely: f32,
    /// below this they are not; between the two a person is asked
    pub maybe: f32,
}

/// Whatever finds faces and tells them apart. The rest of Commonty knows
/// only this
pub trait Faces: Send {
    /// What its numbers are told by: the model's own hash
    fn id(&self) -> &str;
    /// None: the model's maker did not say, and it is to be measured
    fn likeness(&self) -> Option<Likeness>;
    fn look(&mut self, picture: &Picture) -> Result<Vec<Face>, String>;
}

/// How like two faces are, -1 to 1. None: their numbers are not of one model
pub fn like(a: &[f32], b: &[f32]) -> Option<f32> {
    (a.len() == b.len() && !a.is_empty()).then(|| a.iter().zip(b).map(|(a, b)| a * b).sum())
}
