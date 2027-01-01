//! Taking things out of a photo (docs/design/photos.md, Remove: the spec).
//! `spot` finds dust, a mark or a wire at a tap; `fill` makes up what was
//! behind a selection from the rest of the photo, and `Gone` is that as an
//! edit keeps it, drawn into a picture of any size. Neither needs a model, and
//! the same photo and selection always give the same picture.
mod fill;
mod gone;
mod spot;

pub use fill::fill;
pub use gone::Gone;
pub use spot::spot;
