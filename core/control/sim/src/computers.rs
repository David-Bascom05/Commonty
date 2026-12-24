//! A member's computers: the orders from the controller to a box, and what
//! comes back.
//!
//! Real: the controller's `Computers` (compute.rs), the box's compute service
//! (`Host`: offer, begin, finish, status, and the work of a delete, restore
//! and purge) with its record on disk, and the agent's judging of each order
//! (`hand_on_with`).
//!
//! Mirrored: the agent's loop over orders (v2runtime.rs, `compute_orders`),
//! the service's start of computers left running (main.rs, `restore`), and the
//! work that needs a VM (create, start, stop, resize, rebuild).
//!
//! Held throughout: never two running copies, never a start after a stop, the
//! only copy of a disk is never cleared, My hardware only never takes more
//! than half of what the member's boxes have, a box's computers never more
//! than the room it gives them, and no computer is stopped unless its member
//! asked or something of it failed.
//!
//! Simulated: VMs, the clock, when each piece of work ends, work failing,
//! answers lost both ways, the service and the agent restarting, boxes
//! rebooting, and old or another box's orders handed to a box again.

use commonty_compute_box::computer::Os;
use commonty_compute_box::host::{Change, Config, Host, Job, Offer, Record};
use commonty_compute_box::order::{Order, Pins};
use commonty_control_agent::compute::{hand_on_with, held_in};
use commonty_control_worker::compute::{Ask, Candidate, Computers, Counted, Done, Policy, Res, MOST_DONE, OVERHEAD};
use commonty_control_worker::wire::Envelope;
use commonty_sim::{Fail, Model, Rng, Run};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const GIB: u64 = 1 << 30;
const OWNER: [u8; 32] = [1; 32];
const EPOCH: u64 = 1;
const SSH: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri";
/// the member's computers, at most
const COMPUTERS: u64 = 3;
const BOXES: usize = 2;
/// each box whole, and the room it gives computers: (millicores, GiB)
const WHOLE: [(u64, u64); BOXES] = [(8000, 16), (4000, 12)];
const ROOM: [(u64, u64); BOXES] = [(6000, 10), (3000, 6)];

