//! Photos' People without I/O (docs/design/photos.md, People: the spec).
//! Two things kept apart: `group` puts faces that look alike together, by
//! numbers of one model, and can be done again at any time; `said` is what
//! the person said, each word of it about a photo and a place in it, never
//! about numbers or a group. Nothing here knows who anybody is.
pub mod clothes;
pub mod group;
pub mod said;
pub mod shown;

use serde::{Deserialize, Serialize};

/// Where a face is, in parts of its photo's width and height
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Two places this much on each other are one face, whichever model found it
const SAME: f32 = 0.35;

impl Place {
    /// How much of the two together is in both, 0 to 1
    pub fn shared(&self, o: &Place) -> f32 {
        let along = |a: f32, aw: f32, b: f32, bw: f32| ((a + aw).min(b + bw) - a.max(b)).max(0.0);
        let both = along(self.x, self.w, o.x, o.w) * along(self.y, self.h, o.y, o.h);
        let all = self.w * self.h + o.w * o.h - both;
        if all > 0.0 { both / all } else { 0.0 }
    }

    pub fn same(&self, o: &Place) -> bool {
        self.shared(o) >= SAME
    }
}

/// A photo's id in hex, as its entry has it
pub type Photo = String;

/// A face as the person means it: a photo, and a place in it
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub photo: Photo,
    pub place: Place,
}
