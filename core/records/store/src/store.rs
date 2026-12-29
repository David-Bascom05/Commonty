//! A store on a device: its journal, its keys and its access chain, synced
//! with boxes.
use crate::chain::{Chain, Change};
use crate::files::State;
use crate::journal::Journal;
use crate::syncing::Syncing;
use crate::seal::Keys;
use commonty_records::codec::{Reader, Writer};
use commonty_records::{Access, Hash, Op, Refused, Replica, LogId};
use commonty_storage::boxes::PieceStore;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// the write was not made
    Refused(Refused),
    /// a change of who may write that this version does not know, or one that
    /// does not follow: nothing is written until the app is updated
    Chain,
    /// not all that a writer sent could be read here yet: it is removed by
    /// itself as soon as it is, so that nothing it wrote is lost
    Unread,
    /// no box that holds records answered
    NoBox,
    /// the device cannot seal (no key)
    Keys,
    /// a file of the store's folder is not there, as after a copy that was not
    /// whole: nothing was begun over; [`Store::recover`] goes on
    Missing(&'static str),
    /// the store's first box did not answer: what is here was sent to the
    /// others, but this device waits there to join who may write
    FirstBoxAway,
    /// another window or program of this device has the store open
    InUse,
    /// a newer app has taken the table over: this one shows it read-only
    NewerApp,
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Refused(r) => write!(f, "not written: {r:?}"),
            Error::Chain => write!(f, "who may write changed in a way this version does not know"),
            Error::Unread => write!(f, "it is removed once all it wrote has been read here"),
            Error::NoBox => write!(f, "no box for records answered"),
            Error::Keys => write!(f, "this device cannot seal for the store"),
            Error::Missing(what) => write!(f, "the store lacks its {what}: it was not started over"),
            Error::FirstBoxAway => write!(f, "sent, but this device cannot join until the store's first box answers"),
            Error::InUse => write!(f, "another window or program has this open"),
            Error::NewerApp => write!(f, "a newer version of the app writes this: update to change it"),
        }
    }
}
impl std::error::Error for Error {}

/// What the boxes did not give, though another device left word of it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Withheld {
    /// changes that others here build on, for a day or longer
    Changes,
    /// part of the checkpoint a device begins with
    Pages,
}

impl std::fmt::Display for Withheld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self {
            Withheld::Changes => "Some changes made on other devices have not arrived for a day or longer.",
            Withheld::Pages => "This device cannot read everything yet, so it shows less than there is.",
        };
        write!(f, "{what} A box lost part of it or is holding it back. Open the app on your other devices: they send what is missing again.")
    }
}

/// Where a device stands in the owner's account (the space's members)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// listed now
    Now,
    /// listed once, removed since
    Before,
    /// listed now to read and not to write (an organisation's guest): what it
    /// wrote before stops counting as if removed, and its device asks no box
    /// to take anything
    Reads,
    Never,
}

pub type Accepts = Box<dyn Fn(&[u8; 32]) -> Standing + Send + Sync>;

// a sync offers a checkpoint once this much is above the settled one, so a
// box's logs stay short and a device that opens has little to fold
const CHECKPOINT_BATCHES: usize = 256;
const CHECKPOINT_BYTES: usize = 1 << 20;
/// How often a box is read again where a checkpoint settled as it was read
const MOST_LOOKS: usize = 8;
/// How often what the boxes hold above the settled checkpoint is read back
const CHECK_MS: u64 = 24 * 3600 * 1000;

/// Where an own log is two, and what the boxes have of it from there on
type Parted = (u64, BTreeMap<u64, Vec<u8>>);

/// What the boxes held, fetched for a new log
#[derive(Default)]
pub(crate) struct There {
    /// settled checkpoints, whose pages are here
    pub(crate) heads: Vec<Vec<u8>>,
    pub(crate) batches: Vec<(LogId, u64, Vec<u8>)>,
    /// a settled checkpoint there is under keys that are yet to come: what it
    /// counts cannot be told from what can be read
    pub(crate) ahead: bool,
}

pub struct Store {
    pub(crate) state: State,
    pub replica: Replica<Journal, Keys>,
    pub(crate) keys: Keys,
    pub(crate) chain: Chain,
    pub(crate) dir: PathBuf,
    /// the links held, so the chain survives a restart and a box that forgot
    links: Vec<Vec<u8>>,
    links_file: PathBuf,
    /// where the signer of a change of who may write stands
    pub(crate) accepts: Accepts,
    /// the last checkpoint offered that was read, and how much was applied
    /// then: it is the whole store, so it is read once
    examined: Option<(String, u64)>,
    /// where new logs' ids come from in place of randomness: tests set it so
    /// that a history runs the same twice
    #[doc(hidden)]
    pub logs: Option<Box<dyn FnMut() -> LogId + Send>>,
    /// sends a batch for each change, as versions before joining did: for tests
    #[doc(hidden)]
    pub one_by_one: bool,
    /// the sync under way reaches the box that can close a log
    closing: bool,
    /// past every batch of each writer that a box was seen to hold, signed by
    /// it, whether this app can read it or not
    pub(crate) signed_to: BTreeMap<LogId, u64>,
    /// what the last whole sync found to be held back
    withheld: Option<Withheld>,
    /// a settled checkpoint came without all its pages
    short: bool,
    /// what a checkpoint just taken up counts that was made again already
    pub(crate) twice: Vec<(commonty_records::Key, u64)>,
    /// a box has a settled checkpoint under keys that are yet to come: what of an
    /// earlier log counts is not known
    pub(crate) ahead: bool,
    /// changes of who may write that another box than the first told of, and
    /// the list here lacks
    lacking: Vec<Change>,
    /// batches on a box under a number a settled checkpoint covers, which it does
    /// not count: read once since the start
    strays: BTreeSet<String>,
    /// a sync is under way: what it fetched is not yet all stood on
    pub(crate) syncing: bool,
    /// held while the store is open: one program writes a journal
    _lock: File,
}

/// The chain as the links held in `dir` give it, and the links
pub(crate) fn read_links(dir: &Path, keys: &Keys) -> Result<(Chain, Vec<Vec<u8>>), Error> {
        let held = commonty_storage::kept::read(&dir.join("access"))?.unwrap_or_default();
        let mut r = Reader(&held);
        let mut chain = Chain::default();
        let mut links = Vec::new();
        while !r.done() {
            let plain = r.bytes().and_then(|sealed| commonty_records::Seal::open_local(keys, sealed)).ok_or(Error::Chain)?;
            if !chain.take(&plain) {
                return Err(Error::Chain);
            }
            links.push(plain);
        }
        Ok((chain, links))
}

/// A new store's files, the name of its log last: until it is there, nothing
/// was begun
fn begin(dir: &Path, keys: &Keys, log: LogId) -> Result<(), Error> {
    Journal::new(journal_path(dir, &log))?;
    State::load(dir, keys)?.save()?;
    crate::files::sure(dir, commonty_storage::boxes::atomic_write(dir, "log", &log, None))?;
    Ok(())
}

/// Takes the store in `dir` for this program, until the file is dropped
pub(crate) fn lock(dir: &Path) -> Result<File, Error> {
    std::fs::create_dir_all(dir)?;
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join("lock"))?;
    #[cfg(unix)]
    {
        match rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(file),
            Err(e) if e == rustix::io::Errno::WOULDBLOCK => Err(Error::InUse),
            Err(e) => Err(io::Error::from(e).into()),
        }
    }
    // Windows fails at once on a lock another holds
    #[cfg(windows)]
    {
        commonty_storage::boxes::exclusive_file_lock(file).map_err(|e| if e.raw_os_error() == Some(33) { Error::InUse } else { e.into() })
    }
}

/// The writers as this device sees them: itself among them until the chain
/// says otherwise
pub(crate) fn own(chain: &Chain, log: LogId) -> Access {
    let mut access = chain.access.clone();
    access.expect(log);
    access
}

