//! A zip file's entries, read by hand over flate2 (no archive library): for
//! 1Password's `.1pux` and Bitwarden's zip export with attachments. Nothing
//! is written to disk; each entry is inflated into memory under the size
//! its header declares, and a file that lies about it is refused

use std::io::Read;

/// Limits: entries, one entry's inflated size, all of them together
pub const MOST_ENTRIES: usize = 200_000;
pub const MOST_ENTRY: u64 = 50 * 1024 * 1024;
pub const MOST_TOTAL: u64 = 200 * 1024 * 1024;

#[derive(Debug)]
pub struct Entry {
    pub name: String,
    pub bytes: Vec<u8>,
}

fn u16_at(b: &[u8], i: usize) -> Result<usize, String> {
    b.get(i..i + 2).map(|x| u16::from_le_bytes([x[0], x[1]]) as usize).ok_or_else(|| "the zip is cut short".to_string())
}

fn u32_at(b: &[u8], i: usize) -> Result<u32, String> {
    b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]])).ok_or_else(|| "the zip is cut short".to_string())
}

/// Whether these bytes start like a zip file
pub fn is_zip(b: &[u8]) -> bool {
    b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06")
}

/// The entries (directories left out), each inflated and its CRC checked
pub fn entries(b: &[u8]) -> Result<Vec<Entry>, String> {
    // the end-of-central-directory record is in the last 64 KB + 22 bytes
    let from = b.len().saturating_sub(65_557);
    let eocd = (from..b.len().saturating_sub(21)).rev().find(|&i| b[i..].starts_with(b"PK\x05\x06")).ok_or("not a zip file")?;
    let count = u16_at(b, eocd + 10)?;
    let size = u32_at(b, eocd + 12)? as usize;
    let at = u32_at(b, eocd + 16)? as usize;
    if count == 0xFFFF || size == 0xFFFF_FFFF || at == 0xFFFF_FFFF {
        return Err("zip64 files are not read".into());
    }
    if count > MOST_ENTRIES {
        return Err("too many entries in the zip".into());
    }
    if at.checked_add(size).is_none_or(|e| e > b.len()) {
        return Err("the zip's directory is outside the file".into());
    }
    let mut out = Vec::new();
    let mut total = 0u64;
    let mut p = at;
    for _ in 0..count {
        if b.get(p..p + 4) != Some(b"PK\x01\x02") {
            return Err("a damaged zip directory".into());
        }
        let flags = u16_at(b, p + 8)?;
        let method = u16_at(b, p + 10)?;
        let crc = u32_at(b, p + 16)?;
        let csize = u32_at(b, p + 20)? as u64;
        let usize_ = u32_at(b, p + 24)? as u64;
        let (n, e, c) = (u16_at(b, p + 28)?, u16_at(b, p + 30)?, u16_at(b, p + 32)?);
        let local = u32_at(b, p + 42)? as usize;
        let name = String::from_utf8_lossy(b.get(p + 46..p + 46 + n).ok_or("the zip is cut short")?).to_string();
        p += 46 + n + e + c;
        if name.ends_with('/') {
            continue;
        }
        if flags & 1 != 0 {
            return Err("the zip is encrypted".into());
        }
        if usize_ > MOST_ENTRY {
            return Err(format!("{name:?} is over {} MB", MOST_ENTRY / 1_048_576));
        }
        total += usize_;
        if total > MOST_TOTAL {
            return Err("the zip holds over 200 MB".into());
        }
        if b.get(local..local + 4) != Some(b"PK\x03\x04") {
            return Err("a damaged zip entry".into());
        }
        let data = local + 30 + u16_at(b, local + 26)? + u16_at(b, local + 28)?;
        let raw = b.get(data..data.checked_add(csize as usize).ok_or("the zip is cut short")?).ok_or("the zip is cut short")?;
        let bytes = match method {
            0 => raw.to_vec(),
            8 => {
                // one byte past the declared size shows a lie
                let mut v = Vec::with_capacity(usize_.min(1 << 20) as usize);
                flate2::read::DeflateDecoder::new(raw).take(usize_ + 1).read_to_end(&mut v).map_err(|_| format!("{name:?} does not inflate"))?;
                v
            }
            _ => return Err(format!("{name:?} is compressed in a way that is not read")),
        };
        if bytes.len() as u64 != usize_ {
            return Err(format!("{name:?} is not the size the zip says"));
        }
        let mut c = flate2::Crc::new();
        c.update(&bytes);
        if c.sum() != crc {
            return Err(format!("{name:?} is damaged"));
        }
        out.push(Entry { name, bytes });
    }
    Ok(out)
}

