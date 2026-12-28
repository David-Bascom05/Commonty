// The set-up runs as administrator from the app's own folder, which the
// person can write: Windows is told to look for the DLLs it is linked with in
// its system folder alone, never beside the program.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let is = |k: &str, v: &str| std::env::var(k).is_ok_and(|x| x == v);
    if is("CARGO_CFG_TARGET_OS", "windows") && is("CARGO_CFG_TARGET_ENV", "msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
}
