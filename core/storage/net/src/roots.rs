//! Which root an account signs with, as a box knows it. One rule: a root the
//! users log moved on from is never taken again; while a box does not know,
//! it refuses, and asks the log.
//!
//! Everything here is decided from what is passed in: the lists on the disk,
//! a table read from the log or none, and what is asked. `RootGate`
//! (removed.rs) reads the files and the log, and writes what it is told to.
use crate::wire::Key;
use std::collections::{BTreeMap, BTreeSet};

/// A removed account's root in the log's table: no key at all
const NO_KEY: Key = [0; 32];

/// What is known of one name: the roots the log held, and those it moved on from
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    held: BTreeSet<Key>,
    gone: BTreeSet<Key>,
}

/// What the last table read says of one name
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// no table was read since the start
    Unread,
    /// the log names no such account
    Absent,
    Root(Key),
}

impl Known {
    // A table was read, and has this for the name. When it does not go on
    // from what is known (its root is one the log moved on from, or the name
    // is gone from it), no key stands beside what was held: without a table
    // the name is then nobody's, until one goes on again
    fn heard(&mut self, name: &Key, now: Option<&Key>) {
        match now {
            Some(r) if !self.gone.contains(r) => {
                // the first root is the name: replaced once there is another
                if r != name {
                    self.gone.insert(*name);
                }
                self.held.remove(r);
                self.gone.append(&mut self.held);
                self.held.insert(*r);
            }
            None if self.held.is_empty() => {}
            _ => {
                self.held.insert(NO_KEY);
            }
        }
    }

    // `owed`: there may be more on the disk than is known here
    fn refuses(&self, owed: bool, word: Word, name: &Key, root: &Key) -> bool {
        if self.gone.contains(root) {
            return true;
        }
        match word {
            Word::Root(r) => r != *root,
            // an account the log does not name has its first root only
            Word::Absent => root != name,
            // the first root only; replaced, it is among those gone
            Word::Unread => owed || root != name,
        }
    }

    // whether the name is a member's; none: not known
    fn member(&self, owed: bool, word: Word) -> Option<bool> {
        let stands = |r: &Key| *r != NO_KEY && !self.gone.contains(r);
        match word {
            Word::Root(r) => Some(stands(&r)),
            Word::Absent => Some(false),
            Word::Unread if owed || self.held.len() != 1 => None,
            Word::Unread => self.held.first().map(stands),
        }
    }
}

/// A list as the disk gave it
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Disk {
    Nothing,
    /// there, and not to be read now: it is left as it is
    Unreadable,
    /// read, and not whole: whoever writes sets it aside first
    Damaged,
    Bytes(Vec<u8>),
}

/// The lists beside each other: this release's (each root with one byte
/// before it, 1 held or 0 gone, and the name), and those of releases up to
/// 0.46 (`gone` and `held`, name and root, no hash)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    pub ours: Disk,
    pub gone: Disk,
    pub held: Disk,
}

impl Files {
    /// A box that never kept any
    pub const NONE: Files = Files { ours: Disk::Nothing, gone: Disk::Nothing, held: Disk::Nothing };
}

/// What to write, in this order
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lists {
    pub ours: Vec<u8>,
    pub gone: Vec<u8>,
    pub held: Vec<u8>,
}

/// This release's list read; none if any part of it does not read
pub fn rows(bytes: &[u8]) -> Option<Vec<(bool, Key, Key)>> {
    let row = |r: &[u8]| Some((matches!(r[0], 0 | 1).then_some(r[0] == 1)?, r[1..33].try_into().ok()?, r[33..].try_into().ok()?));
    if bytes.len() % 65 != 0 {
        return None;
    }
    bytes.chunks_exact(65).map(row).collect()
}

/// All a box knows of the accounts' roots
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Book {
    names: BTreeMap<Key, Known>,
    /// the last table read since the start
    table: Option<BTreeMap<Key, Key>>,
    /// the disk may hold more than was taken in: until a table is read, no
    /// root is taken
    owed: bool,
    /// what is known here is not all on the disk
    unkept: bool,
    /// at the first start after a release up to 0.46: the root that release
    /// last held for each owner it served. Until a table is read the box goes
    /// on for these and nobody else, as that release did
    before: BTreeMap<Key, Key>,
}

