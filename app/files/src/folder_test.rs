use crate::fs::Fs;
use crate::mount::{forget, mount, start_at, status, stop};
use crate::tree::{Node, Tree, FILES};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{alone, until_whole, with_slow_box, Slow, PIN};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// the folder is one for the whole app
static ONE: Mutex<()> = Mutex::new(());

fn save(d: &Device, name: &str, bytes: &[u8]) {
    d.with_client_mut(|c| c.put(name, bytes).map(drop).map_err(|e| e.to_string())).unwrap();
}

fn big(n: usize) -> Vec<u8> {
    let mut x = 7u64;
    (0..n).map(|_| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (x >> 33) as u8 }).collect()
}

fn names(at: &Path) -> Vec<String> {
    let mut n: Vec<_> = std::fs::read_dir(at).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    n.sort();
    n
}

// a system without FUSE has no folder to test; CI says it must have it
fn fuse() -> bool {
    let has = Path::new("/dev/fuse").exists() && ["/usr/bin/fusermount3", "/run/wrappers/bin/fusermount3"].iter().any(|p| Path::new(p).exists());
    assert!(has || std::env::var_os("COMMONTY_FUSE_TEST").is_none(), "no FUSE here");
    has
}

fn within(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn code<T>(r: std::io::Result<T>) -> Option<i32> {
    r.err().and_then(|e| e.raw_os_error())
}

struct Folder {
    d: Device,
    at: PathBuf,
    _tmp: tempfile::TempDir,
    _one: std::sync::MutexGuard<'static, ()>,
}

impl Folder {
    fn new() -> Option<Folder> {
        Folder::on_device(|dir| {
            let d = alone(dir);
            d.unlock(Some(PIN)).unwrap();
            d
        })
    }
    fn on_device(make: impl FnOnce(&Path) -> Device) -> Option<Folder> {
        if !fuse() {
            return None;
        }
        let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = make(&tmp.path().join("device"));
        let at = tmp.path().join("Commonty");
        start_at(&d, Some(at.clone()));
        Some(Folder { d, at, _tmp: tmp, _one: one })
    }
    fn on(&self, on: bool) {
        self.d.set_setting("drive", &on.into()).unwrap();
        crate::switched(&self.d);
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        stop();
    }
}

#[test]
fn the_tree_is_what_the_files_screen_shows() {
    let f = |n: &str, v: u64| (n.to_string(), [1, v], v, 0);
    let t = Tree::made(vec![f("a.txt", 1), f("d/b.txt", 2), f("d/e/c", 3), f("d", 4), f("mail/1", 5), f("../up", 6), f("x//y", 7), f("d/./z", 8)]);
    let kids = |at: u64| match t.get(at) {
        Some(Node::Folder(k)) => k.clone(),
        _ => panic!("no folder"),
    };
    let top = kids(FILES);
    assert_eq!(top.keys().collect::<Vec<_>>(), ["a.txt", "d", "d (file)"]);
    assert!(matches!(t.get(top["d (file)"]), Some(Node::File { name, size: 4, .. }) if name == "d"));
    assert_eq!(kids(top["d"]).keys().collect::<Vec<_>>(), ["b.txt", "e"]);
    let again = Tree::made(vec![f("a.txt", 9)]);
    let Some(Node::Folder(k)) = again.get(FILES) else { panic!() };
    assert_ne!(k["a.txt"], top["a.txt"], "another version is another file to the kernel");
}

#[test]
fn files_are_listed_opened_and_copied() {
    let Some(f) = Folder::new() else { return };
    let film = big(11 << 20);
    save(&f.d, "notes.txt", b"hello");
    save(&f.d, "films/one/film.mkv", &film);
    save(&f.d, "empty", b"");
    assert_eq!(status()["mounted"], false);
    assert!(!f.at.exists(), "off until it is turned on");
    f.on(true);
    assert_eq!((status()["mounted"].clone(), status()["problem"].clone()), (true.into(), serde_json::Value::Null));
    let files = f.at.join("Files");
    assert_eq!((names(&f.at), names(&files)), (vec!["Files".into()], vec!["empty".into(), "films".into(), "notes.txt".into()]));
    assert_eq!(std::fs::read(files.join("notes.txt")).unwrap(), b"hello");
    assert_eq!(std::fs::read(files.join("empty")).unwrap(), b"");
    let copy = f.at.with_file_name("copy.mkv");
    std::fs::copy(files.join("films/one/film.mkv"), &copy).unwrap();
    assert!(std::fs::read(&copy).unwrap() == film, "copied out");
    // the copy is the person's to change
    std::fs::OpenOptions::new().append(true).open(&copy).unwrap().write_all(b"x").unwrap();
    // a player goes to the end for the index, then plays from the middle
    let mut p = std::fs::File::open(files.join("films/one/film.mkv")).unwrap();
    let mut b = [0; 4000];
    for at in [film.len() - 4000, 5 << 20, 0] {
        p.seek(SeekFrom::Start(at as u64)).unwrap();
        p.read_exact(&mut b).unwrap();
        assert!(b[..] == film[at..at + 4000]);
    }
    // saved, renamed and deleted elsewhere: the folder follows
    save(&f.d, "new.txt", b"new");
    within("a new file is not listed", || names(&files).contains(&"new.txt".to_string()));
    f.d.with_client_mut(|c| c.delete("new.txt").map(drop).map_err(|e| e.to_string())).unwrap();
    within("a deleted file is still listed", || !files.join("new.txt").exists());
    f.on(false);
    assert!(names(&f.at).is_empty());
}

#[test]
fn the_system_refuses_every_change() {
    let Some(f) = Folder::new() else { return };
    save(&f.d, "a/b.txt", b"stays");
    f.on(true);
    let b = f.at.join("Files/a/b.txt");
    let to = f.at.join("Files/c");
    const EROFS: Option<i32> = Some(libc::EROFS);
    assert_eq!(code(std::fs::write(&b, b"x")), EROFS);
    assert_eq!(code(std::fs::OpenOptions::new().read(true).write(true).open(&b)), EROFS);
    assert_eq!(code(std::fs::File::create(&to)), EROFS);
    assert_eq!(code(std::fs::create_dir(&to)), EROFS);
    assert_eq!(code(std::fs::rename(&b, &to)), EROFS);
    assert_eq!(code(std::fs::remove_file(&b)), EROFS);
    assert_eq!(code(std::fs::remove_dir_all(f.at.join("Files/a"))), EROFS);
    assert_eq!(code(std::fs::set_permissions(&b, std::os::unix::fs::PermissionsExt::from_mode(0o400))), EROFS);
    assert_eq!(code(std::os::unix::fs::symlink(&b, &to)), EROFS);
    assert_eq!(std::fs::read(&b).unwrap(), b"stays");
}

// the first bytes of a mapping, as the kernel copies them: an error where the
// program itself would be stopped (SIGBUS)
fn mapped(p: *mut libc::c_void) -> Result<[u8; 4], Option<i32>> {
    let (mut r, w) = std::io::pipe().unwrap();
    let n = unsafe { libc::write(w.as_raw_fd(), p, 4) };
    if n != 4 {
        return Err(std::io::Error::last_os_error().raw_os_error());
    }
    let mut b = [0; 4];
    r.read_exact(&mut b).unwrap();
    Ok(b)
}

#[test]
fn a_lock_takes_back_what_was_read() {
    let Some(f) = Folder::new() else { return };
    save(&f.d, "secret.txt", b"secret bytes");
    f.on(true);
    let files = f.at.join("Files");
    let path = files.join("secret.txt");
    let mut open = std::fs::File::open(&path).unwrap();
    let mut b = [0; 6];
    open.read_exact(&mut b).unwrap();
    let map = unsafe { libc::mmap(std::ptr::null_mut(), 12, libc::PROT_READ, libc::MAP_SHARED, open.as_raw_fd(), 0) };
    assert_ne!(map, libc::MAP_FAILED);
    assert_eq!(mapped(map), Ok(*b"secr"));
    f.d.lock(Why::Asked);
    open.seek(SeekFrom::Start(0)).unwrap();
    assert!(open.read(&mut b).is_err(), "an open file is still read while locked");
    assert_eq!(mapped(map), Err(Some(libc::EFAULT)), "a mapped file is still read while locked");
    assert_eq!(code(std::fs::File::open(&path)), Some(libc::EACCES));
    assert_eq!(code(std::fs::read_dir(&files)), Some(libc::EACCES), "never an empty folder that is not");
    f.d.unlock(Some(PIN)).unwrap();
    within("not readable after the unlock", || std::fs::read(&path).is_ok_and(|b| b == b"secret bytes"));
    open.read_exact(&mut b).unwrap();
    assert_eq!((&b, mapped(map)), (b"secret", Ok(*b"secr")), "the program that had it open goes on");
    unsafe { libc::munmap(map, 12) };
}

// locked between a read's last look at the bytes and its answer
#[test]
fn a_read_that_meets_the_lock_gives_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let d = alone(dir.path());
    d.unlock(Some(PIN)).unwrap();
    save(&d, "f", b"secret");
    let fs = Arc::new(Fs::new(&d));
    let ino = fs.lookup(FILES, "f".as_ref()).unwrap().ino.0;
    fs.open(ino).unwrap();
    assert_eq!(fs.read(ino, 0, 6).unwrap(), b"secret");
    let held = fs.read.lock().unwrap();
    let read = std::thread::spawn({
        let fs = fs.clone();
        move || fs.read(ino, 0, 6)
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(!read.is_finished());
    d.lock(Why::Asked);
    drop(held);
    assert!(read.join().unwrap().is_err());
}

#[test]
fn a_file_open_when_it_is_replaced_goes_on_as_it_was() {
    let Some(f) = Folder::new() else { return };
    let (one, two) = (big(6 << 20), vec![9; 5 << 20]);
    save(&f.d, "f", &one);
    f.on(true);
    let path = f.at.join("Files/f");
    let mut open = std::fs::File::open(&path).unwrap();
    let mut got = vec![0; 1000];
    open.read_exact(&mut got).unwrap();
    save(&f.d, "f", &two);
    within("the new one is not there", || std::fs::metadata(&path).is_ok_and(|m| m.len() == two.len() as u64));
    assert!(std::fs::read(&path).unwrap() == two);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(open.metadata().unwrap().len(), one.len() as u64);
    open.read_to_end(&mut got).unwrap();
    assert!(got == one, "half of each");
}

#[test]
fn turned_off_in_use_it_still_ends_at_the_lock() {
    let Some(f) = Folder::new() else { return };
    save(&f.d, "f", b"secret");
    f.on(true);
    let mut open = std::fs::File::open(f.at.join("Files/f")).unwrap();
    let mut b = [0; 6];
    open.read_exact(&mut b).unwrap();
    f.on(false);
    assert!(names(&f.at).is_empty());
    f.d.lock(Why::Asked);
    open.seek(SeekFrom::Start(0)).unwrap();
    assert!(open.read(&mut b).is_err());
}

#[test]
fn a_folder_with_files_of_its_own_is_left_alone() {
    let Some(f) = Folder::new() else { return };
    std::fs::create_dir(&f.at).unwrap();
    std::fs::write(f.at.join("mine"), b"mine").unwrap();
    f.on(true);
    assert_eq!((status()["mounted"].clone(), status()["problem"].clone()), (false.into(), "not-empty".into()));
    assert_eq!(names(&f.at), ["mine"]);
}

// many readers at once, and locks between them: nothing hangs, and nothing is
// read that is not the file
#[test]
fn locks_among_many_readers() {
    let Some(f) = Folder::new() else { return };
    let bytes = Arc::new(big(9 << 20));
    save(&f.d, "f", &bytes);
    f.on(true);
    let path = f.at.join("Files/f");
    let end = Instant::now() + Duration::from_secs(4);
    let readers: Vec<_> = (0..4).map(|i| {
        let (path, bytes) = (path.clone(), bytes.clone());
        std::thread::spawn(move || {
            let (mut at, mut read) = (i * 1_000_003, 0);
            while Instant::now() < end {
                let mut b = vec![0; 70_000];
                at = (at + 777_777) % (bytes.len() - b.len());
                let r = std::fs::File::open(&path).and_then(|mut f| {
                    f.seek(SeekFrom::Start(at as u64))?;
                    f.read_exact(&mut b)
                });
                if r.is_ok() {
                    assert!(b[..] == bytes[at..at + b.len()]);
                    read += 1;
                }
            }
            read
        })
    }).collect();
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(150));
        f.d.lock(Why::Asked);
        f.d.unlock(Some(PIN)).unwrap();
    }
    for r in readers {
        assert!(r.join().unwrap() > 0, "one read nothing");
    }
}

