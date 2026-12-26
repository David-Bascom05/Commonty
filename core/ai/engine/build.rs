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
        } else if p.extension().is_some_and(|x| x == "a") {
            out.push(p);
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=vendor");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("engine");
    run(Command::new("cmake")
        .arg("-S").arg(manifest.join("native"))
        .arg("-B").arg(&out)
        .arg("-DCMAKE_BUILD_TYPE=Release")
        .arg(format!("-DCOMMONTY_VULKAN={}", if std::env::var_os("CARGO_FEATURE_VULKAN").is_some() { "ON" } else { "OFF" }))
        .arg("-DCMAKE_POLICY_VERSION_MINIMUM=3.5"));
    let mut build = Command::new("cmake");
    build.arg("--build").arg(&out).args(["--target", "commonty_engine"]);
    // make takes its turns from cargo's own jobs, so the two together never run more compilers than cargo was given;
    // without cargo's (or with another generator) as many as cargo was given
    match std::env::var("CARGO_MAKEFLAGS") {
        Ok(flags) if out.join("Makefile").exists() => { build.env("MAKEFLAGS", flags); }
        _ => { build.args(["-j", &std::env::var("NUM_JOBS").unwrap_or_else(|_| "2".into())]); }
    }
    run(&mut build);

    let mut libs = Vec::new();
    find_libs(&out, &mut libs);
    // consumers before what they use: engine, whisper, then ggml's parts
    let rank = |name: &str| match name {
        "commonty_engine" => 0,
        "whisper" => 1,
        "ggml" => 2,
        "ggml-vulkan" => 3,
        "ggml-cpu" => 4,
        "ggml-base" => 5,
        // after the backend that calls it
        "commonty_vkloader" => 7,
        _ => 6,
    };
    let mut names: Vec<(i32, String, PathBuf)> = libs
        .iter()
        .filter_map(|p| {
            let stem = p.file_stem()?.to_str()?.strip_prefix("lib")?.to_string();
            Some((rank(&stem), stem, p.parent()?.to_path_buf()))
        })
        .collect();
    names.sort();
    for (_, name, dir) in &names {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static={name}");
    }
    println!("cargo:rustc-link-lib=stdc++");
    println!("cargo:rustc-link-lib=m");
    println!("cargo:rustc-link-lib=pthread");
    println!("cargo:rustc-link-lib=dl");
}