#[derive(Clone, Debug)]
pub enum Step {
    /// the member's ask: create, or a change of one of their computers
    Member { what: u64, computer: u64, size: u64 },
    /// the box's agent does its next thing: asks the controller, or hands an
    /// order on to the compute service
    Agent { b: u64 },
    /// one piece of the service's work ends
    Finish { b: u64, which: u64, fails: bool },
    /// the answer to the agent's next ask of the controller is lost
    LoseAsk { b: u64, reached: bool },
    /// the service's next answer to the agent is lost
    LoseAnswer { b: u64 },
    AgentRestart { b: u64 },
    ServiceRestart { b: u64 },
    Reboot { b: u64 },
    /// an order handed on before is handed to a box again
    Replay { b: u64, which: u64 },
    Wait { seconds: u64 },
    /// a box loses its connection to the controller, or has it back
    Away { b: u64 },
    /// a box stops counting toward what the member added, or counts again
    Count { b: u64 },
    /// days, as far as what waits for a box goes
    Days { seconds: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// the service began one order twice
    Twice,
    /// a box began an order not meant for it
    WrongBox,
    /// an order was told as done that the box had not done
    FalseDone,
    /// all quiet, and the member is shown something the box does not hold
    Differ,
    /// all quiet, and a computer runs that its member is shown as stopped or
    /// in Trash with nothing said
    Hidden,
    /// one computer runs on two boxes
    TwoCopies,
    /// a box came back and started a computer its member had stopped
    StartAfterStop,
    /// a computer the member has not purged is on no box
    Lost,
    /// all quiet, and a computer its member is shown running is down
    Down,
    /// My hardware only takes more than half of what the member added
    OverHalf,
    /// a box holds more than the room it gives computers
    OverRoom,
    /// a computer is told to stop, unasked and with nothing of it failed
    Stopped,
}

/// What the service is working on
struct Work {
    job: Job,
    /// the order it is for; none for a start after the service came back
    order: Option<Envelope>,
    /// an agent still waits for the answer (not one that replayed it, nor
    /// one restarted since)
    heard: bool,
}

#[derive(Default)]
struct Agent {
    after: u64,
    untold: Vec<Done>,
    /// orders answered and not yet handed on (the agent asks again after
    /// each, so only the first is used)
    /// (with when the service first had it, once it has: it checks the order
    /// as of then, however long it then waits)
    holding: Option<(Envelope, Option<u64>)>,
    more: bool,
    /// handed on, its answer not yet come
    waiting: bool,
    /// the held computers the controller has been asked about
    asked: Vec<String>,
}

struct Box_ {
    host: Host,
    agent: Agent,
    /// computers whose VM runs
    up: BTreeSet<String>,
    work: Vec<Work>,
    restore: VecDeque<String>,
    lose_ask: Option<bool>,
    lose_answer: bool,
    /// cut off from the controller: its agent asks nothing
    away: bool,
    /// the computers the controller has confirmed since its service started
    confirmed: BTreeSet<String>,
}

struct World {
    ctl: Computers,
    boxes: Vec<Box_>,
    key: SigningKey,
    now: u64,
    root: PathBuf,
    /// every (box, order) the service began
    begun: BTreeSet<(u64, u64)>,
    /// every order an agent handed to its service
    signed: Vec<(usize, Envelope)>,
    /// computers whose last word was a failure nobody has put right
    failed: BTreeSet<String>,
    /// computers made and not purged since
    made: BTreeSet<String>,
    /// computers the member's last ask stopped, deleted or purged, each with
    /// the count the orders had reached then
    member_stopped: BTreeMap<String, u64>,
    /// computers the member ever asked to stop, restart, delete or purge
    asked_down: BTreeSet<String>,
    /// the boxes that count toward what the member added
    counted: [bool; BOXES],
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn box_id(b: usize) -> u64 {
    b as u64 + 1
}

fn cid(n: u64) -> String {
    format!("{n:016x}")
}

fn fresh_root() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let shm = PathBuf::from("/dev/shm");
    let base = if shm.is_dir() { shm } else { std::env::temp_dir() };
    base.join(format!("commonty-control-sim-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)))
}

fn config(root: &std::path::Path, b: usize, key: &SigningKey) -> Config {
    let d = root.join(format!("box{b}"));
    let none = PathBuf::from("false");
    Config {
        pins: Pins {
            fleet: "06".repeat(32),
            controller_key: key.verifying_key().to_bytes().iter().map(|b| format!("{b:02x}")).collect(),
            controller_epoch: EPOCH,
            box_id: box_id(b),
        },
        uids: (60000, 60063),
        state: d.join("state"),
        run: d.join("run"),
        qemu: none.clone(),
        qemu_img: none.clone(),
        images: d.join("images"),
        nested: false,
        attach: d.join("attach.sock"),
        systemd_run: none.clone(),
        systemctl: none.clone(),
        mkfs_fat: none.clone(),
        mcopy: none,
        cpu_millis: ROOM[b].0,
        memory: ROOM[b].1 * GIB,
        time_policy: None,
        orders_gid: None,
        now_gid: None,
    }
}

impl World {
    fn new() -> Result<World, String> {
        let key = SigningKey::from_bytes(&[9; 32]);
        let root = fresh_root();
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let mut boxes = Vec::new();
        for b in 0..BOXES {
            std::fs::create_dir_all(root.join(format!("box{b}"))).map_err(|e| e.to_string())?;
            boxes.push(Box_ {
                host: Host::open(config(&root, b, &key))?,
                agent: Agent::default(),
                up: BTreeSet::new(),
                work: Vec::new(),
                restore: VecDeque::new(),
                lose_ask: None,
                lose_answer: false,
                away: false,
                confirmed: BTreeSet::new(),
            });
        }
        Ok(World { ctl: Computers::default(), boxes, key, now: 1_000_000, root, begun: BTreeSet::new(), signed: Vec::new(), failed: BTreeSet::new(), made: BTreeSet::new(), member_stopped: BTreeMap::new(), asked_down: BTreeSet::new(), counted: [true; BOXES] })
    }

    fn candidates(&self) -> Vec<Candidate> {
        (0..BOXES)
            .map(|b| Candidate {
                id: box_id(b),
                key: format!("{:02x}", b + 7).repeat(32),
                name: format!("home{b}"),
                active: true,
                ours: true,
                genuine: true,
                capabilities: vec![
                    "compute".into(),
                    format!("compute-cpu:{}", ROOM[b].0),
                    format!("compute-memory:{}", ROOM[b].1 * 1024),
                    format!("box-cpu:{}", WHOLE[b].0),
                    format!("box-memory:{}", WHOLE[b].1 * 1024),
                ],
                kvm: true,
                images: vec!["nixos".into()],
                jobs: Default::default(),
            })
            .collect()
    }

    /// What the engine does before it asks: what the member added
    fn count(&mut self) {
        let mut own = Res::default();
        for b in (0..BOXES).filter(|b| self.counted[*b]) {
            own.cpu_millis += WHOLE[b].0;
            own.memory += WHOLE[b].1 * GIB;
        }
        self.ctl.allowances.insert(owner_hex(), Counted { all: own, boxes: (0..BOXES).filter(|b| self.counted[*b]).map(box_id).collect(), own });
    }

    /// All the member reserves with My hardware only, running or not
    fn reserved(&self) -> (u64, u64) {
        self.ctl.kept.values().filter(|k| k.mine_only && k.trashed == 0).fold((0, 0), |r, k| (r.0 + k.held().cpu_millis, r.1 + k.held().memory))
    }

    fn status(&self, b: usize) -> Value {
        let up = self.boxes[b].up.clone();
        self.boxes[b].host.status_with(&|id| up.contains(id))
    }

    /// The service starts what its record says should run, one at a time
    fn restore_next(&mut self, b: usize, run: &mut Run) -> Result<(), Fail<Kind>> {
        let x = &mut self.boxes[b];
        x.restore.extend(x.host.take_due());
        if x.work.iter().any(|w| w.order.is_none()) {
            return Ok(());
        }
        // one whose computer is busy is tried again later, as the service does
        for _ in 0..x.restore.len() {
            let Some(id) = x.restore.pop_front() else { break };
            if x.host.is_busy(&id) {
                x.restore.push_back(id);
                continue;
            }
            if x.host.wanted().contains(&id) {
                if !x.confirmed.contains(&id) {
                    return Err(Fail { kind: Kind::StartAfterStop, detail: format!("box {} starts {id} from its record alone, unconfirmed since it came back", box_id(b)) });
                }
                if let Ok(job) = x.host.begin(Order::Start { id }) {
                    run.count("restore");
                    x.work.push(Work { job, order: None, heard: false });
                    break;
                }
            }
        }
        Ok(())
    }

    /// An ask of the member's: whatever it does, it takes My hardware only no
    /// further past half
    fn member(&mut self, what: u64, computer: u64, size: u64, run: &mut Run) -> Result<(), Fail<Kind>> {
        self.count();
        let was = self.reserved();
        self.ask(what, computer, size, run);
        let now = self.reserved();
        let own = self.ctl.allowances[&owner_hex()].own;
        if now.0 > was.0.max(own.cpu_millis / 2) || now.1 > was.1.max(own.memory / 2) {
            return Err(Fail { kind: Kind::OverHalf, detail: format!("My hardware only went from {was:?} to {now:?}, half being {:?}", (own.cpu_millis / 2, own.memory / 2)) });
        }
        Ok(())
    }

    fn ask(&mut self, what: u64, computer: u64, size: u64, run: &mut Run) {
        let id = cid(computer % COMPUTERS);
        let verbs = ["create", "start", "stop", "restart", "rebuild", "delete", "restore", "purge", "stop", "start"];
        let what = verbs[(what % verbs.len() as u64) as usize];
        if what == "create" {
            let ask = Ask {
                id: id.clone(),
                name: format!("c{}", computer % COMPUTERS),
                os: String::new(),
                image: Some("commonty/nixos".into()),
                cpu_millis: 1000 * (1 + size % 4),
                memory: (1 + size / 4 % 5) * GIB,
                root_bytes: 8 * GIB,
                home_bytes: GIB,
                place: if size / 20 % 3 == 0 { "any".into() } else { "myHardwareOnly".into() },
                user: "dana".into(),
                ssh_keys: vec![SSH.into()],
            };
            let boxes = self.candidates();
            let Ok(on) = self.ctl.choose(&owner_hex(), &ask, &boxes, &Policy::default()).cloned() else { return };
            let made = self.ctl.create(&OWNER, "Dana", &ask, &on, self.now);
            if made.is_ok() {
                self.member_stopped.remove(&id);
                run.op();
                run.count("created");
            }
        } else if self.may_change(&id, what) && self.ctl.change(&OWNER, &id, what, self.now).is_ok() {
            if ["stop", "restart", "delete", "purge"].contains(&what) {
                self.asked_down.insert(id.clone());
            }
            if ["stop", "delete", "purge"].contains(&what) {
                let at = self.ctl.boxes.values().map(|o| o.seq).max().unwrap_or(0);
                self.member_stopped.insert(id.clone(), at);
            }
            if ["start", "restart"].contains(&what) {
                self.member_stopped.remove(&id);
            }
            run.op();
            run.count("changed");
            self.failed.remove(&id);
        }
    }

    /// The engine's check before a change (engine.rs, "computer-change")
    fn may_change(&self, id: &str, what: &str) -> bool {
        self.ctl.may_change(&owner_hex(), id, what, &self.candidates(), &Policy::default()).is_ok()
    }

    /// The agent's next step: an ask of the controller, or an order handed on
    fn agent(&mut self, b: usize, run: &mut Run) -> Result<(), Fail<Kind>> {
        if self.boxes[b].agent.waiting {
            return Ok(());
        }
        if let Some((order, came)) = self.boxes[b].agent.holding.take() {
            if came.is_none() {
                self.signed.push((b, order.clone()));
            }
            let came = came.unwrap_or(self.now);
            return self.offer(b, order, came, true, run);
        }
        let lose = self.boxes[b].lose_ask.take();
        let a = &mut self.boxes[b].agent;
        let tell = !a.more || a.untold.iter().any(|d| d.error.is_some()) || a.untold.len() >= MOST_DONE;
        let told: Vec<Done> = if tell { a.untold.drain(..a.untold.len().min(MOST_DONE)).collect() } else { Vec::new() };
        let after = a.after;
        if lose == Some(false) {
            a.untold.splice(0..0, told);
            run.count("ask lost on the way");
            return Ok(());
        }
        for d in &told {
            self.controller_hears(b, d);
        }
        let failures: Vec<Done> = told.clone();
        self.ctl.outcomes(box_id(b), &failures).map_err(|e| Fail { kind: Kind::Differ, detail: e })?;
        let held = held_in(&self.status(b));
        self.ctl.confirm(box_id(b), &held, self.now);
        let pins = self.boxes[b].host.config.pins.clone();
        let orders = self
            .ctl
            .answer(box_id(b), after, &pins.fleet, EPOCH, self.now, &self.key)
            .map_err(|e| Fail { kind: Kind::Differ, detail: e })?;
        if lose == Some(true) {
            self.boxes[b].agent.untold.splice(0..0, told);
            run.count("answer to an ask lost");
            return Ok(());
        }
        let a = &mut self.boxes[b].agent;
        a.asked = held;
        a.more = orders.len() > 1;
        match orders.into_iter().next() {
            Some(o) => {
                if let Ok(Order::Stop { id } | Order::Delete { id, .. }) = serde_json::from_str::<Order>(&o.payload) {
                    // a start that failed, or ran out unanswered, is stopped too, and said
                    let said = self.failed.contains(&id) || self.ctl.kept.get(&id).is_some_and(|k| !k.failed.is_empty());
                    if !self.asked_down.contains(&id) && !said {
                        return Err(Fail { kind: Kind::Stopped, detail: format!("the controller stops {id}: its member never asked, and nothing of it failed") });
                    }
                }
                if let Ok(order @ (Order::Keep { .. } | Order::Start { .. })) = serde_json::from_str::<Order>(&o.payload) {
                    if self.member_stopped.get(order.id()).is_some_and(|at| o.sequence > *at) {
                        return Err(Fail { kind: Kind::StartAfterStop, detail: format!("the controller asks for a {} of {} after the member stopped it", order.verb(), order.id()) });
                    }
                }
                a.holding = Some((o, None));
            }
            None => a.more = false,
        }
        Ok(())
    }

    fn controller_hears(&mut self, b: usize, d: &Done) {
        let id = self.ctl.boxes.get(&box_id(b).to_string()).and_then(|o| o.waiting.iter().find(|w| w.seq == d.seq)).and_then(|w| order_id(&w.order));
        if let (Some(id), Some(_)) = (id, &d.error) {
            self.failed.insert(id);
        }
    }

    /// An envelope handed to box `b`'s service; `mine` when the agent waits
    fn offer(&mut self, b: usize, envelope: Envelope, came: u64, mine: bool, run: &mut Run) -> Result<(), Fail<Kind>> {
        let audience = envelope.audience.clone();
        let offered = self.boxes[b].host.offer_at(&envelope, came);
        let answer = match offered {
            // the service holds the agent's connection until the computer is
            // free (main.rs); a replayed order just waits no one
            Offer::Busy => {
                run.count("order waits for its computer");
                if mine {
                    // as of when it came: offered again with the same time
                    self.boxes[b].agent.holding = Some((envelope, Some(came)));
                }
                return Ok(());
            }
            Offer::Stale => {
                run.count("order taken already");
                json!({"error": "an order already taken", "stale": true})
            }
            Offer::Work(Err(e)) => {
                run.count("order refused");
                json!({"error": e})
            }
            Offer::Work(Ok(job)) => {
                if !self.begun.insert((box_id(b), envelope.sequence)) {
                    return Err(Fail { kind: Kind::Twice, detail: format!("box {} began order {} again", box_id(b), envelope.sequence) });
                }
                if audience != format!("compute/box/{}", box_id(b)) {
                    return Err(Fail { kind: Kind::WrongBox, detail: format!("box {} began an order for {audience}", box_id(b)) });
                }
                run.say(|| format!("    box {} begins order {} {}", box_id(b), envelope.sequence, verb(&envelope)));
                run.count("order begun");
                if let Ok(Order::Keep { id } | Order::Start { id }) = serde_json::from_str::<Order>(&envelope.payload) {
                    self.boxes[b].confirmed.insert(id);
                }
                if mine {
                    self.boxes[b].agent.waiting = true;
                }
                // a keep has no work to wait for
                let at_once = matches!(job.order, Order::Keep { .. });
                self.boxes[b].work.push(Work { job, order: Some(envelope), heard: mine });
                if at_once {
                    let last = self.boxes[b].work.len() as u64 - 1;
                    return self.finish(b, last, false, run);
                }
                return Ok(());
            }
        };
        if mine {
            self.answered(b, envelope, answer, run)?;
        }
        Ok(())
    }

    /// The service's answer reaches the agent (or is lost): the agent judges
    /// the order and moves past it
    fn answered(&mut self, b: usize, order: Envelope, answer: Value, run: &mut Run) -> Result<(), Fail<Kind>> {
        let lost = std::mem::take(&mut self.boxes[b].lose_answer);
        let status = self.status(b);
        let done = hand_on_with(
            &mut |line| {
                if line.contains("\"ask\"") {
                    Ok(json!({"ok": status}))
                } else if lost {
                    Err("the answer was lost".into())
                } else {
                    Ok(answer.clone())
                }
            },
            &order,
        );
        run.say(|| format!("    order {} {} answered {answer}: told {}", order.sequence, verb(&order), done.error.as_deref().unwrap_or("done")));
        if done.error.is_none() {
            self.check_done(b, &order)?;
            run.count("told as done");
        } else {
            run.count("told as failed");
        }
        let a = &mut self.boxes[b].agent;
        a.after = order.sequence;
        a.untold.push(done);
        a.waiting = false;
        Ok(())
    }

    /// What `order` means is what box `b` holds: checked when the agent is
    /// about to tell the controller it was done
    fn check_done(&self, b: usize, order: &Envelope) -> Result<(), Fail<Kind>> {
        let Ok(o) = serde_json::from_str::<Order>(&order.payload) else { return Ok(()) };
        let x = &self.boxes[b];
        let r = x.host.state.computers.get(o.id());
        let up = x.up.contains(o.id());
        let held = match &o {
            Order::Create { .. } => r.is_some(),
            Order::Start { .. } => r.is_some_and(|r| r.running && up),
            Order::Stop { .. } => r.is_some_and(|r| !r.running && !up),
            Order::Delete { .. } => r.is_some_and(|r| r.trashed.is_some()),
            Order::Restore { .. } => r.is_some_and(|r| r.trashed.is_none() && !r.running),
            Order::Purge { .. } => r.is_none(),
            _ => true,
        };
        if held {
            Ok(())
        } else {
            Err(Fail {
                kind: Kind::FalseDone,
                detail: format!(
                    "order {} {} of {} told as done; the box has it wanted running: {:?}, VM up: {up}, in Trash: {:?}",
                    order.sequence,
                    o.verb(),
                    o.id(),
                    r.map(|r| r.running),
                    r.and_then(|r| r.trashed)
                ),
            })
        }
    }

    fn finish(&mut self, b: usize, which: u64, fails: bool, run: &mut Run) -> Result<(), Fail<Kind>> {
        let x = &mut self.boxes[b];
        if x.work.is_empty() {
            return Ok(());
        }
        let Work { job, order, heard } = x.work.remove((which % x.work.len() as u64) as usize);
        let id = job.order.id().to_string();
        let what = commonty_compute_box::now::event_of(job.order.verb());
        let done = if fails { Err("the work failed".to_string()) } else { work(x, &job) };
        match (&job.order, &done) {
            (Order::Create { .. }, Ok(_)) => {
                self.made.insert(id.clone());
            }
            (Order::Purge { .. }, Ok(_)) => {
                self.made.remove(&id);
            }
            // tried again, as the service does
            (Order::Start { .. }, Err(_)) if order.is_none() => x.restore.push_back(id.clone()),
            _ => {}
        }
        let answer = match x.host.finish(&id, what, done) {
            Ok(v) => json!({"ok": v}),
            Err(e) => json!({"error": e}),
        };
        match order {
            Some(order) if heard => self.answered(b, order, answer, run)?,
            Some(_) => {}
            None => self.restore_next(b, run)?,
        }
        Ok(())
    }

    fn service_restart(&mut self, b: usize, reboot: bool, run: &mut Run) -> Result<(), Fail<Kind>> {
        let config = self.boxes[b].host.config.clone();
        let x = &mut self.boxes[b];
        if reboot {
            x.up.clear();
        }
        x.host = Host::open_with(config, &|id| x.up.contains(id)).map_err(|e| Fail { kind: Kind::Differ, detail: e })?;
        // work not finished is lost with the service
        let handed: Vec<Envelope> = x.work.drain(..).filter(|w| w.heard).filter_map(|w| w.order).collect();
        x.restore.clear();
        x.confirmed.clear();
        // the agent's connection closes: it judges from the status
        for order in handed {
            self.boxes[b].lose_answer = true;
            self.answered(b, order, Value::Null, run)?;
        }
        self.restore_next(b, run)
    }

    fn step(&mut self, step: &Step, run: &mut Run) -> Result<(), Fail<Kind>> {
        let n = |b: &u64| (*b % BOXES as u64) as usize;
        match step {
            Step::Member { what, computer, size } => self.member(*what, *computer, *size, run)?,
            Step::Count { b } => {
                self.counted[n(b)] ^= true;
                run.count("a box counted differently");
            }
            Step::Agent { b } => {
                if !self.boxes[n(b)].away {
                    self.agent(n(b), run)?
                }
            }
            Step::Away { b } => self.boxes[n(b)].away ^= true,
            Step::Days { seconds } => {
                if self.boxes.iter().any(|x| x.away) {
                    run.count("box away over a day");
                }
                self.now += seconds;
                self.ctl.forget(self.now);
            }
            Step::Finish { b, which, fails } => self.finish(n(b), *which, *fails, run)?,
            Step::LoseAsk { b, reached } => self.boxes[n(b)].lose_ask = Some(*reached),
            Step::LoseAnswer { b } => self.boxes[n(b)].lose_answer = true,
            Step::AgentRestart { b } => {
                run.count("agent restarted");
                let x = &mut self.boxes[n(b)];
                x.agent = Agent::default();
                x.work.iter_mut().for_each(|w| w.heard = false);
            }
            Step::ServiceRestart { b } => {
                run.count("service restarted");
                self.service_restart(n(b), false, run)?
            }
            Step::Reboot { b } => {
                run.count("box rebooted");
                self.service_restart(n(b), true, run)?
            }
            Step::Replay { b, which } => {
                if !self.signed.is_empty() {
                    let (_, e) = self.signed[(*which % self.signed.len() as u64) as usize].clone();
                    run.count("order replayed");
                    self.offer(n(b), e, self.now, false, run)?;
                }
            }
            Step::Wait { seconds } => {
                self.now += seconds;
                self.ctl.forget(self.now);
            }
        }
        Ok(())
    }

    /// What holds at every moment
    fn copies(&self) -> Result<(), Fail<Kind>> {
        for (b, k) in self.candidates().iter().enumerate() {
            let held: Vec<_> = self.ctl.kept.values().filter(|x| x.box_id == k.id && x.running && x.trashed == 0).map(|x| x.held()).collect();
            let cpu: u64 = held.iter().map(|r| r.cpu_millis).sum();
            let memory: u64 = held.iter().map(|r| r.memory + OVERHEAD).sum();
            if cpu > ROOM[b].0 || memory > ROOM[b].1 * GIB {
                return Err(Fail { kind: Kind::OverRoom, detail: format!("box {}: {cpu} millicores and {memory} bytes shown running, the room being {:?} GiB", k.id, ROOM[b]) });
            }
        }
        for n in 0..COMPUTERS {
            let id = cid(n);
            let up: Vec<u64> = (0..BOXES).filter(|b| self.boxes[*b].up.contains(&id)).map(box_id).collect();
            if up.len() > 1 {
                return Err(Fail { kind: Kind::TwoCopies, detail: format!("{id} runs on boxes {up:?}") });
            }
        }
        match self.made.iter().find(|id| !self.boxes.iter().any(|x| x.host.state.computers.contains_key(*id))) {
            Some(id) => Err(Fail { kind: Kind::Lost, detail: format!("the only copy of {id} is gone, and nobody purged it") }),
            None => Ok(()),
        }
    }

    /// No more faults: all work ends and every order is taken and told, then
    /// the member's view and the boxes' records are compared
    fn settle(&mut self, run: &mut Run) -> Result<(), Fail<Kind>> {
        for b in 0..BOXES {
            self.boxes[b].lose_ask = None;
            self.boxes[b].lose_answer = false;
            self.boxes[b].away = false;
        }
        for _ in 0..400 {
            let mut busy = false;
            for b in 0..BOXES {
                self.restore_next(b, run)?;
                if !self.boxes[b].work.is_empty() {
                    self.finish(b, 0, false, run)?;
                    busy = true;
                }
                let waiting = self.ctl.boxes.get(&box_id(b).to_string()).is_some_and(|o| !o.waiting.is_empty());
                let a = &self.boxes[b].agent;
                let unasked = !a.waiting && held_in(&self.status(b)) != a.asked;
                if a.holding.is_some() || !a.untold.is_empty() || (waiting && !a.waiting) || unasked {
                    // a box that heard only failures asks past them
                    self.agent(b, run)?;
                    busy = true;
                }
            }
            if !busy {
                break;
            }
            self.now += 1;
        }
        for (id, k) in &self.ctl.kept {
            let b = (k.box_id - 1) as usize;
            let runs = self.boxes[b].host.state.computers.get(id).is_some_and(|r| r.running && r.trashed.is_none());
            // shown stopped or in Trash with the failure said, its buttons
            // are there to press; with nothing said, nobody would
            if runs && (!k.running || k.trashed != 0) && k.failed.is_empty() {
                return Err(Fail {
                    kind: Kind::Hidden,
                    detail: format!(
                        "all quiet: box {} keeps {id} running; the member sees it running: {}, in Trash: {}, failure: {:?}",
                        k.box_id,
                        k.running,
                        k.trashed != 0,
                        k.failed
                    ),
                });
            }
            if self.failed.contains(id) || !k.failed.is_empty() || k.purging {
                continue;
            }
            let b = (k.box_id - 1) as usize;
            let r = self.boxes[b].host.state.computers.get(id);
            let (wanted, trashed) = r.map_or((false, false), |r| (r.running, r.trashed.is_some()));
            if r.is_none() || wanted != k.running || trashed != (k.trashed != 0) {
                return Err(Fail {
                    kind: Kind::Differ,
                    detail: format!(
                        "all quiet: the member sees {id} running: {}, in Trash: {}; box {} has it: {}, wanted running: {wanted}, in Trash: {trashed}",
                        k.running,
                        k.trashed != 0,
                        k.box_id,
                        r.is_some()
                    ),
                });
            }
            let up = self.boxes[b].up.contains(id);
            if wanted && !trashed && !r.is_some_and(|r| r.asleep) && !up {
                return Err(Fail { kind: Kind::Down, detail: format!("all quiet: {id} is shown running and is down on box {}", k.box_id) });
            }
            run.count("agreed");
        }
        Ok(())
    }
}

fn owner_hex() -> String {
    OWNER.iter().map(|b| format!("{b:02x}")).collect()
}

fn verb(e: &Envelope) -> String {
    serde_json::from_str::<Order>(&e.payload).map_or_else(|_| "?".into(), |o| format!("{} {}", o.verb(), &o.id()[15..]))
}

fn order_id(order: &str) -> Option<String> {
    let v: Value = serde_json::from_str(order).ok()?;
    v.get("id").or_else(|| v.get("settings").and_then(|s| s.get("id"))).and_then(|i| i.as_str()).map(String::from)
}

/// The work of an order, ended. A delete, restore or purge is the service's
/// own; what needs a VM is mirrored (host.rs, `Job::run`)
fn work(x: &mut Box_, job: &Job) -> Result<(Change, Value), String> {
    let id = job.order.id().to_string();
    let known = || job.record.clone().ok_or_else(|| "no record".to_string());
    match &job.order {
        Order::Create { settings, user, ssh_keys } => {
            std::fs::create_dir_all(x.host.config.state.join("computers").join(&id)).map_err(|e| e.to_string())?;
            let r = Record {
                settings: settings.clone(),
                user: user.clone(),
                ssh_keys: ssh_keys.clone(),
                uid: job.uid.ok_or("no user")?,
                generation: 1,
                backing: x.host.config.state.join("images").join(Os::Nixos.label()),
                running: false,
                saves: 0,
                trashed: None,
                events: Vec::new(),
                asleep: false,
                closing_start: None,
                placement: 0,
            };
            Ok((Change::Set(r), json!({"created": id})))
        }
        Order::Start { .. } => {
            let mut r = known()?;
            r.running = true;
            r.asleep = false;
            let already = !x.up.insert(id.clone());
            Ok((Change::Set(r), json!({"running": id, "already": already})))
        }
        Order::Stop { .. } => {
            let mut r = known()?;
            x.up.remove(&id);
            r.running = false;
            r.asleep = false;
            Ok((Change::Set(r), json!({"stopped": id})))
        }
        Order::Delete { .. } => {
            x.up.remove(&id);
            job.run()
        }
        Order::Replaced { .. } => {
            x.up.remove(&id);
            job.run()
        }
        Order::Keep { .. } | Order::Restore { .. } | Order::Purge { .. } => job.run(),
        Order::Resize { settings } => {
            let mut r = known()?;
            r.settings = settings.clone();
            Ok((Change::Set(r), json!({"resized": id})))
        }
        Order::Rebuild { .. } => {
            let mut r = known()?;
            r.generation += 1;
            Ok((Change::Set(r), json!({"rebuilt": id})))
        }
        Order::SaveNow { .. } => Ok((Change::Set(known()?), json!({"saved": id}))),
    }
}

pub struct Orders {
    pub steps: usize,
}

impl Model for Orders {
    type Step = Step;
    type Kind = Kind;

    fn script(&self, seed: u64) -> Vec<Step> {
        let mut r = Rng(seed);
        // each run has its own mix of faults, so some are common in it
        let faults = r.swarm(0b1111111);
        // every run has a computer to fight over from the start
        let mut out = vec![Step::Member { what: 0, computer: 0, size: r.below(60) }];
        for _ in 0..self.steps {
            let b = r.below(BOXES as u64);
            let fault = r.below(100);
            let step = match fault {
                0..=3 if faults & 1 != 0 => Step::LoseAsk { b, reached: r.chance(500) },
                4..=7 if faults & 2 != 0 => Step::LoseAnswer { b },
                8..=9 if faults & 4 != 0 => Step::AgentRestart { b },
                10..=12 if faults & 8 != 0 => Step::ServiceRestart { b },
                13..=15 if faults & 16 != 0 => Step::Reboot { b },
                16..=19 if faults & 32 != 0 => Step::Replay { b, which: r.next_u64() },
                20..=22 if faults & 64 != 0 => Step::Away { b },
                23 if faults & 64 != 0 => Step::Days { seconds: 86_401 + r.below(86_400) },
                // what the hold after a boot is about
                24..=29 if faults & 16 != 0 => Step::Reboot { b },
                30 => Step::Count { b },
                _ => match r.below(100) {
                    0..=24 => Step::Member { what: r.below(10), computer: r.below(COMPUTERS), size: r.below(60) },
                    25..=59 => Step::Agent { b },
                    60..=92 => Step::Finish { b, which: r.below(4), fails: faults & 2 != 0 && r.chance(60) },
                    _ => Step::Wait { seconds: r.below(90) },
                },
            };
            out.push(step);
        }
        out
    }

    fn run(&self, _seed: u64, steps: &[Step], run: &mut Run) -> Result<(), Fail<Kind>> {
        let mut w = World::new().map_err(|e| Fail { kind: Kind::Differ, detail: e })?;
        let start = w.now;
        for (i, step) in steps.iter().enumerate() {
            run.step(i);
            run.say(|| format!("{step:?}"));
            w.step(step, run)?;
            // the service's start of what was confirmed (main.rs)
            for b in 0..BOXES {
                w.restore_next(b, run)?;
            }
            w.copies()?;
        }
        run.step(steps.len());
        w.settle(run)?;
        run.spanned((w.now - start) * 1000);
        Ok(())
    }
}
