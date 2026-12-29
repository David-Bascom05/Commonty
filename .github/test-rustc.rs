//! cargo's RUSTC_WRAPPER where tests are built (app.yml): a test program, a
//! crate's tests/*.rs, is compiled as it is, not optimised. That was over half
//! of its build, and what takes a test's time is the code under test, which
//! keeps its own level. Cargo has no profile for the one without the other.
//! Cargo's fingerprints do not see it: nothing is built again without it.
//! A program and no script: Windows starts nothing else for cargo.
//!   RUSTC_WRAPPER=$(.github/test-rustc.sh)     builds it and says where it is
use std::process::{exit, Command};

/// The compiler's arguments, a test program's without optimisation; a crate
/// built faster than level 1 (Cargo.toml) keeps its own
fn leveled(args: Vec<String>) -> Vec<String> {
    let program = |a: &String| {
        let a = a.replace('\\', "/");
        a.ends_with(".rs") && !a.contains("/src/") && (a.starts_with("tests/") || a.contains("/tests/"))
    };
    if !args.iter().any(|a| a == "--test") || !args.iter().any(program) {
        return args;
    }
    args.into_iter().map(|a| if a == "opt-level=1" { "opt-level=0".into() } else { a }).collect()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let rustc = args.next().expect("the compiler to call");
    let mut args: Vec<String> = args.collect();
    // too many for Windows' command line: cargo writes them to a file, one a line
    let mut own = None;
    if let [one] = &args[..] {
        if let Some(file) = one.strip_prefix('@') {
            let asked = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}"));
            let file = format!("{file}.leveled");
            let lines = leveled(asked.lines().map(String::from).collect());
            std::fs::write(&file, lines.join("\n")).unwrap_or_else(|e| panic!("{file}: {e}"));
            args = vec![format!("@{file}")];
            own = Some(file);
        }
    }
    let ended = Command::new(&rustc).args(leveled(args)).status();
    if let Some(file) = own {
        let _ = std::fs::remove_file(file);
    }
    match ended {
        Ok(status) => exit(status.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("{rustc}: {e}");
            exit(1)
        }
    }
}
