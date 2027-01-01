//! Files read where they are, inside the .zip and .tgz parts of an export:
//! nothing is unpacked to the disk. A part is as large as 50 GB, and a
//! .tgz is one stream from its first byte to its last, so a place in it is
//! reached from the nearest mark before it: the decompressor as it stood
//! there, kept every 64 MB while the stream is gone through.
use commonty_photos_core::exif::{self, Details};
use miniz_oxide::inflate::{core::{decompress, inflate_flags::TINFL_FLAG_HAS_MORE_INPUT, DecompressorOxide}, TINFLStatus};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

const WINDOW: usize = 32_768;
const EVERY: u64 = if cfg!(test) { 100_000 } else { 64 << 20 };
/// A JSON file longer than this is none of Google's
const MOST_JSON: u64 = 4 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum How { Stored, Deflated, Tgz }

/// Where a file is inside a part: kept in an import's list, so that it goes
/// on after a restart without looking through the part again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inside {
    pub archive: PathBuf,
    /// the part's own size and time, when this was noted
    pub archive_size: u64,
    pub archive_time: i64,
    /// its path in the export
    pub at: String,
    pub how: How,
    /// in the part's bytes, or for a .tgz in what it holds
    pub start: u64,
    pub len: u64,
    pub crc: Option<u32>,
}

pub struct Entry {
    pub inside: Inside,
    pub modified: i64,
    /// of a .tgz's files, read on the way
    pub hash: Option<[u8; 32]>,
    pub json: Option<Vec<u8>>,
    /// what a picture's first bytes say of when it was taken
    pub details: Option<Details>,
}

/// As much of a picture as its details are looked for in
pub const HEAD: usize = 128 << 10;
pub fn picture(at: &str) -> bool { at.rsplit_once('.').is_some_and(|(_, e)| ["jpg", "jpeg", "heic", "heif", "png", "webp", "dng", "avif", "tiff", "tif"].iter().any(|x| e.eq_ignore_ascii_case(x))) }

#[derive(Default)]
pub struct Index {
    pub entries: Vec<Entry>,
    /// what is wrong with the part: `entries` is what can be read all the same
    pub broken: Option<&'static str>,
    /// files it names that cannot be read, and why
    pub unread: Vec<(String, &'static str)>,
}

pub const CUT_OFF: &str = "not whole: download it again";
pub const DAMAGED: &str = "damaged: download it again";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
fn bad(why: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, why) }
fn time_of(m: &std::fs::Metadata) -> i64 { m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64) }

#[derive(Clone, Copy, PartialEq)]
enum Phase { Header, Body, End }

// the decompressor between two bytes of its output
#[derive(Clone)]
struct State {
    raw: Box<DecompressorOxide>,
    window: Box<[u8; WINDOW]>,
    at: usize,
    // the next byte of the file to read, and how many came out
    input: u64,
    out: u64,
    phase: Phase,
    member: u64,
    crc: crc32fast::Hasher,
}

type Marks = Arc<Mutex<BTreeMap<u64, State>>>;

struct Stream {
    file: PathBuf,
    start: u64,
    gzip: bool,
    marks: Marks,
    // the last reader that was done, to go on from
    spare: Mutex<Option<Inflate>>,
}

impl Stream {
    fn new(file: &Path, start: u64, gzip: bool) -> Arc<Stream> { Arc::new(Stream { file: file.into(), start, gzip, marks: Marks::default(), spare: Mutex::default() }) }

    fn first(&self) -> State {
        State { raw: Box::default(), window: Box::new([0; WINDOW]), at: 0, input: self.start, out: 0, phase: if self.gzip { Phase::Header } else { Phase::Body }, member: 0, crc: Default::default() }
    }

    fn read_from(&self, pos: u64) -> io::Result<Inflate> {
        let mark = lock(&self.marks).range(..=pos).next_back().map(|(_, s)| s.clone());
        let near = lock(&self.spare).take_if(|i| i.pos() <= pos && mark.as_ref().is_none_or(|m| m.out <= i.pos()));
        let mut i = match near {
            Some(i) => i,
            None => {
                let st = mark.unwrap_or_else(|| self.first());
                let mut file = File::open(&self.file)?;
                file.seek(SeekFrom::Start(st.input))?;
                Inflate { marks: self.marks.clone(), first: self.start, gzip: self.gzip, file, st, buf: vec![0; 1 << 16], from: 0, to: 0, ready: (0, 0) }
            }
        };
        i.skip_to(pos)?;
        Ok(i)
    }
}

