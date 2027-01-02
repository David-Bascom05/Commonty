//! An unlocked device files in what a locked phone put down
//! (docs/design/add-key.md, "Filing in"): the uploads found at the boxes, read
//! whole; the account's list of the items filed in; and an item's parts let go
//! once it is on that list. The program between them adds the file to what it
//! is for. What asks a box needs no client, so none is held meanwhile.
use super::*;
use crate::adder::{drop_name, drop_parts, Grant, ADDERS, HEADER, PART_MOST};
use crate::dropped::{open_header, open_part, parts_of, read_whole, Header, PART};
use crate::merged::{self, Mergeable, Merged};
use sha2::Digest;

/// Where the account keeps the lists, one for each add key
pub const FILED: &str = ".commonty/phone-uploads";
const LIST: &str = "commonty phone uploads 1";
const PAGE: usize = 1024;

/// Who put an item down
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// a device in the account now
    Device(Key),
    /// one taken off the account since: what it sent is not trusted to be a
    /// photo, and goes into a plain folder
    Removed(Key),
}

/// A finished item: at least one box has its header
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub adder: Key,
    pub item: [u8; 16],
    pub from: By,
    /// when the add key's grant ends, in seconds
    pub ends: u64,
}

/// What became of an item
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Done {
    /// its phone found it at no box, and sends the file again as another item
    GivenUp,
    /// filed in: stronger, as then the file is not sent again
    In,
}

/// The items of one add key that are never filed in again
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filed {
    /// when the add key's last grant ends, in seconds: the list goes a year
    /// after
    pub ends: u64,
    pub items: BTreeMap<[u8; 16], Done>,
}

impl Mergeable for Filed {
    fn decode(b: &[u8]) -> Option<Filed> {
        let mut lines = std::str::from_utf8(b).ok()?.lines();
        if lines.next()? != LIST {
            return None;
        }
        let ends = lines.next()?.strip_prefix("ends ")?.parse().ok()?;
        let items = lines.map(|l| {
            let (id, done) = l.split_once(' ')?;
            let done = match done {
                "in" => Done::In,
                "given-up" => Done::GivenUp,
                _ => return None,
            };
            Some((item_id(id)?, done))
        });
        Some(Filed { ends, items: items.collect::<Option<_>>()? })
    }

    fn encode(&self) -> Vec<u8> {
        let mut s = format!("{LIST}\nends {}\n", self.ends);
        for (id, done) in &self.items {
            s += &format!("{} {}\n", hex(id), if *done == Done::In { "in" } else { "given-up" });
        }
        s.into_bytes()
    }

    // an item once on the list stays on it, whatever a side was made from
    fn merge(_: Option<&Filed>, a: &Filed, b: &Filed) -> Filed {
        let mut out = Filed { ends: a.ends.max(b.ends), items: a.items.clone() };
        for (id, done) in &b.items {
            out.note(*id, *done);
        }
        out
    }
}

impl Filed {
    fn note(&mut self, id: [u8; 16], done: Done) {
        let was = self.items.entry(id).or_insert(done);
        *was = done.max(*was);
    }
}

