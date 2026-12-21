//! The trust stores, as the browsers read them (passwords.md, Local HTTPS:
//! each line of the table is a contract test on a real system). Linux: the
//! authority written through NSS's own module, read back by NSS's certutil,
//! and trusted by a real Chrome. Needs NSS (and, for the browser part,
//! Chrome or Chromium); COMMONTY_TRUST_TEST=1, set in CI, makes their
//! absence a failure rather than a skip
#![cfg(target_os = "linux")]

use commonty_loopback::server::{Alive, Server, Service, State, EXTENSION_ORIGINS};
use commonty_loopback::tls::Made;
use commonty_loopback::trust::{self, Kind, Store, Trust};

#[derive(Clone)]
struct Setup {
    port: u16,
    secret: String,
    made: Made,
}

impl Setup {
    fn new() -> Setup {
        let s = Service::new().unwrap();
        Setup { port: s.port, secret: s.secret, made: commonty_loopback::tls::make().unwrap() }
    }
    fn service(&self) -> Service {
        Service { port: self.port, secret: self.secret.clone() }
    }
    #[allow(dead_code)]
    fn address(&self) -> String {
        self.service().address()
    }
}

fn start(s: &Setup) -> Result<Server, String> {
    Server::start(s.service(), &s.made, EXTENSION_ORIGINS, Box::new(Alive))
}

use std::path::{Path, PathBuf};
use std::process::Command;

fn required() -> bool {
    std::env::var("COMMONTY_TRUST_TEST").is_ok()
}

fn which(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    names.iter().find_map(|n| std::env::split_paths(&path).map(|d| d.join(n)).find(|p| p.is_file()))
}

fn nss_here(dir: &Path, ca: &[u8]) -> bool {
    match trust::install(&Store { kind: Kind::Nss, dir: dir.to_path_buf(), name: "probe".into() }, ca) {
        Ok(()) => true,
        Err(e) if e.contains("not on this computer") => false,
        Err(e) => panic!("{e}"),
    }
}

