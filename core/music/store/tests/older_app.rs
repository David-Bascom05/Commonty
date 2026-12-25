//! Members update their devices at different times: the released app, on
//! another device of the same person, leaves the records it does not know
//! (`music/p/folders`, `music/p/saved`) as they are.
//!
//! The other device is the released app's own code, built from its commit
//! (older_app/README.md says how) and named by COMMONTY_OLDER_APP. Each step
//! is one start of it, over one box on disk.
use commonty_music_core::rights::{Rights, Standing};
use commonty_music_core::access::Library;
use commonty_music_store::mine::Record;
use commonty_music_store::{Blobs, Mine, Music};
use commonty_storage::boxes::DirStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, show_version, Client};
use commonty_storage::merged;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

const RECORDS: [&str; 2] = ["music/p/folders", "music/p/saved"];

// this device's storage, as the app's Store is
struct Own(Mutex<Client>);
impl Own {
    fn client(&self) -> std::sync::MutexGuard<'_, Client> { self.0.lock().unwrap() }
    fn sync(&self) { self.client().sync().unwrap(); }
    // each record's version and bytes, and that it is one version, not two
    fn records(&self) -> BTreeMap<String, (String, String)> {
        let c = self.client();
        RECORDS.iter().map(|n| {
            assert_eq!(c.heads_of(n).len(), 1, "{n}");
            (n.to_string(), (show_version(&c.resolve(n).unwrap().id), String::from_utf8(c.get(n).unwrap()).unwrap()))
        }).collect()
    }
}
impl Blobs for Own {
    fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.client().get(n).map_err(|e| e.to_string()) }
    fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { self.client().put(n, b).map(drop).map_err(|e| e.to_string()) }
    fn delete(&self, n: &str) -> Result<(), String> { self.client().delete(n).map_err(|e| e.to_string()) }
    fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.client().list().into_iter().filter(|l| l.name.starts_with(p)).map(|l| (l.name, show_version(&l.version))).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
    fn update(&self, n: &str, join: merged::Join, change: &mut merged::Change) -> Result<Option<Vec<u8>>, String> { merged::update(&mut self.client(), n, join, change) }
}

fn older(app: &str, at: &Path, step: &[&str]) -> Value {
    let out = Command::new(app).arg(at.join("older")).arg(at.join("box")).args(step).env("HOME", at).output().unwrap();
    assert!(out.status.success(), "{step:?}: {}", String::from_utf8_lossy(&out.stderr));
    let said = String::from_utf8(out.stdout).unwrap();
    serde_json::from_str(said.lines().last().unwrap()).unwrap()
}

fn open(at: &Path) -> Music { Music::open(at, [1; 32], [2; 32], [9; 32], "me", Library::Personal("me".into()), "me").unwrap() }
fn none(_: &str, _: u64) -> Standing { Standing { role: None, rung: None, rights: Rights::default() } }
fn record(id: &str, title: &str, at: i64, removed: bool) -> Record { Record { source: "archive".into(), id: id.into(), title: title.into(), by: "Kite Assembly".into(), cover: true, at, removed } }
fn same(there: &Value, ours: &BTreeMap<String, (String, String)>, when: &str) {
    for (n, (version, text)) in ours {
        let r = &there["music"][n];
        assert_eq!((r["heads"].as_u64(), r["version"].as_str(), r["text"].as_str()), (Some(1), Some(version.as_str()), Some(text.as_str())), "{n}, {when}");
    }
}

