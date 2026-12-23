//! An installed app updating itself (docs/design/testing/updates-os.md). The
//! "app" is this test program, installed as each system has it (`system`,
//! below): it opens an older release's account, asks a stand-in for a newer
//! release, checks it, has it put in its own place and is started again.
//! What `app.restart()` does is done here by starting it again.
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

/// The child's side: nothing unless started by the test below
#[test]
fn as_the_installed_app() {
    let Ok(data) = std::env::var("SELF_UPDATE_DATA") else { return };
    let version = system::own_version();
    println!("STARTED {version} {}", open(Path::new(&data)));
    let Ok(stand_in) = std::env::var("SELF_UPDATE_FROM") else { return };
    let key = std::env::var("SELF_UPDATE_KEY").unwrap();
    let mut context = tauri::test::mock_context(tauri::test::noop_assets());
    let conf: serde_json::Value = serde_json::from_str(include_str!("../../../tauri/tauri.conf.json")).unwrap();
    let mut updater = conf["plugins"]["updater"].clone();
    updater["pubkey"] = key.clone().into();
    updater["dangerousInsecureTransportProtocol"] = true.into();
    context.config_mut().plugins.0.insert("updater".into(), updater);
    context.package_info_mut().version = format!("{version}.0").parse().unwrap();
    let app = tauri::test::mock_builder().plugin(plugin()).build(context).unwrap();
    tls();
    let client = reqwest::Client::new();
    let at = move |url: &str| url.replace(GITHUB, &stand_in);
    let done = tauri::async_runtime::block_on(install(
        app.handle(),
        &client,
        &key,
        &repo().unwrap(),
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

fn stand_in(new_app: Vec<u8>, key: &minisign::SecretKey) -> StandIn {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let sign = |bytes: &[u8], comment: &str| {
        let sig = minisign::sign(None, key, bytes, Some(comment), None).unwrap();
        base64::engine::general_purpose::STANDARD.encode(sig.to_string())
    };
    let index = serde_json::to_vec(&AppIndex::new(&repo().unwrap(), Version::parse("0.14").unwrap())).unwrap();
    let index_signature = sign(&index, "timestamp:1700000000\tfile:app.json").into_bytes();
    let signature = sign(&new_app, "timestamp:1700000000\tfile:app.AppImage\tversion:0.14.0");
    let platform = serde_json::json!({ "url": format!("{url}/package"), "signature": signature });
    let platforms: serde_json::Map<String, serde_json::Value> = ["linux", "darwin", "windows"]
        .iter()
        .flat_map(|os| [format!("{os}-x86_64"), format!("{os}-aarch64")])
        .map(|name| (name, platform.clone()))
        .collect();
    let manifest = serde_json::to_vec(&serde_json::json!({ "version": "0.14.0", "platforms": platforms }))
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
    fn start(&self, update: bool, file_limit: Option<usize>) -> Child {
        let mut c = system::command(&self.image, file_limit);
        c.args(["--exact", AS_APP, "--nocapture", "--test-threads=1"])
            .env("SELF_UPDATE_DATA", &self.data)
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
    // macOS's temporary folder is reached through a link, and Tauri will not
    // run from a path with one (on Windows the long form would upset NSIS)
    let folder = if cfg!(windows) { tmp.path().to_path_buf() } else { tmp.path().canonicalize().unwrap() };
    let data = folder.join("laptop");
    copy(&release.join("data"), &data);
    std::fs::copy(release.join("admin.pub"), folder.join("admin.pub")).unwrap();

    let program = std::env::current_exe().unwrap();
    let image = system::install(&folder, &program);
    let package = system::new_release(&folder, &program);

    let keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    let server = stand_in(package, &keys.sk);
    let app = Installed {
        image,
        data,
        from: server.url.clone(),
        key: base64::engine::general_purpose::STANDARD.encode(keys.pk.to_box().unwrap().to_string()),
    };
    let old = system::installed(&app.image);
    let still_old = |when: &str| {
        assert!(system::installed(&app.image) == old, "{when}: the app was touched");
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
    server.stalled.recv_timeout(Duration::from_secs(120)).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    still_old("stopped while downloading");

    // stopped while the new app is being put in place, then left to finish
    serves(Package::Whole);
    system::update_through_a_cut(&app, &still_old);
    app.starts_as("0.14");

    let (ok, said) = app.run(true, None);
    assert!(ok && said.contains("NOTHING 0.14 is the newest"), "{said}");
}

/// An AppImage: one file, its version written at its end
#[cfg(target_os = "linux")]
mod system {
    use super::*;

    const MARK: &str = "\ncommonty-test-version=";

    pub fn own_version() -> String {
        let file = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let tail = String::from_utf8_lossy(&file[file.len().saturating_sub(64)..]).into_owned();
        tail.rsplit_once(MARK).expect("no version written").1.to_string()
    }

    fn of_version(program: &Path, version: &str) -> Vec<u8> {
        [&std::fs::read(program).unwrap()[..], MARK.as_bytes(), version.as_bytes()].concat()
    }

    pub fn install(tmp: &Path, program: &Path) -> PathBuf {
        let image = tmp.join("Commonty.AppImage");
        // copied for its permissions, then given its version
        std::fs::copy(program, &image).unwrap();
        std::fs::write(&image, of_version(program, "0.13")).unwrap();
        image
    }

    pub fn new_release(_: &Path, program: &Path) -> Vec<u8> {
        of_version(program, "0.14")
    }

    pub fn installed(image: &Path) -> Vec<u8> {
        std::fs::read(image).unwrap()
    }

    /// As an AppImage starts it; `file_limit` stops it dead once it writes a
    /// file longer than that, as a power cut would
    pub fn command(image: &Path, file_limit: Option<usize>) -> Command {
        // `ulimit -f` counts 512 or 1024 bytes, by the shell
        let limit = file_limit.map_or("unlimited".to_string(), |bytes| (bytes / 1024).to_string());
        let mut c = Command::new("sh");
        c.args(["-c", "ulimit -c 0; ulimit -f \"$1\"; shift; exec \"$@\"", "sh", &limit])
            .arg(image)
            .env("APPIMAGE", image);
        c
    }

    pub fn update_through_a_cut(app: &Installed, still_old: &dyn Fn(&str)) {
        let (ok, said) = app.run(true, Some(installed(&app.image).len() / 2));
        assert!(!ok && !said.contains("INSTALLED"), "it was not stopped: {said}");
        still_old("stopped while the new app was being written");

        let (ok, said) = app.run(true, None);
        assert!(ok && said.contains("INSTALLED 0.14"), "{said}");
        // nothing of the cut one stays behind
        let folder = app.image.parent().unwrap();
        let left: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert!(!left.iter().any(|n| n.to_string_lossy().ends_with(".new")), "{left:?}");
    }
}

/// An app bundle, its version a file in it; the release is the bundle packed
#[cfg(target_os = "macos")]
mod system {
    use super::*;

    const EXE: &str = "Contents/MacOS/Commonty";
    const VERSION: &str = "Contents/Resources/version";

    pub fn own_version() -> String {
        let exe = std::env::current_exe().unwrap();
        std::fs::read_to_string(exe.ancestors().nth(3).unwrap().join(VERSION)).unwrap()
    }

    fn bundle(folder: &Path, program: &Path, version: &str) -> PathBuf {
        let app = folder.join("Commonty.app");
        for part in [EXE, VERSION] {
            std::fs::create_dir_all(app.join(part).parent().unwrap()).unwrap();
        }
        std::fs::copy(program, app.join(EXE)).unwrap();
        std::fs::write(app.join(VERSION), version).unwrap();
        app
    }

    pub fn install(tmp: &Path, program: &Path) -> PathBuf {
        bundle(&tmp.join("Applications"), program, "0.13").join(EXE)
    }

    pub fn new_release(tmp: &Path, program: &Path) -> Vec<u8> {
        let built = tmp.join("built");
        bundle(&built, program, "0.14");
        let ok = Command::new("sh")
            .args(["-c", "tar -cf - Commonty.app | gzip -1 > package.tar.gz"])
            .current_dir(&built)
            // no `._` files of attributes in the archive
            .env("COPYFILE_DISABLE", "1")
            .status()
            .unwrap();
        assert!(ok.success());
        std::fs::read(built.join("package.tar.gz")).unwrap()
    }

    pub fn installed(exe: &Path) -> Vec<u8> {
        let app = exe.ancestors().nth(3).unwrap();
        [std::fs::read(exe).unwrap(), std::fs::read(app.join(VERSION)).unwrap()].concat()
    }

    pub fn command(exe: &Path, file_limit: Option<usize>) -> Command {
        let limit = file_limit.map_or("unlimited".to_string(), |bytes| (bytes / 1024).to_string());
        let mut c = Command::new("sh");
        c.args(["-c", "ulimit -c 0; ulimit -f \"$1\"; shift; exec \"$@\"", "sh", &limit]).arg(exe);
        c
    }

    /// The new bundle is unpacked aside and exchanged with the old in one
    /// step, so the unpacking is where a cut can fall part way
    pub fn update_through_a_cut(app: &Installed, still_old: &dyn Fn(&str)) {
        let size = std::fs::metadata(&app.image).unwrap().len() as usize;
        let (ok, said) = app.run(true, Some(size / 2));
        assert!(!ok && !said.contains("INSTALLED"), "it was not stopped: {said}");
        still_old("stopped while the new app was being unpacked");

        let (ok, said) = app.run(true, None);
        assert!(ok && said.contains("INSTALLED 0.14"), "{said}");
    }
}

/// A folder an installer wrote; the release is an installer (stand-in.nsi)
/// with the app's own hooks
#[cfg(windows)]
mod system {
    use super::*;
    use std::os::windows::process::CommandExt;

    // the test's own, so that a real installation's entry is never touched
    const PRODUCT: &str = "CommontySelfUpdateTest";
    const BUNDLE: &str = "org.commonty.self-update-test";
    const RUNONCE: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce";

    pub fn own_version() -> String {
        let exe = std::env::current_exe().unwrap();
        std::fs::read_to_string(exe.with_file_name("version.txt")).unwrap()
    }

    pub fn install(tmp: &Path, program: &Path) -> PathBuf {
        let folder = tmp.join("installed");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(program, folder.join("app.exe")).unwrap();
        std::fs::write(folder.join("version.txt"), "0.13").unwrap();
        folder.join("app.exe")
    }

    fn makensis() -> PathBuf {
        let programs = std::env::var("ProgramFiles(x86)").unwrap_or_default();
        let installed = Path::new(&programs).join(r"NSIS\makensis.exe");
        if installed.exists() {
            installed
        } else {
            // on the PATH, or the test says it is missing
            "makensis".into()
        }
    }

    pub fn new_release(tmp: &Path, program: &Path) -> Vec<u8> {
        let ours = Path::new(env!("CARGO_MANIFEST_DIR"));
        let out = tmp.join("setup.exe");
        let define = |name: &str, value: &Path| format!("/D{name}={}", value.display());
        let built = Command::new(makensis())
            .arg(define("HOOKS", &ours.join(r"..\tauri\nsis-hooks.nsh")))
            .arg(define("DIR", &tmp.join("installed")))
            .arg(define("NEW", program))
            .arg(define("OUT", &out))
            .arg("/DVERSION=0.14")
            .arg(format!("/DPRODUCTNAME={PRODUCT}"))
            .arg(format!("/DBUNDLEID={BUNDLE}"))
            .arg(ours.join(r"src\updater\stand-in.nsi"))
            .output()
            .expect("makensis (NSIS) is needed to build the test's installer");
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stdout));
        std::fs::read(out).unwrap()
    }

    pub fn installed(exe: &Path) -> Vec<u8> {
        [std::fs::read(exe).unwrap(), std::fs::read(exe.with_file_name("version.txt")).unwrap()].concat()
    }

    /// no file limit on Windows: the cut is the installer's (`cut-here`)
    pub fn command(exe: &Path, _: Option<usize>) -> Command {
        Command::new(exe)
    }

    /// What the next sign-in would run
    fn run_once() -> Option<String> {
        let out = Command::new("reg")
            .args(["query", RUNONCE, "/v", &format!("!{PRODUCT}")])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        let line = said.lines().find_map(|l| l.split_once("REG_SZ"))?;
        Some(line.1.trim().to_string())
    }

    fn wait_for(what: &str, done: impl Fn() -> bool) {
        let started = std::time::Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(120), "never {what}");
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    pub fn update_through_a_cut(app: &Installed, _: &dyn Fn(&str)) {
        let folder = app.image.parent().unwrap().to_path_buf();
        std::fs::write(folder.join("cut-here"), "").unwrap();
        // the app hands over to the installer and ends
        let (ok, said) = app.run(true, None);
        assert!(ok && said.contains("STARTED 0.13"), "{said}");
        // (it may be held while it is written: asked again)
        let half = || match std::fs::read(&app.image) {
            Ok(bytes) => bytes == b"half an app",
            Err(_) => false,
        };
        wait_for("cut", half);

        // the next sign-in
        let again = run_once().expect("nothing would finish the update");
        assert!(again.ends_with("/P /UPDATE"), "{again}");
        let status = Command::new("cmd").raw_arg(format!("/S /C \"{again}\"")).status().unwrap();
        assert!(status.success());
        wait_for("finished", || run_once().is_none());
        assert!(std::fs::read(&app.image).unwrap() == std::fs::read(std::env::current_exe().unwrap()).unwrap());
        assert_eq!(std::fs::read_to_string(folder.join("version.txt")).unwrap(), "0.14");
    }
}