/// A zip written here, for tests and for exports with attachments (stored,
/// not compressed: the files are mostly sealed already)
pub fn write(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut dir = Vec::new();
    for (name, data) in files {
        let mut c = flate2::Crc::new();
        c.update(data);
        let crc = c.sum();
        let at = out.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        dir.extend_from_slice(b"PK\x01\x02");
        dir.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        dir.extend_from_slice(&crc.to_le_bytes());
        dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
        dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
        dir.extend_from_slice(&(name.len() as u16).to_le_bytes());
        dir.extend_from_slice(&[0; 12]);
        dir.extend_from_slice(&at.to_le_bytes());
        dir.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&dir);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn written_and_read() {
        let z = write(&[("data.json", b"{\"a\":1}"), ("attachments/x/f.txt", b"hello")]);
        assert!(is_zip(&z));
        let e = entries(&z).unwrap();
        assert_eq!((e[0].name.as_str(), e[0].bytes.as_slice(), e[1].name.as_str(), e[1].bytes.as_slice()), ("data.json", &b"{\"a\":1}"[..], "attachments/x/f.txt", &b"hello"[..]));
    }

    #[test]
    fn deflated_entries() {
        // a real zip from Info-ZIP would do; this one is deflated by flate2 and wrapped by hand
        let data = b"abcabcabcabcabcabc".repeat(100);
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(&data).unwrap();
        let packed = enc.finish().unwrap();
        let mut z = write(&[("d", &data)]);
        // turn the stored entry into a deflated one: method 8, sizes, the data
        let crc = u32::from_le_bytes(z[14..18].try_into().unwrap());
        let mut local = Vec::new();
        local.extend_from_slice(b"PK\x03\x04");
        local.extend_from_slice(&[20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        local.extend_from_slice(&crc.to_le_bytes());
        local.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        local.extend_from_slice(&(data.len() as u32).to_le_bytes());
        local.extend_from_slice(&[1, 0, 0, 0, b'd']);
        local.extend_from_slice(&packed);
        let mut dir = Vec::new();
        dir.extend_from_slice(b"PK\x01\x02");
        dir.extend_from_slice(&[20, 0, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        dir.extend_from_slice(&crc.to_le_bytes());
        dir.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
        dir.extend_from_slice(&[1, 0]);
        dir.extend_from_slice(&[0; 12]);
        dir.extend_from_slice(&0u32.to_le_bytes());
        dir.push(b'd');
        z.clear();
        z.extend_from_slice(&local);
        let start = z.len() as u32;
        z.extend_from_slice(&dir);
        z.extend_from_slice(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
        z.extend_from_slice(&(dir.len() as u32).to_le_bytes());
        z.extend_from_slice(&start.to_le_bytes());
        z.extend_from_slice(&[0, 0]);
        assert_eq!(entries(&z).unwrap()[0].bytes, data);
        // a declared size that is less than the truth: refused (a bomb says it is small)
        let mut lie = z.clone();
        let at = z.len() - 22 - dir.len() + 24;
        lie[at..at + 4].copy_from_slice(&10u32.to_le_bytes());
        assert!(entries(&lie).unwrap_err().contains("not the size"), "{:?}", entries(&lie).err());
    }

    #[test]
    fn refusals() {
        assert!(entries(b"not a zip").is_err());
        assert!(entries(&[]).is_err());
        let z = write(&[("a", b"hello")]);
        // damaged content: the CRC says so
        let mut bad = z.clone();
        bad[30 + 1] ^= 1;
        assert!(entries(&bad).unwrap_err().contains("damaged"));
        // cut short, a directory outside the file, an entry past the end
        assert!(entries(&z[..z.len() - 10]).is_err());
        let mut out = z.clone();
        let n = out.len();
        out[n - 6..n - 2].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(entries(&out).is_err());
        // encrypted entries
        let mut enc = z.clone();
        let dir = enc.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
        enc[dir + 8] |= 1;
        assert!(entries(&enc).unwrap_err().contains("encrypted"));
        // an entry that declares more than the limit
        let mut big = z.clone();
        big[dir + 24..dir + 28].copy_from_slice(&((MOST_ENTRY + 1) as u32).to_le_bytes());
        assert!(entries(&big).unwrap_err().contains("MB"));
        // random bytes never panic
        for seed in 0..200u32 {
            let mut v = z.clone();
            let i = (seed as usize * 7) % v.len();
            v[i] = v[i].wrapping_add(seed as u8 | 1);
            let _ = entries(&v);
        }
    }
}
