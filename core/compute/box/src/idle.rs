// Stop when idle (docs/design/compute.md, Built and not yet): a computer its
// owner gave a time (`Record::stop_after`, minutes; none until they do) is
// stopped once nothing ran in it and nobody was signed in for that long.
//
// Never one that is in use, so what is not known counts as use: each minute
// the box asks the guest agent for the cgroup of every process. Only what the
// image itself keeps running (`OWN`) is nothing; a login, a
// program left behind by one, any other service, a container, a job of the
// image's own service or a guest that does not answer all keep it on. So does
// work the box sees its CPU do. The last look is the moment before the stop.

use crate::host::{self, lock, Config, Host, Record};
use crate::order::Order;
use crate::{now, qmp};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// how often a computer with a time set is looked into
pub const LOOK_EVERY: Duration = Duration::from_secs(60);
/// good looks further apart than this say nothing of the time between
const GAP: Duration = Duration::from_secs(180);
/// what the guest agent has to answer in, all together
const AGENT: Duration = Duration::from_secs(8);
/// the time an owner may set, in minutes; 0 is never
pub const LEAST: u32 = 15;
pub const MOST: u32 = 7 * 24 * 60;
/// CPU between two looks past this share of one core is work
const WORK: f64 = 0.05;
/// what keeps a computer on, told to its owner, at most
const TOLD: usize = 5;

/// Someone is signed in, or left something running there, among what keeps a computer on
pub const SIGNED_IN: &str = "signed-in";
/// Its CPU works, with nothing seen that would
pub const WORKING: &str = "working";
/// The box could not look
pub const UNKNOWN: &str = "unknown";

/// The services the image keeps running (core/compute/images/nixos.nix, as
/// one says itself: the test's words), each with the processes it has idle:
/// one more is a connection, a build or a job
const OWN: &[(&str, usize)] = &[
    ("systemd-journald.service", 1), ("systemd-logind.service", 1), ("systemd-networkd.service", 1), ("systemd-resolved.service", 1),
    ("systemd-timesyncd.service", 1), ("systemd-oomd.service", 1), ("systemd-udevd.service", 1), ("dbus-broker.service", 2),
    ("nscd.service", 1), ("nix-daemon.service", 1), ("sshd.service", 1), ("system-getty.slice/getty@tty1.service", 1),
    ("system-serial\\x2dgetty.slice/serial-getty@ttyS0.service", 1),
];
/// Those whose number of processes says nothing: the agent runs this very look
const ANY: &[&str] = &["qemu-guest-agent.service", "systemd-userdbd.service"];

/// Prints the cgroup of every process, by the shell alone: no program of the
/// guest is needed or trusted to be there
const LOOK: &str = "for f in /proc/[0-9]*/cgroup; do while read -r l; do echo \"$l\"; done < \"$f\"; done 2>/dev/null; echo end";

/// What of the guest's processes is somebody's, from what `LOOK` printed:
/// empty when only the image's own services wait. Err when it does not say
pub fn in_use(said: &str) -> Result<Vec<String>, String> {
    let all = said.strip_suffix("end\n").ok_or("the look was cut short")?;
    let mut held = BTreeSet::new();
    let mut own: BTreeMap<&str, usize> = BTreeMap::new();
    let mut init = false;
    for l in all.lines() {
        // one hierarchy, as systemd has had it on every image
        let path = l.strip_prefix("0::/").ok_or("the computer does not say what runs")?;
        match path {
            // the kernel's own threads
            "" => continue,
            "init.scope" => {
                init = true;
                continue;
            }
            _ => {}
        }
        if let Some(user) = path.strip_prefix("user.slice/") {
            // a login's manager stays a moment after it, and is nothing
            let manager = user.split_once('/').is_some_and(|(_, p)| p.starts_with("user@") && p.ends_with(".service/init.scope"));
            if user.contains("/session-") {
                held.insert(SIGNED_IN.to_string());
            } else if !manager {
                held.insert(name(user));
            }
            continue;
        }
        let unit = path.strip_prefix("system.slice/").unwrap_or(path);
        // udevd's own processes are a folder further in
        let unit = unit.strip_suffix("/udev").unwrap_or(unit);
        if ANY.contains(&unit) {
            continue;
        }
        *own.entry(unit).or_default() += 1;
    }
    if !init {
        return Err("the computer does not say what runs".into());
    }
    held.extend(own.iter().filter(|(u, n)| !OWN.iter().any(|(own, most)| own == *u && **n <= *most)).map(|(u, _)| name(u)));
    Ok(held.into_iter().collect())
}

/// A cgroup's last part, as its owner knows it: `nginx`
fn name(path: &str) -> String {
    let last = path.rsplit('/').next().unwrap_or(path);
    let last = last.strip_suffix(".service").unwrap_or(last);
    last.chars().filter(|c| c.is_ascii_graphic()).take(60).collect()
}

