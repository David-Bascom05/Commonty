//! A locked phone's side of the uploads (docs/design/add-key.md, "How a photo
//! is sealed"): one file sent to the boxes part by part, the header last, and
//! gone on with where it stopped, however often the phone stops it. What it
//! remembers of a file is an `Upload`, kept by the phone under a key of its
//! own. Nothing here needs, or could use, a key of the account.
use crate::adder::drop_name;
use crate::codec::{Reader, Writer};
use crate::dropped::{part_len, parts_of, seal_header, seal_part, About, Fixed, Item};
use crate::keys::{Key, KeySigner};
use crate::Error;
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"CTYSEND1";
/// Two boxes of three are enough once they have held the file so long
const TWO_FOR: u64 = 86_400;

/// A box as an add key may ask it, and nothing more
pub trait DropBox {
    /// `Ok` when the box holds these bytes under the name, also from before
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()>;
    /// Whether it holds the part whole: its length and BLAKE3
    fn whole(&self, name: &str, len: u64, hash: &[u8; 32]) -> std::io::Result<bool>;
}

// sealed once for a generation, and kept as it is: sealed again it would be
// other bytes, and a part at a box is never changed
#[derive(Clone, PartialEq, Eq)]
struct Head {
    gen: u64,
    bytes: Vec<u8>,
}

/// One file on its way
#[derive(Clone, PartialEq, Eq)]
pub struct Upload {
    id: [u8; 16],
    // none once enough boxes hold all of it: from there the phone can't open it
    item: Option<Item>,
    about: About,
    fixed: Fixed,
    // the BLAKE3 of the parts sealed so far
    sealed: Vec<[u8; 32]>,
    head: Option<Head>,
    // how many parts each box holds, from the first on; the header is one more
    at: BTreeMap<u64, u64>,
    // since when two boxes hold all of it, in seconds
    two: Option<u64>,
}

/// How far a file is after a run
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// at every box it is to go to, or long enough at two: nothing is left to do
    All,
    /// the rest at the next run
    Going,
    /// no box took any more of it, and one of them has no room for it
    NoRoom,
    /// the file is no longer what was read at first: this item is given up,
    /// and the file begins again as a new one
    Changed,
}

// a box that answers and takes no more is not one that is away
fn took(put: std::io::Result<()>, full: &mut bool) -> bool {
    *full |= put.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
    put.is_ok()
}

impl Upload {
    /// The file read through once, before anything of it is sealed
    pub fn begin(about: About, file: impl Read) -> Result<Upload, Error> {
        let item = Item::new()?;
        Ok(Upload { id: item.id, item: Some(item), about, fixed: Fixed::read(file)?, sealed: vec![], head: None, at: BTreeMap::new(), two: None })
    }

    pub fn id(&self) -> [u8; 16] {
        self.id
    }

    /// The file's SHA-256, as it was read at first
    pub fn sha256(&self) -> [u8; 32] {
        self.fixed.sha256
    }

    /// How many parts the boxes hold together: one more after each that a box took
    pub fn held(&self) -> u64 {
        self.at.values().sum()
    }

    /// How many parts the box that is furthest holds
    pub fn furthest(&self) -> u64 {
        self.at.values().max().copied().unwrap_or(0)
    }

    pub fn size(&self) -> u64 {
        self.fixed.len
    }

    /// How much of the file the box at `place` does not hold yet
    pub fn lacks(&self, place: u64) -> u64 {
        let parts = self.at.get(&place).copied().unwrap_or(0);
        self.fixed.len.saturating_sub(parts.saturating_mul(crate::dropped::PART as u64))
    }

    /// Whether the phone still holds the key of its parts
    pub fn opens(&self) -> bool {
        self.item.is_some()
    }

    fn parts(&self) -> u64 {
        parts_of(self.fixed.len)
    }

    // the boxes that hold all of it, header included
    fn whole_at(&self) -> usize {
        self.at.values().filter(|n| **n > self.parts()).count()
    }

    /// As far as this run gets. `boxes` are those the last grant chose, by
    /// place; one that fails is left out until the next run. `kept` is called
    /// after every step, to keep the upload as it is then, and says whether
    /// another may follow: the header too, without which it is no photo.
    pub fn go(
        &mut self,
        adder: &dyn KeySigner,
        inbox: (u64, &Key),
        file: &mut (impl Read + Seek),
        boxes: &[(u64, &dyn DropBox)],
        now: u64,
        kept: &mut dyn FnMut(&Upload) -> Result<bool, Error>,
    ) -> Result<Sent, Error> {
        let Some(item) = self.item.clone() else { return Ok(Sent::All) };
        let (me, parts) = (adder.public(), self.parts());
        let (had, mut full) = (self.held(), false);
        let mut left: Vec<(u64, &dyn DropBox)> = boxes.to_vec();
        for n in 0..parts {
            let want = |u: &Upload, p: u64| u.at.get(&p).copied().unwrap_or(0) == n;
            if !left.iter().any(|(p, _)| want(self, *p)) {
                continue;
            }
            let len = part_len(self.fixed.len, n).unwrap_or(0);
            let mut plain = Zeroizing::new(vec![0; len]);
            file.seek(SeekFrom::Start(n * crate::dropped::PART as u64))?;
            match file.read_exact(&mut plain) {
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(Sent::Changed),
                r => r?,
            }
            let Some(part) = seal_part(&item, &me, &self.fixed, n, &plain)? else { return Ok(Sent::Changed) };
            if self.sealed.len() as u64 == n {
                self.sealed.push(*blake3::hash(&part).as_bytes());
            }
            let name = drop_name(&me, &self.id, Some(n));
            left.retain(|(p, b)| {
                if !want(self, *p) {
                    return true;
                }
                let there = took(b.put(&name, &part), &mut full);
                if there {
                    self.at.insert(*p, n + 1);
                }
                there
            });
            if !kept(self)? {
                return Ok(Sent::Going);
            }
        }
        // a longer file than was read is another file, header or not
        if file.seek(SeekFrom::End(0))? != self.fixed.len {
            return Ok(Sent::Changed);
        }
        left.retain(|(p, _)| self.at.get(p) == Some(&parts));
        if !left.is_empty() && !self.head(&item, adder, inbox, &mut left, &mut full, kept)? {
            return Ok(Sent::Going);
        }
        let whole = self.whole_at();
        if whole >= 2 {
            self.two.get_or_insert(now);
        }
        let all = boxes.iter().all(|(p, _)| self.at.get(p).is_some_and(|n| *n > parts));
        let long = self.two.is_some_and(|t| now.saturating_sub(t) >= TWO_FOR);
        if whole >= 2 && (all || long) {
            // from here on this phone can't open it either
            self.item = None;
        }
        kept(self)?;
        // with one box to use, one copy is all there is, and the key stays
        // for a second box that comes along
        Ok(match self.item.is_none() || (all && whole == 1) {
            true => Sent::All,
            false if full && self.held() == had => Sent::NoRoom,
            false => Sent::Going,
        })
    }