struct Inflate {
    marks: Marks,
    first: u64,
    gzip: bool,
    file: File,
    st: State,
    buf: Vec<u8>,
    from: usize,
    to: usize,
    // what came out and was not taken yet, in the window
    ready: (usize, usize),
}

impl Inflate {
    fn pos(&self) -> u64 { self.st.out - (self.ready.1 - self.ready.0) as u64 }

    fn skip_to(&mut self, pos: u64) -> io::Result<()> {
        while self.pos() < pos {
            if self.ready.0 == self.ready.1 && !self.more()? { return Err(io::ErrorKind::UnexpectedEof.into()); }
            let n = (pos - self.pos()).min((self.ready.1 - self.ready.0) as u64);
            self.ready.0 += n as usize;
        }
        Ok(())
    }

    fn refill(&mut self) -> io::Result<bool> {
        if self.from == self.to { (self.from, self.to) = (0, self.file.read(&mut self.buf)?); }
        Ok(self.from < self.to)
    }
    fn byte(&mut self) -> io::Result<Option<u8>> {
        if !self.refill()? { return Ok(None); }
        let b = self.buf[self.from];
        self.from += 1;
        self.st.input += 1;
        Ok(Some(b))
    }
    fn needed(&mut self) -> io::Result<u8> { self.byte()?.ok_or_else(|| io::ErrorKind::UnexpectedEof.into()) }

    // a gzip member's header; what follows the last one is padding or nothing
    fn header(&mut self) -> io::Result<()> {
        let first = self.st.input == self.first;
        let magic = [self.byte()?, self.byte()?];
        if magic != [Some(0x1f), Some(0x8b)] {
            if first { return Err(if magic[1].is_none() { io::ErrorKind::UnexpectedEof.into() } else { bad("not a .tgz") }); }
            self.st.phase = Phase::End;
            return Ok(());
        }
        let mut h = [0u8; 8];
        for b in &mut h { *b = self.needed()?; }
        if h[0] != 8 { return Err(bad("not deflated")); }
        if h[1] & 4 != 0 { let n = u16::from_le_bytes([self.needed()?, self.needed()?]); for _ in 0..n { self.needed()?; } }
        for bit in [8, 16] { if h[1] & bit != 0 { while self.needed()? != 0 {} } }
        if h[1] & 2 != 0 { self.needed()?; self.needed()?; }
        (self.st.raw, self.st.member, self.st.crc, self.st.phase) = (Box::default(), 0, Default::default(), Phase::Body);
        Ok(())
    }

    // the next bytes into `ready`; false at the end
    fn more(&mut self) -> io::Result<bool> {
        loop {
            match self.st.phase {
                Phase::End => return Ok(false),
                Phase::Header => { self.header()?; continue; }
                Phase::Body => {}
            }
            {
                let mut marks = lock(&self.marks);
                let last = marks.range(..=self.st.out).next_back().map_or(0, |(o, _)| *o);
                if self.st.out - last >= EVERY { marks.insert(self.st.out, self.st.clone()); }
            }
            let more = self.refill()?;
            let flags = if more { TINFL_FLAG_HAS_MORE_INPUT } else { 0 };
            let (status, used, made) = decompress(&mut self.st.raw, &self.buf[self.from..self.to], &mut self.st.window[..], self.st.at, flags);
            self.from += used;
            self.st.input += used as u64;
            let came = (self.st.at, self.st.at + made);
            self.st.crc.update(&self.st.window[came.0..came.1]);
            self.st.out += made as u64;
            self.st.member += made as u64;
            self.st.at = came.1 % WINDOW;
            self.ready = came;
            match status {
                TINFLStatus::Done if self.gzip => {
                    let mut t = [0u8; 8];
                    for b in &mut t { *b = self.needed()?; }
                    let said = |r: std::ops::Range<usize>| u32::from_le_bytes([t[r.start], t[r.start + 1], t[r.start + 2], t[r.start + 3]]);
                    if said(0..4) != self.st.crc.clone().finalize() || said(4..8) != self.st.member as u32 { return Err(bad("its checksum is wrong")); }
                    self.st.phase = Phase::Header;
                }
                TINFLStatus::Done => self.st.phase = Phase::End,
                TINFLStatus::HasMoreOutput => {}
                TINFLStatus::NeedsMoreInput if more && (used > 0 || made > 0) => {}
                TINFLStatus::NeedsMoreInput | TINFLStatus::FailedCannotMakeProgress if !more => return Err(io::ErrorKind::UnexpectedEof.into()),
                _ => return Err(bad("damaged")),
            }
            if made > 0 { return Ok(true); }
        }
    }
}

