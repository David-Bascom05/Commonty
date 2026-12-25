// A file saved or deleted through the client goes over what was kept in the
// inbox for it earlier, within one second too, and whatever the clock says.
use commonty_storage::client::Client;
use commonty_storage::inbox;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const NOW: u64 = 1_700_000_000;

fn client(dir: &Path) -> Client {
    let mut c = Client::init(dir, "laptop").unwrap().0;
    c.clock = Some(NOW);
    c
}
fn keep(dir: &Path, path: &str, text: &str, at: u64) {
    inbox::save_locked(dir, path, text.as_bytes(), at).unwrap();
}

#[test]
fn the_later_save_is_on_top_whichever_call_makes_it() {
    type Save = fn(&mut Client);
    let saves: [(&str, Save); 5] = [
        ("put", |c| { c.put("a", b"later").unwrap(); }),
        ("put_reader", |c| { c.put_reader("a", &b"later"[..]).unwrap(); }),
        ("put_on", |c| { let v = c.heads_of("a")[0].id; c.put_on("a", b"later", Some(v)).unwrap(); }),
        ("put_all", |c| { c.put_all(&[("b", Some(b"b")), ("a", Some(b"later"))]).unwrap(); }),
        ("restore", |c| { let v = c.versions_of("a").iter().min_by_key(|v| v.id.seq).unwrap().id; c.restore("a", v).unwrap(); }),
    ];
    // kept in the same second, before it, and by a clock that was ahead
    for at in [NOW, NOW - 100, NOW + 100] {
        for (call, save) in saves {
            let tmp = TempDir::new().unwrap();
            let mut c = client(tmp.path());
            c.put("a", b"later").unwrap();
            keep(tmp.path(), "a", "kept 1", at);
            keep(tmp.path(), "a", "kept 2", at);
            save(&mut c);
            assert_eq!(c.get("a").unwrap(), b"later", "{call} {at}");
            assert!(inbox::items(tmp.path()).unwrap().is_empty());
            // both kept ones are in its history, in order
            let mut all = c.versions_of("a");
            all.sort_by_key(|v| v.id.seq);
            let all: Vec<_> = all.iter().map(|v| c.read_version(v).unwrap()).collect();
            assert_eq!(all, [&b"later"[..], b"kept 1", b"kept 2", b"later"], "{call} {at}");
            c.take_inbox().unwrap();
            assert_eq!(c.get("a").unwrap(), b"later");
        }
    }
}

#[test]
fn a_deleted_file_is_not_brought_back_by_what_was_kept_before() {
    let tmp = TempDir::new().unwrap();
    let mut c = client(tmp.path());
    c.put("a", b"1").unwrap();
    keep(tmp.path(), "a", "2", NOW);
    keep(tmp.path(), "only-kept", "3", NOW);
    c.delete("a").unwrap();
    c.delete("only-kept").unwrap();
    assert_eq!(c.take_inbox().unwrap(), 0);
    assert!(c.list().is_empty());
}

#[test]
fn a_file_deleted_among_several_is_not_brought_back_either() {
    let tmp = TempDir::new().unwrap();
    let mut c = client(tmp.path());
    c.put("a", b"1").unwrap();
    keep(tmp.path(), "a", "2", NOW);
    keep(tmp.path(), "only-kept", "3", NOW);
    c.put_all(&[("a", None), ("only-kept", None), ("b", Some(b"b"))]).unwrap();
    assert_eq!(c.take_inbox().unwrap(), 0);
    assert_eq!(c.list().into_iter().map(|l| l.name).collect::<Vec<_>>(), ["b"]);
}

#[test]
fn only_what_is_kept_for_that_file_goes_with_it() {
    let tmp = TempDir::new().unwrap();
    let mut c = client(tmp.path());
    keep(tmp.path(), "a", "a", NOW);
    keep(tmp.path(), "b", "b", NOW);
    // a read copy changes nothing on the disk
    c.read_copy().put("a", b"x").unwrap();
    assert_eq!(inbox::items(tmp.path()).unwrap().len(), 2);
    c.put("c", b"c").unwrap();
    assert_eq!(inbox::items(tmp.path()).unwrap().len(), 2);
    c.put("a", b"later").unwrap();
    assert_eq!(inbox::items(tmp.path()).unwrap().len(), 1);
    // kept after that save, it is the newer one
    keep(tmp.path(), "a", "last", NOW);
    assert_eq!(c.take_inbox().unwrap(), 2);
    assert_eq!((c.get("a").unwrap(), c.get("b").unwrap()), (b"last".to_vec(), b"b".to_vec()));
}

#[test]
fn an_item_that_does_not_open_stops_no_save() {
    let tmp = TempDir::new().unwrap();
    let mut c = client(tmp.path());
    keep(tmp.path(), "a", "kept", NOW);
    let bad = format!("{NOW:016x}-{:016x}{:016x}", 0, 7);
    std::fs::write(tmp.path().join(inbox::INBOX).join(bad), b"unreadable").unwrap();
    c.put("a", b"later").unwrap();
    assert_eq!(c.get("a").unwrap(), b"later");
    assert_eq!(inbox::items(tmp.path()).unwrap().len(), 1);
}

