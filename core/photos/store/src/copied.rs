//! An original read from the form it is kept in, as it comes: what somebody
//! who was let open it saves as their own file.
use crate::library::CODECS;
use commonty_photos_core::kept::{self, HEAD, STORED};
use std::io::{Cursor, Error, Read};

/// The most read whole, where its form can't be read as it comes. It is
/// another person's file, so its own word for its size counts for nothing
const MOST: u64 = 4 << 30;

/// An original as it was added, byte for byte, or an error where it ends: the
/// last read fails if it is not
pub fn read_kept<'a>(mut from: Box<dyn Read + 'a>) -> Result<Box<dyn Read + 'a>, String> {
    let mut head = vec![0; HEAD];
    from.read_exact(&mut head).map_err(|e| e.to_string())?;
    let (codec, len) = kept::head(&head)?;
    if codec == STORED {
        let hash = head[13..45].try_into().expect("32 bytes");
        return Ok(Box::new(Checked { from, left: len, sum: blake3::Hasher::new(), hash }));
    }
    from.take(MOST + 1).read_to_end(&mut head).map_err(|e| e.to_string())?;
    if head.len() as u64 > MOST {
        return Err("it is too large to copy here".into());
    }
    Ok(Box::new(Cursor::new(kept::restore(&head, &CODECS)?)))
}

struct Checked<'a> {
    from: Box<dyn Read + 'a>,
    left: u64,
    sum: blake3::Hasher,
    hash: [u8; 32],
}
impl Read for Checked<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = self.from.read(buf)?;
        self.sum.update(&buf[..n]);
        let fits = self.left.checked_sub(n as u64);
        let whole = n > 0 || (self.left == 0 && self.sum.finalize().as_bytes() == &self.hash);
        self.left = fits.filter(|_| whole).ok_or_else(|| Error::other("it is not the file that was kept"))?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copied(kept: &[u8]) -> Result<Vec<u8>, String> {
        let mut out = vec![];
        read_kept(Box::new(kept))?.read_to_end(&mut out).map_err(|e| e.to_string())?;
        Ok(out)
    }

    #[test]
    fn a_copy_is_the_file_as_it_was_added_or_nothing() {
        let file: Vec<u8> = (0..100_000u32).flat_map(u32::to_be_bytes).collect();
        let kept = [&kept::stored_head(file.len() as u64, blake3::hash(&file).as_bytes())[..], &file].concat();
        assert!(copied(&kept).unwrap() == file);
        let mut changed = kept.clone();
        changed[90_000] ^= 1;
        assert!(copied(&changed).is_err());
        assert!(copied(&kept[..kept.len() - 1]).is_err());
        assert!(copied(&[&kept[..], b"x"].concat()).is_err());
        assert!(copied(b"JPEG").is_err());
        // and a form that is not read as it comes
        let small = kept::keep(&file, &[]);
        assert!(copied(&small).unwrap() == file);
    }
}
