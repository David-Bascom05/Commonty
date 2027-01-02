//! The smaller translator's file, written anew for the engine the app has. Its
//! makers pack three-valued weights as STQ1_0, which the engine does not read;
//! TQ2_0, which it does, holds the same values one for one. Nothing is
//! rounded, so what comes out is one file, known to the byte (pack.rs has the
//! hash of both). The packing is as llama.cpp's pull request 22836 (MIT) gives it.
use crate::Error;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

const STQ1: u32 = 42;
const TQ2: u32 = 35;
const ALIGN: u64 = 32;
/// 256 weights: 64 groups of four by their pattern and sign, and a scale
const PACKED: usize = 42;
/// the same weights at two bits each, and the scale
const OPEN: usize = 66;

/// Four weights, two bits each (0 is -1, 1 is 0, 2 is 1): one of the four is 0
const PATTERNS: [u8; 32] = [
    0xA9, 0x89, 0x29, 0x09, 0xA6, 0x86, 0x26, 0x06, 0x9A, 0x92, 0x1A, 0x12, 0x6A, 0x62, 0x4A, 0x42, 0x01, 0x21, 0x81, 0xA1, 0x04, 0x24, 0x84, 0xA4, 0x10, 0x18, 0x90, 0x98,
    0x40, 0x48, 0x60, 0x68,
];

fn block(from: &[u8], to: &mut [u8]) {
    let (codes, signs) = (&from[..32], &from[32..40]);
    to[..64].fill(0);
    for group in 0..64 {
        let code = codes[group / 2] >> (4 * (group % 2)) & 15;
        let sign = signs[group / 8] >> (group % 8) & 1;
        let four = PATTERNS[usize::from(sign << 4 | code)];
        for lane in 0..4 {
            // which of the 256 it is, and where TQ2_0 has that one
            let at = group / 16 * 64 + lane * 16 + group % 16;
            to[at / 128 * 32 + at % 32] |= (four >> (2 * lane) & 3) << (2 * (at % 128 / 32));
        }
    }
    to[64..66].copy_from_slice(&from[40..42]);
}

struct Head<R> {
    from: R,
    /// all of it that is read, for the file that is written
    read: Vec<u8>,
}

fn wrong() -> std::io::Error {
    std::io::Error::from(std::io::ErrorKind::InvalidData)
}

impl<R: Read> Head<R> {
    fn take(&mut self, n: u64) -> std::io::Result<&[u8]> {
        // a head is some megabytes: its list of words
        if n > 64 << 20 {
            return Err(wrong());
        }
        let at = self.read.len();
        self.read.resize(at + n as usize, 0);
        self.from.read_exact(&mut self.read[at..])?;
        Ok(&self.read[at..])
    }
    fn u32(&mut self) -> std::io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }
    fn u64(&mut self) -> std::io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().expect("eight bytes")))
    }
    fn text(&mut self) -> std::io::Result<&[u8]> {
        let n = self.u64()?;
        self.take(n)
    }
    fn value(&mut self, kind: u32) -> std::io::Result<()> {
        let wide = |kind| Some(match kind {
            0 | 1 | 7 => 1,
            2 | 3 => 2,
            4..=6 => 4,
            10..=12 => 8,
            _ => return None,
        });
        match kind {
            8 => self.text().map(|_| ()),
            9 => {
                let (of, n) = (self.u32()?, self.u64()?);
                match wide(of) {
                    Some(w) => self.take(n.checked_mul(w).ok_or_else(wrong)?).map(|_| ()),
                    None if of == 8 => (0..n).try_for_each(|_| self.text().map(|_| ())),
                    None => Err(wrong()),
                }
            }
            _ => self.take(wide(kind).ok_or_else(wrong)?).map(|_| ()),
        }
    }
}

struct Tensor {
    name: Vec<u8>,
    sides: Vec<u64>,
    kind: u32,
    at: u64,
    /// its bytes here
    size: u64,
}