#[test]
#[ignore = "needs the released app's program: COMMONTY_OLDER_APP (older_app/README.md)"]
fn the_released_app_leaves_the_folders_and_saved_records_as_they_are() {
    let app = std::env::var("COMMONTY_OLDER_APP").expect("COMMONTY_OLDER_APP, the released app's program");
    let tmp = tempfile::tempdir().unwrap();
    let at = tmp.path();
    let set_up = older(&app, at, &["set-up"]);
    let path = std::fs::canonicalize(at.join("box")).unwrap();
    let place = BoxRec { place: set_up["place"].as_str().unwrap().parse().unwrap(), path: path.to_string_lossy().into_owned(), region: "r".into(), home: "h".into(), name: "box".into() };

    // this app joins the account as its second device
    let store = || Arc::new(DirStore::open(&path).unwrap());
    let code = request_join(&at.join("newer"), "newer", store(), &place).unwrap();
    older(&app, at, &["approve", &code]);
    let (c, _) = finish_join(&at.join("newer"), store()).unwrap();
    let own = Own(Mutex::new(c));
    own.sync();
    assert_eq!(own.client().get("notes.txt").unwrap(), b"one", "the two are one account");

    // folders, a playlist in one, a record saved and one taken away: each file written more than once
    let mine = Mine(&own);
    let mut m = open(&at.join("cache"));
    let p = Music::new_playlist("Sunday", 100).unwrap();
    let id = p.id.clone();
    m.save_playlist(&mine, p).unwrap();
    let quiet = m.add_folder(&mine, "Quiet", 100).unwrap();
    m.add_folder(&mine, "Loud", 101).unwrap();
    m.place_playlist(&mine, &id, Some(&quiet), 102).unwrap();
    m.save_record(&mine, record("r1", "Relay", 100, false)).unwrap();
    m.save_record(&mine, record("r2", "Fence Line", 200, false)).unwrap();
    m.save_record(&mine, record("r2", "Fence Line", 300, true)).unwrap();
    own.client().save().unwrap();
    own.sync();
    let wrote = own.records();

    // the released app: starts, syncs, its person changes and deletes files of their own, it
    // thins history, repairs and frees on and on, locks and unlocks; then starts once more
    let used = older(&app, at, &["use"]);
    same(&used, &wrote, "after a day's use and its clean-up");
    // storage frees nothing before each device has seen it marked: this one looks, the other goes on
    own.sync();
    let ours = own.client().gc().unwrap().deleted as u64;
    let freed = older(&app, at, &["use"]);
    same(&freed, &wrote, "after the older versions were freed");
    let sum = |v: &Value, what: &str| v["cleaned"].as_array().unwrap().iter().map(|c| c[what].as_u64().unwrap()).sum::<u64>();
    let done = (sum(&used, "thinned"), sum(&used, "repacked"), sum(&used, "deleted") + ours + sum(&freed, "deleted"));
    assert!(done.0 > 0 && done.1 > 0 && done.2 > 0, "the older versions were let go, what is kept moved, the rest freed: {done:?}");
    let looked = older(&app, at, &["look"]);
    same(&looked, &wrote, "after a new start");
    println!("versions let go, bundles moved, bundles freed: {done:?}");
    println!("the released app's Files lists: {}", looked["files"]);

    // this app takes in what the other did and finds the same versions, byte for byte
    own.sync();
    let notes = own.client().get("notes.txt").unwrap();
    let plan = own.client().get("trips/plan.txt");
    assert!(notes == b"two" && plan.is_err(), "the other device's own changes came");
    assert_eq!(own.records(), wrote);
    let mut again = open(&at.join("another cache"));
    again.refresh(&own, &mine, &none, 1000).unwrap();
    assert_eq!((again.folders(), again.saved()), (m.folders(), m.saved()));
    assert_eq!((again.folders().of(&id), again.folders().active().count()), (Some(quiet.as_str()), 2));
    assert_eq!(again.saved().active().iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["r1"]);

    // so does a new device, which has them from the box alone
    let code = request_join(&at.join("third"), "third", store(), &place).unwrap();
    older(&app, at, &["approve", &code]);
    let third = Own(Mutex::new(finish_join(&at.join("third"), store()).unwrap().0));
    third.sync();
    assert_eq!(third.records(), wrote);

    // and goes on writing them, which the released app takes in as it is
    again.name_folder(&mine, &quiet, "Very quiet", false, 2000).unwrap();
    again.save_record(&mine, record("r3", "Mango Season", 2000, false)).unwrap();
    own.client().save().unwrap();
    own.sync();
    same(&older(&app, at, &["look"]), &own.records(), "after the newer app wrote again");

    // that a loss would be seen here: a member who deletes one by hand in the released app's Files
    let gone = older(&app, at, &["delete", RECORDS[1]]);
    assert!(gone["music"].get(RECORDS[1]).is_none());
    own.sync();
    assert!(own.client().get(RECORDS[1]).is_err() && own.client().get(RECORDS[0]).is_ok());
}