impl Read for Inflate {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || (self.ready.0 == self.ready.1 && !self.more()?) { return Ok(0); }
        let n = out.len().min(self.ready.1 - self.ready.0);
        out[..n].copy_from_slice(&self.st.window[self.ready.0..self.ready.0 + n]);
        self.ready.0 += n;
        Ok(n)
    }
}

// by the part and the place its stream begins
type Streams = HashMap<(PathBuf, u64), Arc<Stream>>;

/// The parts being read, each .tgz with its marks: one for a whole import,
/// so that going from file to file costs no more than what lies between.
#[derive(Clone, Default)]
pub struct Parts(Arc<Mutex<Streams>>);

impl Parts {
    fn stream(&self, archive: &Path, start: u64, gzip: bool) -> Arc<Stream> {
        let mut all = lock(&self.0);
        if !gzip && all.len() > 16 { all.retain(|_, s| s.gzip); }
        all.entry((archive.into(), start)).or_insert_with(|| Stream::new(archive, start, gzip)).clone()
    }

    /// A file of a part from its start, any place in it to be gone to.
    pub fn open(&self, i: &Inside) -> io::Result<Reader> {
        let from = match i.how {
            How::Stored => From::File(File::open(&i.archive)?, None),
            How::Deflated => From::Stream(self.stream(&i.archive, i.start, false), None),
            How::Tgz => From::Stream(self.stream(&i.archive, 0, true), None),
        };
        Ok(Reader { from, start: if i.how == How::Deflated { 0 } else { i.start }, len: i.len, pos: 0 })
    }

