//! Stop when idle, and a computer that stops by itself, on a made-up box: its
//! systemd a script that reads one file, its clock the test's own
use commonty_compute_box::host::{own_stops, work_as, Config, Host, Record};
use commonty_compute_box::idle::{look, Look};
use commonty_compute_box::now::{ask, Now};
use commonty_compute_box::order::Order;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use std::{env, fs};

const ID: &str = "0123456789abcdef";
const NODE: &str = "dev.dana";

fn found(name: &str) -> String {
    let path = env::var_os("PATH").unwrap();
    let at = env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file()).unwrap();
    at.into_os_string().into_string().unwrap()
}

struct Made {
    dir: PathBuf,
    host: Mutex<Host>,
}

/// `vm`: what the box's systemd says of the computer's unit, from a file
fn made(name: &str, os: &str) -> Made {
    let dir = env::temp_dir().join(format!("compute-idle-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("offered")).unwrap();
    let ctl = dir.join("systemctl");
    // the real one says each unit's word on a line; a VM here is off a moment
    // after it was asked whether it runs, as one told to shut down is
    let script = format!(
        "#!{sh}\nread -r vm < {d}/vm\nread -r box < {d}/box\ncase $1 in\n  is-system-running) echo \"$box\";;\n  is-active) if [ \"$2\" = --quiet ]; then [ \"$vm\" = active ] && echo inactive > {d}/vm; else echo \"$vm\"; fi; [ \"$vm\" = active ];;\n  stop) echo inactive > {d}/vm;;\nesac\n",
        sh = found("sh"),
        d = dir.display()
    );
    fs::write(&ctl, script).unwrap();
    fs::set_permissions(&ctl, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(dir.join("vm"), "active\n").unwrap();
    fs::write(dir.join("box"), "running\n").unwrap();
    let uid = match fs::metadata(&dir).unwrap().uid() {
        0 => 100,
        own => own,
    };
    let c: Config = serde_json::from_value(json!({
        "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [uid, uid + 1],
        "state": dir.join("state"), "run": dir.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": dir.join("offered"), "nested": false,
        "attach": "/a", "systemd_run": found("true"), "systemctl": ctl, "mkfs_fat": found("true"), "mcopy": found("true"),
        "cpu_millis": 8000, "memory": 64u64 << 30,
    }))
    .unwrap();
    let mut h = Host::open(c).unwrap();
    // as a record of before this was kept: no time in it
    let r: Record = serde_json::from_value(json!({
        "settings": {"id": ID, "name": "dev", "os": os, "cpuMillis": 1000, "memory": 1u64 << 30, "rootBytes": 8u64 << 30, "homeBytes": 1u64 << 30, "where": "any",
            "networks": [{ "network": "00112233445566778899aabbccddeeff", "node": NODE }]},
        "user": "u", "ssh_keys": [], "uid": uid, "generation": 1, "backing": "/x", "running": true, "saves": 0, "trashed": null
    }))
    .unwrap();
    h.state.computers.insert(ID.into(), r);
    Made { dir, host: Mutex::new(h) }
}

impl Made {
    fn set(&self, minutes: u32) -> Value {
        ask(&Now::default(), &self.host, &json!({ "node": NODE, "stopAfter": minutes }).to_string())
    }
    fn runs(&self) -> bool {
        self.host.lock().unwrap().state.computers[ID].running
    }
    fn last(&self) -> Option<String> {
        self.host.lock().unwrap().state.computers[ID].events.last().map(|e| e.what.clone())
    }
    fn told(&self) -> Value {
        serde_json::from_slice(&fs::read(self.dir.join("run/stopped.json")).unwrap()).unwrap()
    }
    fn vm(&self, word: &str) {
        fs::write(self.dir.join("vm"), format!("{word}\n")).unwrap();
    }
}

/// The test's clock, a minute a look, and what the box sees inside
struct Clock {
    from: Instant,
    minute: u64,
    cpu: AtomicU64,
}

impl Clock {
    fn new() -> Clock {
        Clock { from: Instant::now(), minute: 0, cpu: AtomicU64::new(0) }
    }
    fn at(&self) -> Instant {
        self.from + Duration::from_secs(60 * self.minute)
    }
    /// `minutes` looks, one a minute, each finding `held`, the CPU busy for
    /// `share` of one core
    fn pass(&mut self, m: &Made, minutes: u64, held: &[&str], share: f64) {
        for _ in 0..minutes {
            self.minute += 1;
            self.cpu.fetch_add((60e6 * share) as u64, SeqCst);
            look(&m.host, self.at(), &|_, _| Ok(Look { held: held.iter().map(|h| h.to_string()).collect(), cpu: self.cpu.load(SeqCst) }));
        }
    }
    fn blind(&mut self, m: &Made, minutes: u64) {
        for _ in 0..minutes {
            self.minute += 1;
            look(&m.host, self.at(), &|_, _| Err("the VM is not answering".into()));
        }
    }
}

#[test]
fn off_until_its_owner_sets_a_time() {
    let m = made("off", "nixos");
    let mut c = Clock::new();
    c.pass(&m, 60 * 24, &[], 0.0);
    assert!(m.runs());
    let v = ask(&Now::default(), &m.host, &json!({ "node": NODE }).to_string());
    assert_eq!((&v["ok"]["stopAfter"], &v["ok"]["staysOn"]), (&json!(0), &Value::Null), "{v}");
}

#[test]
fn an_idle_one_stops_at_its_time_and_the_controller_is_told() {
    let m = made("stops", "nixos");
    assert_eq!(m.set(30)["ok"]["stopAfter"], 30);
    let mut c = Clock::new();
    c.pass(&m, 30, &[], 0.01);
    let v = ask(&Now::default(), &m.host, &json!({ "node": NODE }).to_string());
    assert_eq!(v["ok"]["staysOn"], json!([]), "{v}");
    m.vm("active");
    assert!(m.runs(), "29 minutes since the first look");
    c.pass(&m, 1, &[], 0.01);
    assert!(!m.runs());
    assert_eq!(m.last().as_deref(), Some("stopped-idle"));
    assert_eq!(m.told(), json!([ID]));
    // its time is kept, and over a restart of the service
    let v = ask(&Now::default(), &m.host, &json!({ "node": NODE }).to_string());
    assert_eq!((&v["ok"]["running"], &v["ok"]["wanted"], &v["ok"]["stopAfter"]), (&json!(false), &json!(false), &json!(30)), "{v}");
    let again = Host::open(m.host.lock().unwrap().config.clone()).unwrap();
    assert_eq!(again.state.computers[ID].stop_after, 30);
}

#[test]
fn one_in_use_never_stops() {
    for (name, held, share) in [("signed", &["signed-in"][..], 0.0), ("runs", &["nginx"][..], 0.0), ("works", &[][..], 0.2)] {
        let m = made(name, "nixos");
        m.set(15);
        let mut c = Clock::new();
        c.pass(&m, 60 * 24, held, share);
        assert!(m.runs(), "{name}");
        let v = ask(&Now::default(), &m.host, &json!({ "node": NODE }).to_string());
        assert_eq!(v["ok"]["staysOn"], if held.is_empty() { json!(["working"]) } else { json!(held) }, "its owner is told why");
    }
}

#[test]
fn use_for_a_moment_begins_the_time_again() {
    let m = made("again", "nixos");
    m.set(30);
    let mut c = Clock::new();
    c.pass(&m, 30, &[], 0.0);
    c.pass(&m, 1, &["signed-in"], 0.0);
    c.pass(&m, 30, &[], 0.0);
    assert!(m.runs());
    c.pass(&m, 1, &[], 0.0);
    assert!(!m.runs());
}

#[test]
fn one_the_box_cannot_look_into_never_stops() {
    let m = made("blind", "nixos");
    m.set(15);
    let mut c = Clock::new();
    c.blind(&m, 60 * 24);
    assert!(m.runs());
    // nor on the time it could not see
    c.pass(&m, 10, &[], 0.0);
    c.blind(&m, 10);
    c.pass(&m, 15, &[], 0.0);
    assert!(m.runs());
    c.pass(&m, 1, &[], 0.0);
    assert!(!m.runs());
}

#[test]
fn a_login_between_the_look_and_the_stop_keeps_it_on() {
    let m = made("late", "nixos");
    m.set(15);
    let c = Clock::new();
    let looks = AtomicU64::new(0);
    for n in 1..=40 {
        // from the look that would stop it on, each second look finds a login
        look(&m.host, c.from + Duration::from_secs(60 * n), &|_, _| {
            let was = looks.fetch_add(1, SeqCst);
            Ok(Look { held: if was >= 16 && was % 2 == 0 { vec!["signed-in".into()] } else { vec![] }, cpu: 0 })
        });
    }
    assert!(looks.load(SeqCst) > 40, "it came to the last look");
    assert!(m.runs());
}

#[test]
fn an_order_or_a_new_time_begins_it_again() {
    let m = made("order", "nixos");
    m.set(30);
    let mut c = Clock::new();
    c.pass(&m, 30, &[], 0.0);
    m.set(15);
    c.pass(&m, 14, &[], 0.0);
    assert!(m.runs(), "the new time counts from when it was set");
    // turned off at the last minute
    m.set(0);
    c.pass(&m, 60, &[], 0.0);
    assert!(m.runs());
    // an order of its owner's: what was counted before it is gone
    m.set(15);
    c.pass(&m, 15, &[], 0.0);
    work_as(&m.host, None, |h| h.begin(Order::Stop { id: ID.into() })).unwrap();
    m.vm("active");
    m.host.lock().unwrap().state.computers.get_mut(ID).unwrap().running = true;
    c.pass(&m, 15, &[], 0.0);
    assert!(m.runs());
    c.pass(&m, 1, &[], 0.0);
    assert!(!m.runs());
}

#[test]
fn a_time_set_while_an_order_works_is_kept() {
    let m = made("meanwhile", "nixos");
    let job = m.host.lock().unwrap().begin(Order::Stop { id: ID.into() }).unwrap();
    m.set(60);
    let done = job.run();
    m.host.lock().unwrap().finish(ID, Some("stopped"), done).unwrap();
    assert_eq!(m.host.lock().unwrap().state.computers[ID].stop_after, 60);
}

#[test]
fn only_a_time_that_makes_sense_and_only_for_a_computer() {
    let m = made("words", "nixos");
    for bad in [1, 14, 7 * 24 * 60 + 1, u32::MAX] {
        assert!(m.set(bad)["error"].is_string(), "{bad}");
    }
    for bad in [json!({ "node": NODE, "stopAfter": -1 }), json!({ "node": NODE, "stopafter": 15 }), json!({ "node": "other.dana", "stopAfter": 15 })] {
        assert!(ask(&Now::default(), &m.host, &bad.to_string())["error"].is_string(), "{bad}");
    }
    assert_eq!(m.host.lock().unwrap().state.computers[ID].stop_after, 0);
    let game = made("game", "games");
    assert!(game.set(15)["error"].is_string());
    let v = ask(&Now::default(), &game.host, &json!({ "node": NODE }).to_string());
    assert!(v["ok"].get("stopAfter").is_none(), "{v}");
}

#[test]
fn one_shut_down_from_inside_is_written_down_and_told() {
    let m = made("inside", "nixos");
    let mut up = BTreeSet::new();
    own_stops(&m.host, &mut up);
    assert!(m.runs());
    m.vm("inactive");
    own_stops(&m.host, &mut up);
    assert!(!m.runs());
    assert_eq!(m.last().as_deref(), Some("stopped-itself"));
    assert_eq!(m.told(), json!([ID]));
}

#[test]
fn what_is_no_stop_of_its_own_is_left_alone() {
    // the box shutting down takes its computers with it: they start again
    let m = made("shutdown", "nixos");
    let mut up = BTreeSet::new();
    own_stops(&m.host, &mut up);
    fs::write(m.dir.join("box"), "stopping\n").unwrap();
    m.vm("inactive");
    own_stops(&m.host, &mut up);
    assert!(m.runs());
    // one this service never saw up is still to be started
    let m = made("unseen", "nixos");
    m.vm("inactive");
    own_stops(&m.host, &mut BTreeSet::new());
    assert!(m.runs());
    // a systemd that does not answer, or one between two states
    for word in ["", "deactivating", "activating"] {
        let m = made("odd", "nixos");
        let mut up = BTreeSet::new();
        own_stops(&m.host, &mut up);
        m.vm(word);
        own_stops(&m.host, &mut up);
        assert!(m.runs(), "{word:?}");
    }
}
