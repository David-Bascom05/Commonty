//! Compiles Sources/*.swift into one static library, with Apple's own
//! compiler, for an iPhone or its simulator. On Linux, where only
//! `cargo check` runs (.github/iphone-check.py), there is nothing to link and
//! nothing is compiled
use std::path::PathBuf;
use std::process::Command;

/// The oldest iOS the app runs on: app/ios/build.py says it for a whole build
const OLDEST: &str = "17.0";

fn said(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(out.status.success(), "{cmd:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("text").trim().to_string()
}

fn main() {
    println!("cargo:rerun-if-changed=Sources");
    println!("cargo:rerun-if-env-changed=IPHONEOS_DEPLOYMENT_TARGET");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("ios") || !cfg!(target_os = "macos") {
        return;
    }
    let simulator = std::env::var("CARGO_CFG_TARGET_ABI").as_deref() == Ok("sim");
    let oldest = std::env::var("IPHONEOS_DEPLOYMENT_TARGET").unwrap_or_else(|_| OLDEST.into());
    let (sdk, triple) = if simulator { ("iphonesimulator", format!("arm64-apple-ios{oldest}-simulator")) } else { ("iphoneos", format!("arm64-apple-ios{oldest}")) };
    let root = said(Command::new("xcrun").args(["--sdk", sdk, "--show-sdk-path"]));
    let swiftc = said(Command::new("xcrun").args(["--sdk", sdk, "--find", "swiftc"]));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    let mut sources: Vec<PathBuf> = std::fs::read_dir("Sources").expect("Sources").map(|e| e.expect("a source").path()).filter(|p| p.extension().is_some_and(|x| x == "swift")).collect();
    sources.sort();
    let lib = out.join("libcommonty_ios.a");
    said(Command::new(&swiftc)
        .args(["-emit-library", "-static", "-parse-as-library", "-module-name", "CommontyPhone", "-swift-version", "5", "-O", "-warnings-as-errors"])
        .args(["-sdk", &root, "-target", &triple])
        .arg("-o").arg(&lib)
        .args(&sources));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=commonty_ios");
    // Swift's own libraries: the system's, and the compiler's for what the oldest iOS has not
    println!("cargo:rustc-link-search=native={root}/usr/lib/swift");
    let tools = PathBuf::from(&swiftc);
    println!("cargo:rustc-link-search=native={}", tools.parent().and_then(|p| p.parent()).expect("a toolchain").join("lib/swift").join(sdk).display());
    for framework in ["AVFoundation", "BackgroundTasks", "CryptoKit", "Foundation", "LocalAuthentication", "Network", "Photos", "PhotosUI", "Security", "UIKit", "WebKit"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
