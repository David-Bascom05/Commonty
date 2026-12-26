//! A computer's name and keys changed after it was made
use commonty_compute_box::host::{work_as, Config, Host, Record};
use commonty_compute_box::keys::{settle, settle_with, Change};
use commonty_compute_box::now::{ask, Now};
use commonty_compute_box::order::Order;
use serde_json::{json, Value};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::{fs, path::PathBuf, sync::Mutex};

const ID: &str = "0123456789abcdef";
const LAPTOP: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri";

fn phone() -> String {
    ssh_key::PublicKey::from(ssh_key::public::Ed25519PublicKey([7; 32])).to_openssh().unwrap()
}

/// One computer, and a systemd of the test's own: it runs while the file
/// `up` is there, each stop takes it away, and nothing starts
fn host(name: &str, os: &str, up: bool) -> (PathBuf, Mutex<Host>) {
    let d = std::env::temp_dir().join(format!("compute-changed-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    if up {
        fs::write(d.join("up"), b"").unwrap();
    }
    let sh = std::env::split_paths(&std::env::var_os("PATH").unwrap()).map(|p| p.join("sh")).find(|p| p.is_file()).unwrap();
    let script = |name: &str, body: &str| {
        let p = d.join(name);
        fs::write(&p, format!("#!{}\n{body}\n", sh.display())).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p
    };
    let up = d.join("up");
    let systemctl = script("systemctl", &format!("echo \"$1\" >> {0}.log\ncase $1 in is-active) test -e {0};; stop) rm -f {0};; esac", up.display()));
    let systemd_run = script("systemd-run", &format!("echo run >> {}.log; exit 1", up.display()));
    let uid = match fs::metadata(&d).unwrap().uid() {
        0 => 100,
        own => own,
    };
    let c: Config = serde_json::from_value(json!({
        "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [uid, uid + 1],
        "state": d.join("state"), "run": d.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": d.join("offered"), "nested": false,
        "attach": "/a", "systemd_run": systemd_run, "systemctl": systemctl, "mkfs_fat": "/m", "mcopy": "/mc",
        "cpu_millis": 8000, "memory": 64u64 << 30, "placed_within": 1,
    })).unwrap();
    let mut h = Host::open(c).unwrap();
    // as a box kept it before keys had names
    let r: Record = serde_json::from_value(json!({
        "settings": {"id": ID, "name": "dev", "os": os, "cpuMillis": 1000, "memory": 1u64 << 30, "rootBytes": 8u64 << 30, "homeBytes": 1u64 << 30, "where": "any",
            "networks": [{"network": "07".repeat(32), "node": "dev.alice"}]},
        "user": "alice", "ssh_keys": [format!("{LAPTOP} commonty")], "uid": uid, "generation": 1, "backing": "/x", "running": up.exists(), "saves": 0, "trashed": null
    })).unwrap();
    h.state.computers.insert(ID.into(), r);
    let disks = d.join("state/computers").join(ID);
    fs::create_dir_all(&disks).unwrap();
    for f in ["root.qcow2", "home.qcow2"] {
        fs::write(disks.join(f), b"disk").unwrap();
    }
    fs::write(d.join("state/keys").join(ID), b"k").unwrap();
    (d, Mutex::new(h))
}

fn record(h: &Mutex<Host>) -> Record {
    h.lock().unwrap().state.computers[ID].clone()
}
fn rename(name: &str, network: &str) -> Order {
    serde_json::from_value(json!({"do": "rename", "id": ID, "name": name, "networks": [{"network": network.repeat(32), "node": format!("{name}.alice")}]})).unwrap()
}

#[test]
fn a_stopped_computer_has_its_new_name_at_its_next_start() {
    let (d, h) = host("stopped", "nixos", false);
    for _ in 0..2 {
        work_as(&h, None, |h| h.begin(rename("work", "07"))).unwrap();
        let r = record(&h);
        assert_eq!((r.settings.name.as_str(), r.settings.networks[0].node.as_str()), ("work", "work.alice"));
        assert_eq!(r.generation, 2, "the guest sets itself up again, once");
    }
    assert_eq!(h.lock().unwrap().status()["computers"][0]["name"], "work");
    assert!(work_as(&h, None, |h| h.begin(rename("more", "08"))).is_err(), "another network");
    assert!(work_as(&h, None, |h| h.begin(rename("No Label", "07"))).is_err());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn a_running_one_is_not_stopped_for_a_name_the_network_does_not_know() {
    let (d, h) = host("running", "nixos", true);
    let t = std::time::Instant::now();
    let e = work_as(&h, None, |h| h.begin(rename("work", "07"))).unwrap_err();
    assert!(e.contains("private network") && t.elapsed().as_secs() >= 1, "{e}");
    assert!(d.join("up").exists(), "still running");
    let r = record(&h);
    assert_eq!((r.settings.name.as_str(), r.generation, r.running), ("dev", 1, true));
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn one_that_does_not_start_by_its_new_name_keeps_the_old() {
    let (d, h) = host("back", "nixos", true);
    h.lock().unwrap().state.computers.get_mut(ID).unwrap().settings.networks.clear();
    let order: Order = serde_json::from_value(json!({"do": "rename", "id": ID, "name": "work", "networks": []})).unwrap();
    assert!(work_as(&h, None, |h| h.begin(order)).is_err());
    assert_eq!(fs::read_to_string(d.join("up.log")).unwrap().matches("run").count(), 2, "by the new name, then by the old");
    let r = record(&h);
    assert_eq!((r.settings.name.as_str(), r.generation), ("dev", 1));
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn a_game_server_keeps_its_name_and_lets_nobody_in() {
    let (d, h) = host("game", "games", false);
    assert!(work_as(&h, None, |h| h.begin(rename("work", "07"))).is_err());
    assert!(h.lock().unwrap().change_key("dev.alice", Change::Add { key: phone(), name: "phone".into() }).is_err());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn a_key_is_let_in_and_taken_out_once_the_computer_hears() {
    let (d, h) = host("keys", "nixos", true);
    let now = Now::default();
    let say = |key: Value| ask(&now, &h, &json!({"node": "dev.alice", "key": key}).to_string());
    // its guest agent is not there: kept, and said to wait
    let v = say(json!({"add": {"key": format!("{} me@phone", phone()), "name": "Phone\n"}}))["ok"].clone();
    assert_eq!(v["keys"], json!([{"key": LAPTOP, "name": null, "due": false}, {"key": phone(), "name": "Phone", "due": true}]));
    assert_eq!(h.lock().unwrap().keys_due(), [ID]);
    // the agent takes it
    let mut asked = vec![];
    let log = std::sync::Arc::new(Mutex::new(vec![]));
    let agent = |fails: bool| {
        let log = log.clone();
        move |_: &Config, _: &Record| -> Result<Box<dyn FnMut(&Value) -> Result<Value, String>>, String> {
            Ok(Box::new(move |v: &Value| {
                log.lock().unwrap().push(v.clone());
                if fails { Err("no such user".into()) } else { Ok(json!({})) }
            }))
        }
    };
    assert!(settle_with(&h, ID, agent(true)).is_err());
    assert_eq!(record(&h).keys_due.len(), 1, "refused: still to take");
    settle_with(&h, ID, agent(false)).unwrap();
    asked.append(&mut log.lock().unwrap());
    // the empty line last: the file ends with a line break
    let told = |what: &str, keys: Vec<String>| json!({"execute": format!("guest-ssh-{what}-authorized-keys"), "arguments": {"username": "alice", "keys": keys}});
    assert_eq!(asked[1..], [told("remove", vec!["".into()]), told("add", vec![phone(), "".into()])]);
    assert!(h.lock().unwrap().keys_due().is_empty());
    // out again: the laptop's, then not the last one
    let v = say(json!({"remove": {"key": LAPTOP}}))["ok"].clone();
    assert_eq!((v["keys"].as_array().unwrap().len(), &v["leaving"]), (1, &json!([{"key": LAPTOP, "name": ""}])));
    assert!(say(json!({"remove": {"key": phone()}}))["error"].as_str().unwrap().contains("only key"));
    settle_with(&h, ID, agent(false)).unwrap();
    assert_eq!(*log.lock().unwrap(), [told("remove", vec![LAPTOP.into(), "".into()]), told("add", vec!["".into()])]);
    // nothing that is not a key, no other computer's, no other word
    for bad in [json!({"add": {"key": "command=\"sh\" ssh-ed25519 AAAA", "name": "x"}}), json!({"add": {"key": format!("{}\nssh-ed25519 AAAA", phone()), "name": "x"}}), json!({"reset": {}})] {
        assert!(say(bad.clone())["error"].is_string(), "{bad}");
    }
    assert!(ask(&now, &h, &json!({"node": "dev.bob", "key": {"remove": {"key": phone()}}}).to_string())["error"].is_string());
    // on disk, and what happened is in its activity
    let again = Host::open(h.lock().unwrap().config.clone()).unwrap();
    assert_eq!(again.state.computers[ID].ssh_keys, [phone()]);
    let said: Vec<_> = record(&h).events.iter().map(|e| (e.what.clone(), e.why.clone())).collect();
    assert_eq!(said, [("key-added".to_string(), Some("Phone".to_string())), ("key-removed".into(), None)]);
    let _ = fs::remove_dir_all(&d);
}

// a change made while an order works on the computer is not undone by it,
// and is taken after it
#[test]
fn a_key_changed_during_an_order_stays() {
    let (d, h) = host("during", "nixos", false);
    let job = h.lock().unwrap().begin(Order::Stop { id: ID.into() }).map_err(|e| panic!("{e}")).ok().unwrap();
    h.lock().unwrap().change_key("dev.alice", Change::Add { key: phone(), name: "Phone".into() }).unwrap();
    // never beside the order's own talk with the guest
    fs::write(d.join("up"), b"").unwrap();
    settle(&h, ID).unwrap();
    fs::remove_file(d.join("up")).unwrap();
    let done = job.run();
    h.lock().unwrap().finish(ID, Some("stopped"), done).unwrap();
    let r = record(&h);
    assert_eq!((r.ssh_keys.len(), r.keys_due.len(), r.key_names[&phone()].as_str()), (2, 1, "Phone"));
    let _ = fs::remove_dir_all(&d);
}
