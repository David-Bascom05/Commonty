// What a computer is doing now, for its owner's page (docs/design/compute.md,
// Built and not yet): its CPU from its QEMU's cgroup, its memory and its two
// filesystems' use from the guest agent, how long it has run, and what
// happened to it lately. Asked on `now.sock` by the box's network service,
// which lets only the owner's own devices ask (commonty-storage-net,
// compute_now.rs); this side answers by the computer's node on its owner's
// network and changes nothing.

use crate::host::{self, Host, Record};
use crate::qmp;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// events kept per computer, newest last
pub const EVENTS: usize = 20;
/// an answer is given again for this long rather than asked of the guest
pub const FRESH: Duration = Duration::from_secs(2);
/// what the guest agent has to answer in
const AGENT: Duration = Duration::from_secs(5);
/// the CPU is measured over at least this where nothing was read before
const SAMPLE: Duration = Duration::from_millis(300);
/// a reading is measured from once it is this old: over less, a computer
/// that works in bursts is told by chance
const STEADY: Duration = Duration::from_secs(1);
/// and no longer once this old: it is of what the computer did before
const PAST: Duration = Duration::from_secs(20);
/// How often `look` reads each running computer's CPU, so that a first ask
/// is answered at once and rightly
pub const LOOK_EVERY: Duration = Duration::from_secs(5);

/// One thing that happened to a computer on this box
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub at: u64,
    /// created, started, stopped, rebuilt, resized, trashed, restored,
    /// box-restarted, box-updated, asleep, woke, or failed (with why)
    pub what: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

pub fn push(r: &mut Record, what: &str, why: Option<String>) {
    let why = why.map(|w| {
        let w: String = w.chars().filter(|c| !c.is_control()).take(200).collect();
        w
    });
    r.events.push(Event { at: host::now(), what: what.into(), why });
    let extra = r.events.len().saturating_sub(EVENTS);
    r.events.drain(..extra);
}

/// The event a finished order makes, by its verb: None for one that
/// changed nothing worth saying
pub fn event_of(verb: &str) -> Option<&'static str> {
    Some(match verb {
        "create" => "created",
        "start" => "started",
        "stop" => "stopped",
        "rebuild" => "rebuilt",
        "resize" => "resized",
        "delete" => "trashed",
        "restore" => "restored",
        "leave" => "stopped",
        _ => return None,
    })
}

/// What `systemctl show` says of a unit: its cgroup and since when it ran
pub fn unit_facts(show: &str) -> (Option<String>, Option<u64>) {
    let mut cg = None;
    let mut since = None;
    for l in show.lines() {
        if let Some(v) = l.strip_prefix("ControlGroup=") {
            // a path under the cgroup tree, nothing else
            if v.starts_with('/') && !v.split('/').any(|p| p == "..") && !v.is_empty() {
                cg = Some(v.to_string());
            }
        } else if let Some(v) = l.strip_prefix("ActiveEnterTimestamp=@") {
            since = v.trim().parse().ok().filter(|&t| t > 0);
        }
    }
    (cg, since)
}

/// cpu.stat's usage in microseconds
pub fn cpu_usec(stat: &str) -> Option<u64> {
    stat.lines().find_map(|l| l.strip_prefix("usage_usec ")).and_then(|v| v.trim().parse().ok())
}

/// The memory a guest's /proc/meminfo says is in use: all but what a program
/// could still have, so never its file cache. Its box cannot tell the two
/// apart: seen from there a computer that has read some files is full
pub fn guest_memory(meminfo: &str) -> Option<u64> {
    let kib = |what: &str| -> Option<u64> {
        meminfo.lines().find_map(|l| l.strip_prefix(what)?.trim().strip_suffix("kB")?.trim().parse().ok())
    };
    kib("MemTotal:")?.checked_sub(kib("MemAvailable:")?)?.checked_mul(1024)
}

/// The guest's / and /home from `guest-get-fsinfo`: used and total bytes
pub fn filesystems(fsinfo: &Value) -> (Option<Value>, Option<Value>) {
    let find = |mount: &str| {
        fsinfo.as_array()?.iter().find(|f| f["mountpoint"] == mount).and_then(|f| {
            let used = f["used-bytes"].as_u64()?;
            let total = f["total-bytes"].as_u64()?;
            Some(json!({ "used": used.min(total), "total": total }))
        })
    };
    (find("/"), find("/home"))
}

