//! The new device is an Android phone: every device is lost, and the app on an
//! emulator, signed in on its own screens with the recovery key alone, shows
//! what was there. tests/android/lost.sh is the person's side. The fleet and
//! the lost device are this machine's; the phone reaches them over `adb
//! reverse`. Run by .github/workflows/android-lost.yml
use super::*;

/// The app as an APK, and the Android SDK with an emulator
const APK: &str = "COMMONTY_LOST_APK";
const SDK: &str = "COMMONTY_LOST_SDK";

#[test]
#[ignore = "needs an Android emulator and the app's APK (.github/workflows/android-lost.yml)"]
fn a_phone_shows_it_too() {
    let given = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let (apk, sdk) = (given(APK), given(SDK));
    let tmp = tempfile::tempdir().unwrap();
    let at = tmp.path();
    let stands = stands(at, 2);
    play("lost", at);
    loses(at, "lost");
    let f = &stands.fleet;
    let fleet = json!({ "usersUrl": f.url, "usersOwner": hex::encode(f.owner), "adminKeys": [f.admin], "usersNamesKey": hex::encode(f.names),
        "mailUrl": f.mail, "mailWorkerKey": hex::encode(f.hold), "sshDomain": "commonty.org", "testBoxes": f.boxes });
    std::fs::write(at.join("test-fleet.json"), fleet.to_string()).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/android/lost.sh");
    let went = Command::new("bash").arg(script).args([&apk, &sdk]).arg(at).env("TMPDIR", at).current_dir(at).status().unwrap();
    stands.rt.shutdown_background();
    assert!(went.success(), "the phone did not show what was there");
}
