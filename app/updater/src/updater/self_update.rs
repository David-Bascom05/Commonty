//! An installed app updating itself (docs/design/testing/updates-os.md). The
//! "app" is this test program under an AppImage's name, its version written
//! at its end: it opens an older release's account, asks a stand-in for a
//! newer release, checks it, puts it in its own place and is started again.
//! What `app.restart()` does is done here by starting the file again.
use super::*;
use base64::Engine;
use commonty_accounts::transport::{Answer, Transport};
use commonty_app_core::release::AppIndex;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

const AS_APP: &str = "updater::self_update::as_the_installed_app";
const MARK: &str = "\ncommonty-test-version=";
const GITHUB: &str = "https://github.com";

/// The users service, away: an update must not need it to open the account
struct Away;

impl Transport for Away {
    fn call(&self, _: &str, _: &str, _: &[u8]) -> Result<Answer, String> {
        Err("connection refused".into())
    }
}

fn open(data: &Path) -> String {
    let admin = data.with_file_name("admin.pub");
    let d = Device::with_parts(
        data,
        Box::new(commonty_app_keystore::FileStore::new(data.join("keys"))),
        Config {
            transport: Arc::new(Away),
            owner: Some([3; 32]),
            admins: vec![std::fs::read_to_string(admin).unwrap().trim().to_string()],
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
    // the PIN of the data folders in app/device/tests/data/releases
    d.unlock(Some("654321")).unwrap();
    d.status().username.unwrap()
}

/// The releases both sides speak of; every request goes to the stand-in
const REPO: &str = "David-Bascom05/Commonty";

/// This process's version, as written at the end of its own file
fn own_version() -> String {
    let file = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    let tail = &file[file.len().saturating_sub(64)..];
    let tail = String::from_utf8_lossy(tail);
    tail.rsplit_once(MARK).expect("no version written").1.to_string()
}

/// The child's side: nothing unless started by the test below
#[test]
fn as_the_installed_app() {
    let Ok(data) = std::env::var("SELF_UPDATE_DATA") else { return };
    let version = own_version();
    println!("STARTED {version} {}", open(Path::new(&data)));
    let Ok(stand_in) = std::env::var("SELF_UPDATE_FROM") else { return };
    let key = std::env::var("SELF_UPDATE_KEY").unwrap();
    let mut context = tauri::test::mock_context(tauri::test::noop_assets());
    let conf: serde_json::Value = serde_json::from_str(include_str!("../../../tauri/tauri.conf.json")).unwrap();
    let mut updater = conf["plugins"]["updater"].clone();
    updater["pubkey"] = key.clone().into();
    updater["dangerousInsecureTransportProtocol"] = true.into();
    context.config_mut().plugins.0.insert("updater".into(), updater);
    context.package_info_mut().version = Version::parse(&version).unwrap().semver().parse().unwrap();
    let app = tauri::test::mock_builder().plugin(plugin()).build(context).unwrap();
    tls();
    let client = reqwest::Client::new();
    let at = move |url: &str| url.replace(GITHUB, &stand_in);
    let done = tauri::async_runtime::block_on(install(
        app.handle(),
        &client,
        &key,
        REPO,
        Version::parse(&version).unwrap(),
        &at,
    ));
    match done {
        Ok(Found::Installed(v)) => println!("INSTALLED {v}"),
        Ok(Found::Nothing(said)) => println!("NOTHING {said}"),
        Err(e) => println!("REFUSED {e}"),
    }
}

/// What the stand-in does with the package
#[derive(Clone, Copy, PartialEq)]
enum Package {
    Whole,
    /// the connection ends half way
    Cut,
    /// half of it, and then nothing: the app is stopped while it waits
    Stalls,
    /// not the bytes that were signed
    Changed,
}

struct StandIn {
    url: String,
    package: Arc<Mutex<Package>>,
    /// told when a stalling download has sent its half
    stalled: std::sync::mpsc::Receiver<()>,
}

fn answer(mut s: TcpStream, body: &[u8], send: usize) -> std::io::Result<()> {
    write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
    s.write_all(&body[..send])?;
    s.flush()
}

fn stand_in(new_app: Vec<u8>, version: &str, key: &minisign::SecretKey) -> StandIn {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let sign = |bytes: &[u8], comment: &str| {
        let sig = minisign::sign(None, key, bytes, Some(comment), None).unwrap();
        base64::engine::general_purpose::STANDARD.encode(sig.to_string())
    };
    let version = Version::parse(version).unwrap();
    let index = serde_json::to_vec(&AppIndex::new(REPO, version)).unwrap();
    let index_signature = sign(&index, "timestamp:1700000000\tfile:app.json").into_bytes();
    let signature = sign(&new_app, &format!("timestamp:1700000000\tfile:app.AppImage\tversion:{}", version.semver()));
    let platform = serde_json::json!({ "url": format!("{url}/package"), "signature": signature });
    let manifest = serde_json::to_vec(&serde_json::json!({
        "version": version.semver(),
        "platforms": { "linux-x86_64": platform, "linux-aarch64": platform }
    }))
    .unwrap();
    let package = Arc::new(Mutex::new(Package::Whole));
    let (tell, stalled) = std::sync::mpsc::channel();
    let how = package.clone();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for mut s in listener.incoming().flatten() {
            let mut request = [0u8; 4096];
            let n = s.read(&mut request).unwrap_or(0);
            let line = String::from_utf8_lossy(&request[..n]).lines().next().unwrap_or("").to_string();
            let path = line.split(' ').nth(1).unwrap_or("");
            let small = match path.rsplit('/').next() {
                Some("app.json") => Some(&index),
                Some("app.json.sig") => Some(&index_signature),
                Some("update.json") => Some(&manifest),
                _ => None,
            };
            // a reader that goes away is one of the cases
            let _ = match small {
                Some(body) => answer(s, body, body.len()),
                None if path == "/package" => {
                    let how = *how.lock().unwrap();
                    let mut body = new_app.clone();
                    if how == Package::Changed {
                        body[new_app.len() / 2] ^= 1;
                    }
                    let send = match how {
                        Package::Cut | Package::Stalls => body.len() / 2,
                        _ => body.len(),
                    };
                    if how == Package::Stalls {
                        let kept = s.try_clone().unwrap();
                        let sent = answer(s, &body, send);
                        held.push(kept);
                        let _ = tell.send(());
                        sent
                    } else {
                        answer(s, &body, send)
                    }
                }
                None => s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"),
            };
        }
    });
    StandIn { url, package, stalled }
}

