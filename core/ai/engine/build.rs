// Builds the vendored whisper.cpp and ggml (CPU) and our C layer with CMake,
// then links them statically. No download: everything is in vendor/.
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(cmd: &mut Command) {
    let status = cmd.status().expect("cmake must be installed to build the engine");
    assert!(status.success(), "engine build step failed: {cmd:?}");
}

fn find_libs(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("the engine's build folder") {
        let p = e.expect("the engine's build folder").path();
        if p.is_dir() {
            find_libs(&p, out);
        } else if p.extension().is_some_and(|x| x == "a" || x == "lib") {
            out.push(p);
        }
    }
}

/// The engine built with CMake in this crate's own build folder; where its libraries are
fn built(os: &str) -> PathBuf {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("engine");
    let mut configure = Command::new("cmake");
    configure
        .arg("-S").arg(manifest.join("native"))
        .arg("-B").arg(&out)
        .arg("-DCMAKE_BUILD_TYPE=Release")
        .arg(format!("-DCOMMONTY_VULKAN={}", if std::env::var_os("CARGO_FEATURE_VULKAN").is_some() { "ON" } else { "OFF" }))
        .arg("-DCMAKE_POLICY_VERSION_MINIMUM=3.5");
    if os == "macos" {
        // the processor this app is for, which may be the other Mac's
        configure.arg(format!("-DCMAKE_OSX_ARCHITECTURES={}", if std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|a| a == "aarch64") { "arm64" } else { "x86_64" }));
    }
    run(&mut configure);
    let mut build = Command::new("cmake");
    build.arg("--build").arg(&out).args(["--config", "Release", "--target", "commonty_engine"]);
    // make takes its turns from cargo's own jobs, so the two together never run more compilers than cargo was given;
    // without cargo's (or with another generator) as many as cargo was given
    match std::env::var("CARGO_MAKEFLAGS") {
        Ok(flags) if out.join("Makefile").exists() => { build.env("MAKEFLAGS", flags); }
        _ => { build.args(["-j", &std::env::var("NUM_JOBS").unwrap_or_else(|_| "2".into())]); }
    }
    run(&mut build);
    out
}

fn main() {
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-env-changed=COMMONTY_ENGINE_BUILT");
    let target = |what: &str| std::env::var(format!("CARGO_CFG_TARGET_{what}")).unwrap_or_default();
    let (os, windows_ms) = (target("OS"), target("ENV") == "msvc");
    // the phone's app has no engine: Dictation's Android part is not built yet (lib.rs, `native!`)
    if os == "android" {
        return;
    }
    // Nix builds it once for every build of this crate (core/rust.nix, `engine`), without the GPU
    let out = match std::env::var_os("COMMONTY_ENGINE_BUILT") {
        Some(dir) if std::env::var_os("CARGO_FEATURE_VULKAN").is_none() => PathBuf::from(dir),
        _ => built(&os),
    };

    let mut libs = Vec::new();
    find_libs(&out, &mut libs);
    // consumers before what they use: engine, whisper and mtmd, llama (which mtmd uses), then ggml's parts
    let rank = |name: &str| match name {
        "commonty_engine" => 0,
        "mtmd" | "whisper" => 1,
        "llama" => 2,
        "ggml" => 3,
        "ggml-vulkan" => 4,
        "ggml-cpu" => 4,
        "ggml-base" => 5,
        _ => 5,
    };
    let mut names: Vec<(i32, String, PathBuf)> = libs
        .iter()
        .filter_map(|p| {
            let stem = p.file_stem()?.to_str()?;
            // `ggml.a` on Windows, `libggml.a` elsewhere
            let stem = stem.strip_prefix("lib").unwrap_or(stem).to_string();
            Some((rank(&stem), stem, p.parent()?.to_path_buf()))
        })
        .collect();
    names.sort();
    for (_, name, dir) in &names {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static={name}");
    }
    // the C++ library and what ggml asks of the system
    let system: &[&str] = match os.as_str() {
        "macos" => &["c++", "framework=Accelerate"],
        "windows" if windows_ms => &["advapi32"],
        "windows" => &["stdc++", "advapi32"],
        _ => &["stdc++", "m", "pthread", "dl"],
    };
    for lib in system {
        println!("cargo:rustc-link-lib={lib}");
    }
}