pub(crate) fn get(b: &dyn PieceStore, name: &str) -> io::Result<Option<Vec<u8>>> {
    match b.get(name) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The number of the batch kept at `name`
pub(crate) fn number(name: &str) -> Option<u64> {
    name.rsplit('/').next()?.split('-').next()?.parse().ok()
}

/// Every name under `dir`, in order
pub(crate) fn names(b: &dyn PieceStore, dir: &str) -> io::Result<Vec<String>> {
    b.list(dir).map(|mut n| {
        n.sort_unstable();
        n
    })
}

/// Each log has a journal of its own, so a device that joins again changes
/// over at once
pub(crate) fn journal_path(dir: &Path, log: &LogId) -> PathBuf {
    dir.join(format!("journal-{}", commonty_storage::stripe::hex(log)))
}

impl Store {
    /// Opens (or begins) the store kept in `dir`
    pub fn open(dir: &Path, keys: Keys, accepts: Accepts) -> Result<Store, Error> {
        let lock = lock(dir)?;
        Store::open_locked(dir, keys, accepts, lock)
    }

    /// [`Store::open`] beginning, if the store is new, with a chosen log id:
    /// for histories that must run the same each time
    #[doc(hidden)]
    pub fn open_as(dir: &Path, keys: Keys, accepts: Accepts, first: LogId) -> Result<Store, Error> {
        let lock = lock(dir)?;
        if crate::files::check(dir, &keys)?.is_none() {
            begin(dir, &keys, first)?;
        }
        Store::open_locked(dir, keys, accepts, lock)
    }

    /// The keys told who signs each log, as the links held say, without
    /// opening the journal
    pub(crate) fn expect_writers(dir: &Path, keys: &Keys, log: LogId) -> Result<(), Error> {
        keys.expect(&read_links(dir, keys)?.0, &[log]);
        Ok(())
    }

    /// [`Store::open`] once the caller holds [`lock`]
    pub(crate) fn open_locked(dir: &Path, keys: Keys, accepts: Accepts, lock: File) -> Result<Store, Error> {
        // where that cannot be done now, what is there can be read all the same
        let anew = crate::files::write_anew(dir);
        let (chain, links) = read_links(dir, &keys)?;
        let links_file = dir.join("access");
        let log = match crate::files::check(dir, &keys)? {
            Some(log) => log,
            None => {
                let log = commonty_storage::crypto::random_bytes::<16>().map_err(|_| Error::Keys)?;
                begin(dir, &keys, log)?;
                log
            }
        };
        let state = State::load(dir, &keys)?;
        keys.expect(&chain, &[log]);
        let replica = Replica::open(log, Journal::new(journal_path(dir, &log))?, keys.clone(), own(&chain, log))?;
        let mut store = Store { state, replica, keys, chain, dir: dir.to_path_buf(), links, links_file, accepts, examined: None, logs: None, one_by_one: false, closing: false, signed_to: BTreeMap::new(), lacking: Vec::new(), strays: BTreeSet::new(), withheld: None, short: false, twice: Vec::new(), ahead: false, syncing: false, _lock: lock };
        let after = store.after();
        store.replica.raise(after);
        if anew.is_err() {
            store.replica.read_only();
        }
        // nor is a step that a full disk keeps from being finished
        store.or_read_only(Store::finish_switch)?;
        // set aside before it was closed: it goes on until the next sync
        store.keep_writing();
        store.or_read_only(Store::finish_recovery)?;
        Ok(store)
    }

    /// Does a step that was stopped halfway. Where the disk does not take it,
    /// the store is only read until it is opened again, which does it then
    fn or_read_only(&mut self, step: impl FnOnce(&mut Store) -> Result<(), Error>) -> Result<(), Error> {
        match step(self) {
            Err(Error::Io(_) | Error::Refused(Refused::Disk)) => {
                self.replica.read_only();
                Ok(())
            }
            done => done,
        }
    }

    pub fn log(&self) -> LogId {
        self.replica.log
    }

    pub fn chain(&self) -> &Chain {
        &self.chain
    }

    /// Whether the chain names this device as a writer. It writes before that
    /// too, and what it wrote counts from its first sync
    pub fn admitted(&self) -> bool {
        self.chain.access.upto(&self.replica.log) == u64::MAX
    }

    /// Tells the replica which logs were closed for silence, or as their device
    /// moved to another, while that device is listed still. Not those removed
    /// by hand
    pub(crate) fn tell_still_here(&mut self) {
        let still: BTreeSet<LogId> = self.chain.aside.iter().filter(|log| self.chain.signers.get(*log).is_some_and(|s| (self.accepts)(s) == Standing::Now)).copied().collect();
        let open: BTreeSet<_> = self.chain.access.open().filter_map(|log| self.chain.signers.get(log)).collect();
        let on = still.iter().filter(|log| self.chain.signers.get(*log).is_some_and(|s| open.contains(s))).copied().collect();
        self.replica.writes_on(on);
        self.replica.still_here(still);
    }

    /// A log set aside goes on being written until the next sync has pulled
    /// what there is and switches to a new one, in one step with no box asked
    pub(crate) fn keep_writing(&mut self) {
        let aside = self.set_aside_itself();
        self.replica.keep_own(aside);
    }

    /// Whether this device may write now
    pub(crate) fn listed(&self) -> bool {
        (self.accepts)(&self.keys.device.public()) == Standing::Now
    }

    /// Writes one batch: on this device when it returns, on the boxes at the
    /// next sync
    pub fn write(&mut self, mut ops: Vec<Op>, time: u64) -> Result<(), Error> {
        commonty_records::replica::stamp_time(&mut ops, time);
        self.write_again(ops)
    }

    /// The same for changes made before: each keeps its writer's time
    pub(crate) fn write_again(&mut self, ops: Vec<Op>) -> Result<(), Error> {
        if !self.listed() {
            return Err(Error::Refused(Refused::NotAWriter));
        }
        if !self.syncing {
            self.replica.compact();
        }
        self.replica.write_again(ops).map(|_| ()).map_err(Error::Refused)
    }

    /// What the boxes lost or held back, as the last whole sync found it: for
    /// the person, in words of its own
    pub fn withheld(&self) -> Option<Withheld> {
        self.withheld
    }

    fn save_links(&self, links: &[Vec<u8>]) -> Result<(), Error> {
        let mut w = Writer::default();
        for plain in links {
            w.bytes(&commonty_records::Seal::seal_local(&self.keys, plain));
        }
        let dir = self.links_file.parent().ok_or(Error::Chain)?;
        crate::files::sure(dir, commonty_storage::boxes::atomic_write(dir, "access", &w.0, None))?;
        if self.state.get(crate::files::LINKED).is_empty() {
            self.state.put(crate::files::LINKED, &[1])?;
        }
        Ok(())
    }

    fn take_link(&mut self, plain: Vec<u8>) -> Result<(), Error> {
        let mut chain = self.chain.clone();
        if !chain.take(&plain) {
            return Err(Error::Chain);
        }
        // written down first: one that could not be is read again
        self.links.push(plain);
        if let Err(e) = self.save_links(&self.links) {
            self.links.pop();
            return Err(e);
        }
        self.chain = chain;
        self.keys.expect(&self.chain, &[self.replica.log]);
        self.keep_writing();
        self.replica.set_access(own(&self.chain, self.replica.log));
        Ok(())
    }










    /// Changes written here that no box has yet: they are on this device only
    pub fn not_on_boxes(&self) -> usize {
        // what a closed log holds past its end counts nowhere
        let sent = self.sent().min(self.chain.access.cut(&self.replica.log).map_or(u64::MAX, |c| c.0));
        self.replica.batches().filter(|x| x.0 == self.replica.log && x.1 >= sent).map(|x| x.1).collect::<BTreeSet<_>>().len()
    }


    pub(crate) fn object(&self, log: &LogId, n: u64, bytes: &[u8]) -> String {
        crate::envelope::tagged(&self.keys.batch_name(log, n), bytes)
    }

    /// Past every batch of this log that was ever sent towards a box, arrived
    /// or not
    pub(crate) fn tried(&self) -> u64 {
        let plain = self.read_local("tried");
        let mut r = Reader(&plain);
        match r.array::<16>() {
            Some(log) if log == self.replica.log => r.varint().unwrap_or(0),
            _ => 0,
        }
    }

    fn note_tried(&self, count: u64) -> Result<(), Error> {
        if count <= self.tried() {
            return Ok(());
        }
        let mut w = Writer::default();
        w.raw(&self.replica.log);
        w.varint(count);
        self.keep_local("tried", &w.0)
    }

    /// How many of this log's batches are known to have reached a box
    pub(crate) fn sent(&self) -> u64 {
        self.reached("sent")
    }

    /// How many batches of its log were on every box when this device last
    /// reached them all: any copy of its folder made since has the same
    fn shared(&self) -> u64 {
        self.reached("shared")
    }

    fn reached(&self, note: &str) -> u64 {
        let plain = self.read_local(note);
        let mut r = Reader(&plain);
        match r.array::<16>() {
            Some(log) if log == self.replica.log => r.varint().unwrap_or(0),
            _ => 0,
        }
    }


    fn candidate_name(&self) -> String {
        let after = self.replica.settled().map(|c| commonty_storage::stripe::hex(&c.id()[..16]));
        format!("{}cp/{}-{}", self.keys.dir(), self.chain.access.version, after.as_deref().unwrap_or("none"))
    }



    /// Whether losing this device would lose nothing under the settled
    /// checkpoint: two listed devices agreed to it, or the one that did is the
    /// only one listed
    fn held_elsewhere(&self) -> bool {
        let listed = |log: &LogId| self.chain.signers.get(log).filter(|s| (self.accepts)(s) == Standing::Now);
        let agreed: BTreeSet<&[u8; 32]> = self.replica.agreed_by().filter_map(listed).collect();
        agreed.len() >= 2 || self.chain.signers.keys().filter_map(listed).all(|s| agreed.contains(s))
    }




    /// Removes `log`: what this device has seen of it stays. Syncs first.
    pub fn remove(&mut self, boxes: &[&dyn PieceStore], log: LogId) -> Result<(), Error> {
        Syncing::own(self).remove(boxes, log)
    }

    /// Both ways with every box that holds records. The first of them orders
    /// changes of who may write.
    ///
    /// `boxes` are all of the store's boxes, in the order every device of it
    /// has them, those that do not answer too: who may write is added to on
    /// the first alone ([`Error::FirstBoxAway`])
    pub fn sync(&mut self, boxes: &[&dyn PieceStore]) -> Result<(), Error> {
        Syncing::own(self).sync(boxes)
    }

    /// [`Store::sync`] with the device's clock read by the caller, in
    /// milliseconds: it decides only how long a writer has been silent
    pub fn sync_at(&mut self, boxes: &[&dyn PieceStore], now: u64) -> Result<(), Error> {
        Syncing::own(self).sync_at(boxes, now)
    }

    /// Folds what is here into a checkpoint and offers it to the other
    /// writers, unless one is already being agreed. A sync does this by
    /// itself once enough batches have piled up
    pub fn checkpoint(&mut self, boxes: &[&dyn PieceStore]) -> Result<(), Error> {
        Syncing::own(self).checkpoint(boxes)
    }
}

impl Syncing<'_> {
    /// The links a box has past those held. A link is taken once a device
    /// listed now signed it or one after it (each names the one before), so a
    /// removed device can add nothing of its own. A device that holds no link
    /// yet also takes those of devices since removed, or an owner who lost
    /// every old device could not read the store.
    pub(crate) fn read_chain(&mut self, b: &dyn PieceStore) -> Result<(), Error> {
        let first = self.chain.length == 0;
        let mut ahead = self.chain.clone();
        let mut pending = Vec::new();
        loop {
            let name = self.keys.link_name(ahead.length);
            let Some(bytes) = self.away(|| get(b, &name))? else { break };
            // one that does not check out is a box's doing, not the chain's
            let Some((plain, signer)) = self.keys.open_as(&name, &bytes) else { break };
            let standing = (self.accepts)(&signer);
            if standing == Standing::Never {
                break;
            }
            // one after another than the last held here: the box has the list
            // another way, which `heal_links` settles
            if crate::chain::Link::decode(&plain).is_some_and(|l| l.prev != ahead.head) {
                break;
            }
            if !ahead.take(&plain) {
                return Err(Error::Chain);
            }
            pending.push((plain, signer));
            if standing == Standing::Now {
                for (plain, _) in pending.drain(..) {
                    self.take_link(plain)?;
                }
            }
        }
        // while one of those listed is left, only what hurts no one is taken of
        // the rest
        let alone = !ahead.signers.values().any(|s| (self.accepts)(s) == Standing::Now);
        for (plain, signer) in pending.into_iter().take_while(|_| first) {
            let change = crate::chain::Link::decode(&plain).map(|l| l.change);
            if !alone && !change.map_or(Ok(false), |change| self.harmless(b, &change, &signer))? {
                break;
            }
            self.take_link(plain)?;
        }
        Ok(())
    }

    /// Puts the next link on the box, which takes each number once; false if
    /// another change got there first
    pub(crate) fn append(&mut self, b: &dyn PieceStore, change: Change) -> Result<bool, Error> {
        let link = self.chain.next(change);
        let name = self.keys.link_name(link.number);
        let plain = link.encode();
        let sealed = self.keys.seal_as(&name, &plain).ok_or(Error::Keys)?;
        if let Err(e) = self.away(|| b.put(&name, &sealed)) {
            return match self.away(|| get(b, &name))? {
                Some(there) if there != sealed => {
                    self.read_chain(b)?;
                    if self.chain.length == link.number {
                        self.build_on_departed(b, true)?;
                    }
                    if self.chain.length == link.number {
                        self.clear_left_over(b)?;
                    }
                    Ok(false)
                }
                // it arrived, and only the answer was lost
                Some(_) => self.take_link(plain).map(|()| true),
                None => Err(e.into()),
            };
        }
        self.take_link(plain)?;
        Ok(true)
    }

    /// A writer since removed may have left a link nobody here had read: the
    /// box takes each number once, so the next change has to follow it or
    /// there is never another. Followed only if it can hurt no one, and taken
    /// off the box if it can (`clear`: the first box, which orders the list)
    fn build_on_departed(&mut self, b: &dyn PieceStore, clear: bool) -> Result<(), Error> {
        loop {
            let name = self.keys.link_name(self.chain.length);
            let Some((plain, signer)) = self.away(|| get(b, &name))?.and_then(|bytes| self.keys.open_as(&name, &bytes)) else { break };
            if !matches!((self.accepts)(&signer), Standing::Before | Standing::Reads) || !self.chain.clone().take(&plain) {
                break;
            }
            let Some(link) = crate::chain::Link::decode(&plain) else { break };
            if !self.harmless(b, &link.change, &signer)? {
                if clear {
                    self.away(|| b.delete(&name))?;
                }
                break;
            }
            self.take_link(plain)?;
        }
        Ok(())
    }

    /// Whether what a writer since removed said of the list can hurt no one
    fn harmless(&mut self, b: &dyn PieceStore, change: &Change, signer: &[u8; 32]) -> Result<bool, Error> {
        Ok(match change {
            Change::Admit { signer: admitted, .. } => admitted == signer,
            Change::Remove { log, count, .. } => self.chain.signers.get(log).is_some_and(|s| (self.accepts)(s) != Standing::Now) && !self.leaves_out(b, log, *count)?,
            // undone by joining again, by one that is still there to do so
            Change::SetAside { log, count, .. } => !self.leaves_out(b, log, *count)?,
            // a removed one's word moves nobody: one of those who agreed to a
            // checkpoint has to be a writer still
            Change::Vouch { .. } | Change::Other { .. } => true,
        })
    }

    /// Whether there is more of `log` than its first `count` batches: here, on
    /// the box, or under a checkpoint settled there. Not told of a list that a
    /// checkpoint has settled under since: what that counts may be nowhere else,
    /// and it is read only with the list it was made under
    fn leaves_out(&mut self, b: &dyn PieceStore, log: &LogId, count: u64) -> Result<bool, Error> {
        if self.chain.access.cut(log).is_some() {
            return Ok(false);
        }
        let mut settled = Vec::new();
        for (_, by, name) in self.settled(b)? {
            let Some((plain, signer)) = self.away(|| get(b, &name))?.and_then(|bytes| self.keys.open_as(&name, &bytes)) else { continue };
            if self.chain.signers.get(&by) == Some(&signer) {
                settled.push(plain);
            }
        }
        if settled.iter().any(|head| self.replica.made_under(head) > self.chain.access.version) {
            return Ok(false);
        }
        if self.replica.applied().get(log).is_some_and(|h| h.count > count) || settled.iter().any(|head| self.replica.counts_under(head, log) > count) {
            return Ok(true);
        }
        let dir = self.keys.log_dir(log);
        for name in self.away(|| names(b, &dir))? {
            let Some(n) = number(&name).filter(|n| *n >= count) else { continue };
            if self.away(|| get(b, &name))?.is_some_and(|bytes| self.keys.signed(log, n, &name, &bytes)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Of one who left, how much may be read still: what those listed had seen
    /// of it when they wrote, or their own changes would wait for it
    fn stood_on(&self, log: &LogId) -> u64 {
        self.replica.seen_by(log, |by| self.chain.signers.get(by).is_some_and(|s| (self.accepts)(s) == Standing::Now))
    }

    /// Takes off the box the link that stands where the next one goes and that
    /// follows nothing: the box lost one before it, and another was put there
    /// since. What it says is noted, to be said again
    fn clear_left_over(&mut self, b: &dyn PieceStore) -> Result<(), Error> {
        let name = self.keys.link_name(self.chain.length);
        let Some((plain, signer)) = self.away(|| get(b, &name))?.and_then(|bytes| self.keys.open_as(&name, &bytes)) else { return Ok(()) };
        // of one this version does not know nothing can be told
        let Some(link) = crate::chain::Link::decode(&plain) else { return Ok(()) };
        if link.prev == self.chain.head || (self.accepts)(&signer) == Standing::Never {
            return Ok(());
        }
        if !self.chain.says(&link.change) && self.may_say(b, &link.change, &signer)? {
            self.note_to_say_again(&plain)?;
        }
        self.away(|| b.delete(&name))?;
        Ok(())
    }

    /// On this disk before it goes from the box: no other device may have it
    fn note_to_say_again(&self, plain: &[u8]) -> Result<(), Error> {
        let mut noted = self.read_local("resay");
        let mut w = Writer::default();
        w.bytes(plain);
        noted.extend_from_slice(&w.0);
        self.keep_local("resay", &noted)
    }

    fn to_say_again(&self) -> Vec<Change> {
        let noted = self.read_local("resay");
        let mut r = Reader(&noted);
        std::iter::from_fn(|| r.bytes().map(<[u8]>::to_vec)).filter_map(|plain| crate::chain::Link::decode(&plain)).map(|l| l.change).collect()
    }

    fn may_say(&mut self, b: &dyn PieceStore, change: &Change, signer: &[u8; 32]) -> Result<bool, Error> {
        Ok((self.accepts)(signer) == Standing::Now || self.harmless(b, change, signer)?)
    }

    /// Its own batches again on top of what is here, none having left
    fn rewrite_own(&mut self) -> Result<(), Error> {
        // the read copy is told from its journal's length and ends
        let _ = std::fs::remove_file(self.dir.join(crate::app::VIEW));
        match self.replica.rewrite_own() {
            // what it must see first has not come: at a later sync
            Ok(()) | Err(Refused::Behind) => Ok(()),
            Err(e) => Err(Error::Refused(e)),
        }
    }

    /// Admits this device's log, or a new one's: from what this device has
    pub(crate) fn admit(&mut self, b: &dyn PieceStore) -> Result<(), Error> {
        for _ in 0..64 {
            self.read_chain(b)?;
            if self.chain.signers.contains_key(&self.replica.log) {
                return Ok(());
            }
            // what it wrote before it had read all that is said first here, no
            // box holds yet: written again on top now, so that it stands from
            // the moment the link does, wherever this sync stops
            if self.replica.behind_itself() {
                self.rewrite_own()?;
            }
            // what others wrote that it has; never its own, which waits on nothing
            let start = self.replica.applied().iter().filter(|(l, _)| **l != self.replica.log).map(|(l, h)| (*l, h.count)).collect();
            let change = Change::Admit { log: self.replica.log, signer: self.keys.device.public(), start };
            if self.append(b, change)? {
                return Ok(());
            }
        }
        Err(Error::Chain)
    }

    /// Whether a box holds something of `log` that is not read here: a batch or
    /// a page that went bad, or is lost there, is put right by a device that has
    /// it. Closed before that, all after it would be nobody's. `end`: the last
    /// batch that is waited for; none after it
    fn unread(&mut self, able: &[&dyn PieceStore], log: &LogId, end: &str) -> Result<bool, Error> {
        let from = self.replica.applied().get(log).map_or(0, |h| h.count);
        let Some(last) = number(end).filter(|last| *last >= from) else { return Ok(self.short) };
        if self.short || self.replica.lacks(log) {
            return Ok(true);
        }
        Ok(self.signs_of(able, log, from..=last, false)?.values().any(|held| !held))
    }

    /// The names of the batches of `log` in `range`, here and on the boxes, each
    /// with whether it is held here. `whole`: not those gone bad since
    fn signs_of(&mut self, able: &[&dyn PieceStore], log: &LogId, range: std::ops::RangeInclusive<u64>, whole: bool) -> Result<BTreeMap<String, bool>, Error> {
        let mut all: BTreeMap<String, bool> = self.replica.batches().filter(|x| x.0 == *log && range.contains(&x.1)).map(|(l, n, bytes)| (self.object(&l, n, bytes), true)).collect();
        let Some(signer) = self.chain.signers.get(log).copied() else { return Ok(all) };
        let dir = self.keys.log_dir(log);
        for b in able {
            for name in self.away(|| names(*b, &dir))? {
                let Some(n) = number(&name).filter(|n| range.contains(n)) else { continue };
                if all.contains_key(&name) {
                    continue;
                }
                let is = self.away(|| get(*b, &name))?.is_some_and(|bytes| if whole { self.keys.signed(log, n, &name, &bytes) } else { crate::envelope::may_be_of(&signer, &bytes) });
                if is {
                    all.insert(name, false);
                }
            }
        }
        Ok(all)
    }

    /// The last batch of `log` there is a sign of, here or on a box. Its name
    /// tells its bytes, and those the ones before: it fixes the whole log
    fn last_of(&mut self, able: &[&dyn PieceStore], log: &LogId, whole: bool) -> Result<String, Error> {
        let from = self.replica.applied().get(log).map_or(0, |h| h.count);
        let all = self.signs_of(able, log, from..=u64::MAX, whole)?;
        Ok(all.into_keys().filter_map(|name| Some((number(&name)?, name))).max().map(|x| x.1).unwrap_or_default())
    }

    /// Takes in what is lacking of `log` up to its batch `end`, once all of it
    /// is there: each names the one before, so its writer can have put nothing
    /// else in between since `end` was noted
    fn read_up_to(&mut self, able: &[&dyn PieceStore], log: &LogId, end: &str) -> Result<(), Error> {
        let head = self.replica.applied().get(log).copied().unwrap_or_default();
        let Some(last) = number(end).filter(|last| *last >= head.count) else { return Ok(()) };
        let mut at: BTreeMap<u64, Vec<(String, Vec<u8>)>> = BTreeMap::new();
        for (l, n, bytes) in self.replica.batches().filter(|x| x.0 == *log && x.1 >= head.count) {
            at.entry(n).or_default().push((self.object(&l, n, bytes), bytes.to_vec()));
        }
        let dir = self.keys.log_dir(log);
        for b in able {
            for name in self.away(|| names(*b, &dir))? {
                let Some(n) = number(&name).filter(|n| (head.count..=last).contains(n)) else { continue };
                if at.get(&n).is_some_and(|v| v.iter().any(|x| x.0 == name)) {
                    continue;
                }
                if let Some(bytes) = self.away(|| get(*b, &name))?.filter(|bytes| self.keys.signed(log, n, &name, bytes)) {
                    at.entry(n).or_default().push((name, bytes));
                }
            }
        }
        let mut whole = Vec::new();
        let mut want = None;
        for n in (head.count..=last).rev() {
            let next = at.remove(&n).into_iter().flatten().find_map(|(name, bytes)| {
                let plain = commonty_records::Seal::open(&self.keys, log, n, &bytes)?;
                let right = want.map_or(name == end, |want| commonty_records::hash(&plain) == want);
                right.then_some(())?;
                Some((commonty_records::batch::Batch::decode(&plain)?.prev, bytes))
            });
            let Some((prev, bytes)) = next else { return Ok(()) };
            want = Some(prev);
            whole.push((n, bytes));
        }
        if want == Some(head.last) {
            for (n, bytes) in whole.into_iter().rev() {
                self.replica.receive(*log, n, &bytes);
            }
        }
        Ok(())
    }

    /// The writers whose removal waits, each since when, and the last batch there
    /// was a sign of then: the last that was whole, and the last of all
    fn leaving(&self) -> BTreeMap<LogId, (u64, [String; 2])> {
        let held = self.read_local("unread");
        let mut r = Reader(&held);
        std::iter::from_fn(|| {
            let (log, since) = (r.array()?, r.varint()?);
            let mut name = || String::from_utf8(r.bytes()?.to_vec()).ok();
            Some((log, (since, [name()?, name()?])))
        })
        .collect()
    }

    /// Cuts the logs of writers no longer listed (a member who left, a device
    /// taken off the account) and of those a person here removed, once all they
    /// sent is read; or after as long as a silent one is waited for
    fn drop_departed(&mut self, b: &dyn PieceStore, able: &[&dyn PieceStore], now: u64) -> Result<(), Error> {
        if !self.admitted() || (self.accepts)(&self.keys.device.public()) != Standing::Now {
            return Ok(());
        }
        let asked = self.read_local("remove");
        let asked = |log: &LogId| asked.chunks_exact(16).any(|l| l == log);
        let gone: Vec<LogId> = self
            .chain
            .access
            .open()
            .filter(|l| **l != self.replica.log && (asked(l) || self.chain.signers.get(*l).is_some_and(|s| matches!((self.accepts)(s), Standing::Before | Standing::Reads))))
            .copied()
            .collect();
        let held = self.leaving();
        let mut waits = BTreeMap::new();
        for log in gone {
            // what it writes from now on is not waited for, nor read
            let (since, ends) = match held.get(&log) {
                Some((since, ends)) => (*since, ends.clone()),
                None => (now, [self.last_of(able, &log, true)?, self.last_of(able, &log, false)?]),
            };
            // one that went bad and never comes right keeps none before it back
            for end in &ends {
                self.read_up_to(able, &log, end)?;
            }
            if now.saturating_sub(since) < crate::rejoin::AWAY_MS && self.unread(able, &log, &ends[1])? {
                waits.insert(log, (since, ends));
                continue;
            }
            let head = self.replica.applied().get(&log).copied().unwrap_or_default();
            // another change first: the next sync tries again
            self.append(b, Change::Remove { log, count: head.count, last: head.last })?;
        }
        if waits != held {
            let mut w = Writer::default();
            for (log, (since, ends)) in &waits {
                w.raw(log);
                w.varint(*since);
                ends.iter().for_each(|end| w.bytes(end.as_bytes()));
            }
            self.keep_local("unread", &w.0)?;
        }
        self.forget_removed()
    }

    /// Lets go of what a person asked to be removed and now is
    fn forget_removed(&mut self) -> Result<(), Error> {
        let asked = self.read_local("remove");
        let left: Vec<u8> = asked.chunks_exact(16).filter(|l| LogId::try_from(*l).is_ok_and(|log| self.chain.access.cut(&log).is_none())).flatten().copied().collect();
        if left != asked {
            self.keep_local("remove", &left)?;
        }
        Ok(())
    }

    /// Removes `log`: all it sent stays. Syncs first. [`Error::Unread`]: a later
    /// sync does it, once that is read
    pub fn remove(&mut self, boxes: &[&dyn PieceStore], log: LogId) -> Result<(), Error> {
        self.sync(boxes)?;
        if !self.listed() {
            return Err(Error::Refused(Refused::NotAWriter));
        }
        let first = self.away(|| boxes.iter().find(|b| b.takes_records().unwrap_or(false))).ok_or(Error::NoBox)?;
        for _ in 0..64 {
            self.read_chain(*first)?;
            if self.chain.access.cut(&log).is_some() {
                return self.sync(boxes);
            }
            let able: Vec<&dyn PieceStore> = self.away(|| boxes.iter().copied().filter(|b| b.takes_records().unwrap_or(false)).collect());
            let end = self.last_of(&able, &log, false)?;
            if self.unread(&able, &log, &end)? {
                let mut asked = self.read_local("remove");
                if !asked.chunks_exact(16).any(|l| l == log) {
                    asked.extend_from_slice(&log);
                    self.keep_local("remove", &asked)?;
                }
                // from here on nothing more it writes is read
                self.sync(boxes)?;
                return if self.chain.access.cut(&log).is_some() { Ok(()) } else { Err(Error::Unread) };
            }
            let head = self.replica.applied().get(&log).copied().unwrap_or_default();
            if self.append(*first, Change::Remove { log, count: head.count, last: head.last })? {
                return self.sync(boxes);
            }
        }
        Err(Error::Chain)
    }

    /// [`Store::sync`] with the device's clock read by the caller, in
    /// milliseconds: it decides only how long a writer has been silent
    pub fn sync_at(&mut self, boxes: &[&dyn PieceStore], now: u64) -> Result<(), Error> {
        let done = self.sync_whole(boxes, now);
        if done.is_err() {
            // where the disk fails too, the next sync does it: said is the first
            let _ = self.go_on_alone();
        }
        let _ = self.make_again_shut_out();
        done
    }

    fn sync_whole(&mut self, boxes: &[&dyn PieceStore], now: u64) -> Result<(), Error> {
        self.short = false;
        self.ahead = false;
        self.sync_with(boxes, now)?;
        // the list may have told only now that this log was closed: what it
        // sent past that counts for nobody until it is made again
        for _ in 0..2 {
            if !self.set_aside_itself() {
                break;
            }
            self.sync_with(boxes, now)?;
        }
        // not after a box failed: what it has could not be asked for
        let mut since = None;
        if self.replica.waits() {
            since = self.read_local("waits").try_into().ok().map(u64::from_le_bytes);
            if since.is_none() {
                self.keep_local("waits", &now.to_le_bytes())?;
            }
        } else if !self.read_local("waits").is_empty() {
            self.keep_local("waits", &[])?;
        }
        self.withheld = match since {
            _ if self.short => Some(Withheld::Pages),
            // not at once: another device may be sending it just now
            Some(since) if now.abs_diff(since) >= CHECK_MS => Some(Withheld::Changes),
            _ => None,
        };
        Ok(())
    }

    fn sync_with(&mut self, boxes: &[&dyn PieceStore], now: u64) -> Result<(), Error> {
        // a box that fails is left out, and said at the end: the others go on
        let mut failed = None;
        let mut able: Vec<(usize, &dyn PieceStore)> = self.away(|| boxes.iter().copied().enumerate().filter(|(_, b)| b.takes_records().unwrap_or(false)).collect());
        if able.is_empty() {
            return Err(Error::NoBox);
        }
        let mut kept = Vec::new();
        for (i, b) in able.drain(..) {
            match self.read_chain(b).and_then(|()| if self.listed() { self.heal_links(b, i == 0, kept.first().is_some_and(|(first, _)| *first == 0)) } else { Ok(()) }) {
                Ok(()) => kept.push((i, b)),
                Err(Error::Io(e)) => failed = failed.or(Some(Error::Io(e))),
                Err(e) => return Err(e),
            }
        }
        // who may write is one list: it is added to on the first box alone, so
        // that no two boxes ever take different links under one number
        let first = kept.first().filter(|(i, _)| *i == 0).map(|(_, b)| *b);
        let told = self.chain.length;
        self.closing = first.is_some();
        let able: Vec<&dyn PieceStore> = kept.into_iter().map(|(_, b)| b).collect();
        if able.is_empty() {
            return Err(failed.unwrap_or(Error::NoBox));
        }
        if !self.listed() {
            return self.read_only(&able, failed);
        }
        let mut parts = self.forked(&able)?;
        if let Some((from, there)) = &parts {
            if self.joined_there(*from, there) {
                parts = self.forked(&able)?;
            }
        }
        if let Some((from, there)) = parts {
            self.note_fork(from)?;
            // its writer went on from another than the one before it here: they
            // parted before that, under batches that are gone from the box
            if there.get(&from).is_some_and(|bytes| !self.replica.goes_on(from, bytes)) {
                self.parted(from)?;
            }
            // what is under a checkpoint is no longer there to compare: it may
            // part earlier than the batches show
            for b in &able {
                self.settled_apart(*b)?;
            }
        }
        // closed on batches this folder does not hold: it was put back from an
        // older copy, and what is here under their numbers counts nowhere yet
        if let Some((count, last)) = self.chain.access.cut(&self.replica.log) {
            if self.replica.own_ends_otherwise(count, &last, self.sent()) {
                self.parted(count)?;
            }
        }
        // on no box yet, where this device had another log before it: a folder
        // recovered or put back, and the other may have gone on further than
        // is held here. What was written since is made again beside that, not
        // passed over for it
        let me = self.keys.device.public();
        let own = self.replica.batches().any(|x| x.0 == self.replica.log);
        if first.is_some() && own && self.tried() == 0 && !self.chain.signers.contains_key(&self.replica.log) && self.chain.signers.values().any(|s| *s == me) {
            self.note_fork(0)?;
        }
        let listed = self.listed();
        let links;
        let (mut moved, mut again) = (false, false);
        loop {
            let moving = self.set_aside_itself() || (self.fork().is_some() && listed);
            // what is there is pulled first, so that what was not sent is made
            // again where it can be told what changed meanwhile. The app goes
            // on writing into the old log until the switch, which takes it all
            if moving {
                // first the last word of those who left, or a checkpoint settled
                // under it would be refused, and older changes made again on top
                for (i, b) in able.iter().enumerate() {
                    self.build_on_departed(*b, i == 0 && first.is_some())?;
                }
                let there = self.fetch(&able)?;
                let closing = self.closing;
                self.move_on(true, closing, there)?;
            }
            // a copy that cannot join yet goes on with its new log as it is
            if let Some(first) = first {
                if self.chain.access.cut(&self.replica.log).is_none() {
                    self.admit(first)?;
                }
                let noted = self.to_say_again();
                let mut lacking = std::mem::take(&mut self.lacking);
                lacking.extend(noted.iter().cloned());
                for change in lacking {
                    // where another change got there first: at the next sync
                    if !self.chain.says(&change) {
                        self.append(first, change)?;
                    }
                }
                if !noted.is_empty() && noted.iter().all(|change| self.chain.says(change)) {
                    self.keep_local("resay", &[])?;
                }
            }
            let before = self.chain.length;
            for b in &able {
                self.pull(*b)?;
            }
            // what it sent before it had read what is first to be read can never
            // count: made again in a new log, on top of that. So where an earlier
            // self of this folder sent it, read from the box now or before the last start
            let from_box = self.replica.batches().any(|(log, n, sealed)| log == self.replica.log && !self.replica.wrote(&log, n, sealed));
            let left = self.tried() > 0 || from_box || self.signed_to.contains_key(&self.replica.log);
            if let Some(counts) = self.replica.own_shut_out().filter(|_| listed && left) {
                self.note_fork(counts)?;
            }
            // a later checkpoint settled meanwhile, and what it covers went off
            // the box between two calls: read again, now with that. Where it
            // still lacks some of its own, nothing it writes under those
            // numbers could count: it goes on in a new log
            if listed && self.fork().is_none() && self.holed() {
                if !again {
                    again = true;
                    continue;
                }
                // and it may have sent what is here, too
                self.keep_local("uncounted", &[1])?;
                self.note_fork(self.sent().min(self.replica.own_whole_to()))?;
            }
            // a pull may find only now that a copy wrote on: dealt with at once
            if moved || self.fork().is_none() || !listed {
                links = before;
                break;
            }
            moved = true;
        }
        // taken off the list by hand, for good: what does not count any more is
        // put to the person
        if self.chain.access.cut(&self.replica.log).is_some() && !self.set_aside_itself() {
            self.tell_uncounted()?;
        }
        // after the pull, so that all they did that is here stays
        if let Some(first) = first {
            self.close_left(first)?;
            self.drop_departed(first, &able, now)?;
        }
        if listed && !self.ahead {
            self.take_off_twice()?;
            self.shut_since()?;
            for b in &able {
                self.left_on(*b)?;
            }
            let signers = &self.chain.signers;
            let again = self.replica.taken_again(|a, b| signers.get(a).is_some_and(|s| signers.get(b) == Some(s)));
            if !again.is_empty() && self.admitted() {
                self.write_again(again)?;
            }
        }
        self.answered()?;
        // written before joining a store that has since cleaned up: written
        // again on top, while no box holds any of it
        if self.replica.stuck() && self.tried() == 0 {
            let dir = self.keys.log_dir(&self.replica.log);
            if self.away(|| able.iter().try_fold(true, |none, b| names(*b, &dir).map(|n| none && n.is_empty())))? {
                self.rewrite_own()?;
            }
        }
        // before anything says how much of this log there is
        self.gather(&able);
        if self.replica.batches().count() >= CHECKPOINT_BATCHES || self.replica.held_bytes() >= CHECKPOINT_BYTES {
            self.offer(&able)?;
        }
        if self.replica.owes_ack() && self.admitted() {
            self.write(Vec::new(), 0)?;
        }
        // one that is full or fails now does not keep the rest from the others
        let last = self.read_local("checked").try_into().map(u64::from_le_bytes).ok();
        let check = last.is_some_and(|last| now.abs_diff(last) >= CHECK_MS);
        // a seventh of the pages for each day since: all within a week
        let day = now / CHECK_MS;
        let since = last.map_or(0, |last| day.abs_diff(last / CHECK_MS).min(7));
        let share = move |hash: &Hash| check && (day + u64::from(hash[0]) % 7) % 7 < since;
        let mut all = true;
        for b in &able {
            if let Err(e) = self.push(*b, check, &share) {
                all = false;
                failed = failed.or(Some(e));
            }
        }
        // every box was read before it was sent to, and none had this log
        // otherwise
        if all && failed.is_none() && able.len() == boxes.len() && self.fork().is_none() {
            self.keep_local("shared", &self.read_local("sent"))?;
        }
        if last.is_none() || check && all {
            self.keep_local("checked", &now.to_le_bytes())?;
        }
        if let Some(first) = first {
            self.set_aside(first, now)?;
        }
        // whether its log was closed before all of this was sent, by one since
        // removed too: what was sent past the end would be nobody's
        if let Some(first) = first {
            self.read_chain(first)?;
            self.build_on_departed(first, true)?;
        }
        // the other boxes hear of it now, not at the next sync: there may be
        // none, and the first box may be the one that is lost
        if self.chain.length != told {
            for b in able.iter().skip(1) {
                if let Err(e) = self.heal_links(*b, false, first.is_some()) {
                    failed = failed.or(Some(e));
                }
            }
        }
        // a link taken since the pull may name a writer whose batches others
        // stand on: fetch them now, or this device could not write
        if self.chain.length != links {
            for b in &able {
                self.pull(*b)?;
            }
        }
        self.replica.compact();
        if let Some(e) = failed {
            return Err(e);
        }
        if first.is_none() && !self.chain.signers.contains_key(&self.replica.log) {
            return Err(Error::FirstBoxAway);
        }
        Ok(())
    }

    /// The rest of a sync for a device that may only read: everything is
    /// taken in and nothing put
    fn read_only(&mut self, able: &[&dyn PieceStore], mut failed: Option<Error>) -> Result<(), Error> {
        for b in able {
            if let Err(e) = self.pull(*b) {
                failed = failed.or(Some(e));
            }
        }
        self.tell_uncounted()?;
        self.replica.compact();
        failed.map_or(Ok(()), Err)
    }

    /// A box that lost links gets them back. One that has another under a
    /// number held here was put back from an older copy, and written on since:
    /// the first box's list stands, and this device's changes are made again
    /// after it; any other box is given the list as it is (`settled`: the first
    /// box was read)
    fn heal_links(&mut self, b: &dyn PieceStore, first: bool, settled: bool) -> Result<(), Error> {
        for (number, plain) in self.links.clone().iter().enumerate() {
            let name = self.keys.link_name(number as u64);
            if let Some(there) = self.link_there(b, &name)? {
                let opened = self.keys.open_as(&name, &there);
                if opened.as_ref().is_some_and(|(held, _)| held == plain) {
                    continue;
                }
                // whole, under a key not held here
                if opened.is_none() && crate::envelope::read(&name, &there).is_some_and(|e| !self.keys.has(e.generation)) {
                    return Ok(());
                }
                if opened.is_some_and(|(_, signer)| (self.accepts)(&signer) != Standing::Never) {
                    if first {
                        return self.follow_first(b, number);
                    }
                    // the last word of someone let in or removed may be there
                    if !settled || self.told_elsewhere(b, number as u64)? {
                        return Ok(());
                    }
                }
                self.away(|| b.delete(&name))?;
            }
            let sealed = self.keys.seal_as(&name, plain).ok_or(Error::Keys)?;
            self.put_once(b, &name, &sealed)?;
        }
        Ok(())
    }

    /// Whether the list on a box that is not the first says, from link `at`
    /// on, what the one here does not. What a listed device said of it is
    /// noted, to be said again on the first box; for what only removed ones
    /// said, or what cannot be read, the box's list just stays as it is
    fn told_elsewhere(&mut self, b: &dyn PieceStore, at: u64) -> Result<bool, Error> {
        let mut pending = Vec::new();
        let mut more = false;
        for number in at.. {
            let name = self.keys.link_name(number);
            let Some(bytes) = self.away(|| get(b, &name))? else { break };
            let Some((plain, signer)) = self.keys.open_as(&name, &bytes) else { return Ok(true) };
            let standing = (self.accepts)(&signer);
            if standing == Standing::Never {
                break;
            }
            let Some(link) = crate::chain::Link::decode(&plain) else { return Ok(true) };
            if !self.chain.says(&link.change) {
                more = true;
                pending.push(link.change);
            }
            if standing == Standing::Now {
                self.lacking.append(&mut pending);
            }
        }
        Ok(more)
    }

    /// Puts what another device may put at the same moment
    /// The link at `name`, read again where it does not open: a byte read wrong
    /// once is no reason to take it off the box
    fn link_there(&mut self, b: &dyn PieceStore, name: &str) -> Result<Option<Vec<u8>>, Error> {
        let there = self.away(|| get(b, name))?;
        match there {
            Some(bytes) if self.keys.open_as(name, &bytes).is_none() => Ok(self.away(|| get(b, name))?),
            there => Ok(there),
        }
    }

    fn put_once(&mut self, b: &dyn PieceStore, name: &str, sealed: &[u8]) -> Result<bool, Error> {
        match self.away(|| b.put(name, sealed)) {
            Ok(()) => Ok(true),
            Err(e) => match self.away(|| get(b, name))? {
                Some(there) => Ok(there == sealed),
                None => Err(e.into()),
            },
        }
    }

    /// Takes the first box's list from link `at` on, where it differs from the
    /// one here, and makes again after it every change that only the one here
    /// has: a writer let in stays one, and one removed stays removed. The list
    /// here stands until all of that is on the box
    fn follow_first(&mut self, b: &dyn PieceStore, at: usize) -> Result<(), Error> {
        let mut links = self.links[..at].to_vec();
        let mut ahead = Chain::default();
        if !links.iter().all(|plain| ahead.take(plain)) {
            return Err(Error::Chain);
        }
        let mut lost: std::collections::VecDeque<Change> = self.links[at..].iter().filter_map(|plain| crate::chain::Link::decode(plain)).map(|l| l.change).collect();
        lost.extend(self.to_vouch_for(&ahead));
        // taken off the box by one that was stopped before it had said them again
        let left = self.to_say_again();
        for change in left {
            if !lost.contains(&change) {
                lost.push_back(change);
            }
        }
        // each turn takes a link of the box or puts one there
        for _ in 0..1 << 16 {
            let name = self.keys.link_name(ahead.length);
            if let Some(bytes) = self.link_there(b, &name)? {
                let opened = self.keys.open_as(&name, &bytes);
                // whole, under a key not held here
                if opened.is_none() && crate::envelope::read(&name, &bytes).is_some_and(|e| !self.keys.has(e.generation)) {
                    return Err(Error::Chain);
                }
                if let Some((plain, signer)) = opened.filter(|(_, signer)| (self.accepts)(signer) != Standing::Never) {
                    // one this version does not know
                    let Some(link) = crate::chain::Link::decode(&plain) else { return Err(Error::Chain) };
                    if ahead.take(&plain) {
                        links.push(plain);
                        // said, now that it is read back
                        if lost.front() == Some(&link.change) {
                            lost.pop_front();
                        }
                        continue;
                    }
                    if link.prev == ahead.head {
                        return Err(Error::Chain);
                    }
                    // left over from the list as it was: the box lost one before
                    // it, and another was put there since. It follows nothing,
                    // and none could ever follow it: said again in its turn
                    if !lost.contains(&link.change) && self.may_say(b, &link.change, &signer)? {
                        self.note_to_say_again(&plain)?;
                        lost.push_back(link.change);
                    }
                }
                self.away(|| b.delete(&name))?;
            }
            let Some(change) = lost.pop_front() else {
                self.save_links(&links)?;
                self.chain = ahead;
                self.links = links;
                self.keys.expect(&self.chain, &[self.replica.log]);
                self.keep_writing();
                let access = own(&self.chain, self.replica.log);
                self.replica.replace_access(access);
                return Ok(());
            };
            if ahead.says(&change) {
                continue;
            }
            let plain = ahead.next(change.clone()).encode();
            let sealed = self.keys.seal_as(&name, &plain).ok_or(Error::Keys)?;
            // read back at the next turn, whoever's it is: a box may say it
            // kept one and lose it
            lost.push_front(change);
            self.put_once(b, &name, &sealed)?;
        }
        Err(Error::Chain)
    }

    /// The word that the checkpoint settled here did settle, for a device that
    /// joined on the first box's list and cannot tell: where it did so under
    /// links that box lost (`kept`: those it has too). Who could write then is
    /// read from the list as it was
    fn to_vouch_for(&self, kept: &Chain) -> Option<Change> {
        let settled = self.replica.settled()?;
        let id = settled.id();
        if settled.access <= kept.access.version || self.chain.access.vouched(&id).is_some() {
            return None;
        }
        let mut then = Chain::default();
        for plain in &self.links {
            if then.access.version == settled.access {
                break;
            }
            then.take(plain);
        }
        let writers: Vec<LogId> = then.access.open().copied().collect();
        let agreed: BTreeSet<&LogId> = self.replica.agreed_by().collect();
        (then.access.version == settled.access && writers.iter().all(|log| agreed.contains(log))).then_some(Change::Vouch { id, writers })
    }

    /// Where this device's own log is two: a copy of its folder wrote on. The
    /// first number that holds more than one batch, on the boxes and here, and
    /// what the boxes have from there on, up to a number that is not one batch
    fn forked(&mut self, able: &[&dyn PieceStore]) -> Result<Option<Parted>, Error> {
        let log = self.replica.log;
        // by number and name, each with the box it is on, or none where held
        let mut at: BTreeMap<u64, BTreeMap<String, Option<usize>>> = BTreeMap::new();
        for (_, n, bytes) in self.replica.batches().filter(|x| x.0 == log) {
            at.entry(n).or_default().insert(self.object(&log, n, bytes), None);
        }
        let dir = self.keys.log_dir(&log);
        for (i, b) in able.iter().enumerate() {
            for name in self.away(|| names(*b, &dir))? {
                let Some(n) = number(&name) else { continue };
                if at.get(&n).is_some_and(|held| held.contains_key(&name)) {
                    continue;
                }
                // a stray file under a batch's number is no batch
                let other = at.contains_key(&n);
                if !other || self.own_batch(*b, n, &name)?.is_some() {
                    at.entry(n).or_default().insert(name, Some(i));
                }
            }
        }
        let Some(from) = at.iter().find(|(_, objects)| objects.len() > 1).map(|x| *x.0) else { return Ok(None) };
        let mut there = BTreeMap::new();
        for n in from.. {
            let on_box: Vec<(&String, usize)> = at.get(&n).into_iter().flatten().filter_map(|(name, i)| Some((name, (*i)?))).collect();
            let [(name, i)] = on_box.as_slice() else { break };
            let Some(bytes) = self.own_batch(able[*i], n, name)? else { break };
            there.insert(n, bytes);
        }
        Ok(Some((from, there)))
    }

    /// This log's batch `n` as the box has it under `name`, asked for again where
    /// it does not come right
    fn own_batch(&mut self, b: &dyn PieceStore, n: u64, name: &str) -> Result<Option<Vec<u8>>, Error> {
        for _ in 0..2 {
            let there = self.away(|| get(b, name))?;
            if let Some(bytes) = there.filter(|bytes| self.keys.signed(&self.replica.log, n, name, bytes)) {
                return Ok(Some(bytes));
            }
        }
        Ok(None)
    }

    /// Goes on from its own batches as a box has them, where they are those here
    /// joined into fewer and none has left this folder as it is
    fn joined_there(&mut self, from: u64, there: &BTreeMap<u64, Vec<u8>>) -> bool {
        from >= self.sent().max(self.tried()) && self.replica.joined_there(from, there)
    }

    /// Whether a box has a batch of this log past a number that is neither there
    /// nor here: a later self of this folder wrote what is missing, and whatever
    /// is written here under those numbers is another
    fn holed(&self) -> bool {
        self.signed_to.get(&self.replica.log).is_some_and(|to| *to > self.replica.own_whole_to())
    }

    /// Whether a box's settled checkpoint counted other batches of this
    /// device's log than those here: noted, to be made again in a new one
    fn apart(&mut self, head: &[u8]) -> Result<bool, Error> {
        let differs = self.replica.own_differs(head, self.sent());
        if let Some(count) = differs {
            self.parted(count)?;
        }
        Ok(differs.is_some())
    }

    /// Others count other batches of this device's log than those here: of the
    /// first `count`, at least the last is another
    fn parted(&mut self, count: u64) -> Result<(), Error> {
        let agreed = self.replica.settled().and_then(|c| c.frontier.get(&self.replica.log).map(|h| h.count)).unwrap_or(0);
        // what of it was counted cannot be told: the person says for those
        // that would add up twice
        self.keep_local("uncounted", &[1])?;
        // what no box had otherwise as it was sent from here may have been
        // counted, and gone from there, before: then nothing past what this
        // device itself agreed to is known to be the same
        let shared = Some(self.shared()).filter(|shared| *shared < count).unwrap_or(0);
        self.note_fork(self.sent().min(agreed.max(shared)))
    }

    /// The same, asked of the latest checkpoint on `b` a listed writer put there
    fn settled_apart(&mut self, b: &dyn PieceStore) -> Result<(), Error> {
        let mut settled = self.settled(b)?;
        while let Some((_, log, name)) = settled.pop() {
            let Some((plain, signer)) = self.away(|| get(b, &name))?.and_then(|bytes| self.keys.open_as(&name, &bytes)) else { continue };
            if self.chain.signers.get(&log) == Some(&signer) {
                self.apart(&plain)?;
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn pull(&mut self, b: &dyn PieceStore) -> Result<(), Error> {
        self.tell_still_here();
        // the settled checkpoint first: the batches under it may be gone. Only
        // only those [`Store::settled`] believes
        let have: u64 = self.replica.settled().map_or(0, |c| c.frontier.values().map(|h| h.count).sum());
        let mut settled = self.settled(b)?;
        let mut heads = Vec::new();
        while let Some((total, log, name)) = settled.pop() {
            // one of nothing is still what the others go on from
            // but for one that stands beside this, which may count less
            if total <= have && self.replica.settled().is_some() && !self.replica.settled_past_an_end() {
                break;
            }
            let Some(bytes) = self.away(|| get(b, &name))? else { continue };
            self.ahead |= self.keys.sealed_ahead(&name, &bytes).is_some_and(|signer| self.chain.signers.get(&log) == Some(&signer));
            let Some((plain, signer)) = self.keys.open_as(&name, &bytes) else { continue };
            if self.chain.signers.get(&log) == Some(&signer) {
                heads.push(plain);
            }
        }
        heads.sort_by_key(|head| self.standing(head));
        for plain in heads {
            // one that counted other batches of this log than those here: a
            // copy of this device wrote them. Not taken up, or what was written
            // here would go with it
            if self.apart(&plain)? {
                break;
            }
            // what of this log stood on the one left is made again on that
            if self.listed() && self.replica.stands_beside(&plain) {
                self.note_fork(0)?;
                break;
            }
            if !self.replica.would_take(&plain) {
                continue;
            }
            // its pages are fetched without the store, and then all are here
            let keys = self.keys.clone();
            let mut page = move |hash: &commonty_records::Hash| {
                let name = keys.page_name(hash);
                get(b, &name).ok()?.and_then(|bytes| keys.open_as(&name, &bytes)).map(|(plain, _)| plain)
            };
            if let Some((root, list_keys, pages)) = self.replica.list_under(&plain) {
                self.away(|| commonty_records::checkpoint::gather(&root, &list_keys, &*pages, Some(&mut page)));
            }
            let made = self.made_again_under(&plain);
            if self.replica.start_from_head(&plain, page) {
                self.note_twice(made);
                self.short = false;
                break;
            }
            // one that is not sound is no one's to wait for
            self.short |= self.replica.sound(&plain);
        }
        // once its log is closed, what counts of it is settled, and all read
        let leaving: BTreeMap<_, _> = self.leaving().into_iter().filter(|(log, _)| self.chain.access.cut(log).is_none()).collect();
        let held: BTreeSet<String> = self.replica.batches().map(|(l, n, bytes)| self.object(&l, n, bytes)).collect();
        // its own last, when what others did is in
        let mine = self.replica.log;
        let mut logs: Vec<LogId> = self.chain.signers.keys().copied().collect();
        logs.sort_by_key(|log| *log == mine);
        for log in logs {
            // a second batch under a number already read is read too
            let from = self.replica.settled().and_then(|c| c.frontier.get(&log).map(|h| h.count)).unwrap_or(0);
            let mut fetched = Vec::new();
            for name in {
                let dir = self.keys.log_dir(&log);
                self.away(|| names(b, &dir))
            }? {
                let Some(n) = number(&name) else { continue };
                if n >= from && !held.contains(&name) {
                    if let Some(bytes) = self.away(|| get(b, &name))? {
                        if !self.keys.signed(&log, n, &name, &bytes) {
                            continue;
                        }
                        let to = self.signed_to.entry(log).or_default();
                        *to = (*to).max(n + 1);
                        match log == mine {
                            true => fetched.push((n, bytes)),
                            // of one who left, only that and what `read_up_to`
                            // takes
                            false if leaving.contains_key(&log) && n >= self.stood_on(&log) => {}
                            false => drop(self.replica.receive(log, n, &bytes)),
                        }
                    }
                }
            }
            // its own under a number held here, or two under one: taken in,
            // they would stop it writing. It goes on as it is until the sync
            // has fetched what there is and switches to a new log
            let mut at = BTreeSet::new();
            let mut twice = fetched.iter().map(|x| x.0).filter(|n| !at.insert(*n) || self.replica.batches().any(|x| x.0 == log && x.1 == *n)).min();
            if log == mine && (self.accepts)(&self.keys.device.public()) == Standing::Now {
                let single = |n: &u64| fetched.iter().filter(|x| x.0 == *n).count() == 1;
                if let Some(from) = twice.filter(|_| at.iter().all(single)) {
                    let there: BTreeMap<u64, Vec<u8>> = fetched.iter().filter(|x| x.0 >= from).cloned().collect();
                    if self.joined_there(from, &there) {
                        let here: BTreeSet<(u64, &[u8])> = self.replica.batches().filter(|x| x.0 == log).map(|x| (x.1, x.2)).collect();
                        fetched.retain(|x| !here.contains(&(x.0, &x.1)));
                        twice = fetched.iter().map(|x| x.0).filter(|n| here.iter().any(|x| x.0 == *n)).min();
                    }
                }
                if let Some(n) = twice {
                    self.note_fork(n)?;
                }
                // what a copy wrote past where they parted goes to the new log:
                // here it could not be read, and would keep this one from writing
                let parted = self.fork().unwrap_or(u64::MAX);
                fetched.retain(|x| x.0 < parted);
            }
            // nor any past a number that is not there (see `holed`): what is
            // written here would run into it, and be refused
            if log == mine {
                fetched.sort_by_key(|x| x.0);
                let mut whole = self.replica.own_whole_to();
                fetched.retain(|x| {
                    whole += u64::from(x.0 == whole);
                    x.0 < whole
                });
            }
            // nor any that goes on from another than the one here: what is under it
            // is gone from the box, and was not what is here
            if log == mine && (self.accepts)(&self.keys.device.public()) == Standing::Now {
                if let Some(at) = fetched.iter().position(|(n, bytes)| !self.replica.goes_on(*n, bytes)) {
                    let from = fetched[at].0;
                    fetched.truncate(at);
                    self.parted(from)?;
                }
            }
            for (n, bytes) in fetched {
                self.replica.receive(log, n, &bytes);
            }
        }
        // the checkpoint being agreed, if this device has none yet to agree to
        let name = self.candidate_name();
        let applied: u64 = self.replica.applied().values().map(|h| h.count).sum();
        let seen = self.examined.as_ref().is_some_and(|(n, at)| *n == name && (*at == applied || *at == u64::MAX && !self.replica.contested()));
        if !seen && !self.replica.owes_ack() && self.admitted() && self.listed() {
            if let Some((manifest, _)) = self.away(|| get(b, &name))?.and_then(|bytes| self.keys.open_as(&name, &bytes)) {
                let agreed = self.replica.verify_manifest(&manifest);
                // of two agreed to apart, all go over to the lower: it takes the
                // other's place
                if !agreed && self.replica.stands_before(&manifest) {
                    if let Some(own) = self.replica.next_checkpoint() {
                        let sealed = self.keys.seal_as(&name, &own.manifest()).ok_or(Error::Keys)?;
                        self.away(|| b.delete(&name))?;
                        self.put_once(b, &name, &sealed)?;
                    }
                }
                self.examined = Some((name, if agreed { u64::MAX } else { applied }));
            }
        }
        Ok(())
    }

    /// All the boxes hold that a new log must be judged against, with nothing
    /// here changed by it: the app writes on meanwhile
    fn fetch(&mut self, able: &[&dyn PieceStore]) -> Result<There, Error> {
        let mut there = There::default();
        // but for its own: which of them a box has says where the log parted
        let mut held: BTreeSet<String> = self.replica.batches().filter(|x| x.0 != self.replica.log).map(|(l, n, bytes)| self.object(&l, n, bytes)).collect();
        for &b in able {
            // a checkpoint settled meanwhile takes its batches off the box: read
            // again with that, or what it covers would be missed
            let mut looks = 0;
            loop {
                let settled = self.settled(b)?;
                self.fetch_from(b, settled.clone(), &mut held, &mut there)?;
                if self.settled(b)? == settled {
                    break;
                }
                looks += 1;
                // nothing is moved on what may lack some of it: at a later sync
                if looks == MOST_LOOKS {
                    return Err(std::io::Error::other("the box changed each time it was read").into());
                }
            }
        }
        there.heads.sort_by_key(|head| self.standing(head));
        Ok(there)
    }

    /// Of two checkpoints side by side, all go on from the one that comes first
    /// by this: one the list does not contradict, then the one made under more of
    /// the list, whose makers knew what those of the other had not heard of
    fn standing(&self, head: &[u8]) -> (bool, std::cmp::Reverse<u64>) {
        let contradicts = self.replica.contradicts(head);
        (contradicts, std::cmp::Reverse(if contradicts { self.replica.made_under(head) } else { 0 }))
    }

    /// What one box holds, but for the batches named in `held`
    fn fetch_from(&mut self, b: &dyn PieceStore, mut settled: Vec<(u64, LogId, String)>, held: &mut BTreeSet<String>, there: &mut There) -> Result<(), Error> {
        // of those the list contradicts all, the others only as far as the last
        while let Some((_, log, name)) = settled.pop() {
            let Some(bytes) = self.away(|| get(b, &name))? else { continue };
            // what an earlier self of this folder counted may be under one that
            // cannot be read yet: the person says
            if self.keys.sealed_ahead(&name, &bytes).is_some_and(|signer| self.chain.signers.get(&log) == Some(&signer)) {
                self.keep_local("uncounted", &[1])?;
                there.ahead = true;
            }
            let Some((plain, signer)) = self.keys.open_as(&name, &bytes) else { continue };
            if self.chain.signers.get(&log) != Some(&signer) {
                continue;
            }
            let keys = self.keys.clone();
            let mut page = move |hash: &commonty_records::Hash| {
                let name = keys.page_name(hash);
                get(b, &name).ok()?.and_then(|bytes| keys.open_as(&name, &bytes)).map(|(plain, _)| plain)
            };
            // its pages are kept here: none is asked for twice
            if let Some((root, list_keys, pages)) = self.replica.list_under(&plain) {
                if !self.away(|| commonty_records::checkpoint::gather(&root, &list_keys, &*pages, Some(&mut page))) {
                    continue;
                }
            }
            if self.replica.contradicts(&plain) {
                there.heads.push(plain);
                continue;
            }
            there.heads.push(plain);
            break;
        }
        // once its log is closed, what counts of it is settled, and all read
        let leaving: BTreeMap<_, _> = self.leaving().into_iter().filter(|(log, _)| self.chain.access.cut(log).is_none()).collect();
        let logs: Vec<LogId> = self.chain.signers.keys().copied().collect();
        for log in logs {
            for name in {
                let dir = self.keys.log_dir(&log);
                self.away(|| names(b, &dir))
            }? {
                let Some(n) = number(&name) else { continue };
                if leaving.contains_key(&log) && n >= self.stood_on(&log) {
                    continue;
                }
                if !held.contains(&name) {
                    if let Some(bytes) = self.away(|| get(b, &name))?.filter(|bytes| self.keys.signed(&log, n, &name, bytes)) {
                        there.batches.push((log, n, bytes));
                        held.insert(name);
                    }
                }
            }
        }
        Ok(())
    }

    /// `check`: each batch the box says it has is read back, and put again
    /// where its bytes went bad: no other device can read past such a one
    fn push(&mut self, b: &dyn PieceStore, check: bool, share: &dyn Fn(&Hash) -> bool) -> Result<(), Error> {
        // what this disk may not hold leaves for nowhere: opened again, the
        // device could write something else under the same number
        self.replica.keep().map_err(Error::Refused)?;
        // its own only once it has joined: until then it may have to write them
        // again on top of what others did, which it can while none has left
        let mut logs: BTreeSet<LogId> = self.replica.batches().map(|x| x.0).collect();
        // and none under numbers a later self of this folder took
        if !self.chain.signers.contains_key(&self.replica.log) || self.holed() {
            logs.remove(&self.replica.log);
        }
        // what of its own this push takes to the box: noted as it is gathered,
        // for a write may add to the log while the box is waited for
        let mut own = None;
        for log in logs {
            let mut there: BTreeSet<String> = {
                let dir = self.keys.log_dir(&log);
                self.away(|| names(b, &dir))
            }?.into_iter().collect();
            if check {
                let held: Vec<(String, Vec<u8>)> = self.replica.batches().filter(|x| x.0 == log).map(|(l, n, bytes)| (self.object(&l, n, bytes), bytes.to_vec())).collect();
                for (name, bytes) in held {
                    if there.contains(&name) && self.away(|| get(b, &name))?.is_none_or(|t| t != bytes) {
                        self.away(|| b.delete(&name))?;
                        there.remove(&name);
                    }
                }
            }
            let missing: Vec<(String, Vec<u8>)> = self
                .replica
                .batches()
                .filter(|x| x.0 == log)
                .map(|(l, n, bytes)| (self.object(&l, n, bytes), bytes))
                .filter(|(name, _)| !there.contains(name))
                .map(|(name, bytes)| (name, bytes.to_vec()))
                .collect();
            if log == self.replica.log {
                let sent = self.sent();
                let joined = self.chain.signers.contains_key(&log);
                let last = self.replica.batches().filter(|x| joined && x.0 == log && x.1 >= sent).map(|x| x.1 + 1).max();
                own = last.map(|last| (log, last, self.replica.top()));
                // noted before anything goes: it may arrive and not be answered
                if let Some(most) = missing.iter().filter_map(|x| number(&x.0)).max() {
                    self.note_tried(most + 1)?;
                }
            }
            for (name, bytes) in missing {
                self.away(|| b.put(&name, &bytes))?;
            }
        }
        if let Some((log, last, top)) = own {
            let mut w = Writer::default();
            w.raw(&log);
            w.varint(last);
            self.keep_local("sent", &w.0)?;
            // the highest number that has left this device
            self.keep_local("top", &top.to_le_bytes())?;
        }
        self.publish(b, share)
    }

    /// The settled checkpoints on a box that can be believed, by how many
    /// batches each covers: put there by a writer still open, or by a device
    /// still listed (its earlier log, set aside since: the batches under its
    /// copy are gone, so that copy must go on counting)
    fn settled(&mut self, b: &dyn PieceStore) -> io::Result<Vec<(u64, LogId, String)>> {
        let writers: Vec<(String, LogId)> = self
            .chain
            .signers
            .iter()
            .filter(|(l, signer)| self.chain.access.cut(l).is_none() || (self.accepts)(signer) == Standing::Now)
            .map(|(l, _)| (self.keys.settled_name(0, l), *l))
            .collect();
        let mut out = Vec::new();
        for name in {
                let dir = format!("{}settled/", self.keys.dir());
                self.away(|| names(b, &dir))
            }? {
            let Some((total, who)) = name.rsplit('/').next().and_then(|n| n.split_once('-')) else { continue };
            let Ok(total) = total.parse() else { continue };
            if let Some((_, log)) = writers.iter().find(|(w, _)| w.ends_with(who)) {
                out.push((total, *log, name));
            }
        }
        out.sort_unstable();
        Ok(out)
    }

    /// The settled checkpoint, and the batches under it dropped. Its pages go
    /// each by itself, so only those that changed are sent
    fn publish(&mut self, b: &dyn PieceStore, share: &dyn Fn(&Hash) -> bool) -> Result<(), Error> {
        // as it stands now: a write meanwhile may settle a later one
        let (Some(cp), Some(head)) = (self.replica.settled().cloned(), self.replica.settled_head()) else { return Ok(()) };
        let held_elsewhere = self.held_elsewhere();
        let total: u64 = cp.frontier.values().map(|h| h.count).sum();
        let under: Vec<LogId> = cp.frontier.keys().copied().collect();
        let mut settled = self.settled(b)?;
        // a later one is its holders' to look after; a name alone is not one
        for (_, log, name) in settled.iter().rev().take_while(|x| x.0 > total) {
            if self.believed(b, log, name)? {
                return Ok(());
            }
        }
        settled.retain(|x| x.0 <= total);
        // another's copy under this number is that one's word only
        let mine = self.keys.settled_name(total, &self.replica.log);
        let put = settled.iter().any(|x| x.2 == mine);
        if !put && !self.admitted() {
            return Ok(());
        }
        // the pages first, and again if a box lost or dropped one
        let there: BTreeSet<String> = {
                let dir = self.keys.page_dir();
                self.away(|| names(b, &dir))
            }?.into_iter().collect();
        let pages = self.replica.page_names(&cp).ok_or(Error::Keys)?;
        // those not put here and now: what the box has under their names is
        // not known yet
        let mut unread = Vec::new();
        for hash in &pages {
            let name = self.keys.page_name(hash);
            if there.contains(&name) {
                unread.push(*hash);
                continue;
            }
            let page = self.replica.page(hash).ok_or(Error::Keys)?;
            let sealed = self.keys.seal_as(&name, &page).ok_or(Error::Keys)?;
            if let Err(e) = self.away(|| b.put(&name, &sealed)) {
                // another device may have put it just now
                if !self.away(|| b.exists(&name))? {
                    return Err(e.into());
                }
                unread.push(*hash);
            }
        }
        if !put {
            let sealed = self.keys.seal_as(&mine, &head).ok_or(Error::Keys)?;
            self.away(|| b.put(&mine, &sealed))?;
        }
        // a page can go bad there long after it was read back
        let due: Vec<Hash> = unread.iter().filter(|hash| share(hash)).copied().collect();
        if !self.pages_right(b, &due)? {
            return Ok(());
        }
        unread.retain(|hash| !due.contains(hash));
        // what it takes the place of goes, older checkpoints and batches alike,
        // only once another listed device has what is under it too, and the box
        // gives this device's copy back whole, and every page
        if !held_elsewhere {
            return Ok(());
        }
        let older: Vec<String> = settled.into_iter().filter(|x| x.0 < total).map(|x| x.2).collect();
        let mut gone = Vec::new();
        for log in under {
            gone.extend(self.under_settled(b, &log)?.0);
        }
        if older.is_empty() && gone.is_empty() || !self.kept_as(b, &mine, cp.id())? {
            return Ok(());
        }
        if !self.pages_right(b, &unread)? {
            return Ok(());
        }
        // older ones, and pages only they name: kept by the box for its 90 days
        for old in older {
            let head = self.away(|| get(b, &old))?.and_then(|bytes| self.keys.open_as(&old, &bytes));
            let old_pages = head.and_then(|(plain, _)| self.replica.list_under(&plain)).and_then(|(root, list_keys, store)| {
                let keys = self.keys.clone();
                let mut page = move |hash: &commonty_records::Hash| {
                    let name = keys.page_name(hash);
                    get(b, &name).ok()?.and_then(|bytes| keys.open_as(&name, &bytes)).map(|(plain, _)| plain)
                };
                self.away(|| commonty_records::checkpoint::page_names(&root, &list_keys, &*store, Some(&mut page)))
            });
            self.away(|| b.delete(&old))?;
            for page in old_pages.into_iter().flatten().filter(|p| !pages.contains(p)) {
                let name = self.keys.page_name(&page);
                if self.away(|| b.exists(&name))? {
                    self.away(|| b.delete(&name))?;
                }
            }
        }
        for name in gone {
            self.away(|| b.delete(&name))?;
        }
        Ok(())
    }

    /// What `b` has of `log` under the settled checkpoint, in order: that which
    /// it counts, and the rest. A folder put back from a copy may have sent
    /// something else under a number long covered, and nobody has read that:
    /// it is its device's to make again, and does not go with the others. Told
    /// apart by the last that counts, as each names the one before
    pub(crate) fn under_settled(&mut self, b: &dyn PieceStore, log: &LogId) -> Result<(Vec<String>, Vec<String>), Error> {
        let Some(end) = self.replica.settled().and_then(|c| c.frontier.get(log)).copied() else { return Ok(Default::default()) };
        let dir = self.keys.log_dir(log);
        let there: Vec<String> = self.away(|| names(b, &dir))?.into_iter().filter(|name| number(name).is_some_and(|n| n < end.count)).collect();
        let known: BTreeSet<String> = self.replica.let_go(log).map(|(n, hash)| format!("{}-{}", self.keys.batch_name(log, n), commonty_storage::stripe::hex(&hash[..8]))).collect();
        let (mut counted, unknown): (Vec<String>, Vec<String>) = there.into_iter().partition(|name| known.contains(name));
        let mut rest = Vec::new();
        if unknown.iter().any(|name| !self.strays.contains(name)) {
            let mut read: BTreeMap<Hash, (String, Hash)> = BTreeMap::new();
            for name in std::mem::take(&mut counted).into_iter().chain(unknown) {
                let n = number(&name).unwrap_or(0);
                let Some(bytes) = self.away(|| get(b, &name))? else { continue };
                if !self.keys.signed(log, n, &name, &bytes) {
                    // no batch: it goes with the others
                    counted.push(name);
                    continue;
                }
                match commonty_records::Seal::open(&self.keys, log, n, &bytes) {
                    Some(plain) => {
                        let prev = commonty_records::batch::Batch::decode(&plain).map_or([0; 32], |batch| batch.prev);
                        read.insert(commonty_records::hash(&plain), (name, prev));
                    }
                    // under keys that are yet to come
                    None => rest.push(name),
                }
            }
            let mut last = end.last;
            while let Some((name, prev)) = read.remove(&last) {
                counted.push(name);
                last = prev;
            }
            let (more, left): (Vec<String>, Vec<String>) = read.into_values().map(|x| x.0).partition(|name| known.contains(name));
            counted.extend(more);
            rest.extend(left);
            self.strays.extend(rest.iter().cloned());
        } else {
            rest = unknown;
        }
        counted.sort_unstable();
        rest.sort_unstable();
        Ok((counted, rest))
    }

    /// Reads these pages back from the box and puts right what is not what its
    /// name says: a member may have put anything there, or the disk lost it, and
    /// the true one cannot be written over it. False if the box still gives
    /// something else
    fn pages_right(&mut self, b: &dyn PieceStore, pages: &[Hash]) -> Result<bool, Error> {
        for hash in pages {
            if self.gives_page(b, hash)? {
                continue;
            }
            let name = self.keys.page_name(hash);
            let page = self.replica.page(hash).ok_or(Error::Keys)?;
            let sealed = self.keys.seal_as(&name, &page).ok_or(Error::Keys)?;
            self.away(|| if b.exists(&name)? { b.delete(&name) } else { Ok(()) })?;
            self.away(|| b.put(&name, &sealed))?;
            if !self.gives_page(b, hash)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether the box gives back the page `hash` names
    fn gives_page(&mut self, b: &dyn PieceStore, hash: &commonty_records::Hash) -> Result<bool, Error> {
        let name = self.keys.page_name(hash);
        let held = self.away(|| get(b, &name))?.and_then(|bytes| self.keys.open_as(&name, &bytes));
        Ok(held.is_some_and(|(plain, _)| commonty_records::hash(&plain) == *hash))
    }

    /// Whether what a box holds as the settled checkpoint of `log` is one this
    /// device would take: signed by that log's writer, with every agreement
    fn believed(&mut self, b: &dyn PieceStore, log: &LogId, name: &str) -> Result<bool, Error> {
        let Some((plain, signer)) = self.away(|| get(b, name))?.and_then(|bytes| self.keys.open_as(name, &bytes)) else { return Ok(false) };
        Ok(self.chain.signers.get(log) == Some(&signer) && self.replica.would_take(&plain) && self.replica.sound(&plain))
    }

    /// Whether the box gives back, as `name`, this device's own copy of the
    /// checkpoint `id`
    fn kept_as(&mut self, b: &dyn PieceStore, name: &str, id: commonty_records::Hash) -> Result<bool, Error> {
        let held = self.away(|| get(b, name))?.and_then(|bytes| self.keys.open_as(name, &bytes));
        Ok(held.is_some_and(|(plain, signer)| signer == self.keys.device.public() && commonty_records::replica::head_id(&plain) == Some(id)))
    }

    /// Joins what of this log has not left into as few batches as can be, so
    /// that it goes up as few: never under a number that was ever sent towards
    /// a box, or that a box holds. One that cannot say what it holds leaves
    /// them as they are
    fn gather(&mut self, able: &[&dyn PieceStore]) {
        let log = self.replica.log;
        let from = self.sent().max(self.tried());
        // nor before it has joined, when none is sent: joined to more than an
        // earlier self of this folder sent, they could not be told from those
        if self.one_by_one || !self.chain.signers.contains_key(&log) || self.replica.applied().get(&log).map_or(0, |h| h.count) <= from.saturating_add(1) {
            return;
        }
        let dir = self.keys.log_dir(&log);
        let mut held = 0;
        for b in able {
            let Ok(there) = self.away(|| names(*b, &dir)) else { return };
            held = there.iter().filter_map(|n| number(n)).max().map_or(held, |n| held.max(n + 1));
        }
        let from = held.max(self.sent()).max(self.tried());
        self.replica.gather(from);
    }

    /// Puts a checkpoint of everything applied on the boxes, to be agreed;
    /// false if one is there already or this device may not offer one
    fn offer(&mut self, able: &[&dyn PieceStore]) -> Result<bool, Error> {
        let name = self.candidate_name();
        let nothing = self.replica.applied().values().all(|h| h.count == 0);
        if nothing || !self.listed() || !self.admitted() || self.replica.owes_ack() {
            return Ok(false);
        }
        for b in able {
            if self.away(|| b.exists(&name))? {
                return Ok(false);
            }
        }
        // one that has taken none of those a box holds would begin a history
        // of its own, without what is under them
        if self.replica.settled().is_none() {
            let dir = format!("{}settled/", self.keys.dir());
            for b in able {
                for name in self.away(|| names(*b, &dir))? {
                    let Some(bytes) = self.away(|| get(*b, &name))? else { continue };
                    let unknown = crate::envelope::read(&name, &bytes).is_some_and(|e| !self.keys.has(e.generation));
                    // a stray file is none
                    if unknown || self.keys.open_as(&name, &bytes).is_some_and(|(plain, _)| self.replica.is_checkpoint(&plain)) {
                        return Ok(false);
                    }
                }
            }
        }
        let checkpoint = self.replica.next_checkpoint().ok_or(Error::Refused(Refused::TooBig))?;
        let manifest = checkpoint.manifest();
        let sealed = self.keys.seal_as(&name, &manifest).ok_or(Error::Keys)?;
        let own = self.replica.applied().get(&self.replica.log).map_or(0, |h| h.count);
        self.note_tried(own)?;
        for b in able {
            // another device offered one meanwhile: that is the one to agree
            if !self.put_once(*b, &name, &sealed)? {
                return Ok(false);
            }
        }
        self.replica.offered(checkpoint);
        // made here, so already agreed to
        self.examined = Some((name, u64::MAX));
        Ok(true)
    }

    /// Folds what is here into a checkpoint and offers it to the other
    /// writers, unless one is already being agreed. A sync does this by
    /// itself once enough batches have piled up
    pub fn checkpoint(&mut self, boxes: &[&dyn PieceStore]) -> Result<(), Error> {
        self.sync(boxes)?;
        let able: Vec<&dyn PieceStore> = self.away(|| boxes.iter().copied().filter(|b| b.takes_records().unwrap_or(false)).collect());
        if self.offer(&able)? {
            self.sync(boxes)?;
        }
        Ok(())
    }

    /// Both ways with every box that holds records. The first of them orders
    /// changes of who may write.
    ///
    /// `boxes` are all of the store's boxes, in the order every device of it
    /// has them, those that do not answer too: who may write is added to on
    /// the first alone ([`Error::FirstBoxAway`])
    pub fn sync(&mut self, boxes: &[&dyn PieceStore]) -> Result<(), Error> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        self.sync_at(boxes, now)
    }
}
