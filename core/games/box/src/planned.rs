// The planned stops of the servers on this box (games.md, Schedule), carried
// out here, whatever the owner's devices are doing: players told before, the
// world saved, then the game restarted, or the server off until its downtime
// is over. It asks the runner only for what every runner knows (say, save,
// stop, start), so a server keeps its plan whatever runner it was made with.
use super::*;
use commonty_compute_box::games::PLAN;
use commonty_games_core::plan::{self, Kind, Mark, Next, Plan, Stop};
use serde::Serialize;

/// When this box restarts itself, in Unix seconds, written by its update
/// agent before it does (os.md, Update order and reboots)
pub const BOX_RESTARTS: &str = "/run/commonty-restart-at";

/// A server's plan, and how far it is
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Planned {
    pub plan: Plan,
    pub mark: Mark,
    /// under way: taken up again if this service ended in the middle of it
    pub doing: Option<Stop>,
    /// off for downtime until then; `start`: it was up before
    pub off: Option<Off>,
    /// why the last one was not carried out
    pub failed: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Off {
    pub until: u64,
    pub start: bool,
}

pub fn read(c: &Config, id: &str) -> Result<Planned, String> {
    match fs::read(host::dirs(c, id).disks.join(PLAN)) {
        Ok(b) => {
            let plain = open(&sealing_key(c, id)?, format!("{PLAN}\0{id}").as_bytes(), &b)?;
            serde_json::from_slice(&plain).map_err(|e| format!("{PLAN}: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Planned::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn write(c: &Config, id: &str, p: &Planned) -> Result<(), String> {
    let bytes = serde_json::to_vec(p).map_err(|e| e.to_string())?;
    let sealed = seal(&sealing_key(c, id)?, format!("{PLAN}\0{id}").as_bytes(), &bytes);
    host::replace_file(&host::dirs(c, id).disks.join(PLAN), &sealed, host::own_uid(), 0o600)
}

// one change of a server's plan at a time: its owner's, and what the box marks
static ONE: Mutex<()> = Mutex::new(());

pub(crate) fn change(c: &Config, id: &str, f: impl FnOnce(&mut Planned)) -> Result<Planned, String> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut p = read(c, id)?;
    let was = p.clone();
    f(&mut p);
    if p != was {
        write(c, id, &p)?;
    }
    Ok(p)
}

/// The owner's new plan. What was due before it was given is not made up for
pub fn set(c: &Config, id: &str, plan: Plan, now: u64) -> Result<Value, String> {
    plan.check()?;
    let p = change(c, id, |p| {
        // downtime set to begin already begins now
        let holds = plan.down_at(now).is_some();
        if !holds || p.plan.down_at(now).is_some() {
            p.mark.done = p.mark.done.max(now);
        }
        p.mark.told = None;
        p.failed = None;
        if let (Some(off), Some(d)) = (&mut p.off, plan.down_at(now)) {
            off.until = d.until;
        }
        p.plan = plan;
    })?;
    serde_json::to_value(p.plan).map_err(|e| e.to_string())
}

/// What everyone who may join is told: the next stop, and the downtime it is
/// in now
pub fn shown(p: &Planned, restarts_at: Option<u64>, now: u64) -> Value {
    let boxs = restarts_at.filter(|t| *t > now).map(|at| Stop { kind: Kind::Box, at, until: None, why: String::new() });
    let next = p.plan.next(p.mark.done.max(now)).into_iter().chain(boxs).min_by_key(|s| s.at);
    let off = p.off.as_ref().map(|o| json!({"until": o.until, "why": p.plan.down_at(now).map(|d| d.why.as_str()).unwrap_or_default()}));
    json!({"next": next, "off": off, "failed": p.failed})
}

/// When this box restarts, if it has said so
pub fn box_restarts(now: u64) -> Option<u64> {
    let said = match fs::read_to_string(BOX_RESTARTS) {
        Ok(said) => said,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("games: when this box restarts cannot be read: {e}");
            return None;
        }
    };
    said.trim().parse().ok().filter(|t| *t > now)
}

/// Whether a player's packet may start it: not while it is off for downtime
pub fn may_wake(p: &Planned, now: u64) -> Result<(), String> {
    match &p.off {
        Some(o) if now < o.until => Err("that server is down until its owner's time".into()),
        _ => Ok(()),
    }
}

/// What the box does to a server, given to the steps below so that they are
/// tested without one
pub(crate) trait Hands {
    fn ask(&self, req: Value) -> Result<Value, String>;
    /// its VM shut down, marked asleep
    fn off(&self) -> Result<(), String>;
    fn on(&self) -> Result<(), String>;
}

/// Players told, in the words the game takes: without the owner's reason if
/// it takes that not
pub(crate) fn tell(h: &dyn Hands, s: &Stop, minutes: u32) {
    let say = |s: &Stop| h.ask(json!({"do": "say", "text": plan::words(s, minutes)}));
    if say(s).is_err() && !s.why.is_empty() {
        let _ = say(&Stop { why: String::new(), ..s.clone() });
    }
}

/// One planned stop carried out. The world is saved and backed up first: a
/// server whose world can't be is left running, and says why
pub(crate) fn carry_out(h: &dyn Hands, s: &Stop, again: bool) -> Result<Option<Off>, String> {
    let st = h.ask(json!({"do": "status"}))?;
    let up = st["want_running"] == true && st["asleep"] != true;
    // one its owner stopped stays so; one this service left half way goes on
    if !up && !again {
        return Ok(None);
    }
    if up {
        if st["status"] == "running" {
            h.ask(json!({"do": "save"})).map_err(|e| format!("its world was not saved, so it was left running: {e}"))?;
        }
        h.ask(json!({"do": "stop"}))?;
    }
    match s.kind {
        Kind::Down => match h.off() {
            Ok(()) => Ok(Some(Off { until: s.until.unwrap_or(s.at), start: true })),
            Err(e) => {
                h.ask(json!({"do": "start"}))?;
                Err(e)
            }
        },
        _ => h.ask(json!({"do": "start"})).map(|_| None),
    }
}

struct Real<'a> {
    host: &'a Arc<Mutex<Host>>,
    c: &'a Config,
    r: &'a Record,
    // asks go one at a time, and leave room for the owner's between them
    games: &'a Games,
}

impl Hands for Real<'_> {
    fn ask(&self, req: Value) -> Result<Value, String> {
        let _held = self.games.channels.take(&self.r.settings.id, deadline(&json!({"do": "stop"}))).ok_or("the server is busy")?;
        ask(self.c, self.r, &req, deadline(&req), LINE_MAX)
    }
    fn off(&self) -> Result<(), String> {
        let _held = self.games.channels.take(&self.r.settings.id, deadline(&json!({"do": "stop"}))).ok_or("the server is busy")?;
        put_to_sleep(self.host, self.c, self.r)
    }
    fn on(&self) -> Result<(), String> {
        let id = &self.r.settings.id;
        let _held = self.games.waking.take(id, QUEUE_WAIT).ok_or("the server is starting")?;
        host::work_as(self.host, Some("woke"), |h| {
            h.state.computers.get(id).ok_or("gone".to_string()).and_then(wakeable)?;
            h.begin(Order::Start { id: id.clone() })
        })
        .map(|_| ())
    }
}

/// What is due for one server now, or None. `up`: its VM runs and is not
/// asleep
pub(crate) fn due(p: &Planned, up: bool, asleep: bool, restarts_at: Option<u64>, now: u64) -> Option<Due> {
    if let Some(s) = &p.doing {
        return Some(match s.kind {
            _ if up => Due::Do(s.clone(), true),
            // it was off when the service ended, and not yet written down so
            Kind::Down if asleep => Due::Hold(s.clone(), true),
            _ => Due::Left,
        });
    }
    if let Some(o) = &p.off {
        // started by its owner in the meantime, or stopped for good
        if !asleep {
            return Some(Due::Left);
        }
        return (now >= o.until || p.plan.down_at(now).is_none()).then_some(Due::Back(o.start));
    }
    match p.plan.look(&p.mark, restarts_at, now) {
        Next::Wait => None,
        Next::Warn(s, m) => up.then_some(Due::Warn(s, m)),
        Next::Do(s) if up => Some(Due::Do(s, false)),
        // asleep through its downtime: no player wakes it, and it stays asleep
        Next::Do(s) if asleep && s.kind == Kind::Down => Some(Due::Hold(s, false)),
        Next::Do(s) => Some(Due::Pass(s)),
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Due {
    Warn(Stop, u32),
    /// carried out; true: taken up again half way
    Do(Stop, bool),
    /// a server that is off, not to be woken until the downtime is over;
    /// true: it was up before
    Hold(Stop, bool),
    /// nothing to stop: it is off already
    Pass(Stop),
    /// downtime over; true: it was up before
    Back(bool),
    /// no longer the plan's to bring back
    Left,
}

/// One server's due step
fn step(h: &dyn Hands, c: &Config, id: &str, d: Due) -> Result<(), String> {
    match d {
        Due::Warn(s, m) => {
            change(c, id, |p| p.mark.told = Some((s.at, m)))?;
            tell(h, &s, m);
        }
        Due::Do(s, again) => {
            // written down first: never the same stop twice
            change(c, id, |p| {
                p.mark.done = p.mark.done.max(s.at);
                p.doing = Some(s.clone());
            })?;
            let done = carry_out(h, &s, again);
            change(c, id, |p| {
                p.doing = None;
                p.failed = done.as_ref().err().cloned();
                p.off = done.clone().ok().flatten();
            })?;
            done?;
        }
        Due::Hold(s, start) => {
            change(c, id, |p| {
                p.mark.done = p.mark.done.max(s.at);
                p.off = Some(Off { until: s.until.unwrap_or(s.at), start });
                p.doing = None;
            })?;
        }
        Due::Pass(s) => {
            change(c, id, |p| p.mark.done = p.mark.done.max(s.at))?;
        }
        Due::Back(start) => {
            if start {
                h.on()?;
            }
            change(c, id, |p| p.off = None)?;
        }
        Due::Left => {
            change(c, id, |p| (p.off, p.doing) = (None, None))?;
        }
    }
    Ok(())
}

/// A look at every game server's plan, each due step on a thread of its own
pub(crate) fn look(host: &Arc<Mutex<Host>>, games: &Arc<Games>) {
    let (c, list) = {
        let h = host::lock(host);
        let mine = |r: &&Record| r.settings.os == Os::Games && r.trashed.is_none() && !h.is_busy(&r.settings.id);
        (h.config.clone(), h.state.computers.values().filter(mine).cloned().collect::<Vec<Record>>())
    };
    let now = host::now();
    let restarts_at = box_restarts(now);
    for r in list {
        let id = r.settings.id.clone();
        // a server its owner stopped, and none that is put to sleep or woken
        let (asleep, up) = (r.running && r.asleep, r.running && !r.asleep);
        let Some(held) = games.planning.take(&id, Duration::ZERO) else { continue };
        let d = match read(&c, &id) {
            Ok(p) => due(&p, up, asleep, restarts_at, now),
            Err(e) => {
                eprintln!("game server {id}: its plan: {e}");
                None
            }
        };
        let Some(d) = d else { continue };
        let (host, games, c) = (host.clone(), games.clone(), c.clone());
        std::thread::spawn(move || {
            let _held = held;
            let h = Real { host: &host, c: &c, r: &r, games: &games };
            if let Err(e) = step(&h, &c, &id, d) {
                eprintln!("game server {id}: its planned stop: {e}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_games_core::plan::Down;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        did: RefCell<Vec<String>>,
        refuses: Vec<&'static str>,
        stopped: bool,
    }

    impl Fake {
        fn one(&self, what: &str, ok: Value) -> Result<Value, String> {
            self.did.borrow_mut().push(what.into());
            if self.refuses.contains(&what) { Err(format!("no {what}")) } else { Ok(ok) }
        }
    }

    impl Hands for Fake {
        fn ask(&self, req: Value) -> Result<Value, String> {
            let what = req["do"].as_str().unwrap().to_string();
            if what == "say" && req["text"].as_str().unwrap().contains('"') {
                return Err("not a text a command can carry".into());
            }
            self.one(&what, json!({"status": "running", "want_running": !self.stopped}))
        }
        fn off(&self) -> Result<(), String> { self.one("off", Value::Null).map(|_| ()) }
        fn on(&self) -> Result<(), String> { self.one("on", Value::Null).map(|_| ()) }
    }

    fn stop(kind: Kind) -> Stop {
        Stop { kind, at: 100, until: (kind == Kind::Down).then_some(200), why: String::new() }
    }

    #[test]
    fn the_world_is_saved_before_anything_stops() {
        let h = Fake::default();
        assert_eq!(carry_out(&h, &stop(Kind::Restart), false), Ok(None));
        assert_eq!(*h.did.borrow(), ["status", "save", "stop", "start"]);
        let h = Fake::default();
        assert_eq!(carry_out(&h, &stop(Kind::Down), false), Ok(Some(Off { until: 200, start: true })));
        assert_eq!(*h.did.borrow(), ["status", "save", "stop", "off"]);
        // a world that can't be saved: nothing is stopped
        let h = Fake { refuses: vec!["save"], ..Fake::default() };
        assert!(carry_out(&h, &stop(Kind::Down), false).unwrap_err().contains("left running"));
        assert_eq!(*h.did.borrow(), ["status", "save"]);
        // a VM that does not go off: its game runs again
        let h = Fake { refuses: vec!["off"], ..Fake::default() };
        assert!(carry_out(&h, &stop(Kind::Down), false).is_err());
        assert_eq!(h.did.borrow().last().unwrap(), "start");
    }

    #[test]
    fn one_its_owner_stopped_stays_stopped() {
        let h = Fake { stopped: true, ..Fake::default() };
        assert_eq!(carry_out(&h, &stop(Kind::Restart), false), Ok(None));
        assert_eq!(*h.did.borrow(), ["status"]);
        // but one this box had stopped when its service ended goes on
        h.did.borrow_mut().clear();
        assert_eq!(carry_out(&h, &stop(Kind::Restart), true), Ok(None));
        assert_eq!(*h.did.borrow(), ["status", "start"]);
    }

    #[test]
    fn a_reason_the_game_can_not_say_is_left_out() {
        let h = Fake::default();
        tell(&h, &Stop { why: "a \"new\" map".into(), ..stop(Kind::Down) }, 10);
        assert_eq!(*h.did.borrow(), ["say"]);
    }

    #[test]
    fn downtime_from_its_beginning_to_its_end() {
        let dir = std::env::temp_dir().join(format!("compute-games-plan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cfg: Config = serde_json::from_value(json!({
            "fleet": "f", "controller_key": "k", "controller_epoch": 1, "box_id": 1, "uids": [100, 101],
            "state": dir.join("state"), "run": dir.join("run"), "qemu": "/q", "qemu_img": "/qi", "images": "/i", "nested": false,
            "attach": "/a", "systemd_run": "/s", "systemctl": "/c", "mkfs_fat": "/m", "mcopy": "/mc",
            "cpu_millis": 3000, "memory": 5u64 << 30,
        }))
        .unwrap();
        let id = "1111111111111111";
        fs::create_dir_all(host::dirs(&cfg, id).disks).unwrap();
        fs::create_dir_all(cfg.state.join("keys")).unwrap();
        fs::write(cfg.state.join("keys").join(id), hex::encode([7u8; 32])).unwrap();
        let t = 1_774_224_000;
        let plan = Plan { down: vec![Down { from: t + 3600, until: t + 7200, why: "New map".into() }], ..Plan::default() };
        set(&cfg, id, plan.clone(), t).unwrap();
        let p = || read(&cfg, id).unwrap();
        assert_eq!(shown(&p(), None, t)["next"]["until"], t + 7200);
        assert_eq!(due(&p(), true, false, None, t), None);
        let h = Fake::default();
        let go = |up: bool, asleep: bool, now: u64| due(&p(), up, asleep, None, now).map(|d| step(&h, &cfg, id, d).unwrap());
        assert!(go(true, false, t + 1800).is_some());
        assert!(go(true, false, t + 1805).is_none(), "told once");
        go(true, false, t + 3600).unwrap();
        assert_eq!(*h.did.borrow(), ["say", "status", "save", "stop", "off"]);
        // off: no packet wakes it, and it says until when
        assert!(may_wake(&p(), t + 3700).is_err());
        assert_eq!(shown(&p(), None, t + 3700)["off"], json!({"until": t + 7200, "why": "New map"}));
        assert!(go(false, true, t + 3700).is_none());
        go(false, true, t + 7200).unwrap();
        assert_eq!(h.did.borrow().last().unwrap(), "on");
        assert!(may_wake(&p(), t + 7200).is_ok());
        assert_eq!(due(&p(), true, false, None, t + 7205), None);
        // its owner starts it in the middle: it stays up
        set(&cfg, id, Plan { down: vec![Down { from: t + 8000, until: t + 9000, why: String::new() }], ..Plan::default() }, t + 7300).unwrap();
        go(true, false, t + 8000).unwrap();
        assert_eq!(due(&p(), true, false, None, t + 8100), Some(Due::Left));
        go(true, false, t + 8100).unwrap();
        assert_eq!(due(&p(), true, false, None, t + 8105), None);
        // asleep when it begins: held, and asleep after it, not started
        set(&cfg, id, Plan { down: vec![Down { from: t + 10_000, until: t + 11_000, why: String::new() }], ..Plan::default() }, t + 9500).unwrap();
        go(false, true, t + 10_000).unwrap();
        assert!(may_wake(&p(), t + 10_500).is_err());
        let n = h.did.borrow().len();
        go(false, true, t + 11_000).unwrap();
        assert_eq!(h.did.borrow().len(), n);
        // downtime taken back while it holds: up again at once
        set(&cfg, id, Plan { down: vec![Down { from: t + 12_000, until: t + 13_000, why: String::new() }], ..Plan::default() }, t + 11_500).unwrap();
        go(true, false, t + 12_000).unwrap();
        set(&cfg, id, Plan::default(), t + 12_100).unwrap();
        assert_eq!(due(&p(), false, true, None, t + 12_105), Some(Due::Back(true)));
        // the service ended half way: the stop goes on, once
        change(&cfg, id, |p| (p.off, p.doing) = (None, Some(stop(Kind::Restart)))).unwrap();
        assert!(matches!(due(&p(), true, false, None, t + 12_200), Some(Due::Do(_, true))));
        // or, its VM off already, is written down as done
        change(&cfg, id, |p| p.doing = Some(stop(Kind::Down))).unwrap();
        go(false, true, t + 12_300).unwrap();
        assert_eq!((p().doing, p().off), (None, Some(Off { until: 200, start: true })));
        // sealed on the disk, and gone with the server's other files
        assert!(!String::from_utf8_lossy(&fs::read(host::dirs(&cfg, id).disks.join(PLAN)).unwrap()).contains("restarts"));
        commonty_compute_box::games::forget(&host::dirs(&cfg, id).disks).unwrap();
        assert_eq!(p(), Planned::default());
        let _ = fs::remove_dir_all(&dir);
    }
}
