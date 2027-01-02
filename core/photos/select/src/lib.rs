//! Selecting in a photo (docs/design/photos.md, Selecting: the spec). Remove,
//! Adjust's masks, Portrait's brushes, stickers and the background all take a
//! `Selection`, and none of them knows how it was made.
//!
//! Places are fractions of the photo as taken and upright, before any turn or
//! crop, so a selection stays on its thing whatever else is edited. Pictures
//! are linear light. What finds things is a `Finder`, a model or not; `Plain`
//! is the one without a model.
mod edge;
mod find;
mod letters;
mod mask;
mod matte;
mod plain;
mod selection;
mod spot;
mod texted;
mod wire;

pub use edge::soften_to;
pub use find::{Ask, Finder, Found, Picture, Reading, Ready, Why};
pub use letters::letters;
pub use mask::{Mask, MOST_SIDE};
pub use plain::Plain;
pub use selection::{How, Selecting, Selection, Step};
pub use spot::spot;
pub use texted::Texted;
pub use wire::wire;
