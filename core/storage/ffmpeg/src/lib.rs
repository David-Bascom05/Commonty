//! ffmpeg over an untrusted file, for Movies and Photos (docs/design/movies.md,
//! Playing): `sandbox` holds it to its own process, user and one connection,
//! `serve` answers that connection with the file's bytes by range, and
//! `still` makes one picture of a video with them, `film` a video of pictures,
//! and `remake` what one made from
//! another needs of it: its size and its sound
pub mod clip;
// (elsewhere it only says that no video can be made)
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
pub mod film;
pub mod remake;
pub mod sandbox;
pub mod serve;
pub mod still;
