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

// the page's one frame, for mail, is sandboxed with nothing allowed and the
// page's code never loosens it
#[test]
fn the_mail_frame_holds() {
    let web = place("COMMONTY_APP_WEB", "../web");
    let read = |f: &str| fs::read_to_string(web.join(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
    assert_eq!(
        commonty_app_core::audit::audit_page(&read("index.html"), &read("app.js")),
        Vec::<String>::new()
    );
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

// the PIN is read from its field only into the unlock call, and the field
// is emptied before the call is awaited: no page variable keeps it
#[test]
fn the_page_keeps_no_pin() {
    let page = place("COMMONTY_APP_WEB", "../web").join("app.js");
    let text = fs::read_to_string(&page).unwrap_or_else(|e| panic!("{}: {e}", page.display()));
    let reads: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("$(\"pin\").value"))
        .map(str::trim)
        .collect();
    assert_eq!(
        reads,
        vec![
            "const call = invoke(\"unlock\", { pin: status.needsPin ? $(\"pin\").value : null });",
            "$(\"pin\").value = \"\";",
        ]
    );
    let call = text.find("const call = invoke(\"unlock\"").unwrap();
    let clear = text.find("$(\"pin\").value = \"\";").unwrap();
    let wait = text.find("await call;").unwrap();
    assert!(call < clear && clear < wait);
    assert!(!text.contains("getElementById(\"pin\")"));
}

// every other secret field (a PIN asked again, a password, the recovery key,
// a security key's PIN) is read only through take(), which empties it as it
// reads, straight into the call it is for
#[test]
fn secret_fields_are_only_taken() {
    let page = place("COMMONTY_APP_WEB", "../web").join("app.js");
    let text = fs::read_to_string(&page).unwrap_or_else(|e| panic!("{}: {e}", page.display()));
    assert!(text.contains("function take(id) { const v = $(id).value; $(id).value = \"\"; return v; }"));
    for id in [
        "create-pin", "signin-pin", "again", "password", "recovery", "key-pin", "manage-key-pin", "new-password",
    ] {
        assert!(!text.contains(&format!("$(\"{id}\").value")), "{id} read directly");
        assert!(!text.contains(&format!("getElementById(\"{id}\")")), "{id} read directly");
        assert!(text.contains(&format!("take(\"{id}\")")), "{id} never taken");
    }
    // a taken value goes into an object literal of a call, never into a name
    for line in text.lines().filter(|l| l.contains("take(\"")) {
        assert!(!line.trim_start().starts_with("const ") || line.contains("invoke("), "{line}");
        assert!(!line.contains("let "), "{line}");
    }
}
