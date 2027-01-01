//! Every service hears everything the device says. `Service`'s calls but one
//! do nothing by default, so a call that is added and not passed on, never
//! made, or made to a service nobody registered is silent: this fails
//! instead. Its own file: the registry is the process's

use commonty_accounts_worker::content::Namespace;
use commonty_app_core::lock::Why;
use commonty_app_device::signin::{self, Config};
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, BoxSeen, Said, Service};
use commonty_accounts_limited::ordered::Order;
use commonty_app_device::sitting::Sitting;
use commonty_app_device::tvs::{Record, TvPart};
use commonty_storage_net::tv::Heads;
use commonty_storage_net::tv_give::{Giving, Orders, Tv};
use commonty_app_keystore::FileStore;
use commonty_storage::client::Client;
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn heard(name: &str) {
    HEARD.lock().unwrap().push(name.to_string());
}

/// A service that takes every call. A new method of `Service` belongs here
/// and in the test below, which names the one that is missing
struct Ear;

impl Service for Ear {
    fn keep_keys(&self, _: &Sitting, _: &Client) {
        heard("keep_keys");
    }
    fn forget(&self, _: &Device, _: u64) {
        heard("forget");
    }
    fn held(&self, _: &Device) -> u64 {
        heard("held");
        7
    }
    fn running(&self, _: &Device) -> Vec<serde_json::Value> {
        heard("running");
        vec![7.into()]
    }
    fn stop(&self, _: &Device, _: &[String]) -> Result<(), String> {
        heard("stop");
        Ok(())
    }
    fn kept_files(&self, _: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
        heard("kept_files");
        Ok((id == "a").then(|| vec!["b".into()]))
    }
    fn client_synced(&self, _: &Device, _: &Client) {
        heard("client_synced");
    }
    fn take_staged(&self, _: &Device) {
        heard("take_staged");
    }
    fn closing(&self, _: &Device) {
        heard("closing");
    }
    fn revoked(&self, _: &Device) {
        heard("revoked");
    }
    fn users_ready(&self, _: &Device) {
        heard("users_ready");
    }
    fn after_sync(&self, _: &Device) {
        heard("after_sync");
    }
    fn after_unlock(&self, _: &Device) {
        heard("after_unlock");
    }
    fn switched(&self, _: &Device) {
        heard("switched");
    }
    fn shared_changed(&self, _: &Device, _: &Namespace) -> Option<Result<(), String>> {
        heard("shared_changed");
        Some(Err("not this time".into()))
    }
    fn synced(&self, _: &Device, _: &BTreeSet<&'static str>) {
        heard("synced");
    }
    fn records_changed(&self, _: &Device) {
        heard("records_changed");
    }
    fn boxes_changed(&self) {
        heard("boxes_changed");
    }
    fn boxes_known(&self, _: &Device, _: &[BoxSeen]) {
        heard("boxes_known");
    }
    fn texts(&self, _: &Device, _: Option<&HashSet<String>>, take: &mut dyn FnMut(Said<'_>) -> bool) -> Result<(), String> {
        heard("texts");
        assert!(take(Said { id: "1", title: "One", text: "a word" }), "what is said fails only itself");
        Ok(())
    }
    fn tv_folders(&self) -> &'static [&'static str] {
        heard("tv_folders");
        &["ear/"]
    }
    fn tv_part(&self, _: &Device, _: &serde_json::Value, _: &mut Giving) -> Result<TvPart, String> {
        heard("tv_part");
        Ok(TvPart { whole: true, ..TvPart::default() })
    }
    fn tv_left(&self, _: &Device, _: &Record) -> Result<(), String> {
        heard("tv_left");
        Err("not this time".into())
    }
    fn update_ready(&self) -> Option<String> {
        heard("update_ready");
        None
    }
    fn contact_app(&self, _: &Device) -> Option<Box<dyn commonty_accounts_contacts::decide::App>> {
        heard("contact_app");
        None
    }
    fn contact_copy<'a>(&self, kept: Box<dyn std::io::Read + 'a>) -> Result<Box<dyn std::io::Read + 'a>, String> {
        heard("contact_copy");
        Ok(Box::new(std::io::Read::chain(kept, &b"!"[..])))
    }
    fn contact_things_changed(&self, _: &Device, app: &str) {
        heard("contact_things_changed");
        assert_eq!(app, "another app");
    }
    fn friends(&self, _: &Device) -> Option<Result<Vec<[u8; 32]>, String>> {
        heard("friends");
        Some(Ok(vec![[3; 32]]))
    }
    fn write_friend(&self, _: &Device, _: &[u8; 32], _: &str) -> Option<Result<(), String>> {
        heard("write_friend");
        Some(Err("not this time".into()))
    }
    fn contact_letter(&self, _: &Device, _: &[u8; 32], _: &[u8]) -> Option<Result<(), String>> {
        heard("contact_letter");
        Some(Err("not this time".into()))
    }
}