/// The CPU used since the last look, as a share of the computer's cores
pub fn cpu_share(before: (Instant, u64), after: (Instant, u64), cpu_millis: u64) -> Option<f64> {
    let wall = after.0.checked_duration_since(before.0)?.as_micros() as f64;
    let used = after.1.checked_sub(before.1)? as f64;
    if wall <= 0.0 || cpu_millis == 0 {
        return None;
    }
    Some((used / wall / (cpu_millis as f64 / 1000.0)).clamp(0.0, 1.0))
}

/// The reading to measure from: the newest old enough to be steady, else
/// the oldest there is. None past `PAST`, or from before the computer was
/// started again, whose count began anew
pub fn measured_from(readings: &[(Instant, u64)], now: (Instant, u64)) -> Option<(Instant, u64)> {
    let age = |r: &&(Instant, u64)| now.0.saturating_duration_since(r.0);
    let good = || readings.iter().filter(|r| age(r) < PAST && r.1 <= now.1);
    good().filter(|r| age(r) >= STEADY).max_by_key(|r| r.0).or_else(|| good().min_by_key(|r| r.0)).copied()
}

/// A computer's cgroup, and its last two CPU readings: when, and its count
type Readings = (PathBuf, Vec<(Instant, u64)>);

/// The answers and CPU readings kept between asks
#[derive(Default)]
pub struct Now {
    cpu: Mutex<BTreeMap<String, Readings>>,
    answers: Mutex<BTreeMap<String, (Instant, Value)>>,
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn usage(cgroup: &Path) -> Option<(Instant, u64)> {
    read(&cgroup.join("cpu.stat")).as_deref().and_then(cpu_usec).map(|u| (Instant::now(), u))
}

/// Its cgroup and since when it runs, by systemd
fn unit(config: &host::Config, id: &str) -> (Option<PathBuf>, Option<u64>) {
    let unit = format!("commonty-computer-{id}.service");
    let show = Command::new(&config.systemctl)
        .args(["show", "--timestamp=unix", "-p", "ControlGroup", "-p", "ActiveEnterTimestamp", &unit])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let (cg, since) = unit_facts(&show);
    (cg.map(|cg| Path::new("/sys/fs/cgroup").join(cg.trim_start_matches('/'))), since)
}

impl Now {
    /// One reading of each running computer's CPU, kept for the next asks
    pub fn look(&self, host: &Mutex<Host>) {
        let (config, ids) = {
            let h = host::lock(host);
            let ids: Vec<String> = h.state.computers.values().filter(|r| r.running && !r.asleep && r.trashed.is_none()).map(|r| r.settings.id.clone()).collect();
            (h.config.clone(), ids)
        };
        self.readings().retain(|id, _| ids.contains(id));
        for id in &ids {
            let kept = self.readings().get(id).map(|(cg, _)| cg.clone());
            // where it is, asked of systemd only when it is not there
            let found = kept.and_then(|cg| Some((usage(&cg)?, cg))).or_else(|| {
                let cg = unit(&config, id).0?;
                Some((usage(&cg)?, cg))
            });
            if let Some((reading, cg)) = found {
                self.keep(id, cg, reading);
            }
        }
    }

