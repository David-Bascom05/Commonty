//! commonty-ci-public-fixture promises tests/ci/public-ci-vm.py three
//! commands (controller, public-send, public-check); any other fails loudly.

use std::process::Command;

#[test]
fn an_unknown_command_fails_and_names_the_commands() {
    let out = Command::new(env!("CARGO_BIN_EXE_commonty-ci-public-fixture")).arg("public-nothing").output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("controller STATE | public-send"));
}
