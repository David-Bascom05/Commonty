// A device's catalog on a box carries a revision (server.rs, put_catalog): a
// folder put back from an older copy takes the newer one in and goes on

use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore, Scoped};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage_net::remote::{RemoteStore, Route};
use commonty_storage_net::config::place_id;
use commonty_storage_net::server::PieceServer;
use ed25519_dalek::SigningKey;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

struct Served {
    key: [u8; 32],
    url: String,
    disk: Arc<DirStore>,
}

fn serve(rt: &tokio::runtime::Runtime, dir: &Path, i: u8, owner: [u8; 32]) -> Served {
    let key = SigningKey::from_bytes(&[i + 1; 32]);
    let disk = Arc::new(DirStore::create_local(&dir.join(format!("box{i}"))).unwrap());
    let server = Arc::new(PieceServer::new(disk.clone(), key.clone(), &[owner], &[], &[], 1 << 30));
    server.restarted_at(0);
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let public = key.verifying_key().to_bytes();
    let handle = move |frame: &[u8]| server.handle(frame);
    rt.spawn(commonty_storage_net::noise::serve_with(listener, key, Arc::new(handle), commonty_storage_net::resource::per_server()));
    Served { key: public, url, disk }
}

fn attach(c: &mut Client, boxes: &[Served]) {
    let owner = c.owner();
    for (i, b) in boxes.iter().enumerate() {
        let store = RemoteStore::new(b.key, c.access().signer, vec![Route::Direct(b.url.clone())]);
        c.attach(place_id(&b.key), "r", &format!("home{i}"), &format!("box{i}"), Arc::new(Scoped::new(Arc::new(store), &owner)));
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let to = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

fn names(c: &Client) -> Vec<String> {
    let mut n: Vec<String> = c.list().into_iter().map(|f| f.name).collect();
    n.sort();
    n
}

fn new_device(dir: &Path, keys: &Keys, boxes: &[Served]) -> Vec<String> {
    let mut c = Client::create(dir, "new", Keys::from_master(*keys.master())).unwrap();
    attach(&mut c, boxes);
    c.sync().unwrap();
    names(&c)
}

#[test]
fn a_folder_put_back_from_an_older_copy_takes_in_what_a_box_has_and_goes_on() {
    let dir = TempDir::new().unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let keys = Keys::generate().unwrap();
    let boxes: Vec<Served> = (0..3).map(|i| serve(&rt, dir.path(), i, keys.owner())).collect();
    let (at, old) = (dir.path().join("device"), dir.path().join("old"));
    let mut c = Client::create(&at, "laptop", Keys::from_master(*keys.master())).unwrap();
    attach(&mut c, &boxes);
    c.put("a", b"first").unwrap();
    c.sync().unwrap();
    copy(&at, &old);
    c.put("b", b"second").unwrap();
    c.sync().unwrap();
    drop(c);
    std::fs::remove_dir_all(&at).unwrap();
    copy(&old, &at);

    let mut c = Client::open(&at).unwrap();
    attach(&mut c, &boxes);
    // refused, it takes in what the box holds; then it goes on as before.
    // (A save made here before that is numbered as one the box already has:
    // renumbering those is not this test's)
    c.sync().unwrap();
    assert_eq!(names(&c), ["a", "b"]);
    c.put("c", b"third").unwrap();
    c.sync().unwrap();
    assert_eq!(names(&c), ["a", "b", "c"]);
    assert_eq!(new_device(&dir.path().join("new"), &keys, &boxes), ["a", "b", "c"]);
}

#[test]
fn a_box_with_a_newer_catalog_that_does_not_open_has_not_taken_this_one() {
    let dir = TempDir::new().unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let keys = Keys::generate().unwrap();
    let boxes: Vec<Served> = (0..3).map(|i| serve(&rt, dir.path(), i, keys.owner())).collect();
    let mut c = Client::create(&dir.path().join("device"), "laptop", Keys::from_master(*keys.master())).unwrap();
    attach(&mut c, &boxes);
    c.put("a", b"first").unwrap();
    c.sync().unwrap();
    // box 0 is written under a revision far ahead, with bytes no key opens
    let prefix = owner_prefix(&c.owner());
    let index = boxes[0].disk.list(&format!("{prefix}index/")).unwrap();
    let inner = index.iter().filter_map(|n| n.strip_prefix(&prefix).or(Some(n))).find(|n| !n.contains('.')).unwrap().to_owned();
    let inner = if inner.starts_with("index/") { inner } else { format!("index/{inner}") };
    let mine = format!("{prefix}{inner}");
    let store = RemoteStore::new(boxes[0].key, c.access().signer, vec![Route::Direct(boxes[0].url.clone())]);
    Scoped::new(Arc::new(store), &c.owner()).put_catalog(&inner, b"not a catalog", (u64::MAX, u64::MAX)).unwrap();

    c.put("b", b"second").unwrap();
    c.sync().unwrap();
    assert_eq!(boxes[0].disk.get(&mine).unwrap(), b"not a catalog");
    assert_ne!(boxes[1].disk.get(&mine).unwrap(), boxes[0].disk.get(&mine).unwrap());
    assert_eq!(new_device(&dir.path().join("new"), &keys, &boxes), ["a", "b"]);
}
