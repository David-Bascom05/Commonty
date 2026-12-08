//! JPEG kept in Lepton's form (photos.md, What is kept; David's decision
//! 2026-12-08): Microsoft's lossless JPEG recompression, its Rust
//! implementation. `kept::keep` stores the Lepton form only after it decodes
//! back to the exact original; a JPEG Lepton refuses is kept as it came.
//! Progressive JPEGs are refused here on purpose: fewer paths, fewer
//! surprises, and they are rare from cameras.
use commonty_photos_core::kept::{Codec, Kind};
use lepton_jpeg::{decode_lepton, encode_lepton, EnabledFeatures, DEFAULT_THREAD_POOL};
use std::io::Cursor;

pub const ID: u8 = 1;
// the largest JPEG given to Lepton; anything larger is kept as it came
const MOST: usize = 256 << 20;

pub struct Lepton;

fn features() -> EnabledFeatures {
    let mut f = EnabledFeatures::compat_lepton_vector_write();
    f.progressive = false;
    f
}

impl Codec for Lepton {
    fn id(&self) -> u8 { ID }
    fn kind(&self) -> Kind { Kind::Jpeg }
    fn shrink(&self, original: &[u8]) -> Option<Vec<u8>> {
        if original.len() > MOST { return None; }
        // a panic inside the codec is a refusal, never a lost photo
        std::panic::catch_unwind(|| {
            let mut out = Cursor::new(Vec::with_capacity(original.len()));
            encode_lepton(&mut Cursor::new(original), &mut out, &features(), &DEFAULT_THREAD_POOL).ok()?;
            Some(out.into_inner())
        }).ok().flatten()
    }
    fn restore(&self, shrunk: &[u8]) -> Result<Vec<u8>, String> {
        std::panic::catch_unwind(|| {
            let mut out = Vec::with_capacity(shrunk.len() * 5 / 4);
            decode_lepton(&mut Cursor::new(shrunk), &mut out, &EnabledFeatures::compat_lepton_vector_read(), &DEFAULT_THREAD_POOL)
                .map_err(|e| e.to_string())?;
            Ok(out)
        }).map_err(|_| "the Lepton decoder failed".to_string())?
    }
}
