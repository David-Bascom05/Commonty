// Storage's chunker over a stream: storage cuts each SEGMENT of a file on its
// own (pipeline.rs), so reading a stream a segment at a time and cutting each
// gives the same chunks as storage gives for the same bytes as one file.

use std::io::Read;

pub use commonty_storage::pipeline::{cut, AVG_CHUNK, MAX_CHUNK, MIN_CHUNK, SEGMENT};

// calls `f` with each chunk of the stream in order; returns the stream's length
pub fn chunk_stream(
    r: &mut dyn Read,
    mut f: impl FnMut(&[u8]) -> crate::Result<()>,
) -> crate::Result<u64> {
    chunk_segments(r, SEGMENT, &mut f)
}

pub(crate) fn chunk_segments(
    r: &mut dyn Read,
    segment: usize,
    f: &mut dyn FnMut(&[u8]) -> crate::Result<()>,
) -> crate::Result<u64> {
    let mut buf = vec![0u8; segment.min(MAX_CHUNK as usize * 2)];
    let mut total = 0u64;
    loop {
        // fill one whole segment (or to the end of the stream)
        let mut seg_len = 0;
        loop {
            if seg_len == buf.len() {
                if buf.len() >= segment {
                    break;
                }
                buf.resize((buf.len() * 2).min(segment), 0);
            }
            let n = r.read(&mut buf[seg_len..])?;
            if n == 0 {
                break;
            }
            seg_len += n;
        }
        if seg_len == 0 {
            return Ok(total);
        }
        for (o, l) in cut(&buf[..seg_len]) {
            f(&buf[o..o + l])?;
        }
        total += seg_len as u64;
        if seg_len < segment {
            return Ok(total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(n: usize, seed: u64) -> Vec<u8> {
        let mut x = seed | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn stream_chunks_equal_storage_cuts() {
        let d = data(9 * 1024 * 1024 + 123, 7);
        let mut got = Vec::new();
        let n = chunk_stream(&mut &d[..], |c| {
            got.push(c.to_vec());
            Ok(())
        })
        .unwrap();
        assert_eq!(n, d.len() as u64);
        let want: Vec<Vec<u8>> = cut(&d).into_iter().map(|(o, l)| d[o..o + l].to_vec()).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn segments_cut_on_their_own_as_storage_does() {
        // a small segment stands in for storage's 64 MiB one
        let d = data(5 * 1024 * 1024, 3);
        let seg = 2 * 1024 * 1024;
        let mut got = Vec::new();
        // a reader that returns short reads, as pipes do
        struct Short<'a>(&'a [u8]);
        impl Read for Short<'_> {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                let n = b.len().min(self.0.len()).min(70_001);
                b[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        chunk_segments(&mut Short(&d), seg, &mut |c| {
            got.push(c.to_vec());
            Ok(())
        })
        .unwrap();
        let mut want = Vec::new();
        for s in d.chunks(seg) {
            for (o, l) in cut(s) {
                want.push(s[o..o + l].to_vec());
            }
        }
        assert_eq!(got, want);
    }
}