fn item_id(s: &str) -> Option<[u8; 16]> {
    if s.len() != 32 || !s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut out = [0; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

fn list_name(adder: &Key) -> String {
    format!("{FILED}/{}", hex(adder))
}

/// An item with no header at any box: no photo, and none to be once its add
/// key's last grant is over, as no box takes more of it then
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub adder: Key,
    pub item: [u8; 16],
    ends: u64,
}
impl Unfinished {
    /// A day's difference between two clocks on either side
    pub fn over(&self, now: u64) -> bool {
        now > self.ends.saturating_add(2 * 86_400)
    }
}

/// The boxes as this device has them, to ask with no client held
pub struct Drops {
    // every box of the account is among them
    all: bool,
    stores: Vec<Arc<dyn PieceStore>>,
    owner: Key,
    now: HashSet<Key>,
    ever: HashSet<Key>,
}

impl Drops {
    /// Every finished item at the boxes that answer. An item whose add key no
    /// device of this account granted is left out, and stays where it is.
    pub fn waiting(&self) -> Vec<Waiting> {
        let mut found: BTreeSet<(Key, [u8; 16])> = BTreeSet::new();
        for s in &self.stores {
            let _ = each_name(s.as_ref(), DROPS, &mut |name| {
                if let Some((adder, item, HEADER)) = drop_parts(name) {
                    found.extend(item_id(item).map(|id| (adder, id)));
                }
            });
        }
        let mut from: HashMap<Key, Option<(By, u64)>> = HashMap::new();
        found
            .into_iter()
            .filter_map(|(adder, item)| {
                let (from, ends) = (*from.entry(adder).or_insert_with(|| self.granted(&adder)))?;
                Some(Waiting { adder, item, from, ends })
            })
            .collect()
    }

    /// What was begun and has no header. None while a box of the account does
    /// not answer, as the header may be there
    pub fn unfinished(&self) -> Option<Vec<Unfinished>> {
        let mut found: BTreeMap<(Key, [u8; 16]), bool> = BTreeMap::new();
        let mut each = |name: &str| {
            if let Some((adder, item, part)) = drop_parts(name) {
                if let Some(id) = item_id(item) {
                    *found.entry((adder, id)).or_default() |= part == HEADER;
                }
            }
        };
        let answered = self.stores.iter().all(|s| each_name(s.as_ref(), DROPS, &mut each).is_ok());
        let of = |((adder, item), _)| Some(Unfinished { adder, item, ends: self.ends(&adder)? });
        (self.all && answered).then(|| found.into_iter().filter(|(_, header)| !header).filter_map(of).collect())
    }

    // when the last grant of this add key ends that a device of the account
    // ever signed; none when a box does not say, or there is no such grant
    fn ends(&self, adder: &Key) -> Option<u64> {
        let mut last = None;
        for s in &self.stores {
            let b = match s.get(&format!("{ADDERS}/{}", hex(adder))) {
                Ok(b) => b,
                Err(e) if crate::boxes::says_absent(&e) => continue,
                Err(_) => return None,
            };
            let Ok(g) = Grant::open(&b) else { continue };
            let ours = self.now.contains(&g.device) || self.ever.contains(&g.device);
            if g.owner == self.owner && g.adder == *adder && ours {
                last = last.max(Some(g.ends));
            }
        }
        last
    }

    // whose the add key is, by a grant with its device's own signature. An
    // ended grant, or one of an older generation, still says so
    fn granted(&self, adder: &Key) -> Option<(By, u64)> {
        let mut removed = None;
        for s in &self.stores {
            let Ok(b) = s.get(&format!("{ADDERS}/{}", hex(adder))) else { continue };
            let Ok(g) = Grant::open(&b) else { continue };
            if g.owner != self.owner || g.adder != *adder {
                continue;
            }
            if self.now.contains(&g.device) {
                return Some((By::Device(g.device), g.ends));
            }
            if self.ever.contains(&g.device) {
                removed = Some((By::Removed(g.device), g.ends));
            }
        }
        removed
    }

    /// The item's header as the boxes have it: each that differs once, as one
    /// box may hold a damaged one
    pub fn headers(&self, w: &Waiting) -> Vec<Vec<u8>> {
        let name = drop_name(&w.adder, &w.item, None);
        let mut out: Vec<Vec<u8>> = vec![];
        for s in &self.stores {
            if let Ok(b) = s.get(&name) {
                if b.len() as u64 <= PART_MOST && !out.contains(&b) {
                    out.push(b);
                }
            }
        }
        out
    }

    /// The file, each part from any box that has it whole. What `each` took is
    /// the file only if this returns well.
    pub fn read(&self, h: &Header, each: &mut dyn FnMut(&[u8]) -> Result<(), Error>) -> Result<(), Error> {
        let mut n = 0;
        read_whole(
            h,
            &mut |name| {
                let want = h.sealed.get(n);
                n += 1;
                self.stores
                    .iter()
                    .filter_map(|s| s.get(name).ok())
                    .find(|b| Some(blake3::hash(b).as_bytes()) == want)
                    .ok_or_else(|| Error::NotFound(name.into()))
            },
            each,
        )
    }

    /// The file's parts brought to a folder of their own on this device, still
    /// sealed, each from any box that has it whole. Those there from a try
    /// that stopped are not asked for again.
    pub fn fetch(&self, h: &Header, dir: &Path) -> Result<Fetched, Error> {
        fs::create_dir_all(dir)?;
        for (n, want) in h.sealed.iter().enumerate() {
            let good = |b: &Vec<u8>| blake3::hash(b).as_bytes() == want;
            if crate::kept::read(&dir.join(n.to_string()))?.is_some_and(|b| good(&b)) {
                continue;
            }
            let name = drop_name(&h.adder, &h.item.id, Some(n as u64));
            let part = self.stores.iter().filter_map(|s| s.get(&name).ok()).find(good).ok_or(Error::NotFound(name))?;
            crate::boxes::atomic_write(dir, &n.to_string(), &part, None)?;
        }
        let f = Fetched { header: Arc::new(h.clone()), dir: dir.to_path_buf() };
        let mut whole = sha2::Sha256::new();
        std::io::copy(&mut f.open(), &mut whole)?;
        if whole.finalize().as_slice() != h.sha256 {
            return Err(Error::Tampered("a phone's upload"));
        }
        Ok(f)
    }

    /// The parts of an item on the list, gone from every box that answers;
    /// whether none is left at any. False too when the list is not whole at
    /// the boxes, and then nothing goes. Asked again it goes on.
    pub fn clear(&self, c: &MayClear) -> bool {
        if !c.list.whole() {
            return false;
        }
        self.parts_go(&c.adder, &c.item)
    }

    /// The parts of an unfinished item, gone once its add key's last grant is
    /// over; whether none is left
    pub fn clear_over(&self, u: &Unfinished, now: u64) -> bool {
        u.over(now) && self.parts_go(&u.adder, &u.item)
    }

    fn parts_go(&self, adder: &Key, item: &[u8; 16]) -> bool {
        let dir = format!("{DROPS}{}/{}/", hex(adder), hex(item));
        let mut all = true;
        for s in &self.stores {
            let mut names = vec![];
            if each_name(s.as_ref(), &dir, &mut |n| names.push(n.to_string())).is_err() {
                all = false;
                continue;
            }
            // the header last: while it is there, a pass stopped here finds
            // the item again
            names.sort_by_key(|n| n.ends_with(HEADER));
            all &= names.iter().all(|n| s.delete(n).is_ok());
        }
        all
    }
}

fn each_name(s: &dyn PieceStore, prefix: &str, each: &mut dyn FnMut(&str)) -> std::io::Result<()> {
    let mut after = String::new();
    loop {
        let page = s.list_page(prefix, &after, PAGE)?;
        page.iter().for_each(|n| each(n));
        match page.last() {
            Some(last) if page.len() == PAGE && *last > after => after = last.clone(),
            _ => return Ok(()),
        }
    }
}

/// A file whose sealed parts are on this device: it is opened as it is read,
/// so nothing of it is written here
pub struct Fetched {
    header: Arc<Header>,
    dir: PathBuf,
}

impl Fetched {
    /// From its start, each time
    pub fn open(&self) -> Reading {
        Reading { header: self.header.clone(), dir: self.dir.clone(), at: 0, held: None }
    }
}

pub struct Reading {
    header: Arc<Header>,
    dir: PathBuf,
    at: u64,
    // the part read last, opened
    held: Option<(u64, zeroize::Zeroizing<Vec<u8>>)>,
}

impl std::io::Read for Reading {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.at / PART as u64;
        if n >= parts_of(self.header.len) || self.at >= self.header.len {
            return Ok(0);
        }
        if self.held.as_ref().is_none_or(|(of, _)| *of != n) {
            let sealed = fs::read(self.dir.join(n.to_string()))?;
            let plain = open_part(&self.header, n, &sealed).map_err(|e| std::io::Error::other(e.to_string()))?;
            self.held = Some((n, zeroize::Zeroizing::new(plain)));
        }
        let from = (self.at % PART as u64) as usize;
        let rest = self.held.as_ref().and_then(|(_, p)| p.get(from..)).unwrap_or_default();
        let len = rest.len().min(buf.len());
        buf[..len].copy_from_slice(&rest[..len]);
        self.at += len as u64;
        Ok(len)
    }
}

