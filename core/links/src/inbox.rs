//! What was added through links and is not yet with its owner: sealed files on
//! this box's own disk, each under the number the sender's browser made up. A
//! stranger can only put bytes after those already there under a number that
//! is theirs; nothing here is ever given to anyone but the member's devices.
//!
//! What is counted is what has come, not what was announced, so nobody takes
//! room by a word.

use crate::added::size_of;
use crate::door::{Refused, MOST_BYTES};
use crate::link::Key;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// Bytes and files that may wait for one link, and for all of one member's.
pub const LINK_WAITS: u64 = 5 << 30;
pub const ACCOUNT_WAITS: u64 = 10 << 30;
pub const LINK_FILES: usize = 2_000;
pub const ACCOUNT_FILES: usize = 5_000;
/// The longest a sealed file may be.
pub const MOST_SEALED: u64 = crate::added::MOST_FILE + (4 << 20);
/// One that is not whole and got nothing for so long goes.
pub const UNFINISHED: u64 = 6 * 3600;
/// How long a device that began to fetch one has it to itself.
pub const FETCHING: u64 = 600;
/// What one device is told of at once.
pub const TOLD: usize = 1_000;
/// What stays free on a box's disk, unless it is set up otherwise: what is
/// added waits on the disk the box itself needs.
pub const SPARE: u64 = 5_000_000_000;
/// Each file counts this much more than its bytes: it takes room of its own.
const EACH: u64 = 4096;
/// Files that went to their owner are known so many longer, so that a browser
/// whose answer was lost does not add them again.
const KNOWN: usize = 10_000;

struct One {
    /// Bytes here, and how many there will be.
    have: u64,
    of: u64,
    last: u64,
    busy: bool,
    /// The device that fetches it, and since when.
    to: Option<(Key, u64)>,
}

impl One {
    fn whole(&self) -> bool {
        self.have == self.of
    }
}

type Place = (Key, Key, Key);

#[derive(Default)]
struct Held {
    /// By account, link and number.
    all: BTreeMap<Place, One>,
    bytes: u64,
    accounts: HashMap<Key, (u64, usize)>,
    links: HashMap<(Key, Key), (u64, usize)>,
    gone: VecDeque<(Key, Key, u64)>,
}

impl Held {
    fn more(&mut self, (account, link, _): &Place, bytes: u64, files: usize) {
        self.bytes += bytes;
        for n in [self.accounts.entry(*account).or_default(), self.links.entry((*account, *link)).or_default()] {
            *n = (n.0 + bytes, n.1 + files);
        }
    }

    fn less(&mut self, (account, link, _): &Place, bytes: u64, files: usize) {
        fn take<K: std::hash::Hash + Eq>(of: &mut HashMap<K, (u64, usize)>, key: &K, bytes: u64, files: usize) {
            if let Some(n) = of.get_mut(key) {
                *n = (n.0.saturating_sub(bytes), n.1.saturating_sub(files));
                if *n == (0, 0) {
                    of.remove(key);
                }
            }
        }
        self.bytes = self.bytes.saturating_sub(bytes);
        take(&mut self.accounts, account, bytes, files);
        take(&mut self.links, &(*account, *link), bytes, files);
    }

    fn has_room(&self, (account, link, _): &Place, bytes: u64, files: usize, most: u64) -> bool {
        let of = |n: Option<&(u64, usize)>| n.copied().unwrap_or_default();
        let (a, l) = (of(self.accounts.get(account)), of(self.links.get(&(*account, *link))));
        self.bytes + bytes <= most && a.0 + bytes <= ACCOUNT_WAITS && l.0 + bytes <= LINK_WAITS && a.1 + files <= ACCOUNT_FILES && l.1 + files <= LINK_FILES
    }
}

/// How much of a file is here after a piece, or why it was not taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Took {
    /// The piece is in, or was already.
    Have(u64),
    /// It does not go on from what is here, which is this much.
    From(u64),
    /// Another piece of the same file is just being written.
    Busy,
    /// Or no sealed file at all.
    TooLarge,
    /// No room for this link, this member or on this box now.
    Full,
    Disk,
}

/// A whole file that waits for its owner.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Waiting {
    /// Hex, both.
    pub link: String,
    pub id: String,
    /// Sealed bytes.
    pub size: u64,
}

/// What a device of a member's is told of.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Waits {
    pub files: Vec<Waiting>,
    /// More is here than `files` names: another device is fetching it, it is
    /// just being written, or it is past `TOLD`. A key goes only without.
    pub more: bool,
}