    // the header to each box; false when there was no time for one: a file is
    // a photo from the first on
    fn head(
        &mut self,
        item: &Item,
        adder: &dyn KeySigner,
        inbox: (u64, &Key),
        left: &mut Vec<(u64, &dyn DropBox)>,
        full: &mut bool,
        kept: &mut dyn FnMut(&Upload) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let (name, parts) = (drop_name(&adder.public(), &self.id, None), self.parts());
        if let Some(old) = self.head.take_if(|h| h.gen != inbox.0) {
            // nothing more is sealed to a generation that is over. A box may
            // have taken the old one, and its answer got lost
            left.retain(|(p, b)| {
                let has = b.whole(&name, old.bytes.len() as u64, blake3::hash(&old.bytes).as_bytes()).unwrap_or(false);
                if has {
                    self.at.insert(*p, parts + 1);
                }
                !has
            });
        }
        let bytes = match &self.head {
            Some(h) => h.bytes.clone(),
            None => {
                let bytes = seal_header(item, adder, &self.about, &self.fixed, &self.sealed, inbox)?;
                self.head = Some(Head { gen: inbox.0, bytes: bytes.clone() });
                // kept before any box has it: each gets the same bytes
                if !kept(self)? {
                    return Ok(false);
                }
                bytes
            }
        };
        for (p, b) in left {
            if took(b.put(&name, &bytes), full) {
                self.at.insert(*p, parts + 1);
            }
        }
        Ok(true)
    }

    /// As the phone keeps it, only under a key of its own: the content key is
    /// in it until the file is sent
    pub fn encode(&self) -> Zeroizing<Vec<u8>> {
        let mut w = Writer::default();
        w.raw(MAGIC);
        w.raw(&self.id);
        w.bool(self.item.is_some());
        if let Some(i) = &self.item {
            w.raw(&i.key);
        }
        for s in [&self.about.name, &self.about.kind, &self.about.folder] {
            w.str(s);
        }
        w.u64(self.about.time);
        w.u64(self.fixed.len);
        w.raw(&self.fixed.sha256);
        for hashes in [&self.fixed.parts, &self.sealed] {
            w.u64(hashes.len() as u64);
            for h in hashes {
                w.raw(h);
            }
        }
        w.bool(self.head.is_some());
        if let Some(h) = &self.head {
            w.u64(h.gen);
            w.bytes(&h.bytes);
        }
        w.u64(self.at.len() as u64);
        for (p, n) in &self.at {
            w.u64(*p);
            w.u64(*n);
        }
        w.bool(self.two.is_some());
        w.u64(self.two.unwrap_or(0));
        Zeroizing::new(w.buf)
    }

    pub fn decode(b: &[u8]) -> Result<Upload, Error> {
        let bad = || Error::Corrupt("an upload on its way");
        let mut r = Reader::new(b);
        if r.raw(8)? != MAGIC {
            return Err(bad());
        }
        let id: [u8; 16] = r.raw(16)?.try_into().map_err(|_| bad())?;
        let item = if r.bool()? { Some(Item { id, key: r.hash()? }) } else { None };
        let about = About { name: r.string()?, kind: r.string()?, folder: r.string()?, time: r.u64()? };
        let (len, sha256) = (r.u64()?, r.hash()?);
        let mut hashes = || -> Result<Vec<[u8; 32]>, Error> { (0..r.count(32)?).map(|_| r.hash()).collect() };
        let (parts, sealed) = (hashes()?, hashes()?);
        let head = if r.bool()? { Some(Head { gen: r.u64()?, bytes: r.bytes()?.to_vec() }) } else { None };
        let mut at = BTreeMap::new();
        for _ in 0..r.count(16)? {
            at.insert(r.u64()?, r.u64()?);
        }
        let (has_two, two) = (r.bool()?, r.u64()?);
        // the header names each part, so they are told apart by number
        let told = |n: &u64| *n <= sealed.len() as u64 || (*n == parts.len() as u64 + 1 && head.is_some());
        if !r.done() || parts.len() as u64 != parts_of(len) || sealed.len() > parts.len() || !at.values().all(told) {
            return Err(bad());
        }
        Ok(Upload { id, item, about, fixed: Fixed { len, sha256, parts }, sealed, head, at, two: has_two.then_some(two) })
    }
}