impl std::io::Seek for Reading {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            std::io::SeekFrom::Start(n) => Some(n),
            std::io::SeekFrom::End(n) => self.header.len.checked_add_signed(n),
            std::io::SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        self.at = at.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

/// A file as the boxes have it, every bundle of it sent
pub struct Stored(Vec<Cached>);

/// Word that files were read back whole from the boxes: only
/// `Client::read_back` gives it
pub struct Whole(());

impl Stored {
    /// Whether every piece is at a box that holds it now. Slow, no client
    pub fn whole(&self) -> bool {
        self.0.iter().all(Cached::stored_safely)
    }
}

/// Leave to let an item's parts go: only `Client::may_clear` gives it
pub struct MayClear {
    adder: Key,
    item: [u8; 16],
    list: Stored,
}

impl Client {
    /// The boxes, to look for what phones put down
    pub fn drops(&self) -> Drops {
        let places = self.places_nearest_first();
        Drops {
            all: self.cat.boxes.iter().all(|b| self.stores.contains_key(&b.place)),
            stores: places.iter().filter_map(|p| self.stores.get(p).cloned()).collect(),
            owner: self.owner(),
            now: self.account().devices().iter().map(|d| d.sign).collect(),
            ever: self.account().signers_ever().devices.into_iter().collect(),
        }
    }