// certutil's listing of a store: the label and its trust flags
fn listed(dir: &Path) -> Option<String> {
    let certutil = which(&["certutil"])?;
    let out = Command::new(certutil).arg("-L").arg("-d").arg(format!("sql:{}", dir.display())).output().unwrap();
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

// what a headless Chrome shows for the server's /alive with `home` as HOME
fn chrome_sees(chrome: &Path, home: &Path, url: &str) -> String {
    let out = Command::new("timeout")
        .arg("90")
        .arg(chrome)
        .args(["--headless=new", "--no-sandbox", "--disable-gpu", "--no-first-run", "--mute-audio"])
        .arg(format!("--user-data-dir={}", home.join("chrome").display()))
        .args(["--dump-dom", url])
        .env("HOME", home)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn nss_stores_and_chrome() {
    let setup = Setup::new();
    let home = tempfile::tempdir().unwrap();
    let nssdb = home.path().join(".pki/nssdb");
    std::fs::create_dir_all(&nssdb).unwrap();
    if !nss_here(&nssdb, &setup.made.ca) {
        assert!(!required(), "NSS (libsoftokn3) missing");
        eprintln!("nss_stores_and_chrome: no NSS here");
        return;
    }
    let store = Store { kind: Kind::Nss, dir: nssdb.clone(), name: "Chrome".into() };
    assert_eq!(trust::status(&store, &setup.made.ca), Trust::Trusted);
    // installing twice keeps one
    trust::install(&store, &setup.made.ca).unwrap();
    match listed(&nssdb) {
        Some(list) => {
            let line = list.lines().find(|l| l.starts_with(trust::LABEL)).unwrap_or_else(|| panic!("{list}"));
            assert!(line.trim_end().ends_with("C,,"), "trusted for servers only: {line}");
            assert_eq!(list.matches(trust::LABEL).count(), 1, "{list}");
        }
        None => assert!(!required(), "certutil missing"),
    }

    // a real Chrome trusts the server with the store, and not without it
    let server = start(&setup).unwrap();
    server.set_state(State::Closed);
    let url = format!("{}/alive", setup.address());
    match which(&["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"]) {
        Some(chrome) => {
            assert!(chrome_sees(&chrome, home.path(), &url).contains("Commonty Passwords"), "Chrome with the store");
            let bare = tempfile::tempdir().unwrap();
            assert!(!chrome_sees(&chrome, bare.path(), &url).contains("Commonty Passwords"), "Chrome without it");
        }
        None => assert!(!required(), "no Chrome or Chromium"),
    }

    trust::remove(&store, &setup.made.ca).unwrap();
    assert_eq!(trust::status(&store, &setup.made.ca), Trust::NotTrusted);
    if let Some(list) = listed(&nssdb) {
        assert!(!list.contains(trust::LABEL), "{list}");
    }
}

#[test]
fn firefox_profile() {
    let setup = Setup::new();
    let probe = tempfile::tempdir().unwrap();
    if !nss_here(probe.path(), &setup.made.ca) {
        assert!(!required(), "NSS (libsoftokn3) missing");
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let ff = home.path().join(".mozilla/firefox");
    std::fs::create_dir_all(ff.join("p.default")).unwrap();
    std::fs::write(ff.join("p.default/prefs.js"), "").unwrap();
    std::fs::write(ff.join("profiles.ini"), "[Profile0]\nName=default\nIsRelative=1\nPath=p.default\n").unwrap();
    let store = trust::stores(home.path()).into_iter().find(|s| s.kind == Kind::Firefox).unwrap();
    trust::install(&store, &setup.made.ca).unwrap();
    assert!(store.dir.join("cert9.db").exists(), "Firefox's own store, made by NSS");
    assert_eq!(trust::status(&store, &setup.made.ca), Trust::Trusted);
    if let Some(list) = listed(&store.dir) {
        assert!(list.lines().any(|l| l.starts_with(trust::LABEL) && l.trim_end().ends_with("C,,")), "{list}");
    }
    // a running Firefox holds the profile: said, not written
    std::os::unix::fs::symlink("127.0.0.1:+1", store.dir.join("lock")).unwrap();
    assert!(matches!(trust::remove(&store, &setup.made.ca), Err(e) if e.contains("Firefox is open")));
    std::fs::remove_file(store.dir.join("lock")).unwrap();
    trust::remove(&store, &setup.made.ca).unwrap();
    assert_eq!(trust::status(&store, &setup.made.ca), Trust::NotTrusted);
}

// the shared certificate on a home folder: trusted by every store found,
// taken out of each once the last service is gone
#[test]
fn trust_and_forget() {
    let setup = Setup::new();
    let probe = tempfile::tempdir().unwrap();
    if !nss_here(probe.path(), &setup.made.ca) {
        assert!(!required(), "NSS (libsoftokn3) missing");
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("snap/chromium/current/.pki/nssdb")).unwrap();
    let cert = commonty_loopback::Certificate::new(data.path(), Some(home.path().to_path_buf()));
    let made = cert.ensure().unwrap();
    commonty_loopback::kept::write_service(data.path(), "passwords", &Service::new().unwrap()).unwrap();
    cert.trust().unwrap();
    let s = cert.status();
    assert_eq!(s.len(), 2);
    assert!(s.iter().all(|v| v.trust == Trust::Trusted), "{s:?}");
    // a service still set up keeps it
    cert.forget_if_unused().unwrap();
    assert!(cert.get().is_some());
    commonty_loopback::kept::forget_service(data.path(), "passwords").unwrap();
    cert.forget_if_unused().unwrap();
    assert!(cert.get().is_none());
    for dir in [home.path().join(".pki/nssdb"), home.path().join("snap/chromium/current/.pki/nssdb")] {
        let store = Store { kind: Kind::Nss, dir, name: String::new() };
        assert_eq!(trust::status(&store, &made.ca), Trust::NotTrusted);
    }
}