struct Installed {
    image: PathBuf,
    data: PathBuf,
    from: String,
    key: String,
}

impl Installed {
    /// Started as an AppImage starts it; `file_limit` stops it dead once it
    /// writes a file longer than that, as a power cut would
    fn start(&self, update: bool, file_limit: Option<usize>) -> Child {
        // `ulimit -f` counts 512 or 1024 bytes, by the shell
        let limit = file_limit.map_or("unlimited".to_string(), |bytes| (bytes / 1024).to_string());
        let mut c = Command::new("sh");
        c.args(["-c", "ulimit -c 0; ulimit -f \"$1\"; shift; exec \"$@\"", "sh", &limit])
            .arg(&self.image)
            .args(["--exact", AS_APP, "--nocapture", "--test-threads=1"])
            .env("SELF_UPDATE_DATA", &self.data)
            .env("APPIMAGE", &self.image)
            .stdout(Stdio::piped());
        if update {
            c.env("SELF_UPDATE_FROM", &self.from).env("SELF_UPDATE_KEY", &self.key);
        }
        c.spawn().unwrap()
    }

    /// Run to its end: whether it ended well, and what it said
    fn run(&self, update: bool, file_limit: Option<usize>) -> (bool, String) {
        let out = self.start(update, file_limit).wait_with_output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// It starts, as `version`, and opens the account
    fn starts_as(&self, version: &str) {
        let (ok, said) = self.run(false, None);
        assert!(ok && said.contains(&format!("STARTED {version} david\n")), "{version}: {said}");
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

// one test: a program just written cannot be started while another thread is
// starting one, and each step goes on from the last
#[test]
fn an_installed_app_updates_itself_and_a_cut_leaves_one_that_starts() {
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("../device/tests/data/releases/0.13");
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("laptop");
    copy(&release.join("data"), &data);
    std::fs::copy(release.join("admin.pub"), tmp.path().join("admin.pub")).unwrap();

    let program = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    let version = |v: &str| [&program[..], MARK.as_bytes(), v.as_bytes()].concat();
    let (old, new) = (version("0.13"), version("0.14"));
    let image = tmp.path().join("Commonty.AppImage");
    std::fs::copy(std::env::current_exe().unwrap(), &image).unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&image)
        .unwrap()
        .write_all(&old[program.len()..])
        .unwrap();

    let keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    let server = stand_in(new.clone(), "0.14", &keys.sk);
    let mut app = Installed {
        image: image.clone(),
        data,
        from: server.url.clone(),
        key: base64::engine::general_purpose::STANDARD.encode(keys.pk.to_box().unwrap().to_string()),
    };
    let still_old = |when: &str| {
        assert!(std::fs::read(&image).unwrap() == old, "{when}: the app was touched");
        app.starts_as("0.13");
    };
    let serves = |how| *server.package.lock().unwrap() = how;
    app.starts_as("0.13");

    serves(Package::Cut);
    let (ok, said) = app.run(true, None);
    assert!(ok && said.contains("REFUSED 0.14"), "{said}");
    still_old("the download ended half way");

    serves(Package::Changed);
    let (ok, said) = app.run(true, None);
    assert!(ok && said.contains("REFUSED 0.14"), "{said}");
    still_old("other bytes than were signed");

    serves(Package::Stalls);
    let mut child = app.start(true, None);
    server.stalled.recv_timeout(Duration::from_secs(60)).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    still_old("stopped while downloading");

    // stopped dead with part of the new app written
    serves(Package::Whole);
    let (ok, said) = app.run(true, Some(old.len() / 2));
    assert!(!ok && !said.contains("INSTALLED"), "it was not stopped: {said}");
    still_old("stopped while the new app was being written");

    let (ok, said) = app.run(true, None);
    assert!(ok && said.contains("INSTALLED 0.14"), "{said}");
    assert!(std::fs::read(&image).unwrap() == new, "not the signed app");
    app.starts_as("0.14");
    // nothing of the cut ones stays behind
    let left: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(!left.iter().any(|n| n.to_string_lossy().ends_with(".new")), "{left:?}");

    let (ok, said) = app.run(true, None);
    assert!(ok && said.contains("NOTHING 0.14 is the newest"), "{said}");

    // a patch of it, and the release after that
    for (is, next) in [("0.14", "0.14.3"), ("0.14.3", "0.15")] {
        let app_of = version(next);
        let server = stand_in(app_of.clone(), next, &keys.sk);
        app.from = server.url.clone();
        let (ok, said) = app.run(true, None);
        assert!(ok && said.contains(&format!("INSTALLED {next}\n")), "{is}: {said}");
        assert!(std::fs::read(&image).unwrap() == app_of, "not the signed {next}");
        app.starts_as(next);
        let (ok, said) = app.run(true, None);
        assert!(ok && said.contains(&format!("NOTHING {next} is the newest")), "{said}");
    }
}
