//! Data folders the last releases wrote, opened by this one: the account is
//! there and the PIN opens it (docs/design/testing/updates-os.md).
//!
//! `tests/data/releases/0.N` is what release app-v0.N wrote at sign-up
//! (`data`), the admin key it was made under, and the users log as its
//! service answered then (`log.json`); `write.md` there says how a new
//! release's is made. A folder is never rewritten to make this pass: the app
//! has to read it.
use crate::device::Device;
use crate::signin::Config;
use crate::testing::PIN;
use commonty_accounts::transport::{Answer, Transport};
use commonty_app_keystore::FileStore;
use std::path::Path;
use std::sync::Arc;

/// The users service as the release left it, or away
struct Log(Option<serde_json::Value>);

impl Transport for Log {
    fn call(&self, method: &str, path: &str, _: &[u8]) -> Result<Answer, String> {
        let from = path.strip_prefix("/v1/log?from=").and_then(|q| q.split('&').next()?.parse::<usize>().ok());
        let (Some(mut log), "GET", Some(from)) = (self.0.clone(), method, from) else {
            return Err("connection refused".into());
        };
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

/// The release's folder, copied, as this release's app finds it
fn updated(release: &Path, service: Option<serde_json::Value>) -> (tempfile::TempDir, Device) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("laptop");
    copy(&release.join("data"), &dir);
    let admin = std::fs::read_to_string(release.join("admin.pub")).unwrap().trim().to_string();
    let d = Device::with_parts(
        &dir,
        Box::new(FileStore::new(dir.join("keys"))),
        Config {
            transport: Arc::new(Log(service)),
            owner: Some([3; 32]),
            admins: vec![admin],
            boxes: vec![],
            mail_url: None,
            mail_keys: vec![],
            names_key: None,
            users_url: None,
            storage_url: None,
            storage_key: None,
            control: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        },
        None,
        None,
    );
    (tmp, d)
}

#[test]
fn the_last_releases_data_folders_still_open() {
    let releases = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/releases");
    let mut opened = 0;
    for release in std::fs::read_dir(&releases).unwrap() {
        let release = release.unwrap().path();
        if !release.is_dir() {
            continue;
        }
        let name = release.display();
        let log = serde_json::from_slice(&std::fs::read(release.join("log.json")).unwrap()).unwrap();
        for service in [None, Some(log)] {
            let answers = service.is_some();
            let (_tmp, d) = updated(&release, service);
            assert_eq!(d.status().username.as_deref(), Some("david"), "{name}: signed out by the update");
            d.unlock(Some(PIN)).unwrap_or_else(|e| panic!("{name}: does not unlock: {e}"));
            let s = d.status();
            assert!(s.unlocked, "{name}");
            // releases before 0.13 kept no users log: nothing to show of the
            // account until the service has answered
            if answers {
                let account = s.account.unwrap_or_else(|| panic!("{name}: the account is gone"));
                assert_eq!(account.username, "david", "{name}");
                assert_eq!(account.ways.len(), 1, "{name}: its way in");
                assert!(account.admin, "{name}");
            }
        }
        opened += 1;
    }
    assert_eq!(opened, 3, "the last three releases");
}
