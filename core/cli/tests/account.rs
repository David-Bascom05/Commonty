// `commonty account` against the users Worker's logic on this machine: the
// owner's account made once with an admin SSH key (made here with
// ssh-keygen), an invite, the listing, and everything a client checks.
use commonty_accounts::codes::{invite_key, parse_invite_code};
use commonty_accounts::Speaker;
use commonty_accounts_core::signin::{Way, DEVICE};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_accounts_worker::wire::way_bytes;
use ed25519_dalek::{Signer, SigningKey};
use std::fs;
use std::path::Path;
use std::process::Command;

fn ssh_key(dir: &Path) -> (std::path::PathBuf, String) {
    let key = dir.join("admin");
    let ok = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "test admin", "-f"])
        .arg(&key)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let public = fs::read_to_string(key.with_extension("pub")).unwrap();
    (key, public.trim().to_string())
}

fn commonty(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_commonty"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn the_owner_once_then_invites() {
    let tmp = tempfile::tempdir().unwrap();
    let (key, public) = ssh_key(tmp.path());
    fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    fs::write(
        tmp.path().join("fleet/fleet.json"),
        serde_json::json!({ "adminKeys": [public] }).to_string(),
    )
    .unwrap();
    // the owner's storage key, and their app's device key and its signature
    let storage = SigningKey::from_bytes(&[5; 32]);
    let owner = storage.public();
    let device = SigningKey::from_bytes(&[6; 32]);
    let w = Way { key: device.public(), kind: DEVICE };
    let code = format!(
        "{}:{}",
        hex::encode(device.public()),
        hex::encode(Signer::sign(&device, &way_bytes(&owner, &owner, &w)).to_bytes())
    );
    let (addr, service) = serve(Service::new(owner, vec![public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let repo = tmp.path().to_str().unwrap();
    let key = key.to_str().unwrap();
    let base = ["--repo", repo, "--url", &url, "--key", key];

    let mut args = vec!["account", "create-owner", "--name", "david", "--storage-key"];
    let hexed = hex::encode(owner);
    args.extend([hexed.as_str(), "--device", &code, "--email", "david@example.org"]);
    args.extend(base);
    let (ok, out, err) = commonty(&args);
    assert!(ok, "{out}{err}");
    assert!(out.contains("david is the fleet owner's account"), "{out}");

    // only once
    let (ok, _, err) = commonty(&args);
    assert!(!ok);
    assert!(err.contains("already has accounts"), "{err}");

    let mut args = vec!["account", "invite", "--email", "ann@example.org"];
    args.extend(base);
    let (ok, out, err) = commonty(&args);
    assert!(ok, "{out}{err}");
    let code = out
        .lines()
        .find_map(|l| l.strip_prefix("Invite code: "))
        .unwrap()
        .to_string();
    let invitee = invite_key(&parse_invite_code(&code).unwrap()).public();

    let mut args = vec!["account", "list"];
    args.extend(base);
    let (ok, out, err) = commonty(&args);
    assert!(ok, "{out}{err}");
    assert!(out.contains("david  admin  1 ways in + recovery key  (reminded: one device)"), "{out}");
    assert!(out.contains("1 open invites"), "{out}");

    let s = service.lock().unwrap();
    assert!(s.state().names.invited.contains(&invitee));
    let ev = s.outbox();
    assert_eq!(ev[0].event, "invite-created");
    assert_eq!(ev[0].code.as_deref(), Some(code.as_str()));

    // the owner key is pinned in fleet.json now
    let fleet: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(tmp.path().join("fleet/fleet.json")).unwrap()).unwrap();
    assert_eq!(fleet["usersOwner"], hex::encode(owner));

    // a Worker serving another owner's log is refused, whatever it says
    let other_owner = SigningKey::from_bytes(&[8; 32]).public();
    let (addr2, _) = serve(Service::new(other_owner, vec![public.clone()])).unwrap();
    let url2 = format!("http://{addr2}");
    let (ok, _, err) = commonty(&["account", "list", "--repo", repo, "--url", &url2]);
    assert!(!ok);
    assert!(err.contains("another fleet"), "{err}");
    // and not over plain http to anywhere but this machine
    let (ok, _, err) = commonty(&["account", "list", "--repo", repo, "--url", "http://users.example.org"]);
    assert!(!ok);
    assert!(err.contains("https"), "{err}");

    // a key that is not fleet.json's is refused
    drop(s);
    let other = tmp.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let (stranger, _) = ssh_key(&other);
    let mut args = vec!["account", "invite", "--repo", repo, "--url", &url, "--key"];
    args.push(stranger.to_str().unwrap());
    let (ok, _, err) = commonty(&args);
    assert!(!ok);
    assert!(err.contains("bad signature"), "{err}");
}
