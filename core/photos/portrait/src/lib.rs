//! Finding people in a photo for Photos' Portrait (docs/design/photos.md,
//! Portrait: the spec): where faces, their parts, hair, skin and bodies are, and
//! nothing of who somebody is. Pure functions on a picture and the models'
//! bytes: no file, no network, nothing kept between two calls.
pub mod find;
pub mod follow;
pub mod models;
mod rows;
pub mod run;
