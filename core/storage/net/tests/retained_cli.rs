use commonty_storage::boxes::{DirStore, PieceStore};
use std::process::Command;

#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn retained_cli_exports_without_a_device_account_and_preserves_source() {
    let source = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let missing_device = output.path().join("no-device-account");
    let store = DirStore::create(source.path()).unwrap();
    store.put("index/fixture", b"synthetic sealed catalog").unwrap();
    store.delete("index/fixture").unwrap();

    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_commonty-storage"));
        command.env("COMMONTY_STORAGE_DIR", &missing_device)
            .arg("retained").arg(source.path());
        command
    };
    let listed = command().arg("list").output().unwrap();
    assert!(listed.status.success(), "{}", String::from_utf8_lossy(&listed.stderr));
    let records: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let record = &records.as_array().unwrap()[0];
    assert_eq!(record["name"], "index/fixture");
    let digest = record["digest"].as_str().unwrap();
    let destination = output.path().join("recovered-blob");
    let exported = command().args(["export", "index/fixture", digest])
        .arg(&destination).output().unwrap();
    assert!(exported.status.success(), "{}", String::from_utf8_lossy(&exported.stderr));
    assert_eq!(std::fs::read(&destination).unwrap(), b"synthetic sealed catalog");
    assert!(!missing_device.exists(), "raw recovery must not initialize a device");
    assert!(!store.exists("index/fixture").unwrap(), "export must not restore into its source");
    let refused = command().args(["export", "index/fixture", digest])
        .arg(&destination).output().unwrap();
    assert!(!refused.status.success(), "export must refuse overwriting an existing file");
    assert_eq!(store.retained_versions().unwrap().len(), 1);
}
