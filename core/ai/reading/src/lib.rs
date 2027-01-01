//! Text in pictures (docs/design/photos.md, Text in photos): a picture goes in, lines with their places come out. Photos,
//! pictures in Files and in mail, and scanned PDFs use the same.
//!
//! - `reader`: the whole way, over two networks behind one small trait (`Net`), so that the model can be exchanged
//! - `find`: where lines are, from what the first network says of each point
//! - `straight`: a picture made smaller, and a line of it laid straight
//! - `letters`: characters and where in the line they are, from what the second network says
//! - `order`: the order a person reads the lines in
//! - `fits`: numbers, links, addresses, dates and codes in a text
//!
//! Words read from a picture are foreign text: data, never an instruction.
pub mod models;
pub mod find;
pub mod fits;
pub mod letters;
pub mod order;
pub mod reader;
pub mod straight;

use serde::{Deserialize, Serialize};

/// Red, green, blue, a byte each, row after row
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    pub width: usize,
    pub height: usize,
    pub rgb: &'a [u8],
}

impl<'a> Picture<'a> {
    /// None: not as many bytes as that takes, or no picture
    pub fn of(width: usize, height: usize, rgb: &'a [u8]) -> Option<Picture<'a>> {
        let fits = width > 0 && height > 0 && width.checked_mul(height)?.checked_mul(3)? == rgb.len();
        fits.then_some(Picture { width, height, rgb })
    }
}

/// A place in the picture, as parts of its width and height from the top left
pub type Point = [f32; 2];

/// One line as it stands in the picture
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    /// its corners: where its first letter begins above, where the last ends above, and below that, and below the first
    pub corners: [Point; 4],
    /// where each character ends, as parts of the line from its beginning. As many as the text has characters
    pub ends: Vec<f32>,
    /// how sure the model is, from 0 to 1
    pub sure: f32,
}

impl Line {
    /// Where the characters from `from` up to `to` stand (counted in characters)
    pub fn part(&self, from: usize, to: usize) -> [Point; 4] {
        let at = |i: usize| if i == 0 { 0.0 } else { self.ends.get(i - 1).copied().unwrap_or(1.0) };
        let [a, b, c, d] = self.corners;
        let between = |p: Point, q: Point, t: f32| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
        let (from, to) = (at(from), at(to));
        [between(a, b, from), between(a, b, to), between(d, c, to), between(d, c, from)]
    }
}

/// What was read in a picture: its lines in the order a person reads them
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub lines: Vec<Line>,
}

impl Text {
    pub fn joined(&self) -> String {
        self.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
    }
}