// `f` done within `most` seconds
fn soon<T: Send + 'static>(what: &str, most: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(Duration::from_secs(most)).unwrap_or_else(|_| panic!("{what} hangs"))
}

// a file on the one box alone, which no longer answers, and a sync waiting
// for it
fn no_answer() -> Option<(Folder, Arc<Slow>, Vec<u8>)> {
    let mut slow = None;
    let f = Folder::on_device(|dir| {
        let (d, s) = with_slow_box(dir);
        slow = Some(s);
        d
    })?;
    let (slow, film) = (slow.unwrap(), big(3 << 20));
    save(&f.d, "film", &film);
    save(&f.d, "d/small", b"small");
    until_whole(&f.d);
    within("not on the box", || f.d.read_copy().unwrap().plan("film").is_ok_and(|p| p.stored()));
    let cache = f.d.read_copy().unwrap().dir().join("cache");
    std::fs::rename(&cache, cache.with_file_name("cache-before")).unwrap();
    slow.hold();
    let d = f.d.clone();
    std::thread::spawn(move || d.sync_whole());
    within("no sync waits", || slow.waiting() > 0);
    f.on(true);
    Some((f, slow, film))
}

#[test]
fn a_box_that_does_not_answer_holds_up_no_listing() {
    let Some((f, slow, film)) = no_answer() else { return };
    let files = f.at.join("Files");
    let path = files.join("film");
    let reads: Vec<_> = (0..20).map(|_| {
        let p = path.clone();
        std::thread::spawn(move || std::fs::read(p))
    }).collect();
    std::thread::sleep(Duration::from_millis(300));
    let (at, began) = (files, Instant::now());
    let seen = soon("a listing", 10, move || (names(&at), names(&at.join("d")), std::fs::metadata(at.join("film")).unwrap().len()));
    assert_eq!(seen, (vec!["d".into(), "film".into()], vec!["small".into()], film.len() as u64));
    assert!(began.elapsed() < Duration::from_secs(1), "a listing took {:?}", began.elapsed());
    for r in reads {
        assert_eq!(code(soon("a read", 20, move || r.join().unwrap())), Some(libc::EIO), "a read gives up");
    }
    slow.release();
    within("not read once the box is back", || std::fs::read(&path).is_ok_and(|b| b == film));
}

