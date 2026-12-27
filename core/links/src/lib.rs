//! Links for people without Commonty (docs/design/links.md): whoever has the
//! link opens what it shows in any browser. Every app's links are these; nothing
//! here knows what a file, a photo or a song is.
//!
//! - [`link`]: the link, and the keys made from the part after its `#`;
//! - [`seal`]: the sealed list and the parts it names, as a browser opens them;
//! - [`added`]: what a visitor adds, sealed so that only the owner opens it;
//! - [`index`]: what a box is told of a member's links, no name and no key;
//! - [`door`]: what a box answers a stranger, and its limits;
//! - [`inbox`]: where a box keeps what was added until the owner has it;
//! - [`pieces`]: the sealed bytes, from a bounded cache or the boxes.

pub mod added;
pub mod door;
pub mod inbox;
pub mod index;
pub mod link;
pub mod opens;
pub mod pieces;
pub mod seal;
