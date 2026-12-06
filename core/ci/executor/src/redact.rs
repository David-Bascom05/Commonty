//! Bounded streaming masking before a byte reaches the retained job log.
//! This is accidental-disclosure protection: malicious workflow code can
//! transform a secret, so placement remains the confidentiality boundary.
use std::io::{Read, Write};
use zeroize::Zeroize;

pub struct Redactor {
    patterns: Vec<Vec<u8>>,
    pending: Vec<u8>,
    longest: usize,
}
impl Drop for Redactor {
    fn drop(&mut self) {
        for p in &mut self.patterns {
            p.zeroize();
        }
        self.pending.zeroize();
    }
}
impl Redactor {
    pub fn new<'a>(values: impl Iterator<Item = &'a str>) -> Self {
        let mut patterns = Vec::new();
        for value in values.filter(|v| !v.is_empty()) {
            patterns.push(value.as_bytes().to_vec());
            // JSON events contain escaped strings; mask both representations.
            let encoded = serde_json::to_string(value).expect("string serialization");
            patterns.push(encoded.as_bytes()[1..encoded.len() - 1].to_vec());
        }
        patterns.sort_by_key(|p| std::cmp::Reverse(p.len()));
        patterns.dedup();
        let longest = patterns.first().map_or(1, Vec::len);
        Self {
            patterns,
            pending: Vec::new(),
            longest,
        }
    }
    pub fn push(
        &mut self,
        bytes: &[u8],
        final_part: bool,
        mut out: impl Write,
    ) -> std::io::Result<()> {
        self.pending.extend_from_slice(bytes);
        let limit = if final_part {
            self.pending.len()
        } else {
            self.pending.len().saturating_sub(self.longest - 1)
        };
        let mut safe = Vec::with_capacity(limit);
        let mut pos = 0;
        while pos < limit {
            if let Some(pattern) = self
                .patterns
                .iter()
                .find(|p| self.pending[pos..].starts_with(p))
            {
                safe.extend_from_slice(b"***");
                pos += pattern.len();
            } else {
                safe.push(self.pending[pos]);
                pos += 1;
            }
        }
        out.write_all(&safe)?;
        self.pending[..pos].zeroize();
        self.pending.drain(..pos);
        Ok(())
    }
    pub fn copy(&mut self, mut input: impl Read, mut out: impl Write) -> std::io::Result<()> {
        let mut bytes = [0u8; 8192];
        loop {
            let count = input.read(&mut bytes)?;
            if count == 0 {
                break;
            }
            self.push(&bytes[..count], false, &mut out)?;
            bytes[..count].zeroize();
        }
        self.push(&[], true, &mut out)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masks_multiline_and_json_secrets_across_every_chunk_boundary() {
        let input = b"before secret\nwith\"quote after secret\\nwith\\\"quote end";
        for split in 0..=input.len() {
            let mut r = Redactor::new(["secret\nwith\"quote"].into_iter());
            let mut output = Vec::new();
            r.push(&input[..split], false, &mut output).unwrap();
            r.push(&input[split..], true, &mut output).unwrap();
            assert_eq!(output, b"before *** after *** end");
        }
    }
    #[test]
    fn handles_overlapping_prefixes_without_losing_nonsecret_suffixes() {
        let mut r = Redactor::new(["abc", "abcdef"].into_iter());
        let mut output = Vec::new();
        for byte in b"xabcdefabcabz" {
            r.push(&[*byte], false, &mut output).unwrap();
        }
        r.push(&[], true, &mut output).unwrap();
        assert_eq!(output, b"x******abz");
    }
}
