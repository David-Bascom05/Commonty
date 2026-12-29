//! A kept original's header (photos.md, What is kept): the codec, the
//! original's length and its hash, before its bytes
const MAGIC: &[u8; 4] = b"CPK1";
/// The kept form's header: magic, codec, original length, hash.
pub const HEAD: usize = 4 + 1 + 8 + 32;

pub const STORED: u8 = 0;

/// The kept form's header for an original kept as it came, written before
/// its bytes when it is too large to hold whole.
pub fn stored_head(len: u64, hash: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEAD);
    out.extend_from_slice(MAGIC);
    out.push(STORED);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(hash);
    out
}

/// The same for a kept form a codec made while the original was streamed
/// (`mp4::streamed`): its body follows.
pub fn streamed_head(codec: u8, len: u64, hash: &[u8; 32]) -> Vec<u8> {
    let mut out = stored_head(len, hash);
    out[4] = codec;
    out
}

/// The codec a kept form uses, and the original's length.
pub fn head(kept: &[u8]) -> Result<(u8, u64), String> {
    if kept.len() < HEAD || &kept[..4] != MAGIC { return Err("not a kept photo".into()); }
    let len = u64::from_be_bytes(kept[5..13].try_into().map_err(|_| "short")?);
    Ok((kept[4], len))
}
/// `r` whole, and how long it says it is with its header: None without one
pub fn sized(r: &mut dyn std::io::Read) -> std::io::Result<(Option<u64>, impl std::io::Read + '_)> {
    use std::io::Read;
    let mut first = Vec::new();
    (&mut *r).take(HEAD as u64).read_to_end(&mut first)?;
    let size = head(&first).ok().map(|(_, len)| len.saturating_add(HEAD as u64));
    Ok((size, std::io::Cursor::new(first).chain(r)))
}

