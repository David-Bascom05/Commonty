fn main() {
    // the window's commands go through the capability files like a plugin's:
    // only those a capability allows can be called
    let manifest =
        tauri_build::AppManifest::new().commands(commonty_app_core::commands::COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri build");
}