/// How much may wait.
pub struct Room {
    /// Bytes, for all members.
    pub most: u64,
    /// Bytes that stay free on the disk, whatever fills it.
    pub spare: u64,
    /// Bytes free there now.
    pub free: Box<dyn Fn() -> io::Result<u64> + Send + Sync>,
}

pub struct Inbox {
    dir: PathBuf,
    room: Room,
    held: Mutex<Held>,
}

impl Inbox {
    /// What is in `dir` is taken up again.
    pub fn new(dir: PathBuf, room: Room) -> io::Result<Inbox> {
        std::fs::create_dir_all(&dir)?;
        let mut held = Held::default();
        let mut dirs = vec![(dir.clone(), Vec::new())];
        while let Some((at, keys)) = dirs.pop() {
            for entry in std::fs::read_dir(&at)? {
                let entry = entry?;
                let name = entry.file_name();
                let name = name.to_str().unwrap_or_default();
                let mut key = [0; 32];
                if hex::decode_to_slice(name.get(..64).unwrap_or_default(), &mut key).is_err() {
                    continue;
                }
                match keys[..] {
                    [account, link] => {
                        let mut have = entry.metadata()?.len();
                        let of = match &name[64..] {
                            "" => have,
                            rest => match rest.strip_prefix('.').and_then(|n| n.parse().ok()) {
                                Some(of) => of,
                                None => continue,
                            },
                        };
                        // the last piece of one that is not whole may have been
                        // half written as the box stopped: it is asked for again
                        if name.len() > 64 {
                            have = have.saturating_sub(MOST_BYTES);
                            OpenOptions::new().write(true).open(entry.path())?.set_len(have)?;
                        }
                        let place = (account, link, key);
                        held.more(&place, have + EACH, 1);
                        held.all.insert(place, One { have, of, last: 0, busy: false, to: None });
                    }
                    _ => dirs.push((entry.path(), [keys.clone(), vec![key]].concat())),
                }
            }
        }
        Ok(Inbox { dir, room, held: Mutex::new(held) })
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn folder(&self, (account, link, _): &Place) -> PathBuf {
        self.dir.join(hex::encode(account)).join(hex::encode(link))
    }

    // `of`: None for a whole one
    fn file(&self, place: &Place, of: Option<u64>) -> PathBuf {
        let id = hex::encode(place.2);
        self.folder(place).join(of.map_or(id.clone(), |of| format!("{id}.{of}")))
    }

    /// Whether anything more may come for this link now: known before a byte
    /// is received.
    pub fn room(&self, account: &Key, link: &Key) -> bool {
        self.held().has_room(&(*account, *link, [0; 32]), EACH + 1, 0, self.room.most)
    }

    /// Puts `bytes` at `at` of a file that will have `of`. The caller has
    /// checked that the link takes files now.
    pub fn take(&self, account: &Key, link: &Key, id: &Key, (at, of): (u64, u64), bytes: &[u8], now: u64) -> Took {
        let (place, len) = ((*account, *link, *id), bytes.len() as u64);
        if of > MOST_SEALED || size_of(of).is_none() || len > MOST_BYTES || at.checked_add(len).is_none_or(|end| end > of) {
            return Took::TooLarge;
        }
        // a disk that does not say is taken for full
        let free = (self.room.free)().unwrap_or(0);
        let new = {
            let mut held = self.held();
            if let Some(g) = held.gone.iter().find(|g| (g.0, g.1) == (*link, *id)) {
                return Took::Have(g.2);
            }
            let new = match held.all.get(&place) {
                Some(one) if one.busy => return Took::Busy,
                Some(one) if one.of != of => return Took::From(one.have),
                Some(one) if at + len <= one.have => return Took::Have(one.have),
                Some(one) if at != one.have => return Took::From(one.have),
                Some(_) => false,
                None if at != 0 => return Took::From(0),
                None => true,
            };
            if len == 0 {
                return Took::From(at);
            }
            let (more, files) = if new { (len + EACH, 1) } else { (len, 0) };
            if free < self.room.spare.saturating_add(len + EACH) || !held.has_room(&place, more, files, self.room.most) {
                return Took::Full;
            }
            held.more(&place, more, files);
            let one = held.all.entry(place).or_insert(One { have: 0, of, last: now, busy: true, to: None });
            (one.busy, one.last) = (true, now);
            new
        };
        // written with nothing held: a slow disk keeps no other link waiting
        let whole = at + len == of;
        let wrote = self.write(&place, at, of, bytes, new, whole);
        let mut held = self.held();
        let Some(one) = held.all.get_mut(&place) else { return Took::Disk };
        one.busy = false;
        match wrote {
            Ok(()) => {
                one.have = at + len;
                Took::Have(at + len)
            }
            Err(_) => {
                if new {
                    held.all.remove(&place);
                    held.less(&place, len + EACH, 1);
                    let _ = std::fs::remove_file(self.file(&place, Some(of)));
                } else {
                    held.less(&place, len, 0);
                }
                Took::Disk
            }
        }
    }

    fn write(&self, place: &Place, at: u64, of: u64, bytes: &[u8], new: bool, whole: bool) -> io::Result<()> {
        let path = self.file(place, Some(of));
        if new {
            let folder = self.folder(place);
            std::fs::create_dir_all(&folder)?;
            // a name on the disk is there for good once its folder is synced
            for at in folder.ancestors().take(3) {
                File::open(at)?.sync_all()?;
            }
        }
        let mut file = OpenOptions::new().write(true).create(new).truncate(new).open(&path)?;
        // past what is known to be in there may be some of a piece that failed
        file.set_len(at)?;
        file.seek(SeekFrom::Start(at))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        if whole {
            let done = self.file(place, None);
            std::fs::rename(&path, &done)?;
            if let Err(e) = File::open(self.folder(place)).and_then(|f| f.sync_all()) {
                // it is not taken, so it keeps the name of one that is not whole
                let _ = std::fs::rename(&done, &path);
                return Err(e);
            }
        }
        Ok(())
    }

    /// The whole files that wait for `account`, but those another device of it
    /// is fetching.
    pub fn waiting(&self, account: &Key, by: &Key, now: u64) -> Waits {
        let held = self.held();
        let mine = held.all.range((*account, [0; 32], [0; 32])..=(*account, [255; 32], [255; 32]));
        let mut told = Waits::default();
        for ((_, link, id), one) in mine.filter(|(_, one)| one.whole() || one.busy) {
            if one.busy || others(one, by, now) || told.files.len() == TOLD {
                told.more = true;
            } else {
                told.files.push(Waiting { link: hex::encode(link), id: hex::encode(id), size: one.of });
            }
        }
        told
    }

    /// Sealed bytes `from..to` of a whole one, for a device of its owner's.
    pub fn read(&self, account: &Key, link: &Key, id: &Key, by: &Key, (from, to): (u64, u64), now: u64) -> Result<Vec<u8>, Refused> {
        let place = (*account, *link, *id);
        {
            let mut held = self.held();
            let one = held.all.get_mut(&place).filter(|o| o.whole() && !o.busy).ok_or(Refused::Unknown)?;
            if others(one, by, now) {
                return Err(Refused::Old);
            }
            if from >= to || to > one.of || to - from > MOST_BYTES {
                return Err(Refused::Malformed);
            }
            one.to = Some((*by, now));
        }
        let read = || {
            let mut file = File::open(self.file(&place, None))?;
            file.seek(SeekFrom::Start(from))?;
            let mut out = vec![0; (to - from) as usize];
            file.read_exact(&mut out).map(|()| out)
        };
        read().map_err(|_| Refused::Disk)
    }

    /// The owner has it: it leaves this box.
    pub fn collected(&self, account: &Key, link: &Key, id: &Key) -> Result<(), Refused> {
        let place = (*account, *link, *id);
        let mut held = self.held();
        let Some(of) = held.all.get(&place).filter(|o| o.whole() && !o.busy).map(|o| o.of) else { return Ok(()) };
        std::fs::remove_file(self.file(&place, None)).map_err(|_| Refused::Disk)?;
        held.all.remove(&place);
        held.less(&place, of + EACH, 1);
        if held.gone.len() >= KNOWN {
            held.gone.pop_front();
        }
        held.gone.push_back((*link, *id, of));
        self.leave(&place);
        Ok(())
    }

    // only an empty folder goes
    fn leave(&self, place: &Place) {
        let folder = self.folder(place);
        if std::fs::remove_dir(&folder).is_ok() {
            let _ = folder.parent().map(std::fs::remove_dir);
        }
    }

    /// Lets go of what began to come and did not go on.
    pub fn tidy(&self, now: u64) {
        let mut held = self.held();
        let left = |o: &One| !o.whole() && !o.busy && now.saturating_sub(o.last) >= UNFINISHED;
        let old: Vec<(Place, u64)> = held.all.iter().filter(|(_, o)| left(o)).map(|(p, o)| (*p, o.of)).collect();
        for (place, of) in old {
            let path = self.file(&place, Some(of));
            let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
            if std::fs::remove_file(&path).is_ok() {
                held.all.remove(&place);
                held.less(&place, bytes + EACH, 1);
                self.leave(&place);
            }
        }
    }
}

fn others(one: &One, by: &Key, now: u64) -> bool {
    one.to.is_some_and(|(who, since)| who != *by && now.saturating_sub(since) < FETCHING)
}
