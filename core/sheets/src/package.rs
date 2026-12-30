//! The package an Excel file is: its files read one by one, and written again
//! with some of them changed. Every other one keeps its packed bytes as they are
use crate::{Refused, DAMAGED};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};

const FILES: usize = 10_000;
/// of one file, unpacked
const OPEN: usize = 512 << 20;
const LOCAL: usize = 30;
const CENTRAL: usize = 46;

pub(crate) struct Package {
    b: Vec<u8>,
    files: Vec<File>,
    names: HashMap<String, usize>,
}

struct File {
    // its record in the directory, with its name, extra and comment
    record: std::ops::Range<usize>,
    // its own header with name and extra, and its bytes as they are packed
    head: std::ops::Range<usize>,
    data: std::ops::Range<usize>,
    how: u16,
    size: usize,
}

fn n16(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at.checked_add(2)?).map(|x| usize::from(u16::from_le_bytes([x[0], x[1]])))
}
fn n32(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at.checked_add(4)?).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
}
fn key(name: &str) -> String {
    name.replace('\\', "/").trim_start_matches('/').to_lowercase()
}

impl Package {
    pub(crate) fn open(b: Vec<u8>) -> Result<Package, Refused> {
        if b.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
            return Err(Refused("This file is locked with a password, or from before 2007."));
        }
        let (files, names) = Self::directory(&b).ok_or(DAMAGED)?;
        for f in &files {
            // locked with a password
            if n16(&b, f.record.start + 8).is_none_or(|flags| flags & 1 == 1) {
                return Err(Refused("This file is locked with a password."));
            }
        }
        Ok(Package { b, files, names })
    }

    fn directory(b: &[u8]) -> Option<(Vec<File>, HashMap<String, usize>)> {
        let last = b.len().checked_sub(22)?;
        let end = (last.saturating_sub(65_535)..=last).rev().find(|at| b[*at..].starts_with(b"PK\x05\x06"))?;
        let (n, mut at) = (n16(b, end + 10)?, n32(b, end + 16)?);
        // (one that says 65,535 or 4 GB is of the larger kind, which Excel writes for no sheet a person changes here)
        if n > FILES || at == 0xffff_ffff {
            return None;
        }
        let (mut files, mut names) = (Vec::with_capacity(n), HashMap::new());
        for i in 0..n {
            if n32(b, at)? != 0x0201_4b50 {
                return None;
            }
            let (long, more, said) = (n16(b, at + 28)?, n16(b, at + 30)?, n16(b, at + 32)?);
            let record = at..at + CENTRAL + long + more + said;
            let name = key(std::str::from_utf8(b.get(at + CENTRAL..at + CENTRAL + long)?).ok()?);
            let (packed, size, head) = (n32(b, at + 20)?, n32(b, at + 24)?, n32(b, at + 42)?);
            if n32(b, head)? != 0x0403_4b50 {
                return None;
            }
            let from = head.checked_add(LOCAL + n16(b, head + 26)? + n16(b, head + 28)?)?;
            b.get(from..from.checked_add(packed)?)?;
            b.get(record.clone())?;
            at = record.end;
            files.push(File { record, head: head..from, data: from..from + packed, how: n16(b, head + 8)? as u16, size });
            // two of one name: which is meant is not known
            if names.insert(name, i).is_some() {
                return None;
            }
        }
        Some((files, names))
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.names.contains_key(&key(name))
    }

    pub(crate) fn any(&self, folder: &str) -> bool {
        self.names.keys().any(|n| n.starts_with(folder))
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.b
    }

    /// All its files, in small letters
    pub(crate) fn names(&self) -> std::collections::BTreeSet<String> {
        self.names.keys().cloned().collect()
    }

    /// One of its files. The size it states is its own word: what comes out is counted
    pub(crate) fn text(&self, name: &str) -> Result<String, Refused> {
        let f = &self.files[*self.names.get(&key(name)).ok_or(DAMAGED)?];
        if f.size > OPEN {
            return Err(Refused("This spreadsheet is too large to be changed here."));
        }
        let packed = &self.b[f.data.clone()];
        let mut out = Vec::new();
        match f.how {
            0 => out.extend_from_slice(packed),
            8 => {
                let most = f.size as u64 + 1;
                flate2::read::DeflateDecoder::new(packed).take(most).read_to_end(&mut out).map_err(|_| DAMAGED)?;
            }
            _ => return Err(DAMAGED),
        }
        if out.len() != f.size {
            return Err(DAMAGED);
        }
        String::from_utf8(out).map_err(|_| DAMAGED)
    }

    /// One of these files alone
    pub(crate) fn of(files: &BTreeMap<String, String>) -> Result<Vec<u8>, Refused> {
        Package { b: Vec::new(), files: Vec::new(), names: HashMap::new() }.grown(&BTreeMap::new(), files)
    }

    /// The package with some files changed, and some gone (`None`). The order
    /// stays, and so do the packed bytes of every other
    pub(crate) fn with(&self, changed: &BTreeMap<String, Option<String>>) -> Result<Vec<u8>, Refused> {
        self.grown(changed, &BTreeMap::new())
    }

    /// And with files it has not had
    pub(crate) fn grown(&self, changed: &BTreeMap<String, Option<String>>, fresh: &BTreeMap<String, String>) -> Result<Vec<u8>, Refused> {
        if fresh.keys().any(|n| self.has(n)) {
            return Err(DAMAGED);
        }
        let by: HashMap<usize, &Option<String>> = changed.iter().filter_map(|(n, to)| Some((*self.names.get(&key(n))?, to))).collect();
        if by.len() != changed.len() {
            return Err(DAMAGED);
        }
        let (mut out, mut directory, mut n) = (Vec::with_capacity(self.b.len() + 4096), Vec::new(), 0u16);
        for (i, f) in self.files.iter().enumerate() {
            let at = u32::try_from(out.len()).map_err(|_| DAMAGED)?;
            let mut record = self.b[f.record.clone()].to_vec();
            let mut head = self.b[f.head.clone()].to_vec();
            // what stood after the bytes now stands before them
            let flags = u16::from_le_bytes([record[8], record[9]]) & !8;
            let packed;
            let data = match by.get(&i) {
                Some(None) => continue,
                Some(Some(text)) => {
                    let mut to = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                    packed = to.write_all(text.as_bytes()).and_then(|()| to.finish()).map_err(|_| DAMAGED)?;
                    let mut crc = flate2::Crc::new();
                    crc.update(text.as_bytes());
                    record[10..12].copy_from_slice(&8u16.to_le_bytes());
                    record[16..20].copy_from_slice(&crc.sum().to_le_bytes());
                    record[20..24].copy_from_slice(&u32::try_from(packed.len()).map_err(|_| DAMAGED)?.to_le_bytes());
                    record[24..28].copy_from_slice(&u32::try_from(text.len()).map_err(|_| DAMAGED)?.to_le_bytes());
                    &packed[..]
                }
                None => &self.b[f.data.clone()],
            };
            record[8..10].copy_from_slice(&flags.to_le_bytes());
            record[42..46].copy_from_slice(&at.to_le_bytes());
            // both headers say the same: how it is packed, its sum and its sizes
            head[6..8].copy_from_slice(&flags.to_le_bytes());
            let (how, sums) = (record[10..12].to_vec(), record[16..28].to_vec());
            head[8..10].copy_from_slice(&how);
            head[14..26].copy_from_slice(&sums);
            out.extend_from_slice(&head);
            out.extend_from_slice(data);
            directory.extend_from_slice(&record);
            n += 1;
        }
        for (name, text) in fresh {
            let at = u32::try_from(out.len()).map_err(|_| DAMAGED)?;
            let mut to = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            let packed = to.write_all(text.as_bytes()).and_then(|()| to.finish()).map_err(|_| DAMAGED)?;
            let mut crc = flate2::Crc::new();
            crc.update(text.as_bytes());
            // made for version 2.0, its name in UTF-8, packed, on the first day there is
            let mut said = Vec::new();
            said.extend_from_slice(&[20, 0, 0, 8, 8, 0, 0, 0, 0x21, 0]);
            said.extend_from_slice(&crc.sum().to_le_bytes());
            for n in [packed.len(), text.len()] {
                said.extend_from_slice(&u32::try_from(n).map_err(|_| DAMAGED)?.to_le_bytes());
            }
            said.extend_from_slice(&u16::try_from(name.len()).map_err(|_| DAMAGED)?.to_le_bytes());
            said.extend_from_slice(&[0, 0]);
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&said);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&packed);
            directory.extend_from_slice(b"PK\x01\x02\x14\0");
            directory.extend_from_slice(&said);
            directory.extend_from_slice(&[0; 10]);
            directory.extend_from_slice(&at.to_le_bytes());
            directory.extend_from_slice(name.as_bytes());
            n = n.checked_add(1).ok_or(DAMAGED)?;
        }
        let at = u32::try_from(out.len()).map_err(|_| DAMAGED)?;
        out.extend_from_slice(&directory);
        out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&u32::try_from(directory.len()).map_err(|_| DAMAGED)?.to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        Ok(out)
    }

    /// Each file's name and packed bytes, for a test that the others stayed
    #[cfg(test)]
    pub(crate) fn packed(&self) -> BTreeMap<String, Vec<u8>> {
        self.names.iter().map(|(n, i)| (n.clone(), self.b[self.files[*i].data.clone()].to_vec())).collect()
    }
}
