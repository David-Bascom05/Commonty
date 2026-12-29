// A quit in the middle of a commit, on the real storage client: what was sent
// is asked about after it, what was not is forgotten (files-drive.md, What a
// quit leaves)
use commonty_drive::client::{file, Own};
use commonty_drive::commit::{kept, land, run_own, Kept};
use commonty_drive::names::System;
use commonty_drive::quit::{after, Entry, Left, Log};
use commonty_drive::stage::{Event, Op, Stage, Target, SETTLE_DELETE};
use commonty_drive::store::{DriveStore, Held, Listing, Made, Moved, Root, Spot, StageId, Step, StoreError};
use commonty_accounts_core::access::Rung;
use commonty_drive::tree::{build, File, Sources, Space, Tree};
use commonty_drive::VersionId;
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;
use tempfile::TempDir;

const T0: u64 = 10_000;

#[derive(Default)]
struct Lines {
    all: RefCell<Vec<Entry>>,
    full: bool,
}
impl Log for Lines {
    fn add(&self, line: &Entry) -> Result<(), String> {
        if self.full {
            return Err("no room".into());
        }
        // as they come back from the disk
        let back = Entry::decode(&line.encode()?);
        assert_eq!(&back, line);
        self.all.borrow_mut().push(back);
        Ok(())
    }
}

// the store until the program stops at call `left`: made or not by then
struct Stops<'a> {
    own: Own<'a>,
    left: u32,
    made: bool,
}
impl Stops<'_> {
    fn call<T>(&mut self, f: impl FnOnce(&mut Own) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let gone = || StoreError::Later("stopped".into());
        match self.left {
            0 => Err(gone()),
            1 => {
                self.left = 0;
                if self.made {
                    f(&mut self.own)?;
                }
                Err(gone())
            }
            _ => {
                self.left -= 1;
                f(&mut self.own)
            }
        }
    }
}
impl DriveStore for Stops<'_> {
    fn list(&self, root: &Root) -> Result<Listing, StoreError> {
        self.own.list(root)
    }
    fn put_on(&mut self, at: &Spot, stage: StageId, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.call(|s| s.put_on(at, stage, base))
    }
    fn rename(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.call(|s| s.rename(from, to, over, base))
    }
    fn rename_folder(&mut self, from: &Spot, to: &Spot, holds: &[Held]) -> Result<Vec<Moved>, StoreError> {
        self.call(|s| s.rename_folder(from, to, holds))
    }
    fn copy(&mut self, from: &Spot, to: &Spot, over: Option<VersionId>, base: Option<VersionId>) -> Result<VersionId, StoreError> {
        self.call(|s| s.copy(from, to, over, base))
    }
    fn delete(&mut self, at: &Spot, base: Option<VersionId>) -> Result<(), StoreError> {
        self.call(|s| s.delete(at, base))
    }
    fn delete_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        self.call(|s| s.delete_folder(at))
    }
    fn make_folder(&mut self, at: &Spot) -> Result<(), StoreError> {
        self.call(|s| s.make_folder(at))
    }
    fn restore(&mut self, at: &Spot, version: VersionId) -> Result<VersionId, StoreError> {
        self.call(|s| s.restore(at, version))
    }
    fn next_version(&self) -> Option<VersionId> {
        self.own.next_version()
    }
    fn made_since(&self, from: VersionId, to: Option<VersionId>) -> Vec<Step> {
        self.own.made_since(from, to)
    }
}

struct World {
    _dir: TempDir,
    c: Client,
    stage: Stage,
    bytes: BTreeMap<StageId, Vec<u8>>,
}

fn own(p: &str) -> Target {
    Target::Store(Spot::own(p))
}

