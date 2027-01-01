//! A phone backs its photos up while Commonty is locked or closed: the app on
//! an Android emulator, signed in to this machine's made-up fleet, and a
//! computer of the same person that files in what the phone's own jobs sent.
//! tests/android/photos.sh is the phone's and the person's side; it asks here
//! for what the boxes and the computer have. Run by
//! .github/workflows/android-lost.yml
use super::*;
use sha2::{Digest, Sha256};

/// The app as an APK, and an Android SDK with an Android 16 emulator
const APK: &str = "COMMONTY_LOST_APK";
const SDK: &str = "COMMONTY_PHOTOS_SDK";

// the sealed parts of uploads at the boxes
fn parts(at: &Path) -> usize {
    use commonty_storage::boxes::{DirStore, PieceStore};
    let of = |n: u8| DirStore::open(&at.join(format!("box{n}"))).unwrap().list("").unwrap().iter().filter(|n| n.contains("drops/")).count();
    of(0) + of(1)
}

// the library once nothing whole waits to be filed in: each original's SHA-256
fn library(d: &Arc<Device>) -> String {
    let waiting = || d.with_client(|c| Ok(c.drops())).unwrap().waiting().len();
    let ids = || {
        commonty_app_photos::photos::read_again(d);
        let months = photos(d, json!({ "do": "summary" }));
        let mut all: Vec<String> = months.as_array().unwrap().iter()
            .flat_map(|m| photos(d, json!({ "do": "month", "month": m["month"] })).as_array().unwrap().clone())
            .map(|p| id(&p)).collect();
        all.sort();
        all
    };
    until("not all is filed in", || {
        d.photos_file_in();
        let _ = d.sync_now();
        waiting() == 0
    });
    // and what the unlocked phone added itself
    let _ = d.sync_now();
    let mut all: Vec<String> = ids().iter()
        .map(|p| hex::encode(Sha256::digest(&d.photos_download(&json!({ "id": p, "original": true })).unwrap().1))).collect();
    all.sort();
    all.join("\n")
}

#[test]
#[ignore = "needs an Android emulator and the app's APK (.github/workflows/android-lost.yml)"]
fn a_locked_phone_backs_up() {
    let given = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let (apk, sdk) = (given(APK), given(SDK));
    let tmp = tempfile::tempdir().unwrap();
    let at = tmp.path();
    let stands = stands(at, 2);
    let f = &stands.fleet;
    let d = f.device(&at.join("computer"));
    d.sign_in(&SignIn::Hold { invite: f.invite.clone(), name: "ann".into() }).unwrap();
    std::fs::write(at.join("recovery-key"), d.test_sign_up(pin()).unwrap().recovery.unwrap()).unwrap();
    goes_on(&d);
    known(&d, f);
    photos(&d, json!({ "do": "session" }));
    sent(&d);
    let fleet = json!({ "usersUrl": f.url, "usersOwner": hex::encode(f.owner), "adminKeys": [f.admin], "usersNamesKey": hex::encode(f.names),
        "mailUrl": f.mail, "mailWorkerKey": hex::encode(f.hold), "sshDomain": "commonty.org", "testBoxes": f.boxes });
    std::fs::write(at.join("test-fleet.json"), fleet.to_string()).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/android/photos.sh");
    let mut phone = Command::new("bash").arg(script).args([&apk, &sdk]).arg(at).env("TMPDIR", at).current_dir(at).spawn().unwrap();
    let mut n = 1;
    let went = loop {
        if let Some(went) = phone.try_wait().unwrap() { break went; }
        let ask = at.join(format!("ask-{n}"));
        if ask.exists() {
            let asked = std::fs::read_to_string(ask).unwrap();
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| if asked == "parts" { parts(at).to_string() } else { library(&d) }));
            std::fs::write(at.join("answer.new"), answer.unwrap_or_else(|_| "no answer".into()) + "\n").unwrap();
            std::fs::rename(at.join("answer.new"), at.join(format!("answer-{n}"))).unwrap();
            n += 1;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    stands.rt.shutdown_background();
    let said = |name: &str| if at.join(name).exists() { std::fs::read_to_string(at.join(name)).unwrap() } else { String::new() };
    assert!(went.success(), "photos.sh ended at step {:?} ({went}): {}", said("step").trim(), said("stopped").trim());
}