    /// All of it, as its part says it was packed.
    pub fn whole(&self, i: &Inside) -> io::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(i.len.min(64 << 20) as usize);
        self.open(i)?.read_to_end(&mut out)?;
        if i.crc.is_some_and(|c| c != crc32fast::hash(&out)) { return Err(bad(DAMAGED)); }
        Ok(out)
    }

    fn head(&self, i: &Inside) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        self.open(i)?.take(HEAD as u64).read_to_end(&mut out)?;
        Ok(out)
    }

    /// Its hash (blake3), and that it is as its part says it was packed.
    pub fn hash(&self, i: &Inside) -> io::Result<[u8; 32]> {
        let (mut r, mut h, mut c, mut buf) = (self.open(i)?, blake3::Hasher::new(), crc32fast::Hasher::new(), vec![0u8; 1 << 20]);
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 { break; }
            h.update(&buf[..n]);
            c.update(&buf[..n]);
        }
        if i.crc.is_some_and(|want| want != c.finalize()) { return Err(bad(DAMAGED)); }
        Ok(*h.finalize().as_bytes())
    }

    /// Every file of a part. `going` is asked between files; false ends it.
    pub fn index(&self, archive: &Path, going: &dyn Fn() -> bool) -> Result<Index, String> {
        let m = std::fs::metadata(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
        let inside = |at: String, how, start, len, crc| Inside { archive: archive.into(), archive_size: m.len(), archive_time: time_of(&m), at, how, start, len, crc };
        let zip = archive.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        let mut out = Index::default();
        let done = if zip { self.zip(archive, &inside, going, &mut out) } else { self.tgz(archive, &inside, going, &mut out) };
        match done {
            Ok(true) => {}
            Ok(false) => return Err("stopped".into()),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => out.broken = Some(CUT_OFF),
            // what came before may be damaged too: nothing says where
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                let unread = out.entries.drain(..).filter(|_| !zip).map(|e| (e.inside.at, DAMAGED)).collect();
                out = Index { entries: Vec::new(), broken: Some(DAMAGED), unread };
            }
            Err(e) => return Err(format!("{}: {e}", archive.display())),
        }
        Ok(out)
    }

    fn zip(&self, archive: &Path, inside: &dyn Fn(String, How, u64, u64, Option<u32>) -> Inside, going: &dyn Fn() -> bool, out: &mut Index) -> io::Result<bool> {
        let told = |e: zip::result::ZipError| match e {
            zip::result::ZipError::Io(e) => e,
            // its list of files is at its end: cut off, it has none
            _ => io::ErrorKind::UnexpectedEof.into(),
        };
        let mut z = zip::ZipArchive::new(io::BufReader::new(File::open(archive)?)).map_err(told)?;
        for n in 0..z.len() {
            if !going() { return Ok(false); }
            let name = z.name_for_index(n).and_then(Result::ok).unwrap_or_default().into_owned();
            let f = match z.by_index_raw(n) { Ok(f) => f, Err(_) => { out.unread.push((name, DAMAGED)); continue; } };
            if !f.is_file() { continue; }
            // the flag for UTF-8 is not always set
            let at = String::from_utf8(f.name_raw().to_vec()).unwrap_or_else(|_| f.name().map_or_else(|_| String::from_utf8_lossy(f.name_raw()).into_owned(), |n| n.into_owned()));
            let how = match f.compression() {
                zip::CompressionMethod::Stored => How::Stored,
                zip::CompressionMethod::Deflated => How::Deflated,
                _ => { out.unread.push((at, "packed in a way that is not read here")); continue; }
            };
            let Some(start) = f.data_start().filter(|_| !f.encrypted()) else { out.unread.push((at, "locked with a password")); continue };
            let modified = f.last_modified().map_or(0, |t| exif::days_from_civil(t.year().into(), t.month().into(), t.day().into()) * 86_400 + i64::from(t.hour()) * 3600 + i64::from(t.minute()) * 60 + i64::from(t.second()));
            let i = inside(at, how, start, f.size(), Some(f.crc32()));
            drop(f);
            let json = (json(&i.at) && i.len <= MOST_JSON).then(|| self.whole(&i));
            let json = match json { Some(Err(_)) => { out.unread.push((i.at, DAMAGED)); continue; } Some(Ok(j)) => Some(j), None => None };
            // one that does not read is said when it is brought in
            let details = picture(&i.at).then(|| self.head(&i).ok()).flatten().map(|h| exif::read(&h));
            out.entries.push(Entry { inside: i, modified, hash: None, json, details });
        }
        Ok(true)
    }

    fn tgz(&self, archive: &Path, inside: &dyn Fn(String, How, u64, u64, Option<u32>) -> Inside, going: &dyn Fn() -> bool, out: &mut Index) -> io::Result<bool> {
        let mut tar = tar::Archive::new(self.stream(archive, 0, true).read_from(0)?);
        let mut buf = vec![0u8; 1 << 20];
        for f in tar.entries()? {
            if !going() { return Ok(false); }
            // tar's own errors say "other": what it read is no tar
            let mut f = f.map_err(|e| if e.kind() == io::ErrorKind::Other { bad("not a tar") } else { e })?;
            if !f.header().entry_type().is_file() { continue; }
            let i = inside(String::from_utf8_lossy(&f.path_bytes()).into_owned(), How::Tgz, f.raw_file_position(), f.size(), None);
            let modified = f.header().mtime().ok().and_then(|t| i64::try_from(t).ok()).unwrap_or(0);
            let (mut hash, mut left, mut json, mut head) = (blake3::Hasher::new(), i.len, (json(&i.at) && i.len <= MOST_JSON).then(Vec::new), picture(&i.at).then(Vec::new));
            while left > 0 {
                if !going() { return Ok(false); }
                let n = f.read(&mut buf)?;
                if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
                hash.update(&buf[..n]);
                if let Some(j) = &mut json { j.extend_from_slice(&buf[..n]); }
                if let Some(h) = head.as_mut().filter(|h| h.len() < HEAD) { h.extend_from_slice(&buf[..n]); }
                left = left.saturating_sub(n as u64);
            }
            out.entries.push(Entry { inside: i, modified, hash: Some(*hash.finalize().as_bytes()), json, details: head.map(|h| exif::read(&h)) });
        }
        // its checksum is at the very end
        let mut rest = tar.into_inner();
        while rest.read(&mut buf)? > 0 { if !going() { return Ok(false); } }
        Ok(true)
    }
}

fn json(at: &str) -> bool { at.to_lowercase().ends_with(".json") }

impl Inside {
    /// Whether the part is as it was when this was noted.
    pub fn unchanged(&self) -> bool { std::fs::metadata(&self.archive).is_ok_and(|m| m.len() == self.archive_size && time_of(&m) == self.archive_time) }
}

enum From { File(File, Option<u64>), Stream(Arc<Stream>, Option<Inflate>) }

