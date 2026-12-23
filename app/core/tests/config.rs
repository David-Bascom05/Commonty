// The app's real configuration passes the audit. Nix passes the files'
// places in COMMONTY_APP_TAURI and COMMONTY_FLEET; cargo finds them beside
use commonty_app_core::audit::audit;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

fn place(var: &str, beside: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(beside))
}

fn json(path: &PathBuf) -> Value {
    let text = fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_slice(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn the_apps_configuration_holds() {
    let tauri = place("COMMONTY_APP_TAURI", "../tauri");
    let fleet = json(&place("COMMONTY_FLEET", "../../fleet/fleet.json"));
    let conf = json(&tauri.join("tauri.conf.json"));
    let mut caps = Vec::new();
    for entry in fs::read_dir(tauri.join("capabilities")).expect("capabilities/") {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // Tauri reads json and toml capability files: only json is written
        assert!(name.ends_with(".json"), "{name}: capabilities are json files");
        caps.push((name, json(&path)));
    }
    assert_eq!(audit(&conf, &caps, &fleet), Vec::<String>::new());
}

// every script of the page, by its path under app/web
fn scripts() -> Vec<(String, String)> {
    fn walk(dir: &PathBuf, base: &PathBuf, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<PathBuf> = fs::read_dir(dir).expect("app/web").flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, base, out);
            } else if p.extension().is_some_and(|e| e == "js" || e == "mjs") {
                let name = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                out.push((name, fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))));
            }
        }
    }
    let web = place("COMMONTY_APP_WEB", "../web");
    let mut out = Vec::new();
    walk(&web, &web, &mut out);
    assert!(out.iter().any(|(n, _)| n == "app.js"), "app.js is among the scripts");
    out
}

fn all_scripts() -> String {
    scripts().into_iter().map(|(_, t)| t + "\n").collect()
}

// the page's one frame, for mail, is sandboxed with nothing allowed and none
// of the page's code loosens it; the page is one document, index.html
#[test]
fn the_mail_frame_holds() {
    let web = place("COMMONTY_APP_WEB", "../web");
    let html = fs::read_to_string(web.join("index.html")).expect("index.html");
    let all = scripts();
    let all: Vec<(&str, &str)> = all.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    assert_eq!(commonty_app_core::audit::audit_page(&html, &all), Vec::<String>::new());
    fn pages(dir: &PathBuf, out: &mut Vec<PathBuf>) {
        for p in fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
            if p.is_dir() {
                pages(&p, out);
            } else if p.extension().is_some_and(|e| e == "html" || e == "htm") {
                out.push(p);
            }
        }
    }
    let mut found = Vec::new();
    pages(&web, &mut found);
    assert_eq!(found, vec![web.join("index.html")], "index.html is the only page");
}

// the isolation frame passes exactly the window's commands
#[test]
fn the_isolation_hook_passes_the_commands_only() {
    let hook = place("COMMONTY_APP_ISOLATION", "../isolation").join("index.js");
    let text = fs::read_to_string(&hook).unwrap_or_else(|e| panic!("{}: {e}", hook.display()));
    let list = text
        .split_once("new Set([")
        .and_then(|(_, rest)| rest.split_once("])"))
        .expect("an allowed set")
        .0;
    let names: Vec<&str> = list
        .split(',')
        .map(|s| s.trim().trim_matches('"'))
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(names, commonty_app_core::commands::COMMANDS);
}

