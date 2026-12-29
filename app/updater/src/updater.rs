//! The app updating itself (docs/design/app.md, Getting it and updating).
//! Only from Rust: no capability gives the window the updater's commands.
//! `app.json` in the release tagged `index`, signed with the update key,
//! names the newest app release, never "latest"; Tauri's updater installs
//! it only if the same key signed it for that very version
//! (requireSignedVersion in tauri.conf.json) and it is strictly newer.
//! Android has no Tauri updater: the same checks are made here, and the
//! system's installer asks the person to confirm (`android`)
#[cfg(desktop)]
use commonty_app_device::device::Device;
use commonty_app_core::release::{self, Version};
use commonty_app_core::update;
#[cfg(any(desktop, test))]
use commonty_app_core::update::Decision;
use std::time::Duration;
use tauri::{AppHandle, Runtime};
#[cfg(desktop)]
use tauri::Manager;
#[cfg(desktop)]
use tauri_plugin_updater::UpdaterExt;

/// tauri.conf.json's updater key until the offline update key's public half
/// is put there (docs/internal/releases.md); nothing is checked
const NO_KEY: &str = "NO-RELEASE-KEY-YET";
const EVERY: Duration = Duration::from_secs(6 * 3600);

/// the version installed and waiting for the restart that comes once locked
static READY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// for the window's status: an update is in, and the app restarts into it once locked
#[cfg(desktop)]
pub fn ready() -> Option<String> {
    READY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(desktop)]
pub fn plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R, tauri_plugin_updater::Config> {
    tauri_plugin_updater::Builder::new().build()
}

/// owner/repo: the first GitHub release address in fleet.json
pub fn repo() -> Option<String> {
    let fleet = commonty_app_device::signin::fleet();
    fleet["releaseSources"]
        .as_array()?
        .iter()
        .filter_map(|s| release::github_repo(s.as_str()?))
        .next()
}

fn release_key<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
    let key = app.config().plugins.0.get("updater")?.get("pubkey")?.as_str()?;
    (key != NO_KEY && !key.is_empty()).then(|| key.to_string())
}

#[cfg(desktop)]
pub fn start<R: Runtime>(app: AppHandle<R>) {
    tauri::async_runtime::spawn(async move {
        loop {
            match check(&app).await {
                Ok(said) => eprintln!("updates: {said}"),
                Err(e) => eprintln!("updates: {e}"),
            }
            tokio_sleep(EVERY).await;
        }
    });
}

#[cfg(desktop)]
async fn tokio_sleep(d: Duration) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(d)).await;
}

#[cfg(desktop)]
/// The provider tauri-plugin-updater 2.14 installs itself, if none is yet
fn tls() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

#[cfg(desktop)]
fn client() -> Result<reqwest::Client, String> {
    tls();
    reqwest::Client::builder()
        .user_agent(concat!("commonty-app/", env!("COMMONTY_APP_VERSION")))
        .timeout(Duration::from_secs(30))
        .https_only(true)
        .build()
        .map_err(|e| e.to_string())
}

