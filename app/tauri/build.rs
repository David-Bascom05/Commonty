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

// this crate's directory as cargo runs this script, not as it was built: a
// target directory shared by several checkouts of the repository runs one
// checkout's build script for another
fn here() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"))
}

fn main() {
    // the window's commands go through the capability files like a plugin's:
    // only those a capability allows can be called
    let manifest =
        tauri_build::AppManifest::new().commands(commonty_app_core::commands::COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri build");

    guides();
    let web = here().join("../web");
    println!("cargo:rerun-if-changed={}", web.display());
    let mut found = Vec::new();
    scripts(&web, &web, &mut found);
    let list: String = found
        .iter()
        .map(|(name, path)| format!("    ({name:?}, include_str!({:?})),\n", path.display().to_string()))
        .collect();
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("web_scripts.rs");
    std::fs::write(out, format!("pub const SCRIPTS: &[(&str, &str)] = &[\n{list}];\n")).unwrap();
    walk_parts();
    own_symbols();
    commit();
    // our sources' texts, for an error's own words (core's phrases.rs)
    let root = here().join("../..");
    for dir in ["app", "core"] {
        println!("cargo:rerun-if-changed={}", root.join(dir).display());
    }
    let phrases = commonty_app_core::phrases::collect(&root);
    std::fs::write(PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("phrases.txt"), phrases).unwrap();
}

// The walk's sections are the files of src/walk: found, so that a new one is
// listed nowhere (src/walk.rs, Part)
fn walk_parts() {
    let dir = here().join("src/walk");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names: Vec<String> = std::fs::read_dir(&dir).expect("src/walk").map(|e| e.expect("src/walk").path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut out: String = names.iter().map(|n| format!("#[path = {:?}]\nmod {n};\n", dir.join(format!("{n}.rs")).display().to_string())).collect();
    out += &format!("pub const SECTIONS: &[&str] = &{names:?};\n");
    out += &format!("const PARTS: &[(&str, Part)] = &[{}];\n", names.iter().map(|n| format!("({n:?}, {n}::PART)")).collect::<Vec<_>>().join(", "));
    std::fs::write(PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("walk_parts.rs"), out).unwrap();
}

// The app carries its own SQLite, and the system's libraries it loads (NSS
// for the browsers' certificate stores, WebKit) use the system's. Exported,
// the app's would answer some of their calls and not others, so nothing from
// a static library leaves the program.
fn own_symbols() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg=-Wl,--exclude-libs,ALL");
    }
}

// The guides (docs/guide) into the window's assets, from the one place they
// are written: every page in pages.txt (its id and text, a NUL after each),
// the rest (order.json, pictures) as files. Written only when changed: this
// script runs again whenever something under app/web is newer
fn guides() {
    let (from, to) = (here().join("../../docs/guide"), here().join("../web/guide"));
    println!("cargo:rerun-if-changed={}", from.display());
    let mut files = Vec::new();
    all_files(&from, &from, &mut files);
    let mut pages = Vec::new();
    let mut wanted = vec![to.join("pages.txt")];
    for (name, path) in &files {
        let bytes = std::fs::read(path).expect("a guide");
        match name.strip_suffix(".md") {
            Some(id) => pages.extend([id.as_bytes(), b"\0", &bytes, b"\0"].concat()),
            None => {
                write_changed(&to.join(name), &bytes);
                wanted.push(to.join(name));
            }
        }
    }
    write_changed(&to.join("pages.txt"), &pages);
    let mut there = Vec::new();
    all_files(&to, &to, &mut there);
    for (_, path) in there.into_iter().filter(|(_, p)| !wanted.contains(p)) {
        std::fs::remove_file(path).expect("a guide that is gone");
    }
}

fn all_files(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).expect("a folder of guides").map(|e| e.expect("a guide").path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            all_files(&p, base, out);
        } else {
            out.push((p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"), p));
        }
    }
}

fn write_changed(path: &Path, bytes: &[u8]) {
    if !matches!(std::fs::read(path), Ok(old) if old == bytes) {
        std::fs::create_dir_all(path.parent().unwrap()).expect("app/web/guide");
        std::fs::write(path, bytes).expect("app/web/guide");
    }
}

// the commit a crash report names (crash.rs): COMMONTY_COMMIT where the
// build gives it (Nix has no .git), else git's HEAD, else "unknown"
fn commit() {
    println!("cargo:rerun-if-env-changed=COMMONTY_COMMIT");
    let hex = |s: &str| (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(here())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
    };
    let given = std::env::var("COMMONTY_COMMIT").ok().filter(|c| hex(c));
    let commit = given.or_else(|| {
        // built again when HEAD moves
        for path in [git(&["rev-parse", "--git-path", "HEAD"]), git(&["symbolic-ref", "-q", "HEAD"]).and_then(|r| git(&["rev-parse", "--git-path", &r]))].into_iter().flatten() {
            let p = here().join(path);
            if p.exists() {
                println!("cargo:rerun-if-changed={}", p.display());
            }
        }
        git(&["rev-parse", "HEAD"]).filter(|c| hex(c))
    });
    println!("cargo:rustc-env=COMMONTY_COMMIT={}", commit.unwrap_or_else(|| "unknown".into()));
}