    /// The first of an item's headers that opens
    pub fn open_upload(&self, w: &Waiting, headers: &[Vec<u8>]) -> Result<Header, Error> {
        let mut why = Error::NotFound(drop_name(&w.adder, &w.item, None));
        for b in headers {
            match open_header(&self.ring, &w.adder, &w.item, b) {
                Ok(h) => return Ok(h),
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    /// The list of this add key's items, as of the last sync: sync right
    /// before adding a file. An error when any of it can't be read: then
    /// nobody knows whether an item was filed in, and none is.
    pub fn filed(&self, adder: &Key) -> Result<Filed, Error> {
        Ok(self.read_filed(adder)?.value.unwrap_or_default())
    }

    fn read_filed(&self, adder: &Key) -> Result<Merged<Filed>, Error> {
        let name = list_name(adder);
        if self.on_its_way(&name) {
            return Err(Error::OnItsWay(name));
        }
        let r: Merged<Filed> = merged::read(self, &name)?;
        if r.unread > 0 {
            return Err(Error::OnItsWay(name));
        }
        Ok(r)
    }

    /// On the list as filed in: its file was read back whole from the boxes,
    /// since from here on its parts may go. `ends`: when the add key's grant ends.
    pub fn note_in(&mut self, adder: &Key, ends: u64, item: [u8; 16], _file: &Whole) -> Result<Filed, Error> {
        self.note(adder, ends, item, Done::In)
    }

    /// On the list as given up, before its phone sends the file again
    pub fn note_given_up(&mut self, adder: &Key, ends: u64, item: [u8; 16]) -> Result<Filed, Error> {
        self.note(adder, ends, item, Done::GivenUp)
    }

    // what other devices put there meanwhile is kept
    fn note(&mut self, adder: &Key, ends: u64, item: [u8; 16], done: Done) -> Result<Filed, Error> {
        let r = self.read_filed(adder)?;
        let mut now = r.value.clone().unwrap_or_default();
        now.ends = now.ends.max(ends);
        now.note(item, done);
        if r.conflicted() || r.value.as_ref() != Some(&now) {
            merged::write(self, &list_name(adder), &r, &now)?;
        }
        Ok(now)
    }

    /// The file as the boxes have it, or none while any of it, or word of it
    /// to the other devices, has still to go up
    pub fn stored(&self, name: &str) -> Result<Option<Stored>, Error> {
        let mut bundles = BTreeSet::new();
        for r in self.manifest(self.resolve(name)?)? {
            let Some(at) = self.cat.chunks.get(&r.id) else { return Ok(None) };
            bundles.insert(at.bundle);
        }
        if self.unsent() {
            return Ok(None);
        }
        let of = |id: &Hash| {
            let b = self.cat.bundles.get(id).filter(|b| b.state == BundleState::Stored)?;
            Some(Cached { bundle: *id, stripe: b.stripe.clone()?, stores: self.stores.clone() })
        };
        Ok(bundles.iter().map(of).collect::<Option<Vec<_>>>().map(Stored))
    }

    /// Every piece of these files is at the boxes, and what the boxes gave
    /// back opens; none while any of that is not so yet. Slow: on a read copy.
    pub fn read_back(&self, names: &[String]) -> Result<Option<Whole>, Error> {
        for name in names {
            let Some(s) = self.stored(name)? else { return Ok(None) };
            if !s.whole() {
                return Ok(None);
            }
            for c in &s.0 {
                let Some(rec) = self.cat.bundles.get(&c.bundle) else { return Ok(None) };
                if !self.opens(rec).all(&self.fetch_bundle(&c.stripe)?) {
                    return Ok(None);
                }
            }
        }
        Ok(Some(Whole(())))
    }

    /// Leave to clear an item, only once it is on the list and the list is up
    pub fn may_clear(&self, adder: &Key, item: &[u8; 16]) -> Result<Option<MayClear>, Error> {
        if !self.filed(adder)?.items.contains_key(item) {
            return Ok(None);
        }
        Ok(self.stored(&list_name(adder))?.map(|list| MayClear { adder: *adder, item: *item, list }))
    }
}