#[test]
fn it_goes_while_a_read_hangs() {
    let Some((f, slow, _)) = no_answer() else { return };
    let path = f.at.join("Files/film");
    let read = std::thread::spawn(move || std::fs::read(path));
    within("no read waits", || slow.waiting() > 1);
    let (at, d) = (f.at.clone(), f.d.clone());
    soon("turning it off", 10, move || {
        d.set_setting("drive", &false.into()).unwrap();
        crate::switched(&d);
        assert!(names(&at).is_empty());
    });
    assert!(soon("the read", 10, move || read.join().unwrap()).is_err());
    f.on(true);
    assert_eq!(names(&f.at), ["Files"], "there again at once");
    slow.release();
}

// the process `a_dead_mount_is_taken_away` starts and kills
#[test]
fn mounts_until_killed() {
    let Some(at) = std::env::var_os("FILES_MOUNT_AT").map(PathBuf::from) else { return };
    crate::register();
    let d = alone(&at.with_file_name("killed"));
    let _s = mount(&Arc::new(Fs::new(&d)), &at, false).unwrap();
    std::fs::write(at.with_file_name("mounted"), b"").unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn a_dead_mount_is_taken_away() {
    let Some(f) = Folder::new() else { return };
    save(&f.d, "f", b"here");
    std::fs::create_dir(&f.at).unwrap();
    let mut other = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "folder_test::mounts_until_killed"])
        .env("FILES_MOUNT_AT", &f.at)
        .spawn()
        .unwrap();
    within("the other never mounted", || f.at.with_file_name("mounted").exists());
    assert_eq!(names(&f.at), ["Files"]);
    other.kill().unwrap();
    other.wait().unwrap();
    within("no dead mount", || code(std::fs::read_dir(&f.at)) == Some(libc::ENOTCONN));
    f.on(true);
    assert_eq!((status()["problem"].clone(), std::fs::read(f.at.join("Files/f")).unwrap()), (serde_json::Value::Null, b"here".to_vec()));
}

// where the folder is mounted by hand (no switch): the pieces by themselves
#[test]
fn a_mount_ends_with_what_holds_it() {
    let Some(f) = Folder::new() else { return };
    let at = f.at.with_file_name("other");
    std::fs::create_dir(&at).unwrap();
    let s = mount(&Arc::new(Fs::new(&f.d)), &at, true).unwrap();
    assert_eq!(names(&at), ["Files"]);
    s.umount_and_join().unwrap();
    assert!(names(&at).is_empty());
    forget();
}
