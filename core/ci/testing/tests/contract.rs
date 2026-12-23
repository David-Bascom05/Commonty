//! commonty-ci-fixture promises the VM tests (tests/ci/*.py) a fixed command
//! line: `pins` prints the fixture's fixed fleet, controller, authority and box
//! keys as JSON, the same every run, and any other command fails loudly.

use ed25519_dalek::SigningKey;
use std::process::Command;

fn fixture(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_commonty-ci-fixture")).args(args).output().unwrap()
}

fn public(n: u8) -> String {
    hex::encode(SigningKey::from_bytes(&[n; 32]).verifying_key().as_bytes())
}

#[test]
fn pins_names_the_fixed_fleet_controller_authority_and_box_keys() {
    let out = fixture(&["pins"]);
    assert!(out.status.success());
    let pins: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(pins["fleet"], hex::encode([6u8; 32]));
    assert_eq!(pins["controller"], public(5));
    assert_eq!(pins["authority"], public(4));
    assert_eq!(pins["target"], public(9));
    assert_eq!(pins["controller_epoch"], 1);
    assert_eq!(pins["minimum_policy_revision"], 1);
}

#[test]
fn pins_are_the_same_every_run() {
    assert_eq!(fixture(&["pins"]).stdout, fixture(&["pins"]).stdout);
}

#[test]
fn pins_read_as_the_clients_pins() {
    let out = fixture(&["pins"]);
    let mut v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    // the client's Pins are the fleet, controller and target; the rest is for the box
    let m = v.as_object_mut().unwrap();
    m.remove("authority");
    m.remove("minimum_policy_revision");
    let pins: commonty_ci_client::start::Pins = serde_json::from_value(v).unwrap();
    assert_eq!(pins.target, public(9));
}

#[test]
fn an_unknown_or_short_command_fails() {
    for args in [&["nope"][..], &[][..], &["verify"][..], &["pins", "extra"][..]] {
        let out = fixture(args);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
    }
}