#[test]
fn an_item_the_disk_does_not_give_goes_beside_the_later_save() {
    let tmp = TempDir::new().unwrap();
    let mut c = client(tmp.path());
    keep(tmp.path(), "a", "kept", NOW);
    // a folder in its place: there, and not to be read
    let item = || {
        let name = inbox::items(tmp.path()).unwrap().remove(0);
        tmp.path().join(if inbox::is_held(&name) { inbox::INBOX_HELD } else { inbox::INBOX }).join(name)
    };
    let (at, aside) = (item(), tmp.path().join("aside"));
    std::fs::rename(&at, &aside).unwrap();
    std::fs::create_dir(&at).unwrap();
    c.put("a", b"later").unwrap();
    assert_eq!(c.get("a").unwrap(), b"later");
    // the disk gives it again
    let at = item();
    std::fs::remove_dir(&at).unwrap();
    std::fs::rename(&aside, &at).unwrap();
    c.clock = Some(NOW + 100);
    assert_eq!(c.take_inbox().unwrap(), 1);
    assert_eq!(c.get("a").unwrap(), b"later");
    let all: Vec<_> = c.versions_of("a").iter().map(|v| c.read_version(v).unwrap()).collect();
    assert!(all.contains(&b"kept".to_vec()), "{all:?}");
}

#[test]
fn what_is_kept_elsewhere_is_asked_for_by_path() {
    let tmp = TempDir::new().unwrap();
    let mut c = client(tmp.path());
    let asked = Arc::new(Mutex::new(vec![]));
    let told = asked.clone();
    c.kept_elsewhere = Some(Arc::new(move |c, path| {
        told.lock().unwrap().push(path.to_string());
        let on = c.heads_of(path).first().map(|v| v.id);
        c.put_on(path, b"kept", on).unwrap();
    }));
    c.put("a", b"later").unwrap();
    assert_eq!(c.get("a").unwrap(), b"later");
    c.delete("a").unwrap();
    assert!(c.list().is_empty());
    assert_eq!(*asked.lock().unwrap(), ["a", "a"]);
}

type Change = fn(&mut Client);

// the files there with their texts, after everything waiting was taken in
fn left(change: Change) -> Vec<(String, String)> {
    let tmp = TempDir::new().unwrap();
    let mut c = client(tmp.path());
    for name in ["d/a", "d/z"] {
        c.put(name, b"before").unwrap();
    }
    keep(tmp.path(), "d/a", "waiting", NOW);
    keep(tmp.path(), "d/new", "waiting", NOW);
    keep(tmp.path(), "else", "waiting", NOW);
    change(&mut c);
    c.take_inbox().unwrap();
    let names: Vec<String> = c.list().into_iter().map(|l| l.name).collect();
    names.into_iter().map(|n| { let t = c.get(&n).unwrap(); (n, String::from_utf8(t).unwrap()) }).collect()
}

fn are(want: &[(&str, &str)]) -> Vec<(String, String)> {
    want.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect()
}

#[test]
fn a_file_or_folder_deleted_stays_deleted() {
    let folder: Change = |c| { c.delete_folder("d").unwrap(); };
    assert_eq!(left(folder), are(&[("else", "waiting")]));
    let all: Change = |c| { c.delete_all(&["d/a".into(), "d/new".into()]).unwrap(); };
    assert_eq!(left(all), are(&[("d/z", "before"), ("else", "waiting")]));
}

#[test]
fn a_file_or_folder_moved_has_the_text_that_waited() {
    let one: Change = |c| { c.rename("d/a", "b").unwrap(); };
    assert_eq!(left(one), are(&[("b", "waiting"), ("d/new", "waiting"), ("d/z", "before"), ("else", "waiting")]));
    let all: Change = |c| { c.rename_all(&[("d/a".into(), "b".into()), ("d/new".into(), "n".into())]).unwrap(); };
    assert_eq!(left(all), are(&[("b", "waiting"), ("d/z", "before"), ("else", "waiting"), ("n", "waiting")]));
    let folder: Change = |c| { c.rename_folder("d", "e").unwrap(); };
    assert_eq!(left(folder), are(&[("e/a", "waiting"), ("e/new", "waiting"), ("e/z", "before"), ("else", "waiting")]));
    // onto a file something waits for: the one moved there is on top
    let over: Change = |c| { c.rename("d/z", "else").unwrap(); };
    assert_eq!(left(over), are(&[("d/a", "waiting"), ("d/new", "waiting"), ("else", "before")]));
}

#[test]
fn files_put_back_are_over_what_waited() {
    let back: Change = |c| {
        let v = c.heads_of("d/a")[0].id;
        c.restore_all(&[("d/a".into(), v)]).unwrap();
    };
    assert_eq!(left(back), are(&[("d/a", "before"), ("d/new", "waiting"), ("d/z", "before"), ("else", "waiting")]));
}