fn write(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut head = Head { from: BufReader::with_capacity(1 << 20, std::fs::File::open(from)?), read: Vec::new() };
    if head.take(4)? != b"GGUF" || head.u32()? != 3 {
        return Err(wrong());
    }
    let (tensors, values) = (head.u64()?, head.u64()?);
    for _ in 0..values {
        // the alignment is the usual one, or nothing here would be where it is looked for
        if head.text()? == b"general.alignment" {
            return Err(wrong());
        }
        let kind = head.u32()?;
        head.value(kind)?;
    }
    let keep = head.read.len();
    let mut all = Vec::new();
    for _ in 0..tensors {
        let name = head.text()?.to_vec();
        let sides = (0..head.u32()?.min(5)).map(|_| head.u64()).collect::<std::io::Result<Vec<_>>>()?;
        all.push(Tensor { name, sides, kind: head.u32()?, at: head.u64()?, size: 0 });
    }
    let data = (head.read.len() as u64).next_multiple_of(ALIGN);
    head.take(data - head.read.len() as u64)?;
    let Head { mut from, mut read } = head;
    read.truncate(keep);

    for t in &mut all {
        let weights = t.sides.iter().try_fold(1u64, |a, b| a.checked_mul(*b)).ok_or_else(wrong)?;
        t.size = match t.kind {
            0 => weights.checked_mul(4).ok_or_else(wrong)?,
            // Q6_K
            14 if weights % 256 == 0 => weights / 256 * 210,
            STQ1 if weights % 256 == 0 => weights / 256 * PACKED as u64,
            _ => return Err(wrong()),
        };
    }
    let mut next = 0u64;
    for t in &all {
        read.extend((t.name.len() as u64).to_le_bytes());
        read.extend(&t.name);
        read.extend((t.sides.len() as u32).to_le_bytes());
        t.sides.iter().for_each(|s| read.extend(s.to_le_bytes()));
        let (kind, size) = if t.kind == STQ1 { (TQ2, t.size / PACKED as u64 * OPEN as u64) } else { (t.kind, t.size) };
        read.extend(kind.to_le_bytes());
        read.extend(next.to_le_bytes());
        next += size.next_multiple_of(ALIGN);
    }
    read.resize(read.len().next_multiple_of(ALIGN as usize), 0);

    let mut out = BufWriter::with_capacity(1 << 20, std::fs::File::create(to)?);
    out.write_all(&read)?;
    let (mut at, mut part, mut open) = (0u64, vec![0u8; PACKED * 4096], vec![0u8; OPEN * 4096]);
    for t in &all {
        // they stand one after the other, with less than `ALIGN` between
        let gap = t.at.checked_sub(at).filter(|g| *g < ALIGN).ok_or_else(wrong)?;
        from.read_exact(&mut part[..gap as usize])?;
        let (mut left, mut written) = (t.size, 0u64);
        while left > 0 {
            let n = left.min(part.len() as u64) as usize;
            from.read_exact(&mut part[..n])?;
            let made = if t.kind == STQ1 {
                part[..n].chunks_exact(PACKED).zip(open.chunks_exact_mut(OPEN)).for_each(|(a, b)| block(a, b));
                &open[..n / PACKED * OPEN]
            } else {
                &part[..n]
            };
            out.write_all(made)?;
            written += made.len() as u64;
            left -= n as u64;
        }
        out.write_all(&[0; ALIGN as usize][..(written.next_multiple_of(ALIGN) - written) as usize])?;
        at = t.at + t.size;
    }
    out.into_inner().map_err(|e| e.into_error())?.sync_all()
}

/// The makers' file at `from` written to `to` as the engine reads it. Whoever
/// asks has checked `from`, and checks `to` before it is used
pub fn unpack(from: &Path, to: &Path) -> Result<(), Error> {
    write(from, to).map_err(|e| Error::Broke { detail: format!("the model file could not be written: {e}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    // the four of a group, as the packing has them, at their places in TQ2_0
    fn weights(open: &[u8]) -> Vec<i8> {
        (0..256).map(|at| (open[at / 128 * 32 + at % 32] >> (2 * (at % 128 / 32)) & 3) as i8 - 1).collect()
    }

    #[test]
    fn every_pattern_is_kept_one_zero_and_three_of_a_size() {
        for (i, four) in PATTERNS.iter().enumerate() {
            let lanes: Vec<i8> = (0..4).map(|l| (four >> (2 * l) & 3) as i8 - 1).collect();
            assert_eq!(lanes.iter().filter(|w| **w == 0).count(), 1, "{i}");
            assert_eq!(lanes.iter().position(|w| *w == 0), Some(i % 16 / 4), "{i}");
            // the other half is the same with the signs turned
            let other: Vec<i8> = (0..4).map(|l| (PATTERNS[i ^ 16] >> (2 * l) & 3) as i8 - 1).collect();
            assert!(lanes.iter().zip(&other).all(|(a, b)| *a == -b), "{i}");
        }
    }

    #[test]
    fn a_block_holds_the_same_weights_and_scale() {
        let mut packed = [0u8; PACKED];
        for group in 0..64usize {
            packed[group / 2] |= ((group % 16) as u8) << (4 * (group % 2));
            packed[32 + group / 8] |= ((group / 16 % 2) as u8) << (group % 8);
        }
        packed[40..].copy_from_slice(&[7, 9]);
        let mut open = [255u8; OPEN];
        block(&packed, &mut open);
        let w = weights(&open);
        for group in 0..64 {
            let four = PATTERNS[((group / 16 % 2) << 4) | (group % 16)];
            for lane in 0..4 {
                assert_eq!(w[group / 16 * 64 + lane * 16 + group % 16], (four >> (2 * lane) & 3) as i8 - 1);
            }
        }
        assert_eq!(open[64..], [7, 9]);
    }

    fn file(kind: u32, body: &[u8]) -> Vec<u8> {
        let mut f = b"GGUF".to_vec();
        f.extend(3u32.to_le_bytes());
        f.extend(1u64.to_le_bytes());
        f.extend(1u64.to_le_bytes());
        f.extend(1u64.to_le_bytes());
        f.push(b'a');
        f.extend(4u32.to_le_bytes());
        f.extend(5u32.to_le_bytes());
        f.extend(1u64.to_le_bytes());
        f.push(b't');
        f.extend(1u32.to_le_bytes());
        f.extend(256u64.to_le_bytes());
        f.extend(kind.to_le_bytes());
        f.extend(0u64.to_le_bytes());
        f.resize(f.len().next_multiple_of(32), 0);
        f.extend(body);
        f
    }

    #[test]
    fn a_file_keeps_all_but_its_packing_and_one_not_understood_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        let packed: Vec<u8> = (0..PACKED as u8).collect();
        std::fs::write(&a, file(STQ1, &packed)).unwrap();
        unpack(&a, &b).unwrap();
        let mut open = [0u8; OPEN];
        block(&packed, &mut open);
        let mut want = file(TQ2, &open);
        want.resize(want.len().next_multiple_of(32), 0);
        assert_eq!(std::fs::read(&b).unwrap(), want);
        for bad in [file(41, &packed), file(STQ1, &packed[..41]), b"GGUF".to_vec(), vec![255; 200]] {
            std::fs::write(&a, bad).unwrap();
            assert!(unpack(&a, &b).is_err());
        }
    }
}
