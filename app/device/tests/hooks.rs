//! Every service hears everything the device says. `Service`'s calls all do
//! nothing by default, so a call that is added and not passed on, never
//! made, or made to a service nobody registered is silent: this fails
//! instead. Its own file: the registry is the process's

use commonty_accounts_worker::content::Namespace;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, BoxSeen, Service};
use commonty_app_keystore::FileStore;
use commonty_storage::client::Client;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn heard(name: &str) {
    HEARD.lock().unwrap().push(name.to_string());
}

/// A service that takes every call. A new method of `Service` belongs here
/// and in `call_all`: the test below names the one that is missing
struct Ear;

impl Service for Ear {
    fn keep_keys(&self, _: &Path, _: &Client, _: u64) {
        heard("keep_keys");
    }
    fn forget_keys(&self, _: &Path) {
        heard("forget_keys");
    }
    fn forget(&self, _: &Device) {
        heard("forget");
    }
    fn held(&self, _: &Device) -> u64 {
        heard("held");
        7
    }
    fn users_ready(&self, _: &Device) {
        heard("users_ready");
    }
    fn after_sync(&self, _: &Path, _: &mut Client) {
        heard("after_sync");
    }
    fn after_unlock(&self, _: &Device) {
        heard("after_unlock");
    }
    fn synced(&self, _: &Device, _: &BTreeSet<&'static str>) {
        heard("synced");
    }
    fn records_changed(&self, _: &Device) {
        heard("records_changed");
    }
    fn shared_changed(&self, _: &Device, _: &Namespace) -> Option<Result<(), String>> {
        heard("shared_changed");
        Some(Err("not this time".into()))
    }
    fn boxes_changed(&self) {
        heard("boxes_changed");
    }
    fn boxes_known(&self, _: &Device, _: &[BoxSeen]) {
        heard("boxes_known");
    }
    fn update_ready(&self) -> Option<String> {
        heard("update_ready");
        None
    }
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
    let body = source.split_once("pub trait Service").unwrap().1.split_once("\n}\n").unwrap().0;
    body.lines().filter_map(|l| l.strip_prefix("    fn ")).map(|l| l.split('(').next().unwrap().to_string()).collect()
}

/// The fan-out that calls a method: its own name, but for `held`
fn fan_out(method: &str) -> &str {
    if method == "held" { "held_except" } else { method }
}

#[test]
fn every_call_reaches_a_registered_service() {
    hooks::register("ear", &Ear);
    let dir = tempfile::tempdir().unwrap();
    let device = Device::with_store(dir.path(), Box::new(FileStore::new(dir.path().join("keys"))));
    let ns = Namespace { record: String::new(), service: String::new(), thing: String::new() };
    HEARD.lock().unwrap().clear();

    // forget_keys, forget and the rest, as the device calls them. keep_keys
    // and after_sync need an unlocked client: their senders are held by the
    // test below, and the device's end-to-end tests unlock
    hooks::forget_keys(dir.path());
    hooks::forget(&device);
    assert_eq!(hooks::held_except(&device, &[]), 7);
    assert_eq!(hooks::held_except(&device, &["ear"]), 0);
    hooks::users_ready(&device);
    hooks::after_unlock(&device);
    hooks::synced(&device, &BTreeSet::new());
    hooks::records_changed(&device);
    assert_eq!(hooks::shared_changed(&device, &ns), Err("not this time".into()), "a service's failure is the device's to hear");
    hooks::boxes_changed();
    hooks::boxes_known(&device, &[]);
    assert_eq!(hooks::update_ready(), None);

    let mut got: BTreeSet<String> = HEARD.lock().unwrap().iter().cloned().collect();
    got.extend(["keep_keys".into(), "after_sync".into()]);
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
            let call = format!("commonty_app_{crate_name}::register();");
            assert!(registered.contains(&call), "services.rs does not register commonty-app-{crate_name} ({who})");
        }
    }
    assert!(found >= 7, "only {found} services found");
}
