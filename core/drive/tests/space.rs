use commonty_accounts_core::access::Rung;
use commonty_drive::commit::{kept, run_spaces};
use commonty_drive::names::System;
use commonty_drive::quit::{after, Entry, Log};
use commonty_drive::space::{version_id, SharedFiles, SpaceStore, Spaces, NO_FILE};
use commonty_drive::stage::{Event, Stage, Target};
use commonty_drive::store::{DriveStore, Made, MemStore, Spot, StageId, StoreError};
use commonty_drive::tree::{build, File, Sources, Space, Tree};
use commonty_drive::VersionId;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

// a service that refuses every save, and counts what it was made to hold
#[derive(Default)]
struct Refusing {
    named: RefCell<BTreeSet<String>>,
}

impl Spaces for Refusing {
    fn open(&self, _: &str, thing: &str, _: bool, _: &mut dyn FnMut(&mut dyn SharedFiles) -> Result<(), String>) -> Result<(), String> {
        self.named.borrow_mut().insert(thing.into());
        Err("recovery commitment is pending verified data placement".into())
    }
    fn new_thing(&self, record: &str, top: &str) -> Result<String, String> {
        Ok(format!("{record}/{top}"))
    }
    fn own_get(&self, path: &str, _: Option<VersionId>) -> Result<Vec<u8>, StoreError> {
        Err(StoreError::Missing(path.into()))
    }
    fn own_put(&self, _: &str, _: &[u8], _: Option<VersionId>) -> Result<VersionId, String> {
        Err("no own files".into())
    }
    fn own_delete(&self, _: &str, _: Option<VersionId>) -> Result<bool, String> {
        Ok(false)
    }
    fn now(&self) -> u64 {
        1
    }
}

#[test]
fn threat_a_thousand_refused_saves_leave_the_service_holding_one_name() {
    let spaces = Refusing::default();
    let things = BTreeMap::new();
    let staged = |_| Ok(Box::new(std::io::empty()) as Box<dyn std::io::Read>);
    let mut store = SpaceStore { spaces: &spaces, listing: &[], things: &things, staged: &staged, sending: &|_| Ok(()) };
    for _ in 0..1000 {
        // two files of one new folder
        for name in ["family/a.jpg", "family/b.jpg"] {
            let r = store.put_on(&Spot::space(&"ab".repeat(32), name), StageId(1), None);
            assert!(matches!(r, Err(StoreError::Later(_))), "{r:?}");
        }
    }
    assert_eq!(spaces.named.borrow().len(), 1);
}

// a space that works, its clock in whole seconds as the real one's is, until
// call `lost` (0: none): sent, and never arrived
#[derive(Default)]
struct Shared {
    files: RefCell<BTreeMap<String, (Vec<u8>, u64)>>,
    lost: Cell<u32>,
}
struct Open<'a>(&'a Shared);

impl SharedFiles for Open<'_> {
    fn head(&self, name: &str) -> Result<Option<([u8; 32], u64)>, String> {
        Ok(self.0.files.borrow().get(name).map(|(b, t)| (*blake3::hash(b).as_bytes(), *t)))
    }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        self.0.files.borrow().get(name).map(|f| f.0.clone()).ok_or(NO_FILE.into())
    }
    fn put(&mut self, name: &str, from: &mut dyn Read, time: u64) -> Result<(), String> {
        let mut b = Vec::new();
        from.read_to_end(&mut b).map_err(|e| e.to_string())?;
        self.0.files.borrow_mut().insert(name.into(), (b, time));
        Ok(())
    }
    fn remove(&mut self, name: &str) -> Result<(), String> {
        self.0.files.borrow_mut().remove(name).map(|_| ()).ok_or(NO_FILE.into())
    }
    fn commit(&mut self) -> Result<(), String> {
        Ok(())
    }
}

impl Spaces for Shared {
    fn open(&self, _: &str, _: &str, _: bool, run: &mut dyn FnMut(&mut dyn SharedFiles) -> Result<(), String>) -> Result<(), String> {
        let before = self.files.borrow().clone();
        run(&mut Open(self))?;
        let n = self.lost.get();
        self.lost.set(n.saturating_sub(1));
        if n == 1 {
            self.files.replace(before);
            return Err("no answer".into());
        }
        Ok(())
    }
    fn new_thing(&self, _: &str, _: &str) -> Result<String, String> {
        Ok("files".into())
    }
    fn own_get(&self, path: &str, _: Option<VersionId>) -> Result<Vec<u8>, StoreError> {
        Err(StoreError::Missing(path.into()))
    }
    fn own_put(&self, _: &str, _: &[u8], _: Option<VersionId>) -> Result<VersionId, String> {
        Err("no own files".into())
    }
    fn own_delete(&self, _: &str, _: Option<VersionId>) -> Result<bool, String> {
        Ok(false)
    }
    fn now(&self) -> u64 {
        1_000
    }
}

