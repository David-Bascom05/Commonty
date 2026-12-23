//! What the admin's command and the box's agent share: a release or index is
//! read only once a release key signed exactly it under its own namespace,
//! an index never leads a box back, rollbacks are new urgent releases that
//! keep the signing trust, and the box's update memory only moves forward.
use commonty::release::{self, Newest, Place, Release, System};
use commonty::update::{within, Plan, State};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn ssh_key(dir: &Path) -> (PathBuf, PathBuf) {
    let key = dir.join("release-key");
    let ok = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "release", "-f"])
        .arg(&key)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let public = fs::read_to_string(key.with_extension("pub")).unwrap();
    let signers = dir.join("signers");
    fs::write(&signers, release::allowed_signers(&[public.trim().to_string()])).unwrap();
    (key, signers)
}

fn sign(key: &Path, namespace: &str, file: &Path) -> PathBuf {
    let ok = Command::new("ssh-keygen")
        .args(["-q", "-Y", "sign", "-n", namespace, "-f"])
        .arg(key)
        .arg(file)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    file.with_extension("json.sig")
}

fn system(signers: &str) -> System {
    System {
        system: "/nix/store/x-system".into(),
        closure: "c".into(),
        bytes: 1,
        update_state_protocol: Some(release::UPDATE_STATE_PROTOCOL),
        release_signers: Some(signers.into()),
        service_contracts: None,
        control_capabilities: None,
        control_architecture: None,
    }
}

fn a_release(counter: u64, signers: &str) -> Release {
    Release {
        counter,
        rev: format!("rev{counter}"),
        created: 1000 + counter,
        boxes: BTreeMap::from([("node1".to_string(), system(signers))]),
        order: vec![],
        urgent: false,
        rollback: None,
    }
}

#[test]
fn a_release_is_read_only_when_signed_exactly_under_the_release_namespace() {
    let dir = tempfile::tempdir().unwrap();
    let (key, signers) = ssh_key(dir.path());
    let file = dir.path().join("release.json");
    let bytes = serde_json::to_vec(&a_release(7, &"a".repeat(64))).unwrap();
    fs::write(&file, &bytes).unwrap();
    let sig = sign(&key, release::NAMESPACE, &file);
    assert_eq!(release::verify(&bytes, &sig, &signers).unwrap().counter, 7);

    let mut changed = bytes.clone();
    changed[bytes.len() / 2] ^= 1;
    assert!(release::not_signed(&release::verify(&changed, &sig, &signers).unwrap_err()));

    let other = dir.path().join("other.json");
    fs::write(&other, &bytes).unwrap();
    let index_sig = sign(&key, release::INDEX_NAMESPACE, &other);
    assert!(release::not_signed(&release::verify(&bytes, &index_sig, &signers).unwrap_err()));
}

#[test]
fn an_envelope_holds_the_index_and_its_whole_signature() {
    let sig = b"-----BEGIN SSH SIGNATURE-----\nAAAA\n-----END SSH SIGNATURE-----\n";
    let env = release::envelope(b"{\"counter\":1}", sig);
    let (m, s) = release::open_envelope(&env).unwrap();
    assert_eq!((m, s), (&b"{\"counter\":1}"[..], &sig[..]));
    assert_eq!(release::open_envelope(b"{\"counter\":1}"), None);
    assert_eq!(release::open_envelope(&env[..env.len() - 10]), None, "cut short");
}

#[test]
fn an_index_naming_an_older_release_than_the_box_keeps_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (key, signers) = ssh_key(dir.path());
    let source = "https://example.invalid/o/r/releases";
    let index = dir.path().join("os.json");
    fs::write(&index, serde_json::to_vec(&Newest::os(source, 5)).unwrap()).unwrap();
    let sig = sign(&key, release::INDEX_NAMESPACE, &index);
    let env = release::envelope(&fs::read(&index).unwrap(), &fs::read(&sig).unwrap());
    let get = |url: &str, to: &Path, _most: u64| -> anyhow::Result<()> {
        assert!(url.contains(release::OS_SIGNED), "{url}");
        fs::write(to, &env)?;
        Ok(())
    };
    let work = dir.path().join("work");
    fs::create_dir_all(&work).unwrap();
    let place = release::locate(source, Some(5), get, &work, &signers).unwrap();
    assert_eq!(place, Place { base: release::base(source, "v0.5"), counter: Some(5) });
    assert!(release::locate(source, Some(6), get, &work, &signers).is_err());
}