impl Book {
    /// At a start. The older lists carry no proof of being whole: unless they
    /// say just what ours say, another release wrote them, or they were cut,
    /// and a read of the log is owed
    pub fn start(files: &Files) -> Book {
        let mut b = Book::default();
        b.owed = b.take(files);
        if b.owed {
            b.before = b.served_before(files);
        }
        b
    }

    // The older lists alone, or changed since ours were written, and both
    // whole as far as can be told: whom that release served, at which root.
    // None of it when ours are damaged: then nothing tells what is missing
    fn served_before(&self, files: &Files) -> BTreeMap<Key, Key> {
        let pairs = |list: &Disk| match list {
            Disk::Bytes(b) if b.len() % 64 == 0 => Some(b.chunks_exact(64).filter_map(|p| Some((p[..32].try_into().ok()?, p[32..].try_into().ok()?))).collect::<Vec<(Key, Key)>>()),
            _ => None,
        };
        let ours = match &files.ours {
            Disk::Bytes(b) => rows(b).is_some(),
            other => *other == Disk::Nothing,
        };
        let (true, Some(_), Some(held)) = (ours, pairs(&files.gone), pairs(&files.held)) else { return BTreeMap::new() };
        let mut before = BTreeMap::new();
        let mut twice = BTreeSet::new();
        for (name, root) in held {
            if before.insert(name, root).is_some() {
                twice.insert(name);
            }
        }
        before.retain(|name, root| *root != NO_KEY && !twice.contains(name) && !self.gone(name, root));
        before
    }

    /// Whether this start goes by an older release's lists
    pub fn after_update(&self) -> bool {
        self.table.is_none() && !self.before.is_empty()
    }

    // the lists taken in; whether there may be more than they gave
    fn take(&mut self, files: &Files) -> bool {
        if *files == Files::NONE {
            return false;
        }
        let ours = if let Disk::Bytes(b) = &files.ours { rows(b) } else { None };
        let mut more = ours.is_none();
        for (held, name, root) in ours.into_iter().flatten() {
            self.add(held, name, root);
        }
        let said = self.lists();
        for (held, list, said) in [(false, &files.gone, said.gone), (true, &files.held, said.held)] {
            more |= *list != Disk::Bytes(said);
            let Disk::Bytes(b) = list else { continue };
            for p in b.chunks_exact(64) {
                let (Ok(name), Ok(root)) = (p[..32].try_into(), p[32..].try_into()) else { continue };
                self.add(held, name, root);
            }
        }
        more
    }

    fn add(&mut self, held: bool, name: Key, root: Key) {
        let k = self.names.entry(name).or_default();
        if held { k.held.insert(root) } else { k.gone.insert(root) };
    }

    pub fn owed(&self) -> bool {
        self.owed
    }

    /// A table read from the log. What is on the disk and not taken in yet
    /// (`files`, asked for only when it is owed) comes first, so that the
    /// table judges it too. What to write, if anything: then `kept`
    pub fn heard(&mut self, table: BTreeMap<Key, Key>, files: impl FnOnce() -> Files) -> Option<Lists> {
        let before = self.names.clone();
        let mut writable = true;
        if self.owed {
            let files = files();
            self.take(&files);
            writable = ![&files.ours, &files.gone, &files.held].contains(&&Disk::Unreadable);
        }
        for name in table.keys() {
            self.names.entry(*name).or_default();
        }
        for (name, known) in &mut self.names {
            known.heard(name, table.get(name));
        }
        self.names.retain(|_, k| !k.held.is_empty() || !k.gone.is_empty());
        self.table = Some(table);
        self.unkept |= self.names != before;
        (writable && (self.owed || self.unkept)).then(|| self.lists())
    }

    /// What `heard` gave to write is on the disk
    pub fn kept(&mut self) {
        (self.owed, self.unkept) = (false, false);
    }

