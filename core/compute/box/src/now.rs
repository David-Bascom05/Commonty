// What a computer is doing now, for its owner's page (docs/design/compute.md,
// Built and not yet): its CPU and memory from its QEMU's cgroup, its two
// filesystems' use from the guest agent, how long it has run, and what
// happened to it lately. Asked on `now.sock` by the box's network service,
// which lets only the owner's own devices ask (commonty-storage-net,
// compute_now.rs); this side answers by the computer's node on its owner's
// network and changes nothing. A figure the box cannot read is null, with why
// in `unknown`: never zero. The last hour of CPU and memory, a sample a
// minute, is kept in memory and given with each answer.

use crate::host::{self, Host, Record};
use crate::qmp;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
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
/// the CPU is measured over at least this
const SAMPLE: Duration = Duration::from_millis(300);
/// a history sample this often, and as long as they are kept
pub const EVERY: Duration = Duration::from_secs(60);
pub const KEPT: u64 = 3600;

/// why a figure is not known
const NO_USAGE: &str = "its box could not read what it uses";
const BUSY: &str = "its box is busy with a change to it";
const NO_ANSWER: &str = "the computer did not answer its box: it may still be starting";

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

/// One sample of a computer's history: CPU as a share of its cores since the
/// sample before, and its memory
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Point {
    pub at: u64,
    pub cpu: Option<f64>,
    pub memory: Option<u64>,
}

#[derive(Default)]
struct Series {
    cpu: Option<(Instant, u64)>,
    points: VecDeque<Point>,
}

/// The answers, CPU readings and history kept between asks
pub struct Now {
    cpu: Mutex<BTreeMap<String, (Instant, u64)>>,
    answers: Mutex<BTreeMap<String, (Instant, Value)>>,
    history: Mutex<BTreeMap<String, Series>>,
    /// where the cgroups are
    cgroups: PathBuf,
}

impl Default for Now {
    fn default() -> Now {
        Now::reading(PathBuf::from("/sys/fs/cgroup"))
    }
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// The cgroup of a computer's QEMU, and since when it ran
fn unit_of(config: &host::Config, id: &str, cgroups: &Path) -> (Option<PathBuf>, Option<u64>) {
    let unit = format!("commonty-computer-{id}.service");
    let show = Command::new(&config.systemctl)
        .args(["show", "--timestamp=unix", "-p", "ControlGroup", "-p", "ActiveEnterTimestamp", &unit])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let (cg, since) = unit_facts(&show);
    (cg.map(|cg| cgroups.join(cg.trim_start_matches('/'))), since)
}

// the guest's memory as its QEMU holds it, never past its size
fn memory_used(cgroup: &Path, size: u64) -> Option<u64> {
    read(&cgroup.join("memory.current")).and_then(|s| s.trim().parse::<u64>().ok()).map(|m| m.min(size))
}

fn cpu_reading(cgroup: &Path) -> Option<(Instant, u64)> {
    read(&cgroup.join("cpu.stat")).as_deref().and_then(cpu_usec).map(|u| (Instant::now(), u))
}

impl Now {
    /// One that reads the cgroups under `cgroups`
    pub fn reading(cgroups: PathBuf) -> Now {
        Now { cpu: Default::default(), answers: Default::default(), history: Default::default(), cgroups }
    }

    /// One sample of every running computer's history, at `at`; what is
    /// older than an hour, or of a computer this box has no more, goes
    pub fn sample(&self, host: &Mutex<Host>, at: u64) {
        let (config, records) = {
            let h = host.lock().unwrap_or_else(|p| p.into_inner());
            (h.config.clone(), h.state.computers.values().map(|r| r.settings.clone()).collect::<Vec<_>>())
        };
        let mut taken = Vec::new();
        for c in &records {
            if host::running(&config, &c.id) {
                let cg = unit_of(&config, &c.id, &self.cgroups).0;
                let memory = cg.as_deref().and_then(|d| memory_used(d, c.memory));
                taken.push((c.id.clone(), c.cpu_millis, cg.as_deref().and_then(cpu_reading), memory));
            }
        }
        let mut history = self.history.lock().unwrap_or_else(|p| p.into_inner());
        for (id, cpu_millis, reading, memory) in taken {
            let s = history.entry(id).or_default();
            let cpu = s.cpu.zip(reading)
                .filter(|(b, a)| a.0.duration_since(b.0) < EVERY * 2)
                .and_then(|(b, a)| cpu_share(b, a, cpu_millis));
            s.cpu = reading;
            s.points.push_back(Point { at, cpu, memory });
        }
        history.retain(|id, s| {
            s.points.retain(|p| p.at.saturating_add(KEPT) > at);
            !s.points.is_empty() && records.iter().any(|c| &c.id == id)
        });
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
            "history": self.history.lock().unwrap_or_else(|p| p.into_inner()).get(&id).map(|s| s.points.clone()).unwrap_or_default(),
            "unknown": {},
        });
        if running {
            let (cg, since) = unit_of(&config, &id, &self.cgroups);
            v["since"] = json!(since);
            if let Some(dir) = cg {
                v["memory"]["used"] = json!(memory_used(&dir, record.settings.memory));
                let sample = || cpu_reading(&dir);
                let last = self.cpu.lock().unwrap_or_else(|p| p.into_inner()).get(&id).copied();
                let before = match last.filter(|(at, _)| at.elapsed() >= SAMPLE && at.elapsed() < Duration::from_secs(60)) {
                    Some(b) => Some(b),
                    None => {
                        let b = sample();
                        std::thread::sleep(SAMPLE);
                        b
                    }
                };
                if let (Some(b), Some(a)) = (before, sample()) {
                    v["cpu"] = json!(cpu_share(b, a, record.settings.cpu_millis));
                    self.cpu.lock().unwrap_or_else(|p| p.into_inner()).insert(id.clone(), a);
                }
            }
            // never beside an order's own talk with the guest
            if !busy {
                let d = host::dirs(&config, &id);
                if let Ok(fs) = qmp::agent(&d.agent(), record.uid, AGENT).and_then(|mut a| a.ask(r#"{"execute":"guest-get-fsinfo"}"#)) {
                    let (root, home) = filesystems(&fs);
                    v["root"] = json!(root);
                    v["home"] = json!(home);
                }
            }
            if v["cpu"].is_null() {
                v["unknown"]["cpu"] = json!(NO_USAGE);
            }
            if v["memory"]["used"].is_null() {
                v["unknown"]["memory"] = json!(NO_USAGE);
            }
            if v["root"].is_null() || v["home"].is_null() {
                v["unknown"]["disk"] = json!(if busy { BUSY } else { NO_ANSWER });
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
        assert_eq!(cpu_share((later, 0), (t, 1), 2000), None, "time went back");
        assert_eq!(cpu_share((t, 5), (later, 1), 2000), None, "a counter that went back");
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
            saves: 0, trashed: None, events: vec![], asleep: false, closing_start: None };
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
