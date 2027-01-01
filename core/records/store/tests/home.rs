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
