//! What an import promises the app: every file found comes, in a steady
//! order and with its source's record when there is one; Ente's records and
//! dump open only with the owner's key, and a wrong key or damaged input is
//! an error, never an empty library or a panic.
use commonty_photos_import::{ente, plan, secretstream};
use std::path::{Path, PathBuf};

const RESULTS: &[u8] = include_bytes!("ente-results.jsonl");
const DUMP: &[u8] = include_bytes!("ente-dump.sql");
const OWNER: &str = "1000000000000001";

fn write(p: &Path, b: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b).unwrap();
}

#[test]
fn files_come_sorted_with_hidden_ones_left_out() {
    let d = tempfile::tempdir().unwrap();
    for n in ["b/2.jpg", "a/1.jpg", "c.jpg", ".hidden/x.jpg", "a/.DS_Store"] { write(&d.path().join(n), n.as_bytes()); }
    let got = plan::files(&[d.path().to_path_buf()]).unwrap();
    let rel: Vec<_> = got.iter().map(|p| p.strip_prefix(d.path()).unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(rel, ["a/1.jpg", "b/2.jpg", "c.jpg"]);
    assert!(plan::files(&[d.path().join("missing")]).is_err());
}

#[test]
fn a_files_hash_is_its_sha256_in_hex() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("abc");
    write(&p, b"abc");
    assert_eq!(plan::sha256(&p).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

#[test]
fn rescue_records_are_keyed_by_hash_with_times_in_seconds() {
    let m = ente::manifest(RESULTS).unwrap();
    let r = &m["23f3cc85d36cf7266f1b796aa9cfe6930e0f9458d646f18e31ccdf9d0b843a1f"];
    assert_eq!((r.file_id.as_str(), r.title.as_str(), r.taken), ("5001", "IMG_0001.JPG", Some(1_665_117_712)));
    // one bad line spoils the manifest: never a silent gap
    let mut bad = RESULTS.to_vec();
    bad.extend_from_slice(b"{\"file_id\": 7\n");
    assert!(ente::manifest(&bad).is_err());
}

#[test]
fn a_file_with_no_record_still_comes_with_its_own_name() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("stray.png"), b"no record of this");
    let found = plan::ente(&[d.path().to_path_buf()], &ente::manifest(RESULTS).unwrap(), None).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].name.as_str(), found[0].taken, found[0].from.as_str()), ("stray.png", None, "Imported from Ente"));
}

#[test]
fn the_dump_opens_only_with_the_owners_master_key() {
    let o = ente::open(DUMP, OWNER, &[9; 32]).unwrap();
    assert!(o.favourites.contains("5001"));
    assert!(ente::open(DUMP, OWNER, &[8; 32]).is_err(), "a wrong key is refused, not an empty library");
    assert!(ente::open(DUMP, OWNER, &[9; 16]).is_err());
}

#[test]
fn takeout_year_folders_are_not_albums_but_other_folders_are() {
    let d = tempfile::tempdir().unwrap();
    let t: PathBuf = d.path().join("Google Photos");
    write(&t.join("Photos from 2020/a.jpg"), b"a");
    write(&t.join("Beach/b.jpg"), b"b");
    write(&t.join("Beach/b.jpg.json"), b"{ broken");
    let f = plan::takeout(&t).unwrap();
    assert_eq!(f.len(), 2, "a broken sidecar never drops its photo");
    let a = f.iter().find(|x| x.name == "a.jpg").unwrap();
    let b = f.iter().find(|x| x.name == "b.jpg").unwrap();
    assert!(a.albums.is_empty());
    assert_eq!(b.albums, ["Beach"]);
    assert_eq!(b.from, "Imported from Google Takeout");
}

#[test]
fn a_sealed_stream_refuses_short_or_forged_input() {
    let key = [3; 32];
    assert!(secretstream::Pull::new(&key, &[0; secretstream::HEADER - 1]).is_err());
    for sealed in [&[][..], &[0; secretstream::ABYTES - 1], &[0; 64]] {
        assert!(secretstream::open_one(&key, &[0; secretstream::HEADER], sealed).is_err());
    }
}
