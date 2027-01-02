//! ffmpeg over an untrusted file, for Movies and Photos (docs/design/movies.md,
//! Playing): `sandbox` holds it to its own process, user and one connection,
//! `serve` answers that connection with the file's bytes by range, and
//! `still` makes one picture of a video with them, and `film` a video of pictures
pub mod clip;
pub mod film;
pub mod sandbox;
pub mod serve;
pub mod still;