impl World {
    fn new(files: &[(&str, &str)]) -> World {
        let dir = TempDir::new().unwrap();
        let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
        c.clock = Some(1_000_000);
        for i in 0..3u64 {
            c.attach(100 + i, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), Arc::new(MemStore::new(1 << 40)));
        }
        for (name, b) in files {
            c.put(name, b.as_bytes()).unwrap();
        }
        World { _dir: dir, c, stage: Stage::new(), bytes: BTreeMap::new() }
    }
    fn tree(&self) -> Tree {
        let files = self.c.list().into_iter().map(file).collect();
        let folders = self.c.folders().into_iter().map(String::into_bytes).collect();
        build(&Sources { files, folders, ..Default::default() }, System::Linux)
    }
    fn does(&mut self, ev: Event) {
        let t = self.tree();
        self.stage.record(&t, ev, "files", T0).unwrap();
    }
    fn renames(&mut self, a: &str, b: &str) {
        self.does(Event::Renamed { from: own(a), to: own(b) });
    }
    fn saves(&mut self, at: &str, b: &str) {
        let id = StageId(self.bytes.len() as u64 + 1);
        self.bytes.insert(id, b.as_bytes().to_vec());
        self.does(Event::Wrote { at: own(at), stage: id });
    }
    fn with<T>(&mut self, f: impl FnOnce(Own) -> T) -> T {
        let bytes = &self.bytes;
        let read = |id: StageId| -> std::io::Result<Box<dyn Read>> { Ok(Box::new(std::io::Cursor::new(bytes[&id].clone()))) };
        f(Own { client: &mut self.c, staged: &read })
    }
    // the calls up to `left` made, then nothing: what is on the disk
    fn quits(&mut self, left: u32, made: bool) -> (Vec<Entry>, Vec<Kept>) {
        let t = self.tree();
        let keep = kept(&self.stage);
        let mut batch = self.stage.take(&t, T0 + SETTLE_DELETE);
        let log = Lines::default();
        self.with(|own| run_own(&mut batch, &mut Stops { own, left, made }, &log));
        self.stage = Stage::new();
        let mut lines = log.all.into_inner();
        // the program was gone when the calls after that one were given
        lines.truncate(left as usize);
        (lines, keep)
    }
    // the next start, as the platform layer does it
    fn starts(&mut self, log: &[Entry], keep: Vec<Kept>) -> Left {
        let t = self.tree();
        let left = self.with(|mut own| {
            let left = after(log, keep, &own, &t);
            assert!(left.put_back(&mut own, &|_| true));
            for k in &left.saves {
                assert!(land(k, &mut own).unwrap());
            }
            left
        });
        let t = self.tree();
        for a in &left.again {
            self.stage.record_again(&t, a, T0).unwrap();
        }
        let mut batch = self.stage.take(&t, T0 + SETTLE_DELETE);
        self.with(|mut own| batch.run(&mut own));
        self.stage.finish(batch, T0 + SETTLE_DELETE);
        let t = self.tree();
        self.stage.listed(&t, T0 + SETTLE_DELETE);
        assert!(!self.stage.asks());
        left
    }
    fn holds(&self, want: &[(&str, &str)]) {
        let mut all: Vec<(String, String)> = self.c.list().into_iter().map(|l| (l.name.clone(), String::from_utf8(self.c.get(&l.name).unwrap()).unwrap())).collect();
        all.sort();
        let want: Vec<(String, String)> = want.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(all, want);
    }
}

#[test]
fn threat_a_save_and_a_rename_leave_one_file_wherever_the_program_stops() {
    // the save, then the rename: stopped at either, before it or after
    for (left, made, name) in [(1, false, "b.txt"), (1, true, "a.txt"), (2, false, "b.txt"), (2, true, "b.txt")] {
        let mut w = World::new(&[("a.txt", "one")]);
        w.saves("a.txt", "two");
        w.renames("a.txt", "b.txt");
        let (log, keep) = w.quits(left, made);
        w.starts(&log, keep);
        // nothing sent yet: the file is where it was, the save beside it
        if (left, made) == (1, false) {
            w.holds(&[("a.txt", "one"), (name, "two")]);
        } else {
            w.holds(&[(name, "two")]);
        }
    }
}

