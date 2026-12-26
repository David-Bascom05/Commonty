// cargo's RUSTC_WRAPPER where tests are built (app.yml): a test program, a
// crate's tests/*.rs, is compiled as it is, not optimised. That was over half
// of its build, and what takes a test's time is the code under test, which
// keeps its own level. Cargo has no profile for the one without the other.
// Cargo's fingerprints do not see it: nothing is built again without it.
// A program and not a script, as cargo starts no script on Windows; the step
// compiles it. Tests: .github/tests/test_test_rustc.py
use std::ffi::OsString;
use std::process::{exit, Command};

/// Whether this is the path of a crate's test program
fn program(arg: &str) -> bool {
    let path = arg.replace('\\', "/");
    path.ends_with(".rs") && !path.contains("/src/") && (path.starts_with("tests/") || path.contains("/tests/"))
}

fn main() {
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.is_empty() {
        eprintln!("test-rustc <rustc> <its arguments>");
        exit(2);
    }
    let rustc = args.remove(0);
    let test = args.iter().any(|a| a == "--test") && args.iter().any(|a| a.to_str().is_some_and(program));
    for a in args.iter_mut() {
        // a crate built faster than that (Cargo.toml) keeps its level
        if test && *a == "opt-level=1" {
            *a = "opt-level=0".into();
        }
    }
    match Command::new(&rustc).args(&args).status() {
        Ok(ended) => exit(ended.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("{}: {e}", rustc.to_string_lossy());
            exit(1);
        }
    }
}
