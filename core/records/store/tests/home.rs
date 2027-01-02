//! One store lent to every app of a device: each sees and hears of its own,
//! a lock ends them all, and a change is taken back without taking another's.
use commonty_records_store::app::{Db, Edit, Indexes, Set, Table, Text};
use commonty_records_store::home::{App, Home};
use commonty_records_store::seal::Keys;
use commonty_records_store::{Error, Standing};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::keys::{GenKeys, Ring};
use ed25519_dalek::SigningKey;
use std::path::Path;
use std::sync::Arc;

const PHOTOS: Table = Table::new("photos.entries", 1);
const MAIL: Table = Table::new("mail.drafts", 1);
const A: Text = Text::new("a");
const B: Text = Text::new("b");
const TAGS: Set = Set::new("tags");

fn keys(who: u8) -> Keys {
    let mut ring = Ring::default();
    ring.gens.insert(0, GenKeys::from_secret([5; 32], &[6; 32]));
    Keys::new(Arc::new(ring), Arc::new(SigningKey::from_bytes(&[who; 32])), "personal")
}

fn open(dir: &Path, who: u8) -> Home {
    Home::open(dir, keys(who), Box::new(|_| Standing::Now), Indexes::default()).unwrap()
}

fn put(app: &App, table: &Table, text: &str) -> [u8; 16] {
    app.edit(table, |e| {
        let id = e.new_record();
        e.put(id, A, text);
        id
    })
    .unwrap()
}

#[test]
fn each_app_hears_of_its_own_tables_after_a_sync() {
    let d = tempfile::TempDir::new().unwrap();
    let place = MemStore::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (one, two) = (open(&d.path().join("one"), 11), open(&d.path().join("two"), 12));
    let photo = put(&one.app("photos"), &PHOTOS, "sea");
    put(&one.app("mail"), &MAIL, "Dear Ann");
    for home in [&one, &two, &one, &two] {
        home.sync(&boxes).unwrap().ended.unwrap();
    }
    assert_eq!(two.app("photos").read(|db| db.text(&PHOTOS, photo, A)).unwrap().as_deref(), Some("sea"));
    one.app("photos").edit(&PHOTOS, |e| e.put(photo, B, "blue")).unwrap();
    assert_eq!(one.care().unwrap().not_on_boxes, 1);
    one.sync(&boxes).unwrap().ended.unwrap();
    assert_eq!(one.care().unwrap(), Default::default());
    let brought = two.sync(&boxes).unwrap();
    assert!(brought.of("photos") && !brought.of("mail"), "{:?}", brought.tables);
    let nothing = two.sync(&boxes).unwrap();
    assert!(!nothing.of("photos") && !nothing.of("mail"), "{:?}", nothing.tables);
}

#[test]
fn an_app_writes_its_own_tables_alone() {
    let d = tempfile::TempDir::new().unwrap();
    let home = open(d.path(), 11);
    assert!(matches!(home.app("mail").edit(&PHOTOS, |_| ()), Err(Error::NotItsTable)));
    let (_, undo) = home.app("photos").edit_undo(&PHOTOS, |e| e.put([1; 16], A, "x")).unwrap();
    assert!(matches!(home.app("mail").undo(&undo), Err(Error::NotItsTable)));
}

/// A lock: nothing answers any more, whoever still holds a handle, and the
/// folder opens again at once with all that was confirmed
#[test]
fn closed_is_closed_for_every_handle() {
    let d = tempfile::TempDir::new().unwrap();
    let home = open(d.path(), 11);
    let app = home.app("photos");
    let id = put(&app, &PHOTOS, "kept");
    home.close();
    assert!(matches!(app.read(|_| ()), Err(Error::Closed)));
    assert!(matches!(app.edit(&PHOTOS, |_| ()), Err(Error::Closed)));
    assert!(matches!(home.care(), Err(Error::Closed)));
    assert!(matches!(home.sync(&[]), Err(Error::Closed)));
    let home = open(d.path(), 11);
    assert_eq!(home.app("photos").read(|db| db.text(&PHOTOS, id, A)).unwrap().as_deref(), Some("kept"));
}