    fn lists(&self) -> Lists {
        let all = |held: bool| self.names.iter().flat_map(move |(n, k)| (if held { &k.held } else { &k.gone }).iter().map(move |r| [&n[..], r].concat()));
        let marked = |held: bool| all(held).flat_map(move |r| [&[u8::from(held)][..], &r].concat());
        Lists { ours: marked(false).chain(marked(true)).collect(), gone: all(false).flatten().collect(), held: all(true).flatten().collect() }
    }

    fn word(&self, name: &Key) -> Word {
        match &self.table {
            None => Word::Unread,
            Some(t) => t.get(name).map_or(Word::Absent, |r| Word::Root(*r)),
        }
    }

    pub fn read_since_start(&self) -> bool {
        self.table.is_some()
    }

    /// Whether the log is known to have moved on from `root`
    pub fn gone(&self, name: &Key, root: &Key) -> bool {
        self.names.get(name).is_some_and(|k| k.gone.contains(root))
    }

    /// Whether a request signed by `root` for `name` is refused. `chain`: the
    /// root in the owner's account as this box keeps it, asked for only at the
    /// first start after an update
    pub fn refuses(&self, name: &Key, root: &Key, chain: impl FnOnce() -> Option<Key>) -> bool {
        if self.after_update() {
            return self.before.get(name) != Some(root) || chain() != Some(*root);
        }
        let none = Known::default();
        self.names.get(name).unwrap_or(&none).refuses(self.owed, self.word(name), name, root)
    }

    /// Whether `name` is a current member; none: not known
    pub fn member(&self, name: &Key) -> Option<bool> {
        if self.after_update() {
            return self.before.contains_key(name).then_some(true);
        }
        let none = Known::default();
        self.names.get(name).unwrap_or(&none).member(self.owed, self.word(name))
    }

    pub fn members(&self) -> Vec<Key> {
        self.names.keys().filter(|n| self.member(n) == Some(true)).copied().collect()
    }

