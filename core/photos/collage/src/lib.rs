//! Collages (docs/design/photos.md, Collages: the spec): what one is, how its
//! photos find their places by themselves, its templates, and how it is drawn.
//! Everything here is rules and sums on what it is given: it reads no library,
//! no network and no clock.
//!
//! A collage is a page or several. A page has areas, each divided among its
//! photos by lines (a grid is one area as large as the page, a template has
//! several), or its photos lie loose where the person put them; words,
//! stickers and months lie over them all. Going from one way to another keeps
//! both: the photos, how each is cut, the loose places and the lines.
mod arrange;
mod cells;
mod change;
mod draw;
mod join;
mod jpeg;
mod model;
mod pdf;
mod see;
mod size;
mod template;
mod together;

pub use arrange::{fill, Want};
pub use cells::{cells, view_box, Cell, LEAST_CELL};
pub use change::{Change, Fresh, MOST_PAGES, MOST_TILES};
pub use join::{join, merged};
pub use jpeg::{jpeg, png, png_over, read, smaller};
pub use draw::{draw, draw_ground, drawn_size, Sources};
pub use model::{Area, Border, Collage, Frame, Ground, Node, Page, Part, Tile, View};
pub use pdf::pdf;
pub use see::{see, Seen};
pub use image::RgbImage;
pub use size::{sizes, Named, Size, Unit};
pub use together::{Book, MOST_BOOK, SEEN};
pub use template::{template, templates, Template};
