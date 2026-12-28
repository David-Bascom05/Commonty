use std::path::Path;

// The set-up runs as administrator from the app's own folder, which the
// person can write. So Windows is told to look for the DLLs it is linked with
// in its system folder alone, never beside the program; and the service and
// the driver's licence are in it, not beside it. They are taken from the
// folder COMMONTY_ADAPTER_PARTS names (package.yml); without one, a set-up is
// built that says it has none.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=COMMONTY_ADAPTER_PARTS");
    let is = |k: &str, v: &str| std::env::var(k).is_ok_and(|x| x == v);
    if is("CARGO_CFG_TARGET_OS", "windows") && is("CARGO_CFG_TARGET_ENV", "msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    let (parts, out) = (std::env::var("COMMONTY_ADAPTER_PARTS").ok(), std::env::var("OUT_DIR").unwrap());
    for name in ["commonty-network-adapter.exe", "wintun-LICENSE.txt"] {
        let to = Path::new(&out).join(name);
        match &parts {
            Some(d) => {
                let p = Path::new(d).join(name);
                println!("cargo:rerun-if-changed={}", p.display());
                std::fs::copy(&p, &to).expect(name);
            }
            None => std::fs::write(&to, []).expect(name),
        }
    }
}