    pub fn root(&self, name: &Key) -> Word {
        self.word(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [Key; 2] = [[1; 32], [2; 32]];
    // an account's first root is its name
    fn root(name: usize, n: usize) -> Key {
        if n == 0 { NAMES[name] } else { [(10 * (name + 1) + n) as u8; 32] }
    }

    // the files as they lie: this release's two copies, then the older lists
    #[derive(Clone, Default)]
    struct Folder {
        ours: [Option<Vec<u8>>; 2],
        // the root in each account as the box keeps it: which of its roots
        chain: [usize; 2],
        gone: Option<Vec<u8>>,
        held: Option<Vec<u8>>,
        unreadable: bool,
    }

    const BAD: &[u8] = b"damaged";

    impl Folder {
        // as kept::read_twice answers: a whole copy, the newer first, and the
        // other one put right from it
        fn files(&mut self) -> Files {
            let whole = self.ours.iter().flatten().find(|b| *b != BAD).cloned();
            if let Some(b) = whole.as_ref().filter(|_| !self.unreadable) {
                self.ours = [Some(b.clone()), Some(b.clone())];
            }
            let list = |l: &Option<Vec<u8>>| l.clone().map_or(Disk::Nothing, Disk::Bytes);
            let ours = match whole {
                _ if self.unreadable => Disk::Unreadable,
                Some(b) => Disk::Bytes(b),
                None if self.ours.iter().any(Option::is_some) => Disk::Damaged,
                None => Disk::Nothing,
            };
            Files { ours, gone: list(&self.gone), held: list(&self.held) }
        }
        // the first `steps` of the writes of `lists`
        fn write(&mut self, l: &Lists, steps: usize) {
            for step in 0..steps {
                match step {
                    0 | 1 => self.ours[step] = Some(l.ours.clone()),
                    2 => self.gone = Some(l.gone.clone()),
                    _ => self.held = Some(l.held.clone()),
                }
            }
        }
        // a release up to 0.46 starts here and reads the log
        fn older_release(&mut self, table: &BTreeMap<Key, Key>) {
            let pairs = |l: &Option<Vec<u8>>| l.iter().flat_map(|b| b.chunks_exact(64)).map(<[u8]>::to_vec).collect::<BTreeSet<_>>();
            let now: BTreeSet<Vec<u8>> = table.iter().map(|(n, r)| [*n, *r].concat()).collect();
            let gone: BTreeSet<Vec<u8>> = pairs(&self.gone).into_iter().chain(pairs(&self.held).into_iter().filter(|p| !now.contains(p))).collect();
            self.gone = Some(gone.into_iter().flatten().collect());
            self.held = Some(now.into_iter().flatten().collect());
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Do {
        /// the log moves on to the name's next root
        Move(usize),
        /// the account at that root reaches the box: taken only at the root
        /// the box knows the log to hold
        HandOver,
        /// the box reads the log; it stops after so many of the four writes,
        /// or not at all
        Read(Option<usize>),
        /// what it reads is a log from before the last move, or one without
        /// the first name
        ReadOld,
        ReadWithout,
        Restart,
        OneCopyBad(usize),
        BothBad,
        /// our list cannot be read at the start, and can again later
        Unreadable,
        Readable,
        OldListsCut,
        OursGone,
        OlderRelease,
    }

    struct World {
        at: [usize; 2],
        folder: Folder,
        book: Book,
        // roots this box was shown, or knows by the name, and then a read of
        // the log, finished, showed as replaced
        replaced: BTreeSet<(usize, usize)>,
        shown: BTreeSet<(usize, usize)>,
        // the log went backwards once: roots it then took back stay refused
        backwards: bool,
        fooled: bool,
        // names the last log read did not list
        dropped: bool,
        // the lists on the disk are whole and what the last read said
        settled: bool,
    }

    impl World {
        fn table(&self) -> BTreeMap<Key, Key> {
            (0..2).map(|n| (NAMES[n], root(n, self.at[n]))).collect()
        }
        fn learnt(&mut self) {
            self.shown.extend((0..2).map(|n| (n, self.at[n])));
            let shown = &self.shown;
            self.replaced.extend((0..2).flat_map(|n| (0..self.at[n]).map(move |r| (n, r))).filter(|x| x.1 == 0 || shown.contains(x)));
        }
        fn step(&mut self, what: Do) {
            match what {
                Do::Read(_) | Do::ReadOld | Do::OlderRelease => self.dropped = false,
                Do::ReadWithout => self.dropped = true,
                _ => {}
            }
            self.settled = match what {
                Do::Read(None) => !self.folder.unreadable,
                Do::Restart | Do::Move(_) | Do::HandOver | Do::Readable => self.settled,
                Do::OneCopyBad(_) => self.settled && self.folder.ours.iter().flatten().all(|b| b != BAD),
                _ => false,
            };
            match what {
                Do::Move(n) => self.at[n] = (self.at[n] + 1).min(2),
                Do::Read(stops) => {
                    let table = self.table();
                    let lists = self.book.heard(table, || self.folder.files());
                    if let Some(l) = &lists {
                        self.folder.write(l, stops.unwrap_or(4));
                    }
                    match stops {
                        Some(_) => self.book = Book::start(&self.folder.files()),
                        None => {
                            if lists.is_some() {
                                self.book.kept();
                            }
                            self.learnt();
                            for n in 0..2 {
                                assert!(self.backwards || !self.book.refuses(&NAMES[n], &root(n, self.at[n]), || None), "the root in force is taken");
                                assert!(self.backwards || self.book.member(&NAMES[n]) == Some(true));
                            }
                        }
                    }
                }
                Do::Readable => self.folder.unreadable = false,
                Do::HandOver => {
                    for n in 0..2 {
                        if self.book.root(&NAMES[n]) == Word::Root(root(n, self.at[n])) {
                            self.folder.chain[n] = self.at[n];
                        }
                    }
                }
                Do::ReadOld | Do::ReadWithout => {
                    self.backwards = true;
                    let mut table: BTreeMap<Key, Key> = (0..2).map(|n| (NAMES[n], root(n, self.at[n].saturating_sub(1)))).collect();
                    if what == Do::ReadWithout {
                        table = self.table();
                        table.remove(&NAMES[0]);
                    }
                    let owed = self.book.owed();
                    if let Some(l) = self.book.heard(table, || self.folder.files()) {
                        self.folder.write(&l, 4);
                        self.book.kept();
                    }
                    // the one thing no box can know: its lists lost, and then
                    // an old log for an answer
                    self.fooled |= owed;
                }
                _ => {
                    match what {
                        Do::OneCopyBad(i) if self.folder.ours[i].is_some() => self.folder.ours[i] = Some(BAD.into()),
                        Do::BothBad => self.folder.ours.iter_mut().flatten().for_each(|b| *b = BAD.into()),
                        Do::Unreadable if self.folder.ours[0].is_some() => self.folder.unreadable = true,
                        // cut anywhere, to a whole row or to nothing: no hash tells
                        Do::OldListsCut => [&mut self.folder.gone, &mut self.folder.held].into_iter().flatten().for_each(|b| b.truncate(b.len() / 128 * 64)),
                        Do::OursGone => self.folder.ours = [None, None],
                        Do::OlderRelease => {
                            self.folder.older_release(&self.table());
                            self.folder.chain = self.at;
                            self.learnt();
                        }
                        _ => {}
                    }
                    self.book = Book::start(&self.folder.files());
                }
            }
        }
    }

    // Every order of what can happen to a small world: whatever was damaged,
    // cut, away or stopped half way, a root the box saw replaced is not taken
    #[test]
    fn a_replaced_root_is_never_taken_again_in_any_order() {
        let all = [
            Do::Move(0),
            Do::Move(1),
            Do::HandOver,
            Do::Read(None),
            Do::Read(Some(0)),
            Do::Read(Some(1)),
            Do::Read(Some(2)),
            Do::Read(Some(3)),
            Do::ReadOld,
            Do::ReadWithout,
            Do::Restart,
            Do::OneCopyBad(0),
            Do::OneCopyBad(1),
            Do::BothBad,
            Do::Unreadable,
            Do::Readable,
            Do::OldListsCut,
            Do::OursGone,
            Do::OlderRelease,
        ];
        // a second either way: 4 deep where the build is optimised
        let (depth, mut cases, mut taken) = (if cfg!(debug_assertions) { 3u32 } else { 4 }, 0u32, 0u32);
        for first in [&[Do::Read(None)][..], &[Do::Read(None), Do::Move(0), Do::Read(None)], &[Do::OlderRelease, Do::Move(0), Do::OlderRelease]] {
            for n in 0..all.len().pow(depth) {
                let order: Vec<Do> = (0..depth).map(|i| all[n / all.len().pow(i) % all.len()]).collect();
                let mut w = World { at: [0, 0], folder: Folder::default(), book: Book::default(), replaced: BTreeSet::new(), shown: BTreeSet::new(), backwards: false, fooled: false, dropped: false, settled: false };
                for (i, what) in first.iter().chain(&order).enumerate() {
                    w.step(*what);
                    if w.fooled {
                        break;
                    }
                    // who is a member, after a start with the log away
                    if !w.book.read_since_start() && !w.backwards {
                        for n in NAMES {
                            assert!(!w.settled || w.book.member(&n) == Some(true), "a member after {:?}", first.iter().chain(&order).take(i + 1).collect::<Vec<_>>());
                        }
                    }
                    if !w.book.read_since_start() && w.dropped {
                        assert!(w.book.member(&NAMES[0]) != Some(true), "no member after {:?}", first.iter().chain(&order).take(i + 1).collect::<Vec<_>>());
                    }
                    for name in 0..2 {
                        for r in 0..3 {
                            let refused = w.book.refuses(&NAMES[name], &root(name, r), || Some(root(name, w.folder.chain[name])));
                            assert!(refused || !w.replaced.contains(&(name, r)), "root {r} of {name} after {:?}", first.iter().chain(&order).take(i + 1).collect::<Vec<_>>());
                            // nobody's root stands in for another's
                            assert!(refused || r <= w.at[name]);
                            taken += u32::from(!refused);
                        }
                    }
                    cases += 1;
                }
            }
        }
        assert!(cases > 50_000 && taken > cases / 2, "{cases} cases, {taken} taken: refusing everything is no answer");
    }

    // The case the review of 2026-12-23 found: a list that could not be read
    // comes back after a table was, with a root the log moved on from in it
    #[test]
    fn a_list_read_late_is_judged_by_the_table() {
        let mut w = World { at: [0, 0], folder: Folder::default(), book: Book::default(), replaced: BTreeSet::new(), shown: BTreeSet::new(), backwards: false, fooled: false, dropped: false, settled: false };
        for what in [Do::Read(None), Do::Unreadable, Do::Move(0), Do::Read(None), Do::Readable, Do::Read(None), Do::Restart] {
            w.step(what);
        }
        assert!(w.book.refuses(&NAMES[0], &root(0, 0), || None) && !w.book.owed());
        assert!(!w.book.refuses(&NAMES[1], &root(1, 0), || None));
        // a name the log stopped listing for a while keeps what it held
        for what in [Do::ReadWithout, Do::Move(0), Do::Read(None), Do::ReadOld] {
            w.step(what);
            assert!(w.book.refuses(&NAMES[0], &root(0, 0), || None) && (what == Do::ReadWithout || w.book.refuses(&NAMES[0], &root(0, 1), || None)));
        }
    }

    // A box updates by itself with the users service away for a day: whom it
    // served it serves, at the root its own copy of the account has; nobody
    // new, no other root; and one read of the log ends it for good
    #[test]
    fn an_update_with_the_log_away_goes_on_for_whom_it_served() {
        let start = || World { at: [0, 0], folder: Folder::default(), book: Book::default(), replaced: BTreeSet::new(), shown: BTreeSet::new(), backwards: false, fooled: false, dropped: false, settled: false };
        let mut w = start();
        for what in [Do::OlderRelease, Do::Move(0), Do::OlderRelease, Do::Restart, Do::Move(1), Do::HandOver] {
            w.step(what);
        }
        let chain = |n: usize, r: usize| move || Some(root(n, r));
        assert!(w.book.after_update() && NAMES.iter().all(|n| w.book.member(n) == Some(true)));
        assert!(!w.book.refuses(&NAMES[0], &root(0, 1), chain(0, 1)) && w.book.refuses(&NAMES[0], &root(0, 0), chain(0, 0)));
        // moved on meanwhile: not known, so the root it had stands, and the new one waits
        assert!(!w.book.refuses(&NAMES[1], &root(1, 0), chain(1, 0)) && w.book.refuses(&NAMES[1], &root(1, 1), chain(1, 1)));
        // the list and the box's own copy of the account must agree
        assert!(w.book.refuses(&NAMES[0], &root(0, 1), chain(0, 0)) && w.book.refuses(&NAMES[0], &root(0, 1), || None));
        assert!(w.book.member(&[7; 32]) != Some(true) && w.book.refuses(&[7; 32], &[7; 32], || Some([7; 32])));
        w.step(Do::Read(None));
        w.step(Do::Restart);
        assert!(!w.book.after_update() && w.book.refuses(&NAMES[1], &root(1, 0), chain(1, 0)));

        // a list that is damaged, or empty, serves nobody
        let mut w = start();
        w.step(Do::OlderRelease);
        let (gone, held) = (w.folder.gone.clone().unwrap(), w.folder.held.clone().unwrap());
        for (gone, held) in [(Some(gone.clone()), Some(held[..100].to_vec())), (Some(vec![1]), Some(held.clone())), (Some(gone.clone()), Some(vec![])), (Some(gone.clone()), None), (None, Some(held.clone()))] {
            let files = Folder { gone, held, ..Folder::default() }.files();
            let b = Book::start(&files);
            assert!(b.owed() && b.members().is_empty() && b.refuses(&NAMES[0], &NAMES[0], || Some(NAMES[0])));
        }
        // that release stopped between its two lists: a root in both is replaced
        let files = Folder { gone: Some([NAMES[0], NAMES[0]].concat()), held: Some(held.clone()), ..Folder::default() }.files();
        assert_eq!(Book::start(&files).members(), vec![NAMES[1]]);
        assert!(Book::start(&files).refuses(&NAMES[0], &NAMES[0], || Some(NAMES[0])));
        // nor do whole older lists stand in for ours when ours are damaged
        w.step(Do::Read(None));
        w.step(Do::BothBad);
        assert!(!w.book.after_update() && w.book.members().is_empty() && w.book.refuses(&NAMES[0], &NAMES[0], || Some(NAMES[0])));
    }
}
