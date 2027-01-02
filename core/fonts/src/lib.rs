//! The fonts every app shares (docs/design/app.md, Fonts). One file draws
//! everywhere: the window and the Rust that writes a file read the same bytes.
//! The small fonts are in here; a large one is named with its size and hash and
//! fetched by the app when first used; a person's own is read here first, as a
//! hostile file (`check`). What each is and where it comes from: README.md.
#![forbid(unsafe_code)]
mod draw;
mod lay;
mod list;
mod own;
pub use draw::{draw, fill, grown, soft, Drawn, Ink};
pub use lay::{lay, Align, Laid, Step, Style, MOST};
pub use list::{family, families, Family, File, Kind, Script, Where, PUBLIC_SANS, RELEASE};
pub use own::{check, Own, OWN_MOST};

use std::sync::Arc;

/// A font's bytes: one that came with the app, or one read from this device
#[derive(Clone, Debug)]
pub enum Bytes {
    Here(&'static [u8]),
    Read(Arc<[u8]>),
}

impl std::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Here(b) => b,
            Bytes::Read(b) => b,
        }
    }
}

/// The fonts that do not come with the app: a large one already on this
/// device, a person's own. None for one that is not here
pub trait Shelf {
    fn read(&self, id: &str, file: &str) -> Option<Arc<[u8]>>;
}

/// Nothing but what comes with the app
pub struct Bare;
impl Shelf for Bare {
    fn read(&self, _: &str, _: &str) -> Option<Arc<[u8]>> { None }
}

/// The bytes that draw `id` at `weight`, and whether this device has them
pub fn bytes(id: &str, weight: u16, shelf: &dyn Shelf) -> Option<Bytes> {
    let Some(f) = family(id) else { return shelf.read(id, id).map(Bytes::Read) };
    let file = f.file(weight);
    match file.at {
        Where::Here(b) => Some(Bytes::Here(b)),
        Where::Fetched { .. } => shelf.read(id, file.name).map(Bytes::Read),
    }
}