/// Packages kept from before, installed or passed over, but `keep`
#[cfg(target_os = "android")]
fn clear(dir: &std::path::Path, keep: Option<&std::path::Path>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if Some(e.path().as_path()) != keep {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// An index and its signature are a few hundred bytes
#[cfg(desktop)]
const MOST_INDEX: usize = 64 * 1024;

#[cfg(desktop)]
async fn get(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("{url}: {e}"))?;
    read_capped(response, MOST_INDEX).await.map_err(|e| format!("{url}: {e}"))
}

#[cfg(desktop)]
/// The body, refused as soon as it says or turns out to be more than `cap`:
/// never held whole first
async fn read_capped(mut response: reqwest::Response, cap: usize) -> Result<Vec<u8>, String> {
    if response.content_length().is_some_and(|n| n > cap as u64) {
        return Err("too large".into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if body.len() + chunk.len() > cap {
            return Err("too large".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(desktop)]
async fn check<R: Runtime>(app: &AppHandle<R>) -> Result<String, String> {
    let Some(key) = release_key(app) else {
        return Ok("no release key in this build: not checking".into());
    };
    let repo = repo().ok_or("fleet.json names no GitHub releases")?;
    let running = app.package_info().version.to_string();
    let running_v = Version::from_semver(&running).ok_or("this build's version is not 0.N.0")?;
    let client = client()?;
    let listed = match install(app, &client, &key, &repo, running_v, &str::to_string).await? {
        Found::Installed(listed) => listed,
        Found::Nothing(said) => return Ok(said),
    };
    *READY.lock().unwrap_or_else(|e| e.into_inner()) = Some(listed.to_string());
    // restart into it once nothing is open
    while app.state::<Device>().status().unlocked {
        tokio_sleep(Duration::from_secs(60)).await;
    }
    // the next copy takes the app's folder as it starts (device's instance.rs)
    commonty_app_device::instance::release();
    app.restart()
}

#[cfg(desktop)]
enum Found {
    Installed(Version),
    Nothing(String),
}

/// A newer release, installed over this app if there is one. `at` says where
/// an address of the release list is asked: itself, but for a test's stand-in
#[cfg(desktop)]
async fn install<R: Runtime>(
    app: &AppHandle<R>,
    client: &reqwest::Client,
    key: &str,
    repo: &str,
    running_v: Version,
    at: &(dyn Fn(&str) -> String + Sync),
) -> Result<Found, String> {
    let url = at(&release::index_url(repo));
    let index = get(client, &url).await?;
    let signature = String::from_utf8(get(client, &format!("{url}.sig")).await?)
        .map_err(|_| "the index's signature is not text")?;
    let Some(offer) = release::app_offer(&index, &signature, key, repo, running_v)? else {
        return Ok(Found::Nothing(format!("{running_v} is the newest")));
    };
    let listed = offer.version;
    let updater = app
        .updater_builder()
        .endpoints(vec![at(&offer.manifest).parse().map_err(|e| format!("{e}"))?])
        .map_err(|e| e.to_string())?
        .version_comparator(move |current, remote| {
            update::decide(&current.to_string(), listed, &remote.version.to_string())
                == Decision::Install
        })
        .build()
        .map_err(|e| e.to_string())?;
    let Some(found) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok(Found::Nothing(format!("{listed} is listed but not an update for this one")));
    };
    // the bytes are checked against the release key and the version before
    // anything is installed
    #[cfg(target_os = "linux")]
    if let Some(image) = app_image(app) {
        let package = found.download(|_, _| {}, || {}).await.map_err(|e| format!("{listed}: {e}"))?;
        replace(&image, &package).map_err(|e| format!("{listed}: {e}"))?;
        return Ok(Found::Installed(listed));
    }
    found
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| format!("{listed}: {e}"))?;
    Ok(Found::Installed(listed))
}

/// The AppImage this app is running from, unless it is a system package
/// (which may inherit the variable from whatever started it)
#[cfg(target_os = "linux")]
fn app_image<R: Runtime>(app: &AppHandle<R>) -> Option<std::path::PathBuf> {
    use tauri::utils::{config::BundleType, platform::bundle_type};
    let package = matches!(bundle_type(), Some(BundleType::Deb | BundleType::Rpm));
    app.env().appimage.filter(|_| !package).map(Into::into)
}

/// The new AppImage written beside the old one and renamed over it: whenever
/// the power goes, the app's name holds one whole app. (The updater's own way
/// moves the old one aside first and then writes, so a cut leaves half an app
/// or none.)
#[cfg(target_os = "linux")]
fn replace(image: &std::path::Path, package: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if !package.starts_with(b"\x7fELF") {
        return Err(std::io::Error::other("the update is not an AppImage"));
    }
    let (Some(folder), Some(name)) = (image.parent(), image.file_name()) else {
        return Err(std::io::Error::other("the app has no folder"));
    };
    // one that a cut left behind is written over
    let new = folder.join(format!(".{}.new", name.to_string_lossy()));
    let permissions = std::fs::metadata(image)?.permissions();
    let written = std::fs::File::create(&new).and_then(|mut out| {
        out.write_all(package)?;
        out.set_permissions(permissions)?;
        out.sync_all()?;
        std::fs::rename(&new, image)?;
        std::fs::File::open(folder)?.sync_all()
    });
    if written.is_err() {
        // already renamed, or of no use
        let _ = std::fs::remove_file(&new);
    }
    written
}

/// Android: the same index, manifest and signature, checked here; the
/// package is kept in the app's cache and the system's installer asks the
/// person to confirm it (app/android, Phone.kt). Android itself refuses a
/// package signed with another APK key, or older than what is installed
#[cfg(target_os = "android")]
pub fn start<R: Runtime>(app: AppHandle<R>) {
    start_when(app, || true);
}

/// The same, where the system's installer comes up only while `free`: on a TV
/// it would stand over the film that plays
#[cfg(target_os = "android")]
pub fn start_when<R: Runtime>(app: AppHandle<R>, free: impl Fn() -> bool + Send + 'static) {
    std::thread::spawn(move || loop {
        match check_android(&app, &free) {
            Ok(said) => eprintln!("updates: {said}"),
            Err(e) => eprintln!("updates: {e}"),
        }
        std::thread::sleep(EVERY);
    });
}

/// Returns once `free` was so twice, `pause` apart: between two episodes it
/// is so for a moment only
#[cfg(any(target_os = "android", test))]
fn once_free(free: &dyn Fn() -> bool, pause: Duration) {
    let mut before = false;
    loop {
        let now = free();
        if now && before {
            return;
        }
        before = now;
        std::thread::sleep(pause);
    }
}

/// An index and its signature are a few hundred bytes, a manifest a few thousand
#[cfg(target_os = "android")]
const MOST_SMALL: u64 = 64 * 1024;

#[cfg(target_os = "android")]
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .user_agent(concat!("commonty-app/", env!("COMMONTY_APP_VERSION")))
        .timeout_global(Some(Duration::from_secs(600)))
        .build()
        .into()
}

#[cfg(target_os = "android")]
fn fetch(url: &str, cap: u64) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err(format!("{url}: not https"));
    }
    let mut r = agent().get(url).call().map_err(|e| commonty_app_device::away::asking(url, &e))?;
    r.body_mut().with_config().limit(cap).read_to_vec().map_err(|e| format!("{url}: {e}"))
}