fn undone(home: &App, change: impl FnOnce(&mut Edit)) -> commonty_records_store::app::Undo {
    home.edit_undo(&PHOTOS, change).unwrap().1
}

#[test]
fn a_change_is_taken_back_and_made_again() {
    let d = tempfile::TempDir::new().unwrap();
    let home = open(d.path(), 11);
    let app = home.app("photos");
    let id = put(&app, &PHOTOS, "first");
    app.edit(&PHOTOS, |e| e.add(id, TAGS, "sea")).unwrap();
    let shows = || app.read(|db| (db.list(&PHOTOS, 9).len(), db.text(&PHOTOS, id, A), db.text(&PHOTOS, id, B), db.members(&PHOTOS, id, TAGS))).unwrap();
    let before = shows();
    let undo = undone(&app, |e| {
        e.put(id, A, "second");
        e.put(id, B, "new");
        e.add(id, TAGS, "sun");
        e.remove(id, TAGS, "sea");
    });
    let after = shows();
    assert_eq!(after, (1, Some("second".into()), Some("new".into()), vec!["sun".into()]));
    let redo = app.undo(&undo).unwrap();
    assert_eq!(shows(), before);
    app.undo(&redo).unwrap();
    assert_eq!(shows(), after);

    let undo = undone(&app, |e| e.delete(id));
    assert_eq!(shows().0, 0);
    let redo = app.undo(&undo).unwrap();
    assert_eq!(shows(), after);
    app.undo(&redo).unwrap();
    assert_eq!(shows().0, 0);

    // a record it made is no longer there
    let undo = undone(&app, |e| e.put([9; 16], A, "made"));
    assert_eq!(shows().0, 1);
    app.undo(&undo).unwrap();
    assert_eq!(shows().0, 0);
}

/// Another device wrote one of the fields meanwhile: that stays
#[test]
fn taking_back_leaves_what_another_wrote_since() {
    let d = tempfile::TempDir::new().unwrap();
    let place = MemStore::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let (one, two) = (open(&d.path().join("one"), 11), open(&d.path().join("two"), 12));
    let id = put(&one.app("photos"), &PHOTOS, "a0");
    for home in [&one, &two, &one] {
        home.sync(&boxes).unwrap().ended.unwrap();
    }
    let undo = undone(&one.app("photos"), |e| {
        e.put(id, A, "a1");
        e.put(id, B, "b1");
    });
    one.sync(&boxes).unwrap().ended.unwrap();
    two.sync(&boxes).unwrap().ended.unwrap();
    two.app("photos").edit(&PHOTOS, |e| e.put(id, A, "theirs")).unwrap();
    two.sync(&boxes).unwrap().ended.unwrap();
    one.sync(&boxes).unwrap().ended.unwrap();
    one.app("photos").undo(&undo).unwrap();
    let shows = |db: &Db| (db.text(&PHOTOS, id, A), db.text(&PHOTOS, id, B));
    assert_eq!(one.app("photos").read(shows).unwrap(), (Some("theirs".into()), None));
}

/// A journal that does not open: what is shown stays, changes are refused, and
/// the person's own word brings the store back with nothing lost
#[test]
fn a_damaged_journal_is_recovered_when_asked() {
    let d = tempfile::TempDir::new().unwrap();
    let home = open(d.path(), 11);
    let ids: Vec<_> = (0..3).map(|i| put(&home.app("photos"), &PHOTOS, &format!("n{i}"))).collect();
    home.close();
    let journal = std::fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().path()).find(|p| p.file_name().unwrap().to_str().unwrap().starts_with("journal-")).unwrap();
    let mut bytes = std::fs::read(&journal).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&journal, &bytes).unwrap();
    let opened = Home::open(d.path(), keys(11), Box::new(|_| Standing::Now), Indexes::default());
    if let Ok(home) = &opened {
        assert!(home.whole().is_err());
        assert!(home.app("photos").edit(&PHOTOS, |_| ()).is_err());
    }
    drop(opened);
    let (home, recovered) = Home::recover(d.path(), keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
    assert!(recovered.aside.is_some());
    let shown = home.app("photos").read(|db| ids.iter().filter(|id| db.text(&PHOTOS, **id, A).is_some()).count()).unwrap();
    assert!(shown >= 2, "{shown} of 3, one batch was damaged");
}

