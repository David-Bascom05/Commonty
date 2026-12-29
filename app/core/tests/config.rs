// The app's real configuration passes the audit. Nix passes the files'
// places in COMMONTY_APP_TAURI and COMMONTY_FLEET; cargo finds them beside
use commonty_app_core::audit::audit;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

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

// Passwords: what is typed and not saved ends in one place (endEdit), and what an edit is compared with is a
// fingerprint, never a copy of the entry (a copy would hold its password in the clear until the lock)
#[test]
fn an_unsaved_edit_ends_in_one_place_and_leaves_no_copy() {
    let all = scripts();
    let text = &all.iter().find(|(n, _)| n == "screens/passwords/passwords.js").expect("passwords.js").1;
    assert_eq!(text.matches("editing = null").count(), 2, "an entry's edit ends in endEdit() alone (and is declared once)");
    assert_eq!(text.matches("sendEditing = null").count(), 2, "a Send's edit ends in endEdit() alone (and is declared once)");
    assert!(text.contains("const snap = (x) => fingerprint("), "the base of an edit is a fingerprint");
    assert!(!text.contains("editBase = JSON") && !text.contains("sendBase = JSON"), "no copy of an edit is kept");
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
    let mut held: Vec<String> = commonty_app_core::audit::VENDORED.iter().map(|v| v.name.to_string()).filter(|n| n.starts_with("vendor/maplibre/")).collect();
    held.sort();
    assert_eq!(scripts, held, "the audit holds exactly these");
    for v in commonty_app_core::audit::VENDORED.iter().filter(|v| v.name.starts_with("vendor/maplibre/")) {
        let name = v.name.rsplit('/').next().unwrap();
        assert!(pinned.contains(&(v.sha256, name)), "{name}: the audit's pin is VENDOR's");
    }
}

