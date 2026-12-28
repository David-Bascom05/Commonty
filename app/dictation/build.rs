// The app's crates outside the window's own get the same `desktop` and
// `mobile` as tauri-build gives that one (Android and iOS are mobile)
fn main() {
    println!("cargo:rustc-check-cfg=cfg(desktop)");
    println!("cargo:rustc-check-cfg=cfg(mobile)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    println!("cargo:rustc-cfg={}", if os == "android" || os == "ios" { "mobile" } else { "desktop" });
}
