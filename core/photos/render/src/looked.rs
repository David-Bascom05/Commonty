//! A photo as a tool may look at it (ask.rs): its size is known, and the
//! screen's picture of it is read only by a tool that looks.
use crate::ask::Seen;
use image::RgbImage;
use std::cell::OnceCell;

pub struct Looked<F: Fn() -> Result<Vec<u8>, String>> {
    size: (u32, u32),
    screen: F,
    picture: OnceCell<Result<RgbImage, String>>,
}

impl<F: Fn() -> Result<Vec<u8>, String>> Looked<F> {
    /// A photo of this size, upright, and how its screen's picture is read.
    pub fn new(size: (u32, u32), screen: F) -> Self { Self { size, screen, picture: OnceCell::new() } }
}

impl<F: Fn() -> Result<Vec<u8>, String>> Seen for Looked<F> {
    fn picture(&self) -> Result<&RgbImage, String> {
        self.picture.get_or_init(|| image::load_from_memory(&(self.screen)()?).map(|i| i.into_rgb8()).map_err(|e| e.to_string())).as_ref().map_err(Clone::clone)
    }
    fn size(&self) -> Result<(u32, u32), String> { Ok(self.size) }
}