/// One look into a computer: what keeps it on, and its CPU time so far, in
/// microseconds
pub struct Look {
    pub held: Vec<String>,
    pub cpu: u64,
}

/// The real look, through the guest agent and the box's own cgroup of its VM
pub fn see(c: &Config, r: &Record) -> Result<Look, String> {
    let id = &r.settings.id;
    let cpu = now::cpu_time(c, id).ok_or("its CPU time does not read")?;
    let until = Instant::now() + AGENT;
    let mut a = qmp::agent(&host::dirs(c, id).agent(), r.uid, AGENT)?;
    let ask = json!({ "execute": "guest-exec", "arguments": { "path": "/bin/sh", "arg": ["-c", LOOK], "capture-output": true } });
    let pid = a.ask(&ask.to_string())?["pid"].as_i64().ok_or("the guest agent gave no process")?;
    loop {
        let v = a.ask(&json!({ "execute": "guest-exec-status", "arguments": { "pid": pid } }).to_string())?;
        if v["exited"] == true {
            return Ok(Look { held: in_use(&printed(&v)?)?, cpu });
        }
        if Instant::now() > until {
            return Err("the computer did not say in time what runs".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn printed(v: &Value) -> Result<String, String> {
    if v["exitcode"] != 0 || v["out-truncated"] == true {
        return Err("the look into it failed".into());
    }
    let bytes = qmp::unb64(v["out-data"].as_str().unwrap_or("")).ok_or("the look into it does not read")?;
    String::from_utf8(bytes).map_err(|_| "the look into it does not read".into())
}

/// What the looks at one computer came to
#[derive(Clone, Debug)]
pub struct Seen {
    /// idle since: every look from here on found nothing
    since: Option<Instant>,
    /// the last good look, and its CPU time
    good: Option<(Instant, u64)>,
    /// what keeps it on, for its owner; None until a look says
    pub held: Option<Vec<String>>,
}

impl Seen {
    fn new() -> Seen {
        Seen { since: None, good: None, held: None }
    }

    /// Takes a look made at `at`: whether it has been idle for `after`
    fn take(&mut self, look: Result<Look, String>, at: Instant, after: Duration) -> bool {
        let Ok(Look { mut held, cpu }) = look else {
            // one look missed is not use, but it stops nothing either; many are
            if self.good.is_none_or(|(g, _)| at.duration_since(g) > GAP) {
                self.since = None;
                self.held = Some(vec![UNKNOWN.into()]);
            }
            return false;
        };
        let before = self.good.replace((at, cpu));
        let steady = before.filter(|(g, _)| at.duration_since(*g) <= GAP);
        let worked = steady.map(|(g, was)| {
            let wall = at.duration_since(g).as_micros() as f64;
            // a counter that went back is another run of it
            cpu < was || (cpu - was) as f64 > wall.max(1.0) * WORK
        });
        if held.is_empty() && worked == Some(true) {
            held.push(WORKING.into());
        }
        held.truncate(TOLD);
        let idle = held.is_empty();
        self.held = Some(held);
        if !idle {
            self.since = None;
            return false;
        }
        if worked.is_none() {
            self.since = None;
        }
        let since = *self.since.get_or_insert(at);
        at.duration_since(since) >= after
    }
}

/// The last look, right before the stop: too soon after the one before it to
/// tell its CPU's work, so only what is there counts
fn still_idle(look: Result<Look, String>) -> bool {
    look.is_ok_and(|l| l.held.is_empty())
}

fn due(h: &Host) -> Vec<Record> {
    h.state
        .computers
        .values()
        .filter(|r| r.stop_after > 0 && r.running && !r.asleep && r.trashed.is_none() && !h.is_busy(&r.settings.id))
        .cloned()
        .collect()
}

/// One look at every computer with a time set, at `at`: those idle that long
/// are stopped as if their owner had, with the event `stopped-idle`. `see`
/// looks into one (`see` above, or a test's)
pub fn look(host: &Mutex<Host>, at: Instant, see: &(dyn Fn(&Config, &Record) -> Result<Look, String> + Sync)) {
    let (c, list) = {
        let mut h = lock(host);
        let list = due(&h);
        // one stopped, started or changed since begins again
        h.idle.retain(|id, _| list.iter().any(|r| r.settings.id == *id));
        for r in &list {
            h.idle.entry(r.settings.id.clone()).or_insert_with(Seen::new);
        }
        (h.config.clone(), list)
    };
    // each on its own: a guest that does not answer holds up no other
    std::thread::scope(|s| {
        for r in &list {
            let c = &c;
            s.spawn(move || one(host, c, r, at, see));
        }
    });
}

fn one(host: &Mutex<Host>, c: &Config, r: &Record, at: Instant, see: &(dyn Fn(&Config, &Record) -> Result<Look, String> + Sync)) {
    let id = &r.settings.id;
    let looked = see(c, r);
    if let Err(e) = &looked {
        eprintln!("computer {id}: not looked into, so it stays on: {e}");
    }
    let after = Duration::from_secs(u64::from(r.stop_after) * 60);
    // an order or its owner's new time in the meantime took its place away
    let idle = lock(host).idle.get_mut(id).is_some_and(|s| s.take(looked, at, after));
    if !idle || !still_idle(see(c, r)) {
        return;
    }
    let stopped = host::work_as(host, Some("stopped-idle"), |h| {
        if !h.idle.contains_key(id) || !due(h).iter().any(|d| d.settings.id == *id && d.stop_after == r.stop_after) {
            return Err("it changed meanwhile".into());
        }
        h.begin(Order::Stop { id: id.clone() })
    });
    match stopped {
        Ok(_) => eprintln!("computer {id}: idle for {} minutes, stopped", r.stop_after),
        Err(e) => eprintln!("computer {id}: idle, not stopped: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // what the image booted in QEMU said, idle (2026-12-26), but for the rest
    // of the kernel's threads
    const IDLE: &str = "0::/\n\
        0::/\n\
        0::/system.slice/sshd.service\n\
        0::/system.slice/qemu-guest-agent.service\n\
        0::/init.scope\n\
        0::/system.slice/systemd-journald.service\n\
        0::/system.slice/systemd-oomd.service\n\
        0::/system.slice/systemd-resolved.service\n\
        0::/system.slice/systemd-udevd.service/udev\n\
        0::/system.slice/nscd.service\n\
        0::/system.slice/dbus-broker.service\n\
        0::/system.slice/systemd-logind.service\n\
        0::/system.slice/dbus-broker.service\n\
        0::/system.slice/qemu-guest-agent.service\n\
        0::/system.slice/systemd-networkd.service\n\
        0::/system.slice/system-getty.slice/getty@tty1.service\n\
        0::/system.slice/system-serial\\x2dgetty.slice/serial-getty@ttyS0.service\n";

    fn with(more: &str) -> Result<Vec<String>, String> {
        in_use(&format!("{IDLE}{more}end\n"))
    }

    #[test]
    fn only_the_images_own_services_are_nothing() {
        assert_eq!(with(""), Ok(vec![]));
        for (more, held) in [
            ("0::/user.slice/user-1000.slice/session-3.scope\n", "signed-in"),
            ("0::/user.slice/user-0.slice/session-c1.scope\n", "signed-in"),
            ("0::/user.slice/user-1000.slice/user@1000.service/app.slice/syncthing.service\n", "syncthing"),
            ("0::/user.slice/user-1000.slice/user@1000.service/tmux-spawn-1.scope\n", "tmux-spawn-1.scope"),
            ("0::/system.slice/nginx.service\n", "nginx"),
            ("0::/system.slice/docker-0123.scope\n", "docker-0123.scope"),
            ("0::/machine.slice/machine-web.scope/payload/init.scope\n", "init.scope"),
            ("0::/system.slice/run-u12.service\n", "run-u12"),
            // one more process of a service of the image's: a build, a connection
            ("0::/system.slice/nix-daemon.service\n0::/system.slice/nix-daemon.service\n", "nix-daemon"),
            ("0::/system.slice/dbus-broker.service\n", "dbus-broker"),
            ("0::/system.slice/sshd.service\n", "sshd"),
            ("0::/system.slice/nginx.service (deleted)\n", "nginx.service(deleted)"),
        ] {
            assert_eq!(with(more), Ok(vec![held.to_string()]), "{more}");
        }
        // the daemon that waits for a build; a login's manager, a moment after
        // the login
        assert_eq!(with("0::/system.slice/nix-daemon.service\n"), Ok(vec![]));
        assert_eq!(with("0::/user.slice/user-1000.slice/user@1000.service/init.scope\n"), Ok(vec![]));
    }

    #[test]
    fn what_does_not_read_is_never_idle() {
        assert!(in_use("").is_err());
        assert!(in_use("end\n").is_err(), "no processes at all");
        assert!(in_use(IDLE).is_err(), "cut short");
        assert!(with("12:cpu:/user.slice\n").is_err(), "the older hierarchies");
        assert!(printed(&json!({ "exited": true, "exitcode": 127 })).is_err());
        assert!(printed(&json!({ "exited": true, "exitcode": 0, "out-truncated": true, "out-data": "" })).is_err());
        assert_eq!(printed(&json!({ "exited": true, "exitcode": 0, "out-data": "ZW5kCg==" })), Ok("end\n".into()));
    }

    #[test]
    fn the_look_reads_this_very_machine() {
        let out = std::process::Command::new("sh").args(["-c", LOOK]).output().unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        assert!(said.ends_with("end\n") && said.lines().count() > 1, "{said}");
    }
}
