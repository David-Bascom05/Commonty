//! What commonty-git-testing promises the git tests: an in-memory order of
//! repository records that only goes forward and fails whole when away, an
//! agent per storage folder that is started once and says no on request, and
//! commands that refuse what `commonty git` does not take.

use commonty_git::order::Order;
use commonty_git_testing::{agent_for, command, MemoryOrder, TestAgent};
use std::sync::atomic::Ordering;

fn temp(tag: &str) -> tempfile::TempDir {
    tempfile::Builder::new().prefix(tag).tempdir().unwrap()
}

#[test]
fn the_memory_order_only_goes_forward() {
    let o = MemoryOrder::default();
    let repo = [1; 32];
    assert_eq!(o.current(&repo).unwrap(), (None, false));
    let h1 = o.order(&repo, 1, &[7; 32], true).unwrap();
    assert_eq!((h1.index, h1.seq, h1.public), (1, 1, true));
    // the same record again answers the head as it is
    assert_eq!(o.order(&repo, 1, &[7; 32], true).unwrap(), h1);
    let h2 = o.order(&repo, 3, &[8; 32], false).unwrap();
    assert_eq!(h2.index, 2);
    assert!(o.order(&repo, 2, &[9; 32], true).is_err());
    assert_eq!(o.current(&repo).unwrap().0, Some(h2));
    // one repository's chain is not another's
    assert_eq!(o.current(&[2; 32]).unwrap().0, None);
}

#[test]
fn an_away_order_fails_every_request() {
    let o = MemoryOrder::default();
    o.away.store(true, Ordering::SeqCst);
    assert!(o.current(&[1; 32]).is_err());
    assert!(o.order(&[1; 32], 1, &[0; 32], true).is_err());
    o.away.store(false, Ordering::SeqCst);
    assert!(o.order(&[1; 32], 1, &[0; 32], true).is_ok());
}

#[test]
fn migration_and_placement_are_what_the_test_set() {
    let o = MemoryOrder::default();
    assert_eq!(o.placed(), None);
    *o.placed.lock().unwrap() = Some(vec!["box-a".into()]);
    assert_eq!(o.placed(), Some(vec!["box-a".to_string()]));
    o.migrated().unwrap();
    assert!(o.current(&[3; 32]).unwrap().1);
}

#[test]
fn commands_refuse_what_commonty_git_does_not_take() {
    let dir = temp("cmd");
    let storage = dir.path().join("dev");
    assert!(command(&storage, "ann", &[]).unwrap_err().contains("not a command"));
    assert!(command(&storage, "ann", &["push", "x"]).unwrap_err().contains("not a command"));
    assert!(command(&storage, "ann", &["public"]).unwrap_err().contains("which repository"));
    assert!(command(&storage, "ann", &["private"]).is_err());
}

#[test]
fn one_agent_per_storage_folder_answering_as_its_user() {
    let dir = temp("agent");
    let storage = dir.path().join("dev");
    std::fs::create_dir_all(&storage).unwrap();
    let a = agent_for(&storage, "ann");
    assert_eq!(agent_for(&storage, "ann"), a);
    assert!(a.exists());
    assert_eq!(a.file_name().unwrap(), "agent.sock");
}

#[test]
fn a_test_agent_starts_asking_nothing_and_can_say_no() {
    let dir = temp("agent");
    let storage = dir.path().join("dev");
    std::fs::create_dir_all(&storage).unwrap();
    let sock = dir.path().join("sock").join("agent.sock");
    let a = TestAgent::start(&storage, "bob", &sock).unwrap();
    assert_eq!(a.address, sock);
    assert!(a.asked().is_empty());
    a.deny(true);
    a.deny(false);
    drop(a);
}