/// What a sync brought is told though an edit, or a question to the boxes, came
/// between its bringing and its telling
#[test]
fn what_came_is_told_whoever_saw_it_first() {
    let d = tempfile::TempDir::new().unwrap();
    let place = MemStore::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let other = open(&d.path().join("other"), 12);
    let mut db = Db::open(&d.path().join("one"), keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
    for _ in 0..2 {
        db.sync(&boxes).unwrap();
        other.sync(&boxes).unwrap().ended.unwrap();
    }
    db.refresh_told().unwrap();
    let photo = put(&other.app("photos"), &PHOTOS, "sea");
    other.sync(&boxes).unwrap().ended.unwrap();
    let before = db.turn();
    db.syncer().unwrap().sync(&boxes).unwrap();
    db.edit(&MAIL, |e| e.put([1; 16], A, "mine")).unwrap();
    assert!(db.turn() > before);
    assert_eq!(db.text(&PHOTOS, photo, A).as_deref(), Some("sea"), "shown with the edit");
    let told = db.refresh_told().unwrap();
    assert!(told.as_ref().is_none_or(|t| t.contains(PHOTOS.name())), "{told:?}");
    let (told, turn) = (db.refresh_told().unwrap(), db.turn());
    assert_eq!(told, Some(Default::default()), "told once");
    db.refresh().unwrap();
    assert_eq!(db.turn(), turn, "nothing changed");

    // and by the home, asked whether all was heard
    let one = open(&d.path().join("three"), 13);
    for _ in 0..2 {
        one.sync(&boxes).unwrap().ended.unwrap();
        other.sync(&boxes).unwrap().ended.unwrap();
    }
    one.sync(&boxes).unwrap();
    other.app("photos").edit(&PHOTOS, |e| e.put(photo, B, "blue")).unwrap();
    other.sync(&boxes).unwrap().ended.unwrap();
    one.app("mail").read(|db| db.syncer().unwrap().sync(&boxes)).unwrap().unwrap();
    assert!(one.heard(&boxes).unwrap());
    assert!(one.sync(&boxes).unwrap().of("photos"), "swallowed by the question");
}

/// A change sees what another device did that no screen showed yet, and can
/// leave it alone; and a column read whole is every record's own value
#[test]
fn an_edit_looks_before_it_writes_and_columns_are_whole() {
    let d = tempfile::TempDir::new().unwrap();
    let place = MemStore::default();
    let boxes: [&dyn PieceStore; 1] = [&place];
    let other = open(&d.path().join("other"), 12);
    let mut db = Db::open(&d.path().join("one"), keys(11), Box::new(|_| Standing::Now), Indexes::default()).unwrap();
    let id = db.edit(&PHOTOS, |e| { let id = e.new_record(); e.put(id, A, "x"); id }).unwrap();
    for _ in 0..2 {
        db.sync(&boxes).unwrap();
        other.sync(&boxes).unwrap().ended.unwrap();
    }
    other.app("photos").edit(&PHOTOS, |e| e.add(id, TAGS, "kept")).unwrap();
    other.sync(&boxes).unwrap().ended.unwrap();
    db.syncer().unwrap().sync(&boxes).unwrap();
    assert!(db.edit(&PHOTOS, |e| e.holds(id, TAGS, "kept") && !e.holds(id, TAGS, "other")).unwrap());
    assert_eq!(db.edit(&PHOTOS, |e| (e.bytes(id, A), e.bytes(id, B))).unwrap(), (Some(b"x".to_vec()), None));

    // in the pages, over them, changed and without a value
    let ids: Vec<[u8; 16]> = db.edit(&PHOTOS, |e| (0..6000u32).map(|n| { let id = e.new_record(); e.put(id, A, n.to_string()); if n % 3 == 0 { e.add(id, TAGS, "three"); } id }).collect()).unwrap();
    db.refresh().unwrap();
    db.edit(&PHOTOS, |e| { e.put(ids[5], A, "changed"); e.put(ids[6], A, ""); e.delete(ids[7]); e.add(ids[8], TAGS, "late"); }).unwrap();
    let mut want: Vec<([u8; 16], String)> = ids.iter().enumerate().filter(|(n, _)| ![6, 7].contains(n)).map(|(n, id)| (*id, if n == 5 { "changed".into() } else { n.to_string() })).collect();
    want.push((id, "x".into()));
    want.sort();
    assert_eq!(db.column(&PHOTOS, A, |v| Some(String::from_utf8(v.to_vec()).unwrap())), want);
    let sets = db.column_of(&PHOTOS, TAGS, |m| Some(m.map(|m| m.to_vec()).collect::<Vec<_>>()));
    assert_eq!(sets.len(), 2000 + 2);
    assert!(sets.contains(&(ids[8], vec![b"late".to_vec()])) && sets.contains(&(id, vec![b"kept".to_vec()])));
}

/// An app that kept what it read knows it for old once the store was opened
/// again, whatever was written meanwhile
#[test]
fn a_turn_read_before_the_store_was_opened_again_is_no_turn_of_it() {
    let d = tempfile::TempDir::new().unwrap();
    let turn = |home: &Home| home.app("photos").read(|db| db.turn()).unwrap();
    let mut had = Vec::new();
    for _ in 0..5 {
        let home = open(d.path(), 1);
        had.push(turn(&home));
        put(&home.app("photos"), &PHOTOS, "sea");
        had.push(turn(&home));
        home.close();
    }
    let all: std::collections::BTreeSet<u64> = had.iter().copied().collect();
    assert_eq!(all.len(), had.len(), "{had:?}");
}

/// Several fields of each record at once, and the same of one record
#[test]
fn rows_give_each_record_its_fields_whole() {
    let d = tempfile::TempDir::new().unwrap();
    let (home, mut want) = (open(d.path(), 1), std::collections::BTreeMap::new());
    let app = home.app("photos");
    let fields = ["b", "tags", "a", "nowhere"];
    let look = |app: &App| app.read(|db| db.rows(&PHOTOS, &fields, |_, v| (v[2] != b"left out").then(|| v.iter().map(|b| b.to_vec()).collect::<Vec<_>>()))).unwrap();
    // some pages of them, then some laid over those
    for (from, to) in [(0, 9000u32), (8990, 9010)] {
        app.edit(&PHOTOS, |e| {
            for n in from..to {
                let id: [u8; 16] = [&n.to_be_bytes()[..], &[7; 12]].concat().try_into().unwrap();
                let a = if n % 100 == 0 { "left out".into() } else { format!("{from} {n}") };
                e.put(id, A, &a);
                if n % 2 == 0 { e.put(id, B, n.to_string()); }
                if n % 3 == 0 { e.add(id, TAGS, "red"); }
                let tags = if n % 3 == 0 { b"\x03red".to_vec() } else { vec![] };
                let b = if n % 2 == 0 { n.to_string().into_bytes() } else { vec![] };
                want.insert(id, vec![b, tags, a.into_bytes(), vec![]]);
            }
        })
        .unwrap();
    }
    let same = |app: &App| {
        let sixth = want.iter().nth(6).unwrap();
        assert_eq!(app.read(|db| db.row(&PHOTOS, *sixth.0, &fields)).unwrap(), *sixth.1);
        let all: Vec<_> = want.iter().filter(|(_, v)| v[2] != b"left out").map(|(k, v)| (*k, v.clone())).collect();
        assert!(look(app) == all);
    };
    same(&app);
    home.close();
    same(&open(d.path(), 1).app("photos"));
}