pub struct Reader { from: From, start: u64, len: u64, pos: u64 }

impl Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let most = self.len.saturating_sub(self.pos).min(out.len() as u64) as usize;
        if most == 0 { return Ok(0); }
        let want = self.start.checked_add(self.pos).ok_or(io::ErrorKind::InvalidData)?;
        let n = match &mut self.from {
            From::File(f, at) => {
                if *at != Some(want) { f.seek(SeekFrom::Start(want))?; }
                let n = f.read(&mut out[..most])?;
                *at = Some(want + n as u64);
                n
            }
            From::Stream(s, cur) => {
                match cur {
                    Some(i) if i.pos() <= want && want - i.pos() < EVERY => i.skip_to(want)?,
                    _ => *cur = Some(s.read_from(want)?),
                }
                match cur { Some(i) => i.read(&mut out[..most])?, None => 0 }
            }
        };
        if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.pos = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.pos.checked_add_signed(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
        }.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}

impl Drop for Reader {
    // the next file is further on in the same stream
    fn drop(&mut self) {
        if let From::Stream(s, cur) = &mut self.from {
            if let Some(i) = cur.take().filter(|_| s.gzip) { *lock(&s.spare) = Some(i); }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    /// A part made of these files, as its name says it is packed
    pub fn pack(to: &Path, files: &[(&str, &[u8])]) {
        if to.extension().is_some_and(|e| e == "zip") {
            let mut z = zip::ZipWriter::new(File::create(to).unwrap());
            for (n, (name, bytes)) in files.iter().enumerate() {
                let how = if n % 2 == 0 { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
                z.start_file(*name, zip::write::SimpleFileOptions::default().compression_method(how)).unwrap();
                z.write_all(bytes).unwrap();
            }
            z.finish().unwrap();
        } else {
            let mut t = tar::Builder::new(Vec::new());
            for (name, bytes) in files {
                let mut h = tar::Header::new_gnu();
                h.set_size(bytes.len() as u64);
                h.set_mode(0o644);
                h.set_mtime(1_600_000_000);
                t.append_data(&mut h, name, *bytes).unwrap();
            }
            std::fs::write(to, gz(&t.into_inner().unwrap())).unwrap();
        }
    }
    pub fn gz(bytes: &[u8]) -> Vec<u8> {
        let mut out = vec![0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 3, b'a', 0];
        out.extend(miniz_oxide::deflate::compress_to_vec(bytes, 6));
        out.extend(crc32fast::hash(bytes).to_le_bytes());
        out.extend((bytes.len() as u32).to_le_bytes());
        out
    }
    // bytes that pack a little: some the same, some not
    fn noise(seed: u32, n: usize) -> Vec<u8> {
        let mut x = seed.wrapping_mul(2_654_435_761) | 1;
        (0..n).map(|i| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; if i % 97 < 40 { b'a' } else { x as u8 } }).collect()
    }

    #[test]
    fn a_file_in_a_part_is_read_in_any_order_and_at_any_place() {
        let d = tempfile::tempdir().unwrap();
        let files: Vec<(String, Vec<u8>)> = (0..9u32).map(|i| (format!("Takeout/Google Photos/é{}/{i}.jpg", "long ".repeat(i as usize * 5)), noise(i, [0, 10, 70_000, 450_000][i as usize % 4]))).collect();
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        for name in ["a.zip", "a.tgz"] {
            let p = d.path().join(name);
            pack(&p, &refs);
            // with the marks of the first pass, and as after a restart
            let first = Parts::default();
            let index = first.index(&p, &|| true).unwrap();
            assert_eq!(index.broken, None);
            assert_eq!(index.entries.iter().map(|e| e.inside.at.as_str()).collect::<Vec<_>>(), refs.iter().map(|r| r.0).collect::<Vec<_>>());
            for parts in [first, Parts::default()] {
                for n in [8, 3, 7, 0, 2, 3, 1, 4, 5, 6] {
                    let (i, want) = (&index.entries[n].inside, refs[n].1);
                    assert_eq!(parts.whole(i).unwrap(), want, "{name} {n}");
                    assert_eq!(parts.hash(i).unwrap(), *blake3::hash(want).as_bytes());
                    let mut r = parts.open(i).unwrap();
                    assert_eq!(r.seek(SeekFrom::End(0)).unwrap(), want.len() as u64);
                    for at in [want.len() * 3 / 4, want.len() / 5, 0, want.len()] {
                        r.seek(SeekFrom::Start(at as u64)).unwrap();
                        let mut got = Vec::new();
                        (&mut r).take(5000).read_to_end(&mut got).unwrap();
                        assert_eq!(got, want[at..(at + 5000).min(want.len())], "{name} {n} at {at}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_part_cut_off_or_damaged_says_so_and_gives_only_what_is_sure() {
        let d = tempfile::tempdir().unwrap();
        let files = [("a.jpg", noise(1, 200_000)), ("b.jpg", noise(2, 200_000)), ("c.jpg", noise(3, 200_000))];
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        let index = |p: &Path| { let i = Parts::default().index(p, &|| true).unwrap(); (i.entries.iter().map(|e| e.inside.at.clone()).collect::<Vec<_>>(), i.broken) };
        let (tgz, zip) = (d.path().join("a.tgz"), d.path().join("a.zip"));
        pack(&tgz, &refs);
        pack(&zip, &refs);
        let (t, z) = (std::fs::read(&tgz).unwrap(), std::fs::read(&zip).unwrap());
        std::fs::write(&tgz, &t[..t.len() * 9 / 10]).unwrap();
        assert_eq!(index(&tgz), (vec!["a.jpg".into(), "b.jpg".into()], Some(CUT_OFF)));
        std::fs::write(&zip, &z[..z.len() * 9 / 10]).unwrap();
        assert_eq!(index(&zip), (vec![], Some(CUT_OFF)));
        // one bit: a .tgz's checksum is over all of it, a .zip's over each file
        let mut one = t.clone();
        let at = one.len() - 7;
        one[at] ^= 1;
        std::fs::write(&tgz, &one).unwrap();
        assert_eq!(index(&tgz), (vec![], Some(DAMAGED)));
        let mut one = z.clone();
        let at = one.windows(300).position(|w| w == &files[1].1[..300]).unwrap();
        one[at + 50] ^= 1;
        std::fs::write(&zip, &one).unwrap();
        let (parts, i) = (Parts::default(), Parts::default().index(&zip, &|| true).unwrap());
        assert!(i.broken.is_none() && parts.whole(&i.entries[0].inside).is_ok() && parts.whole(&i.entries[2].inside).is_ok());
        assert!(parts.whole(&i.entries[1].inside).is_err() && parts.hash(&i.entries[1].inside).is_err());
        for none in [&b""[..], b"PK", b"\x1f\x8b", b"no archive at all, only words in a file of that name"] {
            for p in [&tgz, &zip] { std::fs::write(p, none).unwrap(); let i = index(p); assert!(i.0.is_empty() && i.1.is_some()); }
        }
        pack(&tgz, &refs);
        assert!(Parts::default().index(&tgz, &|| false).is_err(), "stopped");
    }

    #[test]
    fn a_stream_of_several_members_is_one() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (noise(5, 150_000), noise(6, 130_000));
        let p = d.path().join("m.gz");
        std::fs::write(&p, [gz(&a), gz(&b), vec![0; 512]].concat()).unwrap();
        let s = Stream::new(&p, 0, true);
        let mut got = Vec::new();
        s.read_from(0).unwrap().read_to_end(&mut got).unwrap();
        assert_eq!(got, [a, b].concat());
        let mut end = Vec::new();
        s.read_from(270_000).unwrap().read_to_end(&mut end).unwrap();
        assert_eq!(end, got[270_000..]);
        assert!(!lock(&s.marks).is_empty());
    }

    #[test]
    fn any_bytes_end_without_a_panic() {
        let d = tempfile::tempdir().unwrap();
        for seed in 0..60u32 {
            for name in ["x.tgz", "x.zip"] {
                let p = d.path().join(name);
                pack(&p, &[("a.jpg", &noise(seed, 3000)), ("a.jpg.json", b"{}")]);
                let mut b = std::fs::read(&p).unwrap();
                let hit = noise(seed + 1000, 4);
                let at = u32::from_le_bytes([hit[0], hit[1], hit[2], hit[3]]) as usize % b.len();
                b[at] = b[at].wrapping_add(1 + seed as u8);
                std::fs::write(&p, &b).unwrap();
                let parts = Parts::default();
                if let Ok(i) = parts.index(&p, &|| true) { for e in &i.entries { let _ = parts.hash(&e.inside); } }
            }
        }
    }
}
