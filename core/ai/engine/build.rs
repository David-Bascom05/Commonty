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

/// The NDK's compiler, as its own CMake file sets it up: the one named for this processor (app/android.nix), or the NDK's
fn android(arch: &str) -> Vec<String> {
    let under = std::env::var("TARGET").unwrap_or_default().replace('-', "_");
    let named = format!("CMAKE_TOOLCHAIN_FILE_{under}");
    println!("cargo:rerun-if-env-changed={named}");
    let file = std::env::var(&named).ok().or_else(|| {
        let ndk = ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"].iter().find_map(|n| std::env::var(n).ok())?;
        Some(format!("{ndk}/build/cmake/android.toolchain.cmake"))
    });
    let file = file.expect("ANDROID_NDK_HOME must name the NDK to build the engine for a phone");
    let abi = if arch == "aarch64" { "arm64-v8a" } else { "x86_64" };
    // minSdk in app/android/app/build.gradle.kts
    vec![format!("-DCMAKE_TOOLCHAIN_FILE={file}"), format!("-DANDROID_ABI={abi}"), "-DANDROID_PLATFORM=android-28".into()]
}

fn main() {
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=vendor");
    let target = |what: &str| std::env::var(format!("CARGO_CFG_TARGET_{what}")).unwrap_or_default();
    let (os, windows_ms) = (target("OS"), target("ENV") == "msvc");
    // a phone has the networks alone (net.rs): Dictation's part for it is not built yet (lib.rs, `native!`). A TV of 32
    // bits has neither
    let phone = os == "android";
    println!("cargo:rustc-check-cfg=cfg(commonty_nets)");
    println!("cargo:rerun-if-env-changed=COMMONTY_NO_C");
    if phone && target("ARCH") == "arm" {
        return;
    }
    println!("cargo:rustc-cfg=commonty_nets");
    // a lint for a phone on a computer without its compiler (.github/ready.py): nothing of it is linked
    if phone && std::env::var_os("COMMONTY_NO_C").is_some() {
        return;
    }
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
        configure.arg(format!("-DCMAKE_OSX_ARCHITECTURES={}", if target("ARCH") == "aarch64" { "arm64" } else { "x86_64" }));
    }
    if phone {
        configure.arg("-DCOMMONTY_NETS_ONLY=ON").args(android(&target("ARCH")));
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
        // the NDK's own, put into the library: the app carries no other
        "android" => &["static:-bundle=c++_static", "static:-bundle=c++abi", "m", "dl"],
        "windows" if windows_ms => &["advapi32"],
        "windows" => &["stdc++", "advapi32"],
        _ => &["stdc++", "m", "pthread", "dl"],
    };
    for lib in system {
        println!("cargo:rustc-link-lib={lib}");
    }
}
