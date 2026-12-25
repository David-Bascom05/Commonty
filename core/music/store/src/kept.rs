//! How a song's original is kept: the bytes as they came, behind a short
//! header that says so and what the original's length and hash are, so a
//! read proves the stored bytes against it. (No codec: a song is kept whole.)

const MAGIC: &[u8; 4] = b"CPK1";
/// The header's length
pub const HEAD: usize = 4 + 1 + 8 + 32;
const STORED: u8 = 0;

/// The header of an original kept as it came, written before its bytes.
pub fn stored_head(len: u64, hash: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEAD);
    out.extend_from_slice(MAGIC);
    out.push(STORED);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(hash);
    out
}

/// The kind of keeping a header says and the original's length; an error for
/// anything that is not such a header.
pub fn head(kept: &[u8]) -> Result<(u8, u64), String> {
    if kept.len() < HEAD || &kept[..4] != MAGIC { return Err("not a kept song".into()); }
    let len = u64::from_be_bytes(kept[5..13].try_into().map_err(|_| "short")?);
    Ok((kept[4], len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_says_its_length_and_nothing_else_is_one() {
        let h = stored_head(1234, &[7; 32]);
        assert_eq!((h.len(), head(&h)), (HEAD, Ok((STORED, 1234))));
        assert!(head(&h[..HEAD - 1]).is_err() && head(b"not a header at all, not at all, not at all, not even").is_err());
    }
}