#[test]
fn an_index_is_taken_only_for_the_source_it_was_asked_of() {
    let source = "https://example.invalid/o/r/releases";
    assert!(Newest::os(source, 3).check(source).is_ok());
    let mut elsewhere = Newest::os(source, 3);
    elsewhere.base = "https://evil.invalid/download/v0.3".into();
    assert!(elsewhere.check(source).is_err());
    assert!(Newest::os("https://other.invalid/releases", 3).check(source).is_err());
}

#[test]
fn a_rollback_is_a_new_urgent_release_that_keeps_the_signing_trust() {
    let trust = "a".repeat(64);
    let current = a_release(9, &trust);
    let target = a_release(4, &trust);
    let order = Release::rollback_to(&current, &target, 2000).unwrap();
    assert_eq!(order.counter, 10);
    assert!(order.urgent);
    assert_eq!(order.boxes["node1"], target.boxes["node1"]);
    assert!(order.check_rollback().is_ok());

    assert!(Release::rollback_to(&target, &current, 2000).is_err(), "never forward");
    assert!(Release::rollback_to(&current, &target, 0).is_err(), "clock behind");
    assert!(Release::rollback_to(&current, &a_release(4, &"b".repeat(64)), 2000).is_err());
}

#[test]
fn the_box_tries_only_releases_newer_than_it_keeps_and_not_failed() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = State::load(dir.path()).unwrap();
    assert_eq!(s.plan(1), Plan::Try);
    s.counter = Some(5);
    s.failed.push(7);
    s.authorize(9);
    s.authorize(3);
    assert_eq!(s.authorized, Some(9), "authorization never goes back");
    assert_eq!(s.plan(5), Plan::Old);
    assert_eq!(s.plan(8), Plan::Old);
    assert_eq!(s.plan(9), Plan::Try);
    s.save(dir.path()).unwrap();
    let back = State::load(dir.path()).unwrap();
    assert_eq!((back.counter, back.authorized, back.failed.clone()), (Some(5), Some(9), vec![7]));
    assert_eq!(back.newest_counter(), Some(9));
}

#[test]
fn a_damaged_state_file_is_an_error_not_a_fresh_box() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("state.json"), b"{ half").unwrap();
    assert!(State::load(dir.path()).is_err());
}

#[test]
fn update_windows_are_hours_and_may_wrap_midnight() {
    assert!(within("3-5", 3).unwrap() && within("3-5", 4).unwrap() && !within("3-5", 5).unwrap());
    assert!(within("23-2", 23).unwrap() && within("23-2", 1).unwrap() && !within("23-2", 2).unwrap());
    for bad in ["", "3", "5-5", "24-3", "a-b", "3-25"] {
        assert!(within(bad, 3).is_err(), "{bad}");
    }
}

/// Boxes already out refuse an index or a rollback order with a field they do
/// not know, so one added to either stops every one of them updating for
/// good. A release itself may gain fields, which they pass over
#[test]
fn boxes_already_out_can_read_what_is_published_now() {
    use commonty::release::{Newest, Release, Rollback};

    let fields = |v: serde_json::Value| -> Vec<String> {
        v.as_object().unwrap().keys().cloned().collect()
    };
    let index = serde_json::to_value(Newest::os("https://example.org/o/r/releases", 7)).unwrap();
    assert_eq!(fields(index), ["base", "counter", "kind", "tag"]);
    let order = serde_json::to_value(Rollback { withdrawn: 8, target: 4 }).unwrap();
    assert_eq!(fields(order), ["target", "withdrawn"]);

    // the other way: what a newer publisher adds to a release is passed over,
    // and a release from before the waves still reads
    let release: Release = serde_json::from_str(
        r#"{"counter":7,"rev":"r","created":1,"a_later_field":true,
            "boxes":{"home1":{"system":"/nix/store/s","closure":"c","bytes":1,"another":2}}}"#,
    )
    .unwrap();
    assert!(release.order.is_empty() && !release.urgent && release.rollback.is_none());
}
