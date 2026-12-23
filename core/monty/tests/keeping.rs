//! Memory and corrections kept in the member's files, across devices
//! (audit: unreadable is never empty, ids are random, conflict copies merge).
use commonty_monty::corrections::*;
use commonty_monty::decision::*;
use commonty_monty::memory::*;

#[test]
fn two_devices_never_give_two_notes_the_same_id() {
    let mut a = Memory::default();
    let mut b = Memory::default();
    let ia = a.add("Anna is my sister", Kind::Person, None, true, 1).unwrap();
    let ib = b.add("I like dark mode", Kind::Preference, None, true, 1).unwrap();
    assert_ne!(ia, ib, "ids were 1, 2, 3 on each device and clashed");
    let ids: std::collections::HashSet<u64> = (0..200).map(|_| Memory::default().add("x", Kind::Fact, None, true, 1).unwrap()).collect();
    assert!(ids.len() > 190, "ids are random, not counted");
}

use commonty_monty::persist::*;

fn d(p: &str) -> Decision {
    Decision::Go { target: Target { place: p.into(), item: None }, alt: None }
}

struct Failing;
impl Store for Failing {
    fn get(&self, _: &str) -> Result<Option<Vec<u8>>, String> {
        Err("the box is away".into())
    }
    fn put(&self, _: &str, _: &[u8]) -> Result<(), String> {
        panic!("wrote over a file it could not read")
    }
}

#[test]
fn an_unreadable_file_is_never_empty_and_never_written_over() {
    assert!(matches!(load_memory(&Failing), Err(LoadError::Unreadable(_))));
    assert!(save_memory(&Failing, &Memory::default()).is_err());
    assert!(matches!(load_corrections(&Failing), Err(LoadError::Unreadable(_))));
    assert!(save_corrections(&Failing, &Corrections::default()).is_err());
}

#[test]
fn a_damaged_file_is_an_error_and_its_bytes_stay() {
    let s = MemStore::default();
    s.put(MEMORY_FILE, b"{not json").unwrap();
    assert!(matches!(load_memory(&s), Err(LoadError::Corrupt(_))));
    let mut m = Memory::default();
    m.add("a note", Kind::Fact, None, true, 1).unwrap();
    assert!(save_memory(&s, &m).is_err());
    assert_eq!(s.get(MEMORY_FILE).unwrap().unwrap(), b"{not json", "the damaged file is untouched");
}

#[test]
fn no_file_yet_is_the_empty_memory_on_by_default() {
    let s = MemStore::default();
    let m = load_memory(&s).unwrap();
    assert!(m.on && m.notes().is_empty());
}

#[test]
fn a_conflict_copy_is_merged_not_dropped() {
    let s = MemStore::default();
    let mut a = Memory::default();
    a.add("Anna is my sister", Kind::Person, None, true, 1).unwrap();
    save_memory(&s, &a).unwrap();
    // the other device wrote at once: sync kept its file as a conflict copy
    let mut b = Memory::default();
    b.add("I prefer dark mode", Kind::Preference, None, true, 2).unwrap();
    s.add_conflict(MEMORY_FILE, &serde_json::to_vec(&b).unwrap());
    let both = load_memory(&s).unwrap();
    assert_eq!(both.notes().len(), 2);
    // saving writes the merged one; reading it back has both
    save_memory(&s, &both).unwrap();
    assert_eq!(load_memory(&s).unwrap().notes().len(), 2);
}

#[test]
fn an_unreadable_conflict_copy_stops_the_load() {
    let s = MemStore::default();
    s.add_conflict(MEMORY_FILE, b"garbage");
    assert!(matches!(load_memory(&s), Err(LoadError::Corrupt(_))));
    assert!(save_memory(&s, &Memory::default()).is_err());
}

#[test]
fn merging_keeps_the_newer_edit_a_delete_and_the_later_switch() {
    let mut a = Memory::default();
    let keep = a.add("keep", Kind::Fact, None, true, 1).unwrap();
    let edit = a.add("old words", Kind::Fact, None, true, 1).unwrap();
    let del = a.add("to delete", Kind::Fact, None, true, 1).unwrap();
    let mut b = serde_json::from_slice::<Memory>(&serde_json::to_vec(&a).unwrap()).unwrap();
    // device A edits and deletes; device B, older, switches memory off earlier
    a.edit(edit, "new words", 10).unwrap();
    a.delete(del, 11);
    b.set_on(false, 5);
    a.set_on(true, 20);
    let m = a.merge(&b);
    let text = |id| m.notes().iter().find(|n| n.id == id).map(|n| n.text.clone());
    assert_eq!(text(keep).as_deref(), Some("keep"));
    assert_eq!(text(edit).as_deref(), Some("new words"), "the newer edit wins either way round");
    assert_eq!(text(del), None, "a delete beats an older copy from another device");
    assert!(m.on, "the later switch wins");
    // either order gives the same memory, and merging again changes nothing
    let m2 = b.merge(&a);
    assert_eq!(m.notes(), m2.notes());
    assert_eq!(m.merge(&m).notes(), m.notes());
    // a tie on the switch keeps it off
    let mut x = Memory::default();
    let mut y = Memory::default();
    x.set_on(false, 3);
    y.on_at = x.on_at;
    assert!(!x.merge(&y).on);
}

#[test]
fn corrections_from_two_devices_are_both_kept() {
    let s = MemStore::default();
    let mk = |m: &str| Correction { id: random_id(), message: m.into(), state_digest: "".into(), shown: d("a"), wanted: d("b") };
    let mut a = Corrections::default();
    a.add(mk("open taxes"));
    save_corrections(&s, &a).unwrap();
    let mut b = Corrections::default();
    b.add(mk("star the repo"));
    s.add_conflict(CORRECTIONS_FILE, &serde_json::to_vec(&b).unwrap());
    let all = load_corrections(&s).unwrap();
    assert_eq!(all.all().len(), 2);
    let again = all.merge(&all);
    assert_eq!(again.all().len(), 2, "merging twice does not double them");
}

use commonty_monty::memory::random_id;
