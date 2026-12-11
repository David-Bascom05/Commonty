use std::path::{Path, PathBuf};

// every script of the window's pages, for `--audit` (smoke.rs) to hold to the
// mail frame's rules as the config test does
fn scripts(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).expect("app/web").flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            scripts(&p, base, out);
        } else if p.extension().is_some_and(|e| e == "js" || e == "mjs") {
            let name = p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            out.push((name, p.canonicalize().unwrap()));
        }
    }
}

fn main() {
    // the window's commands go through the capability files like a plugin's:
    // only those a capability allows can be called
    let manifest =
        tauri_build::AppManifest::new().commands(commonty_app_core::commands::COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri build");

    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    println!("cargo:rerun-if-changed={}", web.display());
    let mut found = Vec::new();
    scripts(&web, &web, &mut found);
    let list: String = found
        .iter()
        .map(|(name, path)| format!("    ({name:?}, include_str!({:?})),\n", path.display().to_string()))
        .collect();
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("web_scripts.rs");
    std::fs::write(out, format!("pub const SCRIPTS: &[(&str, &str)] = &[\n{list}];\n")).unwrap();
}
