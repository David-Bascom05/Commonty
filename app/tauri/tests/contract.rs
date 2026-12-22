//! What the window's crate promises: its window is granted exactly the
//! commands app-core names for it (every one it answers, none more), and
//! the app's version is one number for every crate built from it
use std::collections::BTreeSet;

#[test]
fn the_window_is_granted_exactly_the_commands_app_core_names() {
    let caps: serde_json::Value = serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
    let granted: BTreeSet<String> = caps["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p.as_str()?.strip_prefix("allow-").map(|c| c.replace('-', "_")))
        .collect();
    let named: BTreeSet<String> = commonty_app_core::commands::COMMANDS.iter().map(|c| c.to_string()).collect();
    assert_eq!(granted, named);
}

#[test]
fn the_apps_version_is_the_window_crates() {
    let manifest = include_str!("../Cargo.toml");
    let version = manifest.lines().find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"')).unwrap();
    let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    if let Some(v) = conf["version"].as_str() {
        assert_eq!(v, version);
    }
    assert_eq!(version.split('.').count(), 3, "{version}");
}