#[test]
fn threat_a_save_on_a_file_renamed_before_the_quit_is_its_next_version() {
    let mut w = World::new(&[("a.txt", "one")]);
    w.renames("a.txt", "b.txt");
    let t = w.tree();
    let mut batch = w.stage.take(&t, T0 + SETTLE_DELETE);
    // written while the rename is on its way
    w.saves("b.txt", "two");
    let keep = kept(&w.stage);
    let log = Lines::default();
    w.with(|own| run_own(&mut batch, &mut Stops { own, left: 1, made: true }, &log));
    w.stage = Stage::new();
    w.starts(&log.all.into_inner(), keep);
    w.holds(&[("b.txt", "two")]);
    assert_eq!(w.c.history("b.txt").unwrap().len(), 3, "one file: as made, renamed and saved");
}

#[test]
fn threat_what_was_sent_and_not_made_is_made_after_the_quit() {
    let mut w = World::new(&[("a.txt", "one")]);
    w.renames("a.txt", "b.txt");
    let (log, keep) = w.quits(1, false);
    assert_eq!(w.starts(&log, keep).again.len(), 1);
    w.holds(&[("b.txt", "one")]);

    w.does(Event::Deleted { at: own("b.txt") });
    let (log, keep) = w.quits(1, false);
    assert_eq!(w.starts(&log, keep).again.len(), 1);
    w.holds(&[]);

    let mut w = World::new(&[("D/a.txt", "one"), ("D/b.txt", "two")]);
    w.renames("D", "E");
    let (log, keep) = w.quits(1, false);
    assert_eq!(w.starts(&log, keep).again.len(), 1);
    w.holds(&[("E/a.txt", "one"), ("E/b.txt", "two")]);
}

#[test]
fn threat_of_two_changes_sent_for_one_file_only_the_last_is_made_after_the_quit() {
    // put off, renamed to another name, and put off again as the program ends
    let mut w = World::new(&[("a.txt", "one")]);
    w.renames("a.txt", "b.txt");
    let (mut log, _) = w.quits(1, false);
    w.renames("a.txt", "c.txt");
    let (more, keep) = w.quits(1, false);
    log.extend(more);
    assert_eq!(w.starts(&log, keep).again.len(), 1);
    w.holds(&[("c.txt", "one")]);

    // its last name another file's by then: it stays
    let mut w = World::new(&[("a.txt", "one")]);
    w.renames("a.txt", "b.txt");
    let (mut log, _) = w.quits(1, false);
    w.renames("a.txt", "c.txt");
    let (more, keep) = w.quits(1, false);
    log.extend(more);
    w.c.put("c.txt", b"another's").unwrap();
    assert!(w.starts(&log, keep).again.is_empty());
    w.holds(&[("a.txt", "one"), ("c.txt", "another's")]);
}

#[test]
fn what_was_not_sent_is_forgotten() {
    let mut w = World::new(&[("a.txt", "one"), ("c.txt", "two")]);
    w.renames("a.txt", "b.txt");
    w.does(Event::Deleted { at: own("c.txt") });
    let (log, keep) = w.quits(0, false);
    let left = w.starts(&log, keep);
    assert_eq!(left, Left::default());
    w.holds(&[("a.txt", "one"), ("c.txt", "two")]);
}

#[test]
fn threat_a_change_sent_before_the_quit_never_takes_a_newer_file() {
    for ev in [Event::Renamed { from: own("a.txt"), to: own("b.txt") }, Event::Deleted { at: own("a.txt") }] {
        let mut w = World::new(&[("a.txt", "one")]);
        w.does(ev);
        let (log, keep) = w.quits(1, false);
        w.c.put("a.txt", b"another's").unwrap();
        assert!(w.starts(&log, keep).again.is_empty());
        w.holds(&[("a.txt", "another's")]);
    }
    let mut w = World::new(&[("a.txt", "one")]);
    w.renames("a.txt", "b.txt");
    let (log, keep) = w.quits(1, false);
    w.c.put("b.txt", b"another's").unwrap();
    w.starts(&log, keep);
    w.holds(&[("a.txt", "one"), ("b.txt", "another's")]);
}