// the vendored noVNC is the release its VENDOR file names, byte for byte,
// with its licences: every file is named there, and only those
#[test]
fn the_vendored_novnc_is_the_pinned_copy() {
    use sha2::{Digest, Sha256};
    fn under(dir: &Path, from: &Path, all: &mut Vec<String>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() {
                under(&e.path(), from, all);
            } else {
                all.push(e.path().strip_prefix(from).unwrap().components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"));
            }
        }
    }
    let dir = place("COMMONTY_APP_WEB", "../web").join("vendor/novnc");
    let vendor = fs::read_to_string(dir.join("VENDOR")).expect("VENDOR");
    let pinned: Vec<(&str, &str)> = vendor.lines().filter_map(|l| l.split_once("  ")).filter(|(h, _)| h.len() == 64).collect();
    let mut files = vec![];
    under(&dir, &dir, &mut files);
    files.retain(|n| n != "VENDOR");
    files.sort();
    let mut named: Vec<String> = pinned.iter().map(|(_, n)| n.to_string()).collect();
    named.sort();
    assert_eq!(files, named, "every vendored file is pinned, and only those");
    for (hash, name) in &pinned {
        assert_eq!(hex::encode(Sha256::digest(fs::read(dir.join(name)).unwrap())), *hash, "{name}");
    }
    for v in commonty_app_core::audit::VENDORED.iter().filter(|v| v.name.starts_with("vendor/novnc/")) {
        assert!(pinned.contains(&(v.sha256, &v.name["vendor/novnc/".len()..])), "{}: the audit's pin is VENDOR's", v.name);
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

// no screen's css can reach another screen's elements: every rule of a
// screen's stylesheets begins (its first compound selector, before any
// space or combinator) with a class or id that no other screen's css names,
// so the rule can only match the screen's own elements. Pages' `.slash`
// styled Git's "/" and its Name box through a rule of this kind. What is
// listed below does reach further today; the list may only shrink
#[test]
fn no_screens_css_reaches_outside_its_screen() {
    // (screen, the rule's first compound selector) that reach outside, as of today
    const REACHES: &[(&str, &str)] = &[
        ("git", ".git"),
        ("git", "c-repohead"),
        ("mail", ".files"),
        ("mail", ".quiet"),
        ("movies", ".wide"),
        ("movies", ".grow"),
        ("photos", ".grow"),
        // came in with main since: Settings' `.adding` is also a Movies shelf state, and Sign-in's
        // `.check-number` is also under Settings' `.adding`
        ("settings", ".adding"),
        ("signin", ".check-number"),
    ];
    // the selectors of a stylesheet, its comments and at-rules' bodies left out
    fn selectors(css: &str) -> Vec<String> {
        let mut text = String::new();
        let mut rest = css;
        while let Some(i) = rest.find("/*") {
            text.push_str(&rest[..i]);
            rest = &rest[i + 2..];
            rest = rest.split_once("*/").map_or("", |(_, r)| r);
        }
        text.push_str(rest);
        let (mut out, mut prelude, mut chars) = (vec![], String::new(), text.chars().peekable());
        while let Some(c) = chars.next() {
            match c {
                '{' => {
                    let p = prelude.trim().to_string();
                    prelude.clear();
                    if p.starts_with("@media") || p.starts_with("@supports") {
                        continue;
                    }
                    // a rule's own body (no nesting in these sheets), or an at-rule's block
                    let mut depth = 1;
                    for d in chars.by_ref() {
                        depth += i32::from(d == '{') - i32::from(d == '}');
                        if depth == 0 { break; }
                    }
                    if !p.starts_with('@') {
                        out.extend(p.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
                    }
                }
                '}' => prelude.clear(),
                c => prelude.push(c),
            }
        }
        out
    }
    // the first compound selector: up to a space or a combinator outside brackets
    fn lead(sel: &str) -> &str {
        let (mut depth, mut end) = (0, sel.len());
        for (i, c) in sel.char_indices() {
            match c {
                '[' | '(' => depth += 1,
                ']' | ')' => depth -= 1,
                c if depth == 0 && (c.is_whitespace() || "> +~".contains(c)) => { end = i; break; }
                _ => {}
            }
        }
        &sel[..end]
    }
    fn names(sel: &str) -> Vec<String> {
        let b = sel.as_bytes();
        let mut out = vec![];
        let mut i = 0;
        while i < b.len() {
            if (b[i] == b'.' || b[i] == b'#') && b.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') {
                let mut j = i + 1;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'-') { j += 1; }
                out.push(sel[i..j].to_string());
                i = j;
            } else {
                i += 1;
            }
        }
        out
    }
    let web = place("COMMONTY_APP_WEB", "../web").join("screens");
    // screen -> its rules' selectors; a sheet directly in screens/ is Home's
    let mut screens: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    fn sheets(dir: &PathBuf, screen: &str, top: bool, out: &mut std::collections::BTreeMap<String, Vec<String>>) {
        for p in fs::read_dir(dir).expect("screens").flatten().map(|e| e.path()) {
            if p.is_dir() {
                let name = p.file_name().unwrap().to_string_lossy().to_string();
                sheets(&p, &name, false, out);
            } else if p.extension().is_some_and(|e| e == "css") {
                let css = fs::read_to_string(&p).unwrap();
                let key = if top { "home".to_string() } else { screen.to_string() };
                out.entry(key).or_default().extend(selectors(&css));
            }
        }
    }
    sheets(&web, "", true, &mut screens);
    assert!(screens.len() > 8 && screens["pages"].len() > 100, "the screens' sheets were not found: {:?}", screens.keys().collect::<Vec<_>>());
    let mut users: std::collections::BTreeMap<String, std::collections::BTreeSet<&str>> = Default::default();
    for (screen, sels) in &screens {
        for s in sels {
            for n in names(s) { users.entry(n).or_default().insert(screen.as_str()); }
        }
    }
    let mut reaching: Vec<(String, String)> = vec![];
    for (screen, sels) in &screens {
        for s in sels {
            let first = lead(s);
            // a name only this screen's css mentions makes the rule this screen's own
            if !names(first).iter().any(|n| users[n].len() == 1) {
                let key = (screen.clone(), first.to_string());
                if !reaching.contains(&key) { reaching.push(key); }
            }
        }
    }
    let mut allowed: Vec<(String, String)> = REACHES.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    reaching.sort();
    allowed.sort();
    let new: Vec<&(String, String)> = reaching.iter().filter(|r| !allowed.contains(r)).collect();
    assert!(new.is_empty(), "these rules can reach other screens' elements (scope them under the screen's own class): {new:?}");
    let gone: Vec<&(String, String)> = allowed.iter().filter(|a| !reaching.contains(a)).collect();
    assert!(gone.is_empty(), "no longer reaching, take them off the list: {gone:?}");
}

// An app's settings live inside the app (David, on 0.14): Commonty's Settings has no tab per
// app, and no screen outside settings/ sends the person to one. An old address with such a tab
// leads to the app's own page (settings.js does that). Projects' own page is being built in
// another branch: until it lands its tab is the one left, and this list is where it comes off.
#[test]
fn no_app_has_a_tab_in_commonty_settings() {
    const APPS: [&str; 10] = ["music", "movies", "pages", "passwords", "photos", "mail", "files", "games", "git", "projects"];
    const UNTIL_ITS_OWN_PAGE: [&str; 0] = [];
    let mut found: Vec<String> = vec![];
    for (name, text) in scripts() {
        if name.ends_with(".test.mjs") { continue; }
        for app in APPS.iter().filter(|a| !UNTIL_ITS_OWN_PAGE.contains(a)) {
            // a file of settings/ named for an app
            if name == format!("screens/settings/{app}.js") { found.push(format!("{name}: a file of Settings for {app}")); }
            for line in text.lines() {
                let tab = line.contains(&format!("tab: \"{app}\"")) || line.contains(&format!("tab: '{app}'"));
                // a screen outside settings/ that opens Settings on an app's tab
                if !name.starts_with("screens/settings/") && tab && (line.contains("go(\"settings\"") || line.contains("go('settings'")) {
                    found.push(format!("{name}: sends to the {app} tab of Settings: {}", line.trim()));
                }
                // a tab added to Settings for an app
                if name == "screens/settings/settings.js" && line.contains("tabs.push(") && line.contains(&format!("key: \"{app}\"")) {
                    found.push(format!("{name}: a tab for {app}"));
                }
            }
        }
    }
    assert!(found.is_empty(), "an app's settings are the app's own page (screens/appsettings.js), not a tab of Commonty's Settings: {found:#?}");
}