/// The package streamed into `<apk>.part` as its signature is checked, and
/// named `apk` only once it checks
#[cfg(target_os = "android")]
fn download(url: &str, apk: &std::path::Path, signature: &str, key: &str, listed: Version) -> Result<(), String> {
    use std::io::Write;
    let part = apk.with_extension("part");
    let mut r = agent().get(url).call().map_err(|e| commonty_app_device::away::asking(url, &e))?;
    let body = r.body_mut().with_config().limit(update::MOST_APK as u64).reader();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&part).map_err(|e| e.to_string())?);
    let checked = update::check_package_from(body, signature, key, listed, &mut |piece| {
        out.write_all(piece).map_err(|e| e.to_string())
    })
    .and_then(|_| out.flush().map_err(|e| e.to_string()));
    drop(out);
    match checked {
        Ok(()) => std::fs::rename(&part, apk).map_err(|e| e.to_string()),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

#[cfg(target_os = "android")]
fn check_android<R: Runtime>(app: &AppHandle<R>, free: &dyn Fn() -> bool) -> Result<String, String> {
    use tauri::Manager;
    let Some(key) = release_key(app) else {
        return Ok("no release key in this build: not checking".into());
    };
    let repo = repo().ok_or("fleet.json names no GitHub releases")?;
    let running = app.package_info().version.to_string();
    let running_v = Version::from_semver(&running).ok_or("this build's version is not 0.N.0")?;
    let url = release::index_url(&repo);
    let index = fetch(&url, MOST_SMALL)?;
    let signature = String::from_utf8(fetch(&format!("{url}.sig"), MOST_SMALL)?).map_err(|_| "the index's signature is not text")?;
    let dir = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("update");
    let Some(offer) = release::app_offer(&index, &signature, &key, &repo, running_v)? else {
        clear(&dir, None);
        return Ok(format!("{running_v} is the newest"));
    };
    let listed = offer.version;
    let manifest = fetch(&offer.manifest, MOST_SMALL)?;
    let (package, package_sig) = update::android_package(&manifest, &repo, &running, listed)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let apk = dir.join(format!("commonty-{listed}.apk"));
    clear(&dir, Some(&apk));
    // checked again whenever it is offered: the cache is the app's own, but
    // nothing unchecked goes to the installer. Read and written a piece at a
    // time, never held whole
    let kept = std::fs::File::open(&apk)
        .ok()
        .is_some_and(|f| update::check_package_from(std::io::BufReader::new(f), &package_sig, &key, listed, &mut |_| Ok(())).is_ok());
    if !kept {
        download(&package, &apk, &package_sig, &key, listed)?;
    }
    once_free(free, Duration::from_secs(10));
    commonty_app_device::android::offer_update(&apk)?;
    *READY.lock().unwrap_or_else(|e| e.into_inner()) = Some(listed.to_string());
    Ok(format!("{listed} is ready to install"))
}

#[cfg(all(test, target_os = "linux"))]
mod self_update;

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn an_update_waits_for_the_film_that_plays() {
        // plays, ends, the next episode begins, ends for good
        let seen = [false, false, true, false, false, true, true];
        let asked = std::cell::Cell::new(0);
        once_free(&|| { asked.set(asked.get() + 1); seen[asked.get() - 1] }, Duration::ZERO);
        assert_eq!(asked.get(), seen.len());
    }

    fn b64(s: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(s)
    }

    struct Keys {
        pk: minisign::PublicKey,
        sk: minisign::SecretKey,
    }

    impl Keys {
        fn new() -> Keys {
            let kp = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
            Keys { pk: kp.pk, sk: kp.sk }
        }
        fn public(&self) -> String {
            b64(&self.pk.to_box().unwrap().to_string())
        }
        /// as `tauri signer sign`: with --app-version, the trusted comment names it
        fn sign(&self, bytes: &[u8], version: Option<&str>) -> String {
            let comment = match version {
                Some(v) => format!("timestamp:1700000000\tfile:app.tar.gz\tversion:{v}"),
                None => "timestamp:1700000000\tfile:app.tar.gz".into(),
            };
            let sig = minisign::sign(None, &self.sk, bytes, Some(&comment), None).unwrap();
            b64(&sig.to_string())
        }
    }

    /// Serve one body to every request, on a port of its own
    fn serve(body: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
            }
        });
        format!("http://{addr}/update.json")
    }

    /// The app's own updater settings from tauri.conf.json, with a test key
    /// and, for the local server only, plain http
    fn app(public: &str) -> tauri::App<tauri::test::MockRuntime> {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri/tauri.conf.json")).unwrap();
        let mut updater = conf["plugins"]["updater"].clone();
        updater["pubkey"] = public.into();
        updater["dangerousInsecureTransportProtocol"] = true.into();
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().plugins.0.insert("updater".into(), updater);
        context.package_info_mut().version = "0.3.0".parse().unwrap();
        tauri::test::mock_builder()
            .plugin(plugin())
            .build(context)
            .unwrap()
    }

    fn manifest(version: &str, signature: &str) -> String {
        serde_json::json!({
            "version": version,
            "platforms": {
                "linux-x86_64": { "url": "http://127.0.0.1:9/app.tar.gz", "signature": signature },
                "windows-x86_64": { "url": "http://127.0.0.1:9/app.zip", "signature": signature },
                "darwin-aarch64": { "url": "http://127.0.0.1:9/app.tar.gz", "signature": signature },
                "darwin-x86_64": { "url": "http://127.0.0.1:9/app.tar.gz", "signature": signature }
            }
        })
        .to_string()
    }

    /// What the app's updater makes of a release listed as `listed`
    fn offered(
        keys: &Keys,
        listed: &str,
        announced: &str,
        signature: &str,
    ) -> Option<tauri_plugin_updater::Update> {
        let app = app(&keys.public());
        let listed = Version::parse(listed).unwrap();
        let url = serve(manifest(announced, signature));
        let updater = app
            .handle()
            .updater_builder()
            .endpoints(vec![url.parse().unwrap()])
            .unwrap()
            .version_comparator(move |current, remote| {
                update::decide(&current.to_string(), listed, &remote.version.to_string())
                    == Decision::Install
            })
            .build()
            .unwrap();
        tauri::async_runtime::block_on(updater.check()).unwrap()
    }

    const PACKAGE: &[u8] = b"the new app";

    #[test]
    fn signed_for_its_version_and_newer_installs() {
        let k = Keys::new();
        let u = offered(&k, "0.4", "0.4.0", &k.sign(PACKAGE, Some("0.4.0"))).unwrap();
        u.verify(PACKAGE).unwrap();
        assert!(u.verify(b"something else").is_err());
    }

    #[test]
    fn a_signature_without_its_version_is_refused() {
        let k = Keys::new();
        let u = offered(&k, "0.4", "0.4.0", &k.sign(PACKAGE, None)).unwrap();
        assert!(u.verify(PACKAGE).is_err());
    }

    #[test]
    fn an_old_release_passed_off_as_new_is_refused() {
        // a signed 0.2 package under a manifest that says 0.4
        let k = Keys::new();
        let u = offered(&k, "0.4", "0.4.0", &k.sign(PACKAGE, Some("0.2.0"))).unwrap();
        assert!(u.verify(PACKAGE).is_err());
    }

    #[test]
    fn another_key_is_refused() {
        let (k, stranger) = (Keys::new(), Keys::new());
        let u = offered(&k, "0.4", "0.4.0", &stranger.sign(PACKAGE, Some("0.4.0"))).unwrap();
        assert!(u.verify(PACKAGE).is_err());
    }

    #[test]
    fn older_the_same_or_not_the_listed_one_is_no_update() {
        let k = Keys::new();
        for (listed, announced) in [("0.2", "0.2.0"), ("0.3", "0.3.0"), ("0.4", "0.5.0")] {
            let sig = k.sign(PACKAGE, Some(announced));
            assert!(offered(&k, listed, announced, &sig).is_none(), "{announced}");
        }
    }

    #[test]
    fn the_repo_is_the_fleets() {
        // the built file's own release source is what is checked: only read
        commonty_app_device::signin::use_pinned();
        assert_eq!(repo().as_deref(), Some("David-Bascom05/Commonty"));
    }

    /// Answer one request with `head`, then send `chunks` chunks of 16 KiB
    /// for as long as the reader takes them; how many it took is sent back
    fn stream(head: &'static str, chunks: usize) -> (String, std::sync::mpsc::Receiver<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let mut sent = 0;
            if s.write_all(head.as_bytes()).is_ok() {
                let chunk = vec![b'x'; 16 * 1024];
                while sent < chunks
                    && write!(s, "{:x}\r\n", chunk.len()).is_ok()
                    && s.write_all(&chunk).is_ok()
                    && s.write_all(b"\r\n").is_ok()
                {
                    sent += 1;
                }
                let _ = s.write_all(b"0\r\n\r\n");
            }
            let _ = tx.send(sent);
        });
        (format!("http://{addr}/app.json"), rx)
    }

    fn read(url: &str, cap: usize) -> Result<Vec<u8>, String> {
        tauri::async_runtime::block_on(async {
            tls();
            let response = reqwest::Client::new().get(url).send().await.unwrap();
            read_capped(response, cap).await
        })
    }

    const CHUNKED: &str = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";

    #[test]
    fn an_endless_index_is_cut_off_at_the_cap() {
        // 64 MiB offered without a length: the reader stops after the cap
        let (url, sent) = stream(CHUNKED, 4096);
        assert_eq!(read(&url, MOST_INDEX).unwrap_err(), "too large");
        let taken = sent.recv().unwrap();
        assert!(taken < 4096, "the whole body was sent: {taken} chunks");
        // within the cap it is read whole
        let (url, _) = stream(CHUNKED, 2);
        assert_eq!(read(&url, MOST_INDEX).unwrap().len(), 32 * 1024);
    }

    #[test]
    fn an_index_that_says_it_is_too_large_is_not_read() {
        let (url, sent) = stream(
            "HTTP/1.1 200 OK\r\nContent-Length: 1000000000\r\nConnection: close\r\n\r\n",
            0,
        );
        assert_eq!(read(&url, MOST_INDEX).unwrap_err(), "too large");
        let _ = sent.recv();
    }
}
