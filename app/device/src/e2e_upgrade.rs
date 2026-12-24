//! Data folders every release wrote, opened by this one, and then by 0.13
//! again: the account is there and the PIN opens it, both ways
//! (docs/design/testing/updates-os.md).
//!
//! `tests/data/releases/0.N` is what release app-v0.N wrote at sign-up
//! (`data`), the admin key it was made under, and the users log as its
//! service answered then (`log.json`); `write.md` there says how a new
//! release's is made. A folder is never rewritten to make this pass: the app
//! has to read it.
//!
//! Going back needs 0.13's own code: `back.sh` there builds it from its tag
//! and runs this test with it (COMMONTY_APP_BACK).
use crate::device::Device;
use crate::signin::Config;
use crate::testing::{commonty, pin, ssh_key, typed_groups, World, PIN};
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::SignIn;
use commonty_app_core::lock::Why;
use commonty_app_keystore::FileStore;
use zeroize::Zeroizing;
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
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        },
        None,
        None,
    );
    (tmp, d)
}

/// Signed in, unlocks, and with the service's answer the account is there
fn opens(name: &str, d: &Device, answers: bool) {
    assert_eq!(d.status().username.as_deref(), Some("david"), "{name}: signed out by the update");
    d.unlock(Some(PIN)).unwrap_or_else(|e| panic!("{name}: does not unlock: {e}"));
    let s = d.status();
    assert!(s.unlocked, "{name}");
    // releases before 0.13 kept no users log: nothing to show of the account
    // until the service has answered
    if answers {
        let account = s.account.unwrap_or_else(|| panic!("{name}: the account is gone"));
        assert_eq!(account.username, "david", "{name}");
        assert_eq!(account.ways.len(), 1, "{name}: its way in");
        assert!(account.admin, "{name}");
    }
}

/// What someone signing up with this build writes, as the stored ones were
/// (tests/data/releases/write.md)
fn written_now(into: &Path) {
    use commonty_accounts::transport::Transport as _;
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    // the stored folders' fleet key, so one `Config` opens them all
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World {
        url: url.clone(),
        owner,
        admins: vec![admin_public.clone()],
        boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")),
        tmp,
    };
    let made = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = made.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let d = w.device("laptop");
    d.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    let shown = d.sign_in(&SignIn::Prepare).unwrap();
    d.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed_groups(&shown).to_string()) }).unwrap();
    let log = Http::new(&url).call("GET", "/v1/log?from=0&limit=1000&fresh=1", b"").unwrap();
    d.lock(Why::Asked);
    drop(d);
    copy(&w.tmp.path().join("laptop"), &into.join("data"));
    std::fs::write(into.join("log.json"), &log.body).unwrap();
    std::fs::write(into.join("admin.pub"), format!("{admin_public}\n")).unwrap();
}

/// 0.13 on a folder this build has used: `back` is its opener (open.rs there)
fn goes_back(back: &str, name: &str, data: &Path, release: &Path, answers: bool) {
    let mut opener = std::process::Command::new(back);
    opener
        .args(["--exact", "e2e::open_data_folder", "--nocapture"])
        .env("OPEN_DATA", data)
        .env("OPEN_ADMIN", release.join("admin.pub"));
    if answers {
        opener.env("OPEN_LOG", release.join("log.json"));
    }
    let out = opener.output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.contains("OPENED david"),
        "{name}: 0.13 does not open it after this build has:\n{said}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn every_releases_data_folder_opens_and_goes_back() {
    let releases = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/releases");
    let mut folders: Vec<_> = std::fs::read_dir(&releases)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    let mut names: Vec<String> = folders.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    names.sort_by_key(|n| n[2..].parse::<u32>().unwrap());
    let released: Vec<String> = (2..=13).map(|n| format!("0.{n}")).collect();
    assert_eq!(names, released, "a folder for every release");
    let now = tempfile::tempdir().unwrap();
    written_now(now.path());
    folders.push(now.path().to_path_buf());
    let back = std::env::var("COMMONTY_APP_BACK").ok();
    if back.is_none() {
        eprintln!("going back to 0.13 is not checked here: tests/data/releases/back.sh");
    }
    for release in folders {
        let name = release.display().to_string();
        let log = serde_json::from_slice(&std::fs::read(release.join("log.json")).unwrap()).unwrap();
        for service in [None, Some(log)] {
            let answers = service.is_some();
            let (tmp, d) = updated(&release, service);
            opens(&name, &d, answers);
            d.lock(Why::Asked);
            drop(d);
            if let Some(back) = &back {
                goes_back(back, &name, &tmp.path().join("laptop"), &release, answers);
            }
        }
    }
}