    fn readings(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Readings>> {
        self.cpu.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn keep(&self, id: &str, cgroup: PathBuf, reading: (Instant, u64)) {
        let mut all = self.readings();
        let of = all.entry(id.to_string()).or_default();
        of.0 = cgroup;
        of.1.push(reading);
        let extra = of.1.len().saturating_sub(2);
        of.1.drain(..extra);
    }

    /// The computer whose owner's-network node is `node`: what it is doing now
    pub fn answer(&self, host: &Mutex<Host>, node: &str) -> Result<Value, String> {
        let (config, record, busy) = {
            let h = host.lock().unwrap_or_else(|p| p.into_inner());
            let r = h
                .state
                .computers
                .values()
                .find(|r| r.settings.networks.iter().any(|n| n.node == node))
                .cloned()
                .ok_or("no such computer on this box")?;
            let busy = h.is_busy(&r.settings.id);
            (h.config.clone(), r, busy)
        };
        let id = record.settings.id.clone();
        if let Some((at, v)) = self.answers.lock().unwrap_or_else(|p| p.into_inner()).get(&id) {
            if at.elapsed() < FRESH {
                return Ok(v.clone());
            }
        }
        let running = record.trashed.is_none() && host::running(&config, &id);
        let mut v = json!({
            "running": running,
            "wanted": record.running,
            "asleep": record.asleep,
            "cpuMillis": record.settings.cpu_millis,
            "memory": { "used": null, "total": record.settings.memory },
            "root": null,
            "home": null,
            "cpu": null,
            "since": null,
            "events": record.events,
        });
        if running {
            let (cgroup, since) = unit(&config, &id);
            v["since"] = json!(since);
            let last = self.readings().get(&id).map(|(_, r)| r.clone()).unwrap_or_default();
            let first = cgroup.as_deref().and_then(usage);
            let from = first.and_then(|f| measured_from(&last, f)).or(first);
            // what the computer itself says, while the CPU is measured, so a
            // first look takes the longer of the two and not both; never
            // beside an order's own talk with it
            if !busy {
                let d = host::dirs(&config, &id);
                if let Ok(mut a) = qmp::agent(&d.agent(), record.uid, AGENT) {
                    if let Ok(m) = qmp::read_guest_file(&mut a, "/proc/meminfo") {
                        v["memory"]["used"] = json!(guest_memory(&String::from_utf8_lossy(&m)).map(|m| m.min(record.settings.memory)));
                    }
                    if let Ok(fs) = a.ask(r#"{"execute":"guest-get-fsinfo"}"#) {
                        let (root, home) = filesystems(&fs);
                        v["root"] = json!(root);
                        v["home"] = json!(home);
                    }
                }
            }
            if let (Some(cg), Some(from)) = (cgroup, from) {
                std::thread::sleep(SAMPLE.saturating_sub(from.0.elapsed()));
                if let Some(to) = usage(&cg) {
                    v["cpu"] = json!(cpu_share(from, to, record.settings.cpu_millis));
                    if last.is_empty() {
                        self.keep(&id, cg, to);
                    }
                }
            }
        }
        let mut answers = self.answers.lock().unwrap_or_else(|p| p.into_inner());
        answers.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(60));
        answers.insert(id, (Instant::now(), v.clone()));
        Ok(v)
    }
}

/// One ask on `now.sock`: `{"node":"name.owner"}`
pub fn ask(now: &Now, host: &Mutex<Host>, line: &str) -> Value {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Ask {
        node: String,
    }
    let r = serde_json::from_str::<Ask>(line).map_err(|e| format!("not an ask: {e}")).and_then(|a| {
        if a.node.len() > 253 || a.node.is_empty() {
            return Err("a node is name.owner".to_string());
        }
        now.answer(host, &a.node)
    });
    match r {
        Ok(v) => json!({ "ok": v }),
        Err(e) => json!({ "error": e }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_units_cgroup_and_start() {
        let (cg, since) = unit_facts("ControlGroup=/system.slice/commonty-computer-0123456789abcdef.service\nActiveEnterTimestamp=@1797000000\n");
        assert_eq!(cg.as_deref(), Some("/system.slice/commonty-computer-0123456789abcdef.service"));
        assert_eq!(since, Some(1_797_000_000));
        assert_eq!(unit_facts("ControlGroup=/a/../../etc\nActiveEnterTimestamp=\n"), (None, None));
        assert_eq!(unit_facts("ControlGroup=\nActiveEnterTimestamp=@0\n"), (None, None));
    }

    #[test]
    fn cpu_as_a_share_of_its_cores() {
        assert_eq!(cpu_usec("usage_usec 1500\nuser_usec 1000\n"), Some(1500));
        assert_eq!(cpu_usec("user_usec 1000\n"), None);
        let t = Instant::now();
        let later = t + Duration::from_secs(1);
        // one full core of two
        assert_eq!(cpu_share((t, 0), (later, 1_000_000), 2000), Some(0.5));
        assert_eq!(cpu_share((t, 0), (later, 9_000_000), 2000), Some(1.0), "never past its cores");
        // an idle machine's few milliseconds are told as they are, not as 0
        assert_eq!(cpu_share((t, 0), (later, 8_000), 4000), Some(0.002));
        assert_eq!(cpu_share((later, 0), (t, 1), 2000), None, "time went back");
        assert_eq!(cpu_share((t, 5), (later, 1), 2000), None, "a counter that went back");
    }

    #[test]
    fn its_memory_as_it_says_itself() {
        // a real computer's, with 1 GiB of files in its cache
        let m = "MemTotal:        1462704 kB\nMemFree:          259616 kB\nMemAvailable:    1173864 kB\nBuffers:           51000 kB\n";
        assert_eq!(guest_memory(m), Some((1462704 - 1173864) * 1024));
        for bad in ["", "MemTotal: 5 kB\n", "MemTotal: 5 kB\nMemAvailable: 6 kB\n", "MemTotal: x kB\nMemAvailable: 6 kB\n"] {
            assert_eq!(guest_memory(bad), None, "{bad}");
        }
    }

    #[test]
    fn its_cpu_from_a_steady_reading() {
        let t = Instant::now();
        let at = |ms: u64, used: u64| (t + Duration::from_millis(ms), used);
        // a computer at 30% by bursts: 600 ms of each second on one core of two
        let (a, b, now) = (at(0, 0), at(5_000, 3_000_000), at(5_400, 3_400_000));
        // the last reading is too new: from the one before it
        assert_eq!(measured_from(&[a, b], now), Some(a));
        assert_eq!(cpu_share(a, now, 2000).map(|c| (c * 100.0).round()), Some(31.0));
        assert_eq!(measured_from(&[a, b], at(6_000, 3_600_000)), Some(b));
        // the only one there is; none too old, none from before a restart
        assert_eq!(measured_from(&[b], now), Some(b));
        assert_eq!(measured_from(&[a], at(20_000, 9)), None);
        assert_eq!(measured_from(&[a, b], at(9_000, 5)), Some(a), "only the one its count has passed");
        assert_eq!(measured_from(&[b], at(9_000, 5)), None);
        assert_eq!(measured_from(&[], now), None);
    }

    #[test]
    fn its_two_filesystems() {
        let fs = json!([
            { "name": "vda1", "mountpoint": "/", "type": "ext4", "used-bytes": 3u64 << 30, "total-bytes": 8u64 << 30 },
            { "name": "vdb", "mountpoint": "/home", "type": "ext4", "used-bytes": 5u64 << 30, "total-bytes": 4u64 << 30 },
            { "name": "x", "mountpoint": "/boot" },
        ]);
        let (root, home) = filesystems(&fs);
        assert_eq!(root, Some(json!({ "used": 3u64 << 30, "total": 8u64 << 30 })));
        assert_eq!(home, Some(json!({ "used": 4u64 << 30, "total": 4u64 << 30 })), "never more used than there is");
        assert_eq!(filesystems(&json!({ "not": "a list" })), (None, None));
    }

    #[test]
    fn events_are_kept_to_the_last_few() {
        let c: crate::computer::Computer = serde_json::from_value(json!({ "id": "0123456789abcdef", "name": "dev", "os": "nixos",
            "cpuMillis": 1000, "memory": 1u64 << 30, "rootBytes": 8u64 << 30, "homeBytes": 1u64 << 30, "where": "any" })).unwrap();
        let mut r = Record { settings: c, user: "dana".into(), ssh_keys: vec![], uid: 1, generation: 1, backing: "/x".into(), running: true,
            saves: 0, trashed: None, events: vec![], asleep: false, held: false, closing_start: None, moving: None };
        for i in 0..EVENTS + 5 {
            push(&mut r, "started", Some(format!("{i}\nnext")));
        }
        assert_eq!(r.events.len(), EVENTS);
        assert_eq!(r.events[0].why.as_deref(), Some("5next"));
        // a record kept before events were has none
        let mut v = serde_json::to_value(&r).unwrap();
        v.as_object_mut().unwrap().remove("events");
        assert!(serde_json::from_value::<Record>(v).unwrap().events.is_empty());
        assert_eq!(event_of("rebuild"), Some("rebuilt"));
        assert_eq!(event_of("purge"), None);
    }
}
