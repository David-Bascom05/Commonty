// The app's crates outside the window's own get the same `desktop` and
// `mobile` as tauri-build gives that one (Android and iOS are mobile), and
// the app's version, which is the window's crate's (app/tauri/Cargo.toml)
fn main() {
    println!("cargo:rustc-check-cfg=cfg(desktop)");
    println!("cargo:rustc-check-cfg=cfg(mobile)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    println!("cargo:rustc-cfg={}", if os == "android" || os == "ios" { "mobile" } else { "desktop" });
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tauri/Cargo.toml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let text = std::fs::read_to_string(&manifest).expect("app/tauri/Cargo.toml");
    let version = text
        .lines()
        .find_map(|l| l.strip_prefix("version = \"").and_then(|v| v.strip_suffix('"')))
        .expect("the app's version in app/tauri/Cargo.toml");
    println!("cargo:rustc-env=COMMONTY_APP_VERSION={version}");
}