#[test]
fn threat_a_save_not_made_is_never_taken_for_another_of_its_name() {
    let mut w = World::new(&[]);
    w.saves("a.txt", "from the folder");
    let (log, keep) = w.quits(1, false);
    // saved in the app before the folder is back, by this very device
    w.c.put("a.txt", b"from the app").unwrap();
    let left = w.starts(&log, keep);
    assert!(left.saves[0].made.is_some(), "it may have been this one");
    let mut all: Vec<Vec<u8>> = w.c.list().iter().map(|l| w.c.get(&l.name).unwrap()).collect();
    all.sort();
    assert_eq!(all, [b"from the app".to_vec(), b"from the folder".to_vec()]);
}

#[test]
fn a_file_put_aside_has_its_name_again_after_a_quit() {
    let mut w = World::new(&[("a.txt", "one"), ("b.txt", "two")]);
    w.renames("a.txt", "c.txt");
    w.renames("b.txt", "a.txt");
    w.renames("c.txt", "b.txt");
    let (log, keep) = w.quits(1, true);
    assert!(matches!(&log[0], Entry::Call { aside: true, op: Op::Rename { .. }, .. }));
    assert!(w.c.list().iter().any(|l| l.name.contains("(moving")));
    w.starts(&log, keep);
    w.holds(&[("a.txt", "one"), ("b.txt", "two")]);
}

#[test]
fn threat_a_call_that_cannot_be_written_down_is_not_made() {
    let mut w = World::new(&[("a.txt", "one")]);
    w.does(Event::Deleted { at: own("a.txt") });
    let t = w.tree();
    let mut batch = w.stage.take(&t, T0 + SETTLE_DELETE);
    let log = Lines { full: true, ..Default::default() };
    w.with(|mut own| run_own(&mut batch, &mut own, &log));
    assert!(w.stage.finish(batch, T0 + SETTLE_DELETE).later.is_some());
    w.holds(&[("a.txt", "one")]);
    assert!(!w.stage.is_empty(), "it waits, and is tried again");
}

#[test]
fn threat_a_line_that_cannot_be_read_never_makes_a_save_taken_for_made() {
    assert_eq!(Entry::decode(b"{\"Later\":1}"), Entry::Unread);
    assert_eq!(Entry::decode(b""), Entry::Unread);
    let made = Entry::Makes(Made { version: Some(VersionId { device: u64::MAX, seq: 3 }), moved: vec![] });
    assert_eq!(Entry::decode(&made.encode().unwrap()), made);

    // a save in a space never sent, a call that cannot be read, and what that
    // one made, which is there
    let w = World::new(&[]);
    let there = VersionId { device: 7, seq: 7 };
    let at = Spot::space("ab", "a.txt");
    let space = Space { record: "ab".into(), name: "Home".into(), rung: Rung::Write, files_hidden: false, files: vec![File { path: b"b.txt".to_vec(), version: Some(there), size: 1, time: 1, conflict: false }], folders: vec![] };
    let tree = build(&Sources { spaces: vec![space], ..Default::default() }, System::Linux);
    let call = Entry::Call { op: Op::Put { at: at.clone(), base: None, stage: StageId(1) }, by: "files".into(), aside: false, next: None };
    let makes = Entry::Makes(Made { version: Some(there), moved: vec![] });
    let save = Kept { at, stage: StageId(1), base: None, moved: None, made: None };
    let mut w = w;
    let left = |w: &mut World, log: &[Entry]| w.with(|own| after(log, vec![save.clone()], &own, &tree)).saves.len();
    assert_eq!(left(&mut w, &[call.clone(), makes.clone()]), 0);
    assert_eq!(left(&mut w, &[call, Entry::Unread, makes]), 1);
}
