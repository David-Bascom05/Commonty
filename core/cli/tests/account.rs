// `commonty account` against the users Worker's logic on this machine: the
// fleet's first invite, made with an admin SSH key (made here with
// ssh-keygen) while there is no account, the listing, and everything a
// client checks.
use commonty_accounts::codes::{invite_key, parse_invite_code};
use commonty_accounts::Speaker;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use ed25519_dalek::SigningKey;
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
fn the_first_invite_then_the_first_account_owns_the_fleet() {
    let tmp = tempfile::tempdir().unwrap();
    let (key, public) = ssh_key(tmp.path());
    fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    fs::write(
        tmp.path().join("fleet/fleet.json"),
        serde_json::json!({ "adminKeys": [public] }).to_string(),
    )
    .unwrap();
    // the fleet's key: no one's
    let fleet = [5; 32];
    let (addr, service) = serve(Service::new(fleet, vec![public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let repo = tmp.path().to_str().unwrap();
    let key = key.to_str().unwrap();
    let base = ["--repo", repo, "--url", &url, "--key", key];
    let hexed = hex::encode(fleet);
    let code_of = |out: &str| {
        out.lines()
            .find_map(|l| l.strip_prefix("Invite code: "))
            .unwrap()
            .to_string()
    };

    // fleet.json does not name the fleet's key yet: it must be given
    let mut args = vec!["account", "first-invite"];
    args.extend(base);
    let (ok, _, err) = commonty(&args);
    assert!(!ok);
    assert!(err.contains("give --owner"), "{err}");

    args.extend(["--owner", hexed.as_str()]);
    let (ok, out, err) = commonty(&args);
    assert!(ok, "{out}{err}");
    let code = code_of(&out);
    let lost = invite_key(&parse_invite_code(&code).unwrap());
    assert!(out.contains("fleet.json now names the fleet's key"), "{out}");
    let fleet_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(tmp.path().join("fleet/fleet.json")).unwrap()).unwrap();
    assert_eq!(fleet_json["usersOwner"], hexed);
    assert_eq!(fleet_json["usersUrl"], url);

    // a lost code: another, while nobody has joined, replaces it
    let mut args = vec!["account", "first-invite"];
    args.extend(base);
    let (ok, out, err) = commonty(&args);
    assert!(ok, "{out}{err}");
    assert_ne!(code_of(&out), code);
    assert!(out.contains("replaces"), "{out}");
    assert!(!out.contains("fleet.json now"), "{out}");
    let first = invite_key(&parse_invite_code(&code_of(&out)).unwrap());

    let mut list = vec!["account", "list"];
    list.extend(base);
    let (ok, out, err) = commonty(&list);
    assert!(ok, "{out}{err}");
    assert!(out.contains("1 open invites"), "{out}");

    // the first person joins with the code, as anyone does; the lost one is dead
    let u = commonty_accounts::Users::http(&url, fleet, vec![public.clone()]);
    assert!(u.hold(&lost, "david").is_err());
    u.hold(&first, "david").unwrap();
    let root = SigningKey::from_bytes(&[6; 32]);
    let device = SigningKey::from_bytes(&[7; 32]);
    let david = u.sign_up(&first, "david", &root, &device, None).unwrap();
    assert_eq!(david, Speaker::public(&first));
    {
        let s = service.lock().unwrap();
        assert_eq!(s.state().names.owner, david, "the first account owns the fleet");
    }
    let (ok, out, err) = commonty(&list);
    assert!(ok, "{out}{err}");
    assert!(out.contains("david  admin  1 ways in + recovery key  (reminded: one device)"), "{out}");
    assert!(out.contains("0 open invites"), "{out}");

    // only before the first account
    let (ok, _, err) = commonty(&args);
    assert!(!ok);
    assert!(err.contains("already has accounts"), "{err}");

    // a Worker serving another fleet's log is refused, whatever it says
    let (addr2, _) = serve(Service::new([8; 32], vec![public.clone()])).unwrap();
    let url2 = format!("http://{addr2}");
    let (ok, _, err) = commonty(&["account", "list", "--repo", repo, "--url", &url2]);
    assert!(!ok);
    assert!(err.contains("another fleet"), "{err}");
    // and not over plain http to anywhere but this machine
    let (ok, _, err) = commonty(&["account", "list", "--repo", repo, "--url", "http://users.example.org"]);
    assert!(!ok);
    assert!(err.contains("https"), "{err}");
}

#[test]
fn a_key_fleet_json_does_not_list_makes_no_invite() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, public) = ssh_key(tmp.path());
    fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    fs::write(
        tmp.path().join("fleet/fleet.json"),
        serde_json::json!({ "adminKeys": [public], "usersOwner": hex::encode([5; 32]) }).to_string(),
    )
    .unwrap();
    let (addr, service) = serve(Service::new([5; 32], vec![public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let other = tmp.path().join("other");
    fs::create_dir_all(&other).unwrap();
    let (stranger, _) = ssh_key(&other);
    let repo = tmp.path().to_str().unwrap();
    let (ok, _, err) = commonty(&[
        "account", "first-invite", "--repo", repo, "--url", &url, "--key", stranger.to_str().unwrap(),
    ]);
    assert!(!ok);
    assert!(err.contains("bad signature"), "{err}");
    assert!(service.lock().unwrap().is_empty());
}
