//! Taking things out of a photo (docs/design/photos.md, Remove: the spec).
//! `spot` finds dust, a mark or a wire at a tap; `shadow` finds the one a thing
//! throws; `fill` makes up what was behind a selection from the rest of the
//! photo, and `Gone` is that as an edit keeps it, drawn into a picture of any
//! size; `behind` blurs or exchanges what is behind a subject; `clear`
//! makes a blurred photo clearer. None needs a
//! model, and the same photo and selection always give the same picture.
mod behind;
mod clear;
mod fill;
mod gone;
mod reflection;
mod shadow;
mod spot;

pub use behind::{alone, behind, Behind};
pub use clear::{blurred, clear};
pub use fill::fill;
pub use gone::Gone;
pub use reflection::reflection;
pub use shadow::shadow;
pub use spot::spot;
