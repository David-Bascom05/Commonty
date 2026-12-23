//! A box's own bucket: written with a limited key, read by anyone when open,
//! and still there, whole, after a restart.

use commonty_buckets::client::{Remote, Want};
use commonty_buckets::kept::{self, id_of, Open};
use commonty_buckets::local::May;
use commonty_buckets::store::{Expect, Object, Store};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn serve(kept: &kept::Kept, open: Option<Open>) -> (tokio::runtime::Runtime, String) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let app = kept.router(open);
    runtime.spawn(async move { axum::serve(listener, app).await.unwrap() });
    (runtime, endpoint)
}

fn open(month_bytes: u64) -> Option<Open> {
    Some(Open { bucket: "ci-cache".into(), month_bytes, at_once: 4 })
}

#[test]
fn written_with_a_key_read_by_anyone_and_kept_over_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let file = dir.path().join("file");
    std::fs::write(&file, &data).unwrap();
    let name = hex::encode(Sha256::digest(&data));
    let want = || Want { sha256: Some(name.clone()), floor: 0, ..Want::default() };
    let at = format!("sha256/{name}");

    let box_ = kept::open(&state).unwrap();
    box_.local.add_bucket("ci-cache", id_of("ci-cache")).unwrap();
    box_.local.add_bucket("private", id_of("private")).unwrap();
    let key = box_.local.make_key("ci", "ci-cache", "", May::Everything, 3600, 1 << 20, now).unwrap();
    drop(box_);

    let box_ = kept::open(&state).unwrap();
    let (runtime, endpoint) = serve(&box_, open(0));
    let writer = Remote::new(&endpoint, Some((key.id.clone(), key.secret.clone()))).unwrap();
    let anyone = Remote::new(&endpoint, None).unwrap();
    let back = dir.path().join("back");
    assert!(anyone.put("ci-cache", &at, &file).is_err(), "writing takes a key");
    writer.put("ci-cache", &at, &file).unwrap();
    assert!(writer.put("private", &at, &file).is_err(), "the key is for one bucket");
    assert_eq!(anyone.get("ci-cache", &at, &back, &want()).unwrap(), data.len() as u64);
    assert!(anyone.list("ci-cache", "").is_err(), "no listing without a key");
    assert!(anyone.get("private", &at, &back, &want()).unwrap_err().contains("403"));
    assert!(anyone.get("ci-cache", "sha256/none", &back, &want()).unwrap_err().contains("404"));
    drop(runtime);
    drop(box_);

    // restarted: the file and the key are there; a month's cap stops reads
    let box_ = kept::open(&state).unwrap();
    let (_runtime, endpoint) = serve(&box_, open(data.len() as u64 * 2 - 1));
    let anyone = Remote::new(&endpoint, None).unwrap();
    anyone.get("ci-cache", &at, &back, &want()).unwrap();
    assert!(anyone.get("ci-cache", &at, &back, &want()).unwrap_err().contains("503"));
    let writer = Remote::new(&endpoint, Some((key.id, key.secret))).unwrap();
    assert_eq!(writer.prune("ci-cache", "", None, Some(0)).unwrap(), [at]);
    assert_eq!(std::fs::read_dir(state.join("data")).unwrap().count(), 0, "deleted frees the disk");
}

fn object(data: &[u8]) -> Object {
    Object { data: Arc::new(data.into()), etag: hex::encode(Sha256::digest(data)), modified: 1, headers: Default::default(), writer: "k".into() }
}

#[test]
fn an_interrupted_write_leaves_the_old_object_and_no_litter() {
    let dir = tempfile::tempdir().unwrap();
    let bucket = [7; 32];
    let disk = commonty_buckets::disk::Disk::open(dir.path()).unwrap();
    assert!(disk.put(&bucket, "a", object(b"one"), &Expect::Absent).unwrap());
    assert!(!disk.put(&bucket, "a", object(b"two"), &Expect::Absent).unwrap(), "it is there");
    assert!(disk.put(&bucket, "a", object(b"three"), &Expect::Etag(object(b"one").etag)).unwrap());
    assert_eq!(std::fs::read_dir(dir.path().join("data")).unwrap().count(), 1, "the old bytes are gone");
    drop(disk);
    // bytes written and never named, and a name half written
    std::fs::write(dir.path().join("data/orphan"), b"x").unwrap();
    std::fs::write(dir.path().join("names/half.partial"), b"{").unwrap();
    let disk = commonty_buckets::disk::Disk::open(dir.path()).unwrap();
    assert_eq!(*disk.get(&bucket, "a").unwrap().unwrap().data, b"three");
    assert_eq!(disk.stored_by("k").unwrap(), 5);
    for litter in ["data/orphan", "names/half.partial"] {
        assert!(!dir.path().join(litter).exists(), "{litter}");
    }
}
