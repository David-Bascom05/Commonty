//! A folder someone had used with 0.12 and 0.13, opened by this build:
//! everything is still there (docs/design/testing/updates-os.md).
//!
//! `tests/data/used/0.N` was made by app-v0.N itself (`used.rs` there): its
//! data folder, the box it saved to, the photos it was importing, and in
//! `expect.json` what it held. The box's path is kept in the sealed catalog,
//! so both are put at the path they were made at.
use crate::prelude::*;
use commonty_accounts::transport::{Answer, Transport};
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_keystore::FileStore;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The users service as the release left it
struct Log(Value);

impl Transport for Log {
    fn call(&self, method: &str, path: &str, _: &[u8]) -> Result<Answer, String> {
        let from = path.strip_prefix("/v1/log?from=").and_then(|q| q.split('&').next()?.parse::<usize>().ok());
        let ("GET", Some(from)) = (method, from) else {
            return Err("connection refused".into());
        };
        let mut log = self.0.clone();
        let entries = log["entries"].as_array_mut().unwrap();
        entries.drain(..from.min(entries.len()));
        Ok(Answer { status: 200, body: log.to_string().into_bytes() })
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

fn json_of(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

fn open(release: &Path, root: &Path) -> Device {
    let dir = root.join("data");
    let admin = std::fs::read_to_string(release.join("admin.pub")).unwrap().trim().to_string();
    let d = Device::with_parts(
        &dir,
        Box::new(FileStore::new(dir.join("keys"))),
        Config {
            transport: Arc::new(Log(json_of(&release.join("log.json")))),
            owner: Some([3; 32]),
            admins: vec![admin],
            boxes: vec![],
            mail_url: None,
            mail_keys: vec![],
            names_key: None,
            users_url: None,
            storage_url: None,
            storage_key: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        },
        None,
        None,
    );
    d.unlock(Some(commonty_app_device::testing::PIN)).unwrap_or_else(|e| panic!("{}: does not unlock: {e}", release.display()));
    d.with_client_mut(|c| c.take_inbox().map(|_| ()).map_err(|e| e.to_string())).unwrap();
    d
}

fn files(d: &Device, names: &BTreeMap<String, String>, when: &str) {
    for (name, hash) in names {
        let bytes = d.with_client_mut(|c| c.get(name).map_err(|e| e.to_string())).unwrap_or_else(|e| panic!("{when}: {name}: {e}"));
        assert_eq!(&blake3::hash(&bytes).to_hex().to_string(), hash, "{when}: {name}");
    }
}

/// Every picture in the library: its name and the hash of its original
fn pictures(d: &Device) -> Vec<(String, String)> {
    let ask = |v: Value| d.photos(&v).unwrap();
    ask(json!({ "do": "open", "view": "timeline" }));
    let mut all = Vec::new();
    for m in ask(json!({ "do": "summary" })).as_array().unwrap() {
        for e in ask(json!({ "do": "month", "month": m["month"] })).as_array().unwrap() {
            let (name, bytes) = d.photos_original(&json!({ "id": e["id"] })).unwrap();
            all.push((name, blake3::hash(&bytes).to_hex().to_string()));
        }
    }
    all.sort();
    all
}

/// The stored files of photos, tiles apart, each with its version
fn photos(d: &Device) -> BTreeMap<String, String> {
    d.with_client(|c| Ok(c.list_under("photos/"))).unwrap().into_iter().filter(|l| !l.name.starts_with("photos/p/")).map(|l| (l.name.clone(), format!("{:?}", l.version))).collect()
}

fn summer(d: &Device) -> u64 {
    let albums = d.photos(&json!({ "do": "albums" })).unwrap();
    albums.as_array().unwrap().iter().find(|a| a["name"] == "Summer trip").and_then(|a| a["count"].as_u64()).unwrap_or(0)
}

#[test]
fn a_used_folder_from_012_and_013_keeps_every_file() {
    crate::register();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/used");
    for version in ["0.12", "0.13"] {
        let release = data.join(version);
        let expect = json_of(&release.join("expect.json"));
        let root = PathBuf::from("/tmp/commonty-used").join(version);
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        for part in ["data", "box", "source"] {
            copy(&release.join(part), &root.join(part));
        }
        // an empty folder is not kept in git: the box needs its own
        std::fs::create_dir_all(root.join("box/tmp")).unwrap();
        // the unfinished import takes a source only as it was
        for (name, secs) in expect["waiting"].as_object().unwrap() {
            let file = std::fs::File::options().write(true).open(root.join("source/Takeout/Trip").join(name)).unwrap();
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs.as_u64().unwrap())).unwrap();
        }
        let names: BTreeMap<String, String> = serde_json::from_value(expect["files"].clone()).unwrap();
        let d = open(&release, &root);
        let s = d.status();
        assert!(s.unlocked && s.username.as_deref() == Some("david"), "{version}: signed out");
        assert_eq!(s.account.map(|a| a.username).as_deref(), Some("david"), "{version}: the account");
        let settings = serde_json::to_value(d.settings()).unwrap();
        for (key, was) in expect["settings"].as_object().unwrap() {
            assert_eq!(&settings[key], was, "{version}: setting {key}");
        }
        files(&d, &names, version);
        // what those versions wrote of photos is not read: the library is empty,
        // and every file of it is still stored, whatever this version does
        assert_eq!(pictures(&d), [], "{version}: the pictures");
        let old = photos(&d);
        assert!(["photos/o/", "photos/e/"].iter().all(|f| old.keys().any(|n| n.starts_with(f))), "{version}: {:?}", old.keys());

        // the import goes on: 0.13 kept a list of what was left, 0.12 kept
        // none and is asked again for the same folder
        if version == "0.13" {
            assert_eq!(d.photos_pending(), 6, "{version}: the unfinished import is not listed");
            d.photos_resume();
        } else {
            d.photos_import_picked("takeout", vec![root.join("source/Takeout")]);
            let found = d.photos_import_plan("takeout", None).unwrap();
            d.photos_import_run(found);
        }
        let state = d.photos_import_state();
        assert_eq!(d.photos_pending(), 0, "{version}: {state}");
        assert_eq!(state["failed"].as_u64(), Some(0), "{version}: {state}");
        let after = pictures(&d);
        assert_eq!(after.len(), 6, "{version}: each picture once: {after:?}");
        let now = photos(&d);
        assert!(old.iter().all(|(n, v)| now.get(n) == Some(v)), "{version}: a file of the old library was changed");
        // the album holds them all, those brought in before the stop too
        assert_eq!(summer(&d), 6, "{version}: the album");

        // all of it on the box: sent, then read with this device's copies gone
        d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
        d.lock(commonty_app_core::lock::Why::Asked);
        drop(d);
        std::fs::remove_dir_all(root.join("data/commonty/cache")).unwrap();
        let _ = std::fs::remove_dir_all(root.join("data/photos/cache"));
        let d = open(&release, &root);
        files(&d, &names, &format!("{version}, from the box"));
        assert_eq!(pictures(&d), after, "{version}: the pictures, from the box");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