/// The users Worker, silent
struct Silent;
impl Heads for Silent {
    fn head(&self, _: &[u8; 32], _: &[u8; 32]) -> Result<Option<Order>, String> {
        Err("no network".into())
    }
}
impl Orders for Silent {
    fn order(&self, _: &[u8; 32], _: &[u8; 32], _: &Order) -> Result<(), String> {
        Err("no network".into())
    }
}

const PIN: &str = "654321";

/// A device set up on its own, reaching nothing, as testing.rs's `alone`
/// makes one (the feature that holds it is off in this crate's own tests)
fn alone(dir: &Path) -> Device {
    let storage = dir.join(commonty_app_device::device::STORAGE);
    let keys = commonty_storage::keys::Keys::generate().unwrap();
    let mut c = Client::create(&storage, "phone", keys.clone()).unwrap();
    c.save().unwrap();
    drop(c);
    for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] {
        let _ = std::fs::remove_file(storage.join(f));
    }
    std::fs::write(storage.join("key"), keys.master()).unwrap();
    // the library is built as shipped for this file: refused by hand
    signin::refuse_pinned();
    let cfg = Config::from_fleet();
    Device::with_parts(dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), cfg, None, None)
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn app() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// Every Rust file of every app crate's `src`, with its crate's folder
fn sources() -> Vec<(String, PathBuf, String)> {
    fn walk(crate_name: &str, dir: &Path, out: &mut Vec<(String, PathBuf, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(crate_name, &path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push((crate_name.to_string(), path.clone(), read(path)));
            }
        }
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(app()).unwrap() {
        let dir = entry.unwrap().path();
        if dir.join("src").is_dir() {
            walk(dir.file_name().unwrap().to_str().unwrap(), &dir.join("src"), &mut out);
        }
    }
    assert!(out.len() > 50, "the app's sources were not found");
    out
}

/// The methods the trait declares, from its source
fn declared() -> BTreeSet<String> {
    let source = include_str!("../src/hooks.rs");
    // by lines, which end in \r\n where Windows checked the file out
    let body = source.lines().skip_while(|l| !l.starts_with("pub trait Service")).take_while(|l| *l != "}");
    body.filter_map(|l| l.strip_prefix("    fn ")).map(|l| l.split('(').next().unwrap().to_string()).collect()
}

/// The fan-out that calls a method: its own name, but for `held`
fn fan_out(method: &str) -> &str {
    match method {
        "held" => "held_except",
        "stop" => "stop_running",
        _ => method,
    }
}

#[test]
fn every_call_reaches_a_registered_service() {
    hooks::register("ear", &Ear);
    let dir = tempfile::tempdir().unwrap();
    let device = alone(dir.path());
    let ns = Namespace { record: String::new(), service: String::new(), thing: String::new() };
    // most calls belong to a sitting: nothing is passed on while locked
    device.unlock_now(Some(PIN), &|_| Ok(())).unwrap();

    // as the device calls them; forget by locking
    hooks::keep_keys(&device);
    hooks::client_synced(&device);
    hooks::take_staged(&device);
    hooks::users_ready(&device);
    hooks::after_sync(&device);
    hooks::after_unlock(&device);
    hooks::switched(&device, &["another app".into()]);
    hooks::switched(&device, &["ear".into()]);
    // it waits for no service: heard a moment later, and before the lock below ends the sitting
    let began = std::time::Instant::now();
    while !HEARD.lock().unwrap().iter().any(|h| h == "switched") {
        assert!(began.elapsed() < std::time::Duration::from_secs(60), "switched is not passed on");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(hooks::shared_changed(&device, &ns), Err("not this time".into()), "a service's failure is the device's to hear");
    hooks::synced(&device, &BTreeSet::new());
    hooks::records_changed(&device);
    hooks::boxes_changed();
    hooks::boxes_known(&device, &[]);
    assert_eq!(hooks::held_except(&device, &[]), 7);
    assert_eq!(hooks::held_except(&device, &["ear"]), 0);
    assert_eq!(hooks::update_ready(), None);
    assert_eq!(hooks::running(&device)["ear"], serde_json::json!([7]));
    assert_eq!(hooks::stop_running(&device, "ear", &[]), Ok(()));
    let mut said = vec![];
    assert_eq!(hooks::texts(&device, "ear", None, &mut |t| { said.push(t.text.to_string()); true }), Ok(()));
    assert_eq!(said, ["a word"]);
    assert!(hooks::texts(&device, "ear", None, &mut |_| false).is_err(), "a service that fails takes nobody with it");
    assert_eq!(hooks::texts(&device, "nobody", None, &mut |_| true), Ok(()));
    // a TV's part, by the app's name; an app that is not there is an error
    let tv = Tv::new([1; 32], [2; 32], 1).unwrap();
    let mut giving = Giving::start(&tv, &Silent, &Default::default());
    assert_eq!(hooks::tv_folders("ear"), Ok(&["ear/"][..]));
    assert!(hooks::tv_part(&device, "ear", &serde_json::Value::Null, &mut giving).unwrap().whole);
    let record = Record { name: "tv".into(), added: 1, tv: tv.clone(), given: Default::default(), lock: None };
    assert_eq!(hooks::tv_left(&device, "ear", &record), Err("ear: not this time".into()));
    assert!(hooks::tv_folders("later").is_err() && hooks::tv_part(&device, "later", &serde_json::Value::Null, &mut giving).is_err());
    assert_eq!(hooks::kept_files(&device, "ear", "a"), Ok(Some(vec!["b".to_string()])));
    assert_eq!(hooks::kept_files(&device, "ear", "gone"), Ok(None));
    assert!(hooks::kept_files(&device, "nobody", "a").is_err());
    // a recovery contact: what nobody answers is no answer, and a failure is the caller's to hear
    assert!(hooks::contact_app(&device, "ear").is_none() && hooks::contact_app(&device, "nobody").is_none());
    assert_eq!(std::io::read_to_string(hooks::contact_copy("ear", Box::new(&b"a"[..])).unwrap()).unwrap(), "a!");
    assert!(hooks::contact_copy("nobody", Box::new(&b"a"[..])).is_err());
    hooks::contact_things_changed(&device, "another app");
    assert_eq!(hooks::friends(&device), Ok(vec![[3; 32]]));
    assert_eq!(hooks::write_friend(&device, &[3; 32], "a"), Err("not this time".into()));
    assert_eq!(hooks::contact_letter(&device, &[3; 32], b"a"), Err("not this time".into()));
    hooks::closing(&device);
    hooks::revoked(&device);
    device.lock(Why::Asked);

    let got: BTreeSet<String> = HEARD.lock().unwrap().iter().cloned().collect();
    assert_eq!(got, declared(), "a method of Service that this test's service does not take, or that nothing passed on");
}

#[test]
fn every_call_has_a_fan_out_and_the_app_makes_it() {
    let hooks_rs = include_str!("../src/hooks.rs");
    let sources = sources();
    for method in declared() {
        let name = fan_out(&method);
        assert!(hooks_rs.contains(&format!("pub fn {name}(")), "Service::{method} has no fan-out in hooks.rs");
        assert!(hooks_rs.contains(&format!(".{method}(")), "hooks.rs never calls Service::{method}");
        let call = format!("hooks::{name}(");
        assert!(sources.iter().any(|(_, _, s)| s.contains(&call)), "nothing in the app calls hooks::{name}");
    }
}

#[test]
fn every_service_is_registered() {
    let sources = sources();
    let registered = read(app().join("tauri/src/services.rs"));
    let mut found = 0;
    for (crate_name, path, source) in &sources {
        for line in source.lines().filter(|l| l.starts_with("impl ")) {
            let Some((what, who)) = line.split_once(" for ") else { continue };
            if !(what.ends_with(" Service") || what.ends_with("hooks::Service")) {
                continue;
            }
            let who = who.trim_end_matches([' ', '{', '}']);
            found += 1;
            let entry = format!("&{who})");
            assert!(
                sources.iter().any(|(c, _, s)| c == crate_name && s.lines().any(|l| l.contains("hooks::register(") && l.contains(&entry))),
                "{}: {who} is a Service that is never registered",
                path.display()
            );
            // the shell's own are for its tests, and the device's for its
            // tests and the example app of docs/design/layers.md (example_app.rs)
            if crate_name == "tauri" || crate_name == "device" {
                continue;
            }
            let call = format!("commonty_app_{crate_name}::register();");
            assert!(registered.contains(&call), "services.rs does not register commonty-app-{crate_name} ({who})");
        }
    }
    assert!(found >= 7, "only {found} services found");
}

/// No test build holds a live address: the built fleet file is read in one
/// place, which refuses them to tests (signin.rs), every crate that uses this
/// one is tested with that refusal on, and no source names a service's host
#[test]
fn no_test_build_holds_a_live_address() {
    signin::refuse_pinned();
    let c = Config::from_fleet();
    assert!(c.users_url.is_none() && c.storage_url.is_none() && c.mail_url.is_none() && c.transport_relays.is_empty());
    assert!(c.transport.call("GET", "/v1/log", b"").is_err());

    let built: serde_json::Value = serde_json::from_str(signin::BUILT_IN).unwrap();
    // (the Git site's address is also shown and written into links)
    let hosts: Vec<&str> = built.as_object().unwrap().iter()
        .filter(|(k, _)| k.ends_with("Url") && *k != "gitUrl")
        .map(|(_, v)| v.as_str().unwrap().split('/').nth(2).unwrap())
        .collect();
    assert!(hosts.len() > 4, "{hosts:?}");
    for (name, path, source) in sources() {
        let at = path.display();
        if path.ends_with("device/src/signin.rs") {
            continue;
        }
        assert!(!source.contains("include_str!(\"../../../fleet/fleet.json\")"), "{at} reads the built fleet file itself: signin::fleet()");
        assert!(!source.contains("BUILT_IN") || path.ends_with("tauri/src/smoke.rs"), "{at} reads the built fleet file unrefused");
        // the app members run is refused nothing: only the test modes are
        assert!(!source.contains("refuse_pinned()") || path.ends_with("tauri/src/lib.rs"), "{at} refuses the live addresses");
        for h in &hosts {
            assert!(!source.contains(&format!("https://{h}")), "{name}: {at} names {h}");
        }
    }
    for entry in std::fs::read_dir(app()).unwrap() {
        let file = entry.unwrap().path().join("Cargo.toml");
        if !file.is_file() || file.ends_with("device/Cargo.toml") {
            continue;
        }
        let toml = read(file.clone());
        let (deps, dev) = toml.split_once("[dev-dependencies]").unwrap_or((&toml, ""));
        let uses = deps.lines().any(|l| l.starts_with("commonty-app-device ="));
        let refuses = dev.lines().any(|l| l.starts_with("commonty-app-device =") && l.contains("\"testing\""));
        let shipped = deps.lines().any(|l| l.starts_with("commonty-app-device") && l.contains("testing"));
        assert!(!shipped, "{}: the app members run would have no live address", file.display());
        assert!(!uses || refuses, "{}: its tests reach live services without commonty-app-device's testing feature", file.display());
    }
}