#[derive(Default)]
struct Lines(RefCell<Vec<Entry>>);
impl Log for Lines {
    fn add(&self, line: &Entry) -> Result<(), String> {
        self.0.borrow_mut().push(line.clone());
        Ok(())
    }
}

const HOME: &str = "abababababababababababababababababababababababababababababababab";

impl Shared {
    fn tree(&self) -> Tree {
        let file = |(name, (b, t)): (&String, &(Vec<u8>, u64))| File {
            path: name.clone().into_bytes(),
            version: Some(version_id(name, *blake3::hash(b).as_bytes(), *t)),
            size: b.len() as u64,
            time: *t,
            conflict: name.contains(" (conflict"),
        };
        let files = self.files.borrow().iter().map(file).collect();
        let home = Space { record: HOME.into(), name: "Home".into(), rung: Rung::Write, files_hidden: false, files, folders: vec![] };
        build(&Sources { spaces: vec![home], ..Default::default() }, System::Linux)
    }
    // everything staged sent, with what is written down of it
    fn sends(&self, stage: &mut Stage, now: u64) -> Vec<Entry> {
        let log = Lines::default();
        let sending = |m: &Made| log.add(&Entry::Makes(m.clone()));
        let staged = |_| Ok(Box::new(std::io::empty()) as Box<dyn Read>);
        let mut store = SpaceStore { spaces: self, listing: &[], things: &BTreeMap::new(), staged: &staged, sending: &sending };
        let mut batch = stage.take(&self.tree(), now);
        run_spaces(&mut batch, &mut store, &log);
        stage.finish(batch, now);
        log.0.into_inner()
    }
    // two empty files of one archive, unpacked into the space
    fn unpacked(&self) -> Stage {
        let mut stage = Stage::new();
        for (i, name) in ["a.txt", "b.txt"].into_iter().enumerate() {
            stage.record(&self.tree(), Event::Wrote { at: Target::Store(Spot::space(HOME, name)), stage: StageId(i as u64 + 1) }, "files", 10_000).unwrap();
        }
        stage
    }
    fn names(&self) -> Vec<String> {
        self.files.borrow().keys().cloned().collect()
    }
}

#[test]
fn threat_of_two_files_alike_saved_in_one_second_the_one_not_made_is_not_taken_for_made() {
    // the program stops as the second is sent
    let (home, mut stage) = (Shared { lost: Cell::new(2), ..Default::default() }, Shared::default().unpacked());
    let keep = kept(&stage);
    let log = home.sends(&mut stage, 10_100);
    assert_eq!(home.names(), ["a.txt"]);
    let left = after(&log, keep, &MemStore::default(), &home.tree());
    assert_eq!(left.saves.iter().map(|k| k.at.path.as_str()).collect::<Vec<_>>(), ["b.txt"]);

    // it goes on, and only the answer never came
    let (home, mut stage) = (Shared { lost: Cell::new(2), ..Default::default() }, Shared::default().unpacked());
    home.sends(&mut stage, 10_100);
    assert!(stage.asks());
    stage.listed(&home.tree(), 10_200);
    assert!(!stage.is_empty(), "the second is still to be sent");
    home.sends(&mut stage, 100_000);
    assert_eq!(home.names(), ["a.txt", "b.txt"]);
}

#[test]
fn threat_a_deletion_of_a_file_another_member_took_away_never_takes_one_alike() {
    let home = Shared::default();
    for name in ["a.txt", "b.txt"] {
        home.files.borrow_mut().insert(name.into(), (vec![], 900));
    }
    let mut stage = Stage::new();
    stage.record(&home.tree(), Event::Deleted { at: Target::Store(Spot::space(HOME, "a.txt")) }, "files", 10_000).unwrap();
    home.files.borrow_mut().remove("a.txt");
    stage.listed(&home.tree(), 10_001);
    home.sends(&mut stage, 100_000);
    assert_eq!(home.names(), ["b.txt"], "the deletion was of the other");
}