// every secret field (the device PIN to unlock or asked again, a password,
// the recovery key, a security key's PIN) is read only through take(), which
// empties it as it reads, straight into the call it is for; no script of the
// page reads one any other way
#[test]
fn secret_fields_are_only_taken() {
    let all = scripts();
    let app = &all.iter().find(|(n, _)| n == "app.js").unwrap().1;
    assert!(app.contains("export function take(id) { const v = $(id).value; $(id).value = \"\"; return v; }"));
    let text = all_scripts();
    assert_eq!(text.matches("function take(").count(), 1, "one take()");
    for id in [
        "pin", "create-pin", "signin-pin", "older-pin", "again", "password", "recovery", "key-pin", "manage-key-pin", "new-password",
    ] {
        assert!(!text.contains(&format!("$(\"{id}\").value")), "{id} read directly");
        assert!(!text.contains(&format!("getElementById(\"{id}\")")), "{id} read directly");
        assert!(!text.contains(&format!("querySelector(\"#{id}\")")), "{id} read directly");
        // the PIN fields of the lock card are taken inside lockCard(), by the
        // id each caller gives it (the lock screen's "pin")
        let taken = text.contains(&format!("take(\"{id}\")")) || (id == "pin" && text.contains("id: \"pin\"") && text.contains("take(id)"));
        assert!(taken, "{id} never taken");
    }
    // a taken value goes into an object literal of a call, never into a name
    for line in text.lines().filter(|l| l.contains("take(\"")) {
        assert!(!line.trim_start().starts_with("const ") || line.contains("invoke("), "{line}");
        assert!(!line.contains("let "), "{line}");
    }
    // the lock card takes the PIN in the call to its caller's unlock itself,
    // and the lock screen sends what it is given
    assert!(text.contains("const call = unlock(status.needsPin ? take(id) : null);"));
    assert!(text.contains("await invoke(\"unlock\", { pin });"));
}

// the vendored mp4box.js is the pinned copy its VENDOR file names, with only
// the changes it lists: any edit shows here
#[test]
fn the_vendored_mp4box_is_the_pinned_copy() {
    use sha2::{Digest, Sha256};
    let dir = place("COMMONTY_APP_WEB", "../web").join("vendor/mp4box");
    let vendor = fs::read_to_string(dir.join("VENDOR")).expect("VENDOR");
    let pinned: Vec<(&str, &str)> = vendor.lines().filter_map(|l| l.split_once("  ")).filter(|(h, _)| h.len() == 64).collect();
    let mut files: Vec<String> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".js")).collect();
    files.sort();
    let mut named: Vec<String> = pinned.iter().map(|(_, n)| n.to_string()).collect();
    named.sort();
    assert_eq!(files, named, "every vendored script is pinned, and only those");
    for (hash, name) in pinned {
        assert_eq!(hex::encode(Sha256::digest(fs::read(dir.join(name)).unwrap())), hash, "{name}");
    }
}

// the vendored MapLibre is the release its VENDOR file names, byte for byte,
// and its scripts are the ones the page audit holds to their review
#[test]
fn the_vendored_maplibre_is_the_pinned_copy() {
    use sha2::{Digest, Sha256};
    let dir = place("COMMONTY_APP_WEB", "../web").join("vendor/maplibre");
    let vendor = fs::read_to_string(dir.join("VENDOR")).expect("VENDOR");
    let pinned: Vec<(&str, &str)> = vendor.lines().filter_map(|l| l.split_once("  ")).filter(|(h, _)| h.len() == 64).collect();
    let mut files: Vec<String> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != "VENDOR").collect();
    files.sort();
    let mut named: Vec<String> = pinned.iter().map(|(_, n)| n.to_string()).collect();
    named.sort();
    assert_eq!(files, named, "every vendored file is pinned, and only those");
    for (hash, name) in &pinned {
        assert_eq!(hex::encode(Sha256::digest(fs::read(dir.join(name)).unwrap())), *hash, "{name}");
    }
    let mut scripts: Vec<String> = pinned.iter().filter(|(_, n)| n.ends_with(".mjs")).map(|(_, n)| format!("vendor/maplibre/{n}")).collect();
    scripts.sort();
    let mut held: Vec<String> = commonty_app_core::audit::VENDORED.iter().map(|v| v.name.to_string()).collect();
    held.sort();
    assert_eq!(scripts, held, "the audit holds exactly these");
    for v in commonty_app_core::audit::VENDORED {
        let name = v.name.rsplit('/').next().unwrap();
        assert!(pinned.contains(&(v.sha256, name)), "{name}: the audit's pin is VENDOR's");
    }
}

// the editor writes words in this Public Sans; photos-render's export
// fills them from its TrueType unpacking (core/photos/render/fonts, pinned
// there too): a changed font here must be unpacked there again
#[test]
fn the_editors_font_is_the_one_the_export_unpacks() {
    use sha2::{Digest, Sha256};
    let font = place("COMMONTY_APP_WEB", "../web").join("fonts/PublicSans.woff2");
    assert_eq!(hex::encode(Sha256::digest(fs::read(font).unwrap())), "5b51cd397718e82956721fa3da846367c4bfdf2ed502ed1fd03d07a4e74b9cb3");
}
