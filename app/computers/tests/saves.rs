//! A computer's saves, both sides on real disks: `examples/saves.rs`, a
//! program of its own because the box's code runs its `pipe` and `start` from
//! the program it is in. Cargo builds it with the tests.
#![cfg(target_os = "linux")]

#[test]
fn a_computer_is_saved_and_brought_back_when_its_box_is_lost() {
    let me = std::env::current_exe().unwrap();
    // where it is from here is the Cargo version's own matter
    let program = me.ancestors().map(|d| d.join("examples/saves")).find(|p| p.is_file()).expect("cargo build --example saves first");
    let ended = std::process::Command::new(&program).status().unwrap_or_else(|e| panic!("{}: {e}", program.display()));
    assert!(ended.success(), "{ended}");
}
