//! Shared by the tests that look at faces: the list's own files, by hash, and
//! made-up faces (drawn by core/photos/testing, nobody's photo).
#![allow(dead_code)]
#[path = "../../../engine/tests/common/mod.rs"]
pub mod engine;
#[allow(unused_imports)]
pub use engine::{auraface, face_finder as finder, face_points as points, sface};

pub struct Rgb {
    pub w: usize,
    pub h: usize,
    pub bytes: Vec<u8>,
}

fn read(jpeg: &[u8]) -> Rgb {
    let i = image::load_from_memory(jpeg).unwrap().to_rgb8();
    Rgb { w: i.width() as usize, h: i.height() as usize, bytes: i.into_raw() }
}
/// One made-up head: in a light and a dark tone of skin, leaning, and turned to a side
pub fn light() -> Rgb {
    read(include_bytes!("../data/light.jpg"))
}
pub fn dark() -> Rgb {
    read(include_bytes!("../data/dark.jpg"))
}
pub fn leaning() -> Rgb {
    read(include_bytes!("../data/leaning.jpg"))
}
pub fn turned() -> Rgb {
    read(include_bytes!("../data/turned.jpg"))
}

/// Pictures of one height beside each other
pub fn beside(all: &[Rgb]) -> Rgb {
    let (h, w) = (all[0].h, all.iter().map(|p| p.w).sum());
    let bytes = (0..h).flat_map(|y| all.iter().flat_map(move |p| &p.bytes[y * p.w * 3..(y + 1) * p.w * 3])).copied().collect();
    Rgb { w, h, bytes }
}
