//! A song's fingerprint: a hash of its original bytes keyed with the
//! library's own key, so the same song added twice is kept once and a box
//! learns nothing from it (music.md, What is kept).

/// The hash, read in parts: a song need not be held whole.
pub struct Hasher(blake3::Hasher);
impl Hasher {
    pub fn new(key: &[u8; 32]) -> Self { Self(blake3::Hasher::new_keyed(key)) }
    pub fn update(&mut self, bytes: &[u8]) { self.0.update(bytes); }
    pub fn finish(&self) -> [u8; 32] { *self.0.finalize().as_bytes() }
}

pub fn text(fp: &[u8; 32]) -> String { hex::encode(fp) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_match_the_whole_and_keys_differ() {
        let (a, b) = ([1u8; 32], [2u8; 32]);
        let song = b"the same song, in two libraries";
        let mut h = Hasher::new(&a);
        h.update(&song[..7]);
        h.update(&song[7..]);
        assert_eq!(h.finish(), *blake3::keyed_hash(&a, song).as_bytes());
        assert_ne!(h.finish(), *blake3::keyed_hash(&b, song).as_bytes());
        assert_eq!(text(&h.finish()).len(), 64);
    }
}
