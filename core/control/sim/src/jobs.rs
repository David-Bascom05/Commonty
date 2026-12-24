//! CI jobs: from a member's submit, through placement and the box's agent, to
//! an approved result.
//!
//! Real: the controller's `Engine` (its client operations, reports, placement
//! and alarm), its normalized save and load (`durable`), and the agent's
//! journal and protocol (`v2::report`, `receive`, `verify`, `apply`).
//!
//! Mirrored: the order in which the agent's loop saves, applies and reports
//! (v2runtime.rs), and the runner's rule that an attempt starts once and is
//! lost by a reboot (ci/executor, `AttemptStore`).
//!
//! Simulated: the runner, the clock, reports and replies lost, replays, the
//! agent stopping in the middle, boxes rebooting and being taken out, and the
//! controller dying while it saves.

use commonty_accounts_worker::service::State as Accounts;
use commonty_control_agent::v2::{self, Driver, ExecutionState, Journal, Observation};
use commonty_control_worker::authority::{Challenge, ClientRequest};
use commonty_control_worker::contracts::*;
use commonty_control_worker::durable::{self, Manifest, Store};
use commonty_control_worker::engine::{Approval, Config, Engine, StartPermit};
use commonty_control_worker::protocol::*;
use commonty_control_worker::releases::{AdmittedContracts, SignedRelease};
use commonty_control_worker::scheduler::{JobStatus, Lifecycle, Node, Service};
use commonty_control_worker::wire::{digest, Envelope};
use commonty_sim::{Fail, Model, Rng, Run};
use ed25519_dalek::{Signer, SigningKey};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const BOXES: u64 = 3;
/// the jobs a run may submit; the odd ones have an effect nobody can undo
const JOBS: u64 = 4;
const CI: u64 = 4;
const CAPACITY: u64 = 500;
const HEADROOM: u64 = 100;
const START: u64 = 1_000;

#[derive(Clone, Debug)]
pub enum Step {
    Submit { job: u64 },
    /// the member asks again for a job whose box was lost
    Renew { job: u64 },
    Cancel { job: u64 },
    /// the member lets a placed job start, and its box gets the input
    Start { job: u64 },
    /// the member approves the result their job's box offered
    Approve { job: u64 },
    /// a box's agent reports and takes the reply
    Report { b: u64 },
    /// a report that does not arrive, or whose reply does not
    Lose { b: u64, reached: bool },
    /// the last report sent, again
    Replay { b: u64 },
    Finish { b: u64 },
    AgentRestart { b: u64 },
    /// the agent stops after it started work and before it saved that
    DieApplying { b: u64 },
    Reboot { b: u64 },
    TakeOut { b: u64 },
    /// the controller's alarm
    Alarm,
    ControllerRestart,
    /// the controller dies after this many writes of its next save
    DieSaving { writes: u64 },
    Wait { seconds: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// one attempt ran twice, or a job with an effect that cannot be repeated
    Twice,
    /// an accepted result changed or went
    Accepted,
    /// the controller's records disagree with each other
    Ledger,
    /// a box runs more than it has
    Overload,
    /// an honest party was refused what it must be able to do
    Refused,
    /// all faults over, and something is still not settled
    Stuck,
}

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}
fn public(n: u8) -> String {
    hex::encode(key(n).verifying_key().to_bytes())
}
fn hash(n: u8) -> String {
    hex::encode([n; 32])
}
fn size(cpu: u64) -> ResourceRequest {
    ResourceRequest { cpu_millis: cpu, memory_bytes: cpu * 1024, scratch_bytes: cpu * 1024, named: vec![] }
}
fn controller_key() -> SigningKey {
    key(1)
}
/// the member's device
const DEVICE: u8 = 3;

fn contract() -> ServiceContract {
    ServiceContract {
        schema: 2,
        id: CI,
        adapter: Adapter::Ci,
        mode: Mode::Job,
        resources: size(100),
        architectures: vec![std::env::consts::ARCH.into()],
        capabilities: vec![],
        dependencies: vec![],
        data: DataClass::PublicVerified,
        verifier: OutputVerifier::CiManifest,
        scaling: Scaling { minimum: 1, maximum: 4, demand_per_instance: 100, trusted_ingress: true },
        readiness: Readiness { path: "/ready".into(), digest: None, needs_data: false },
        effect: EffectClass::Pure,
        safe_overlap: true,
        checkpoint_format: None,
        state_format: 1,
        compatible_state: vec![1],
        required_features: vec!["sandbox-no-network-v1".into()],
        requirements: vec![],
    }
}

/// A names log with one member, whose device signs every ask
fn names() -> &'static (Accounts, u64, String) {
    static NAMES: OnceLock<(Accounts, u64, String)> = OnceLock::new();
    NAMES.get_or_init(|| {
        use commonty_accounts::{transport::Local, Speaker, Users};
        use commonty_accounts_core::log::{Action, Entry};
        use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
        let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
        let fleet = [55u8; 32];
        let admins = vec![admin.public_key().to_openssh().unwrap()];
        let local = Local::new(commonty_accounts_worker::service::Service::new(fleet, admins.clone()));
        *local.now.lock().unwrap() = 100;
        let u = Users::new(Box::new(local), fleet, admins);
        let st = u.state().unwrap();
        let invite = Action::Invite(Speaker::public(&key(200)));
        let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: invite, at: 0 });
        let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
        u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], serde_json::json!({})).unwrap();
        let member = u.sign_up(&key(200), "david", &key(201), &key(DEVICE), None).unwrap();
        let st = u.state().unwrap();
        (st, u.records().len() as u64, hex::encode(member))
    })
}

fn release() -> AdmittedContracts {
    AdmittedContracts {
        signed: SignedRelease { message: "release".into(), signature: String::new(), provenance: None },
        capabilities: None,
        architecture: None,
        system: "/nix/store/sim".into(),
        counter: 1,
        release: hash(9),
        trust: String::new(),
        digest: String::new(),
        contracts: vec![contract()],
    }
}

/// The controller's rows. A save that dies keeps what it staged, and
/// publishes nothing
#[derive(Clone, Default)]
struct Rows {
    root: Option<String>,
    records: BTreeMap<String, String>,
    writes_left: Option<u64>,
}
impl Rows {
    fn write(&mut self) -> Result<(), String> {
        match &mut self.writes_left {
            Some(0) => Err("died".into()),
            Some(n) => {
                *n -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }
}
impl Store for Rows {
    fn root(&self) -> Result<Option<String>, String> {
        Ok(self.root.clone())
    }
    fn read(&self, hash: &str) -> Result<Option<String>, String> {
        Ok(self.records.get(hash).cloned())
    }
    fn stage(&mut self, hash: &str, value: &str) -> Result<(), String> {
        self.write()?;
        self.records.insert(hash.into(), value.into());
        Ok(())
    }
    fn publish(&mut self, manifest: &str) -> Result<(), String> {
        self.write()?;
        self.root = Some(manifest.into());
        Ok(())
    }
    fn remove(&mut self, hash: &str) -> Result<(), String> {
        self.write()?;
        self.records.remove(hash);
        Ok(())
    }
}

/// A box's runner: its own records outlast the agent and a reboot
#[derive(Default)]
struct Runner {
    attempts: BTreeMap<u64, (JobAssignment, ExecutionState)>,
}
impl Driver for Runner {
    fn service(&mut self, _: Adapter, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn job(&mut self, assignment: &JobAssignment, action: &str) -> Result<Observation, String> {
        let entry = self.attempts.entry(assignment.id).or_insert_with(|| (assignment.clone(), ExecutionState::AwaitingInput));
        if entry.0 != *assignment {
            return Err("attempt identity was already bound to another assignment".into());
        }
        if action == "cancel" {
            entry.1 = ExecutionState::Cancelled;
        }
        let candidate = (entry.1 == ExecutionState::Candidate).then(|| result_of(&entry.0));
        Ok(Observation { state: entry.1.clone(), candidate })
    }
}

fn result_of(a: &JobAssignment) -> AttemptResult {
    AttemptResult {
        job: a.job.clone(),
        assignment: a.id,
        attempt: a.attempt,
        generation: a.generation,
        result: digest(format!("result {}", a.id).as_bytes()),
        artifacts: hash(41),
        verification: vec![],
        effect_outcome: EffectOutcome::KnownSucceeded,
    }
}

struct Box_ {
    config: v2::Config,
    /// the agent's journal in memory, and as saved
    journal: Journal,
    saved: Journal,
    runner: Runner,
    last: Option<Envelope>,
    taken_out: bool,
}

struct World {
    engine: Engine,
    config: Config,
    rows: Rows,
    stored: Option<(Engine, Manifest)>,
    boxes: Vec<Box_>,
    now: u64,
    asks: u64,
    submitted: BTreeMap<u64, JobSubmission>,
    /// every (job, attempt) a runner started
    ran: BTreeSet<(String, u64)>,
    accepted: BTreeMap<String, AttemptResult>,
    die_saving: Option<u64>,
}

fn job_id(j: u64) -> String {
    hash(j as u8 + 30)
}

fn stuck(detail: impl Into<String>) -> Fail<Kind> {
    Fail { kind: Kind::Stuck, detail: detail.into() }
}
fn fail(kind: Kind, detail: impl Into<String>) -> Fail<Kind> {
    Fail { kind, detail: detail.into() }
}

impl World {
    fn new() -> Result<World, String> {
        let now = START;
        let mut engine = Engine::new(1, now)?;
        engine.state.recovery_until = now;
        engine.state.authority_until = u64::MAX;
        let c = contract();
        let installed = digest(&serde_json::to_vec(&c).map_err(|e| e.to_string())?);
        engine.state.services.insert(
            CI,
            Service {
                contract: c,
                digest: installed.clone(),
                release: hash(9),
                release_counter: 1,
                desired: 0,
                demand: 0,
                window_start: now,
                window_count: 0,
                low_since: None,
                paused: false,
                bounds: None,
            },
        );
        engine.releases.history.insert("release".into(), release());
        let config = Config { fleet: hash(55), controller: public(1), epoch: 1 };
        let mut boxes = Vec::new();
        for id in 1..=BOXES {
            let name = format!("box{id}");
            engine.state.nodes.insert(
                id,
                Node {
                    id,
                    epoch: 1,
                    key: public(id as u8 + 10),
                    name: name.clone(),
                    endpoint: None,
                    origins: BTreeMap::new(),
                    legacy_home: Default::default(),
                    architecture: std::env::consts::ARCH.into(),
                    capabilities: vec![],
                    capacity: size(CAPACITY),
                    headroom: size(HEADROOM),
                    installed: BTreeMap::from([(CI, installed.clone())]),
                    release: hash(9),
                    release_counter: 1,
                    lifecycle: Lifecycle::Active,
                    sequence: 0,
                    seen: now,
                    admission_backoff: 0,
                    observed: Default::default(),
                    report_minute: 0,
                    reports: 0,
                },
            );
            let agent = v2::Config {
                schema: 2,
                fleet: config.fleet.clone(),
                box_id: id,
                box_epoch: 1,
                controller_epoch: 1,
                controller_key: config.controller.clone(),
                endpoint: "https://control.invalid".into(),
                box_name: name.clone(),
                release_keys: vec![],
                provenance: None,
                contracts: vec![contract()],
                capabilities: vec![],
                architecture: std::env::consts::ARCH.into(),
                service_origin: String::new(),
                service_domain: String::new(),
                storage_dir: String::new(),
                copies_file: String::new(),
                capacity: size(CAPACITY),
                headroom: size(HEADROOM),
            };
            let mut journal = agent.initialize()?;
            journal.releases.admitted.insert(name, release());
            boxes.push(Box_ { config: agent, saved: journal.clone(), journal, runner: Runner::default(), last: None, taken_out: false });
        }
        let mut w = World {
            engine,
            config,
            rows: Rows::default(),
            stored: None,
            boxes,
            now,
            asks: 0,
            submitted: BTreeMap::new(),
            ran: BTreeSet::new(),
            accepted: BTreeMap::new(),
            die_saving: None,
        };
        w.save()?;
        Ok(w)
    }

    fn save(&mut self) -> Result<(), String> {
        let stored = durable::save_engine(&mut self.rows, &self.engine, self.stored.as_ref(), &BTreeSet::new())?;
        self.stored = Some(stored);
        Ok(())
    }

    /// The controller's object starts again from its rows
    fn restart(&mut self, run: &mut Run) -> Result<(), Fail<Kind>> {
        run.count("controller restarted");
        self.rows.writes_left = None;
        let (mut engine, manifest) = durable::load_manifest(&self.rows)
            .and_then(|l| l.ok_or_else(|| "nothing saved".into()))
            .map_err(|e| fail(Kind::Ledger, format!("the controller cannot read what it saved: {e}")))?;
        self.stored = Some((engine.clone(), manifest));
        engine.restarted(self.now);
        self.engine = engine;
        // it takes a moment: reply numbers stay above those given out by the
        // clock (engine.rs, reply), which a restart within a second would not
        self.now += 1;
        Ok(())
    }

    /// One thing asked of the controller: saved before it is answered. None
    /// when it died first
    fn control<T>(&mut self, run: &mut Run, f: impl FnOnce(&mut Engine, &Config, u64) -> Result<T, String>) -> Result<Option<Result<T, String>>, Fail<Kind>> {
        let answer = f(&mut self.engine, &self.config, self.now);
        self.rows.writes_left = self.die_saving.take();
        match self.save() {
            Ok(()) => {
                self.rows.writes_left = None;
                Ok(Some(answer))
            }
            Err(e) if e == "died" => {
                run.count("died saving");
                self.restart(run)?;
                Ok(None)
            }
            Err(e) => Err(fail(Kind::Ledger, format!("saving: {e}"))),
        }
    }

    /// A member's ask, with its fresh challenge
    fn ask(&mut self, run: &mut Run, operation: &str, payload: String) -> Result<Option<Result<String, String>>, Fail<Kind>> {
        self.asks += 2;
        let (n, operation) = (self.asks, operation.to_string());
        let request = |config: &Config, nonce: String, operation: &str, payload: String, now: u64| {
            let mut r = ClientRequest {
                subject: public(DEVICE),
                nonce,
                expires: now + 30,
                operation: operation.into(),
                payload,
                signature: String::new(),
            };
            r.signature = hex::encode(key(DEVICE).sign(&r.bytes(&config.fleet)?).to_bytes());
            Ok::<_, String>(r)
        };
        let answer = self.control(run, |e, config, now| {
            let accounts = Some((&names().0, names().1));
            let ch = request(config, digest(format!("ask {n}").as_bytes()), "challenge", "null".into(), now)?;
            let reply = e.client(config, &ch, accounts, "home", now, &controller_key())?;
            let ch: Challenge = serde_json::from_str(&reply.payload).map_err(|e| e.to_string())?;
            let r = request(config, ch.nonce, &operation, payload, now)?;
            Ok(e.client(config, &r, accounts, "home", now, &controller_key())?.payload)
        })?;
        if let Some(Err(e)) = &answer {
            run.say(|| format!("  refused: {e}"));
        }
        Ok(answer)
    }

    /// The agent's round: what it holds applied, a report, and the reply
    /// taken and applied, saved between each as the agent does
    fn report(&mut self, b: usize, arrives: bool, heard: bool, run: &mut Run) -> Result<(), Fail<Kind>> {
        if self.boxes[b].taken_out {
            // its key is good no more; whatever it sends is refused
            run.count("taken out box reports");
        }
        self.apply(b, run)?;
        let now = self.now;
        let bx = &mut self.boxes[b];
        let report = v2::report(&bx.config, &mut bx.journal, now, &key(b as u8 + 11)).map_err(stuck)?;
        bx.saved = bx.journal.clone();
        if !arrives {
            run.count("report lost");
            return Ok(());
        }
        bx.last = Some(report.clone());
        let answer = self.control(run, |e, config, now| e.report(config, &report, now, &controller_key()))?;
        let reply = match answer {
            None => return Ok(()),
            Some(Err(e)) => {
                run.count("report refused");
                run.say(|| format!("  report refused: {e}"));
                // the agent connects again, with a report made afresh
                self.boxes[b].journal.pending = None;
                // one sent again to a controller that restarted since (its
                // replay journal is not kept) is refused, and rightly
                if !self.boxes[b].taken_out && !e.contains("too many reports") && e != "replayed box report" {
                    return Err(fail(Kind::Refused, format!("box {}'s report was refused: {e}", b + 1)));
                }
                return Ok(());
            }
            Some(Ok(reply)) => reply,
        };
        if !heard {
            run.count("reply lost");
            return Ok(());
        }
        let bx = &mut self.boxes[b];
        if let Err(e) = v2::receive(&bx.config, &mut bx.journal, &reply, now) {
            run.say(|| format!("  plan refused: {e}"));
            return Err(fail(Kind::Refused, format!("box {} refused the controller's plan: {e}", b + 1)));
        }
        run.count("plan taken");
        bx.saved = bx.journal.clone();
        self.apply(b, run)
    }

    fn apply(&mut self, b: usize, run: &mut Run) -> Result<(), Fail<Kind>> {
        let bx = &mut self.boxes[b];
        v2::apply(&bx.config, &mut bx.journal, &mut bx.runner)
            .map_err(|e| fail(Kind::Refused, format!("box {} cannot apply its plan: {e}", b + 1)))?;
        bx.saved = bx.journal.clone();
        let _ = run;
        Ok(())
    }

    fn submit(&mut self, job: u64, renew: bool, run: &mut Run) -> Result<(), Fail<Kind>> {
        let submission = match (self.submitted.get(&job), renew) {
            (None, false) => JobSubmission {
                id: job_id(job),
                service: CI,
                manifest: hash(20),
                architecture: None,
                capabilities: vec![],
                requirements: size(100),
                effect: if job % 2 == 0 { EffectClass::Pure } else { EffectClass::Unknown },
                account: names().2.clone(),
                minutes: 10,
                needs: vec![],
            },
            (Some(s), true) => s.clone(),
            _ => return Ok(()),
        };
        let payload = serde_json::to_string(&submission).map_err(|e| stuck(e.to_string()))?;
        let operation = if renew { "renew" } else { "submit" };
        match self.ask(run, operation, payload)? {
            Some(Ok(_)) => {
                run.op();
                run.count(if renew { "job renewed" } else { "job submitted" });
                self.submitted.insert(job, submission);
            }
            // died before the answer: it may have been saved
            None if self.engine.state.jobs.contains_key(&submission.id) => {
                self.submitted.insert(job, submission);
            }
            _ => {}
        }
        Ok(())
    }

    fn start(&mut self, job: u64, run: &mut Run) -> Result<(), Fail<Kind>> {
        let id = job_id(job);
        let Some(a) = self.engine.state.jobs.get(&id).and_then(|j| j.assignment).and_then(|a| self.engine.state.assignments.get(&a)) else {
            return Ok(());
        };
        let Some(execution) = a.job.clone() else { return Ok(()) };
        let permit = StartPermit { assignment: execution.id, execute: true, input: hash(99), scope: String::new() };
        let payload = serde_json::to_string(&permit).map_err(|e| stuck(e.to_string()))?;
        let Some(Ok(_)) = self.ask(run, "start", payload)? else { return Ok(()) };
        run.count("start permitted");
        // the input reaches the box, if its runner waits for it
        let runner = &mut self.boxes[execution.box_id as usize - 1].runner;
        let Some((held, state)) = runner.attempts.get_mut(&execution.id) else { return Ok(()) };
        if *state != ExecutionState::AwaitingInput || *held != execution {
            return Ok(());
        }
        *state = ExecutionState::Running;
        run.count("job started");
        if !self.ran.insert((execution.job.clone(), execution.attempt)) {
            return Err(fail(Kind::Twice, format!("job {job}'s attempt {} started twice", execution.attempt)));
        }
        if execution.effect == EffectClass::Unknown && self.ran.iter().filter(|r| r.0 == execution.job).count() > 1 {
            return Err(fail(Kind::Twice, format!("job {job}, whose effect cannot be repeated, started again")));
        }
        Ok(())
    }

    fn approve(&mut self, job: u64, run: &mut Run) -> Result<(), Fail<Kind>> {
        let Some(j) = self.engine.state.jobs.get(&job_id(job)) else { return Ok(()) };
        let (Some(mut result), JobStatus::Running) = (j.candidate.clone(), j.status.clone()) else { return Ok(()) };
        let bytes = result.verification_bytes().map_err(stuck)?;
        result.verification = key(DEVICE).sign(&bytes).to_bytes().to_vec();
        let payload = serde_json::to_string(&Approval { result }).map_err(|e| stuck(e.to_string()))?;
        if let Some(Ok(_)) = self.ask(run, "approve", payload)? {
            run.count("result accepted");
        }
        Ok(())
    }

    fn cancel(&mut self, job: u64, run: &mut Run) -> Result<(), Fail<Kind>> {
        if !self.submitted.contains_key(&job) {
            return Ok(());
        }
        let payload = serde_json::to_string(&job_id(job)).map_err(|e| stuck(e.to_string()))?;
        if let Some(Ok(_)) = self.ask(run, "cancel", payload)? {
            run.count("job canceled");
        }
        Ok(())
    }

    fn finish(&mut self, b: usize, run: &mut Run) {
        if let Some((_, state)) = self.boxes[b].runner.attempts.values_mut().find(|a| a.1 == ExecutionState::Running) {
            *state = ExecutionState::Candidate;
            run.count("job finished");
        }
    }

    fn alarm(&mut self, run: &mut Run) -> Result<(), Fail<Kind>> {
        if let Some(Err(e)) = self.control(run, |e, _, now| e.reconcile(now))? {
            return Err(fail(Kind::Ledger, format!("the alarm failed: {e}")));
        }
        Ok(())
    }

    fn step(&mut self, step: &Step, run: &mut Run) -> Result<(), Fail<Kind>> {
        match *step {
            Step::Submit { job } => self.submit(job % JOBS, false, run)?,
            Step::Renew { job } => self.submit(job % JOBS, true, run)?,
            Step::Cancel { job } => self.cancel(job % JOBS, run)?,
            Step::Start { job } => self.start(job % JOBS, run)?,
            Step::Approve { job } => self.approve(job % JOBS, run)?,
            Step::Report { b } => self.report((b % BOXES) as usize, true, true, run)?,
            Step::Lose { b, reached } => self.report((b % BOXES) as usize, reached, false, run)?,
            Step::Replay { b } => {
                if let Some(report) = self.boxes[(b % BOXES) as usize].last.clone() {
                    run.count("report replayed");
                    self.control(run, |e, config, now| e.report(config, &report, now, &controller_key()))?;
                }
            }
            Step::Finish { b } => self.finish((b % BOXES) as usize, run),
            Step::AgentRestart { b } => {
                let bx = &mut self.boxes[(b % BOXES) as usize];
                bx.journal = bx.saved.clone();
                // a new connection takes a new report (v2runtime, connect)
                bx.journal.pending = None;
                run.count("agent restarted");
            }
            Step::DieApplying { b } => {
                let bx = &mut self.boxes[(b % BOXES) as usize];
                let mut lost = bx.saved.clone();
                v2::apply(&bx.config, &mut lost, &mut bx.runner)
                    .map_err(|e| fail(Kind::Refused, format!("applying: {e}")))?;
                bx.journal = bx.saved.clone();
                bx.journal.pending = None;
                run.count("agent died applying");
            }
            Step::Reboot { b } => {
                let bx = &mut self.boxes[(b % BOXES) as usize];
                bx.journal = bx.saved.clone();
                bx.journal.pending = None;
                for (_, state) in bx.runner.attempts.values_mut() {
                    if *state == ExecutionState::Running {
                        *state = ExecutionState::Unknown;
                        run.count("job lost by a reboot");
                    }
                }
            }
            Step::TakeOut { b } => {
                // one box at most, so work has somewhere to go
                let b = (b % BOXES) as usize;
                if self.boxes.iter().all(|x| !x.taken_out) {
                    let revision = self.engine.state.authority_revision + 1;
                    let done = self.control(run, |e, _, _| e.state.exclude(b as u64 + 1, 1, revision, Lifecycle::Revoked))?;
                    if matches!(done, Some(Ok(()))) || self.engine.state.nodes.get(&(b as u64 + 1)).is_none_or(|n| n.lifecycle != Lifecycle::Active) {
                        self.boxes[b].taken_out = true;
                        run.count("box taken out");
                    }
                }
            }
            Step::Alarm => self.alarm(run)?,
            Step::ControllerRestart => self.restart(run)?,
            Step::DieSaving { writes } => self.die_saving = Some(writes),
            Step::Wait { seconds } => self.now += seconds,
        }
        self.check(run)
    }

    fn check(&mut self, run: &mut Run) -> Result<(), Fail<Kind>> {
        let state = &self.engine.state;
        state.check_invariants().map_err(|e| fail(Kind::Ledger, e))?;
        for (id, job) in &state.jobs {
            let desired: Vec<u64> = state.assignments.values().filter(|a| a.desired && a.job.as_ref().is_some_and(|j| &j.job == id)).map(|a| a.id).collect();
            let expected: Vec<u64> = job.assignment.into_iter().collect();
            if job.status == JobStatus::Running && desired != expected || job.status != JobStatus::Running && !desired.is_empty() {
                return Err(fail(Kind::Ledger, format!("a {:?} job names {expected:?} and {desired:?} are wanted", job.status)));
            }
            if let Some(result) = &job.accepted {
                if self.accepted.entry(id.clone()).or_insert_with(|| result.clone()) != result {
                    return Err(fail(Kind::Accepted, "a job accepted another result"));
                }
            } else if self.accepted.contains_key(id) {
                return Err(fail(Kind::Accepted, "an accepted result went"));
            }
        }
        for (b, bx) in self.boxes.iter().enumerate() {
            let running = bx.runner.attempts.values().filter(|a| a.1 == ExecutionState::Running).count() as u64;
            if running * 100 > CAPACITY - HEADROOM {
                return Err(fail(Kind::Overload, format!("box {} runs {running} jobs", b + 1)));
            }
        }
        let _ = run;
        Ok(())
    }

    /// Faults over: every box that is left reports, the member renews, starts
    /// and approves what waits for them, and everything ends
    fn settle(&mut self, run: &mut Run) -> Result<(), Fail<Kind>> {
        self.die_saving = None;
        for _ in 0..30 {
            self.now += 130;
            for b in 0..self.boxes.len() {
                if !self.boxes[b].taken_out {
                    self.report(b, true, true, run)?;
                }
            }
            self.alarm(run)?;
            for job in 0..JOBS {
                if self.engine.state.jobs.get(&job_id(job)).is_some_and(|j| j.status == JobStatus::Queued) {
                    self.submit(job, true, run)?;
                }
                self.start(job, run)?;
            }
            for b in 0..self.boxes.len() {
                if !self.boxes[b].taken_out {
                    self.report(b, true, true, run)?;
                    while self.boxes[b].runner.attempts.values().any(|a| a.1 == ExecutionState::Running) {
                        self.finish(b, run);
                    }
                    self.report(b, true, true, run)?;
                }
            }
            for job in 0..JOBS {
                self.approve(job, run)?;
            }
            self.check(run)?;
        }
        let state = &self.engine.state;
        for (job, s) in &self.submitted {
            let Some(j) = state.jobs.get(&s.id) else { continue };
            match j.status {
                JobStatus::Accepted => run.count("ended accepted"),
                JobStatus::Canceled => run.count("ended canceled"),
                JobStatus::Held if s.effect == EffectClass::Unknown => run.count("ended held"),
                _ => return Err(stuck(format!("job {job} is left {:?}: {}", j.status, j.queued_reason))),
            }
        }
        for a in state.assignments.values() {
            let taken_out = self.boxes[a.box_id as usize - 1].taken_out;
            if !taken_out {
                return Err(stuck(format!("assignment {} is left on box {}, wanted: {}", a.id, a.box_id, a.desired)));
            }
        }
        for (b, bx) in self.boxes.iter().enumerate() {
            if !bx.taken_out && !bx.journal.applied.is_empty() {
                return Err(stuck(format!("box {} still holds {:?}", b + 1, bx.journal.applied.keys().collect::<Vec<_>>())));
            }
        }
        for (id, hold) in &self.engine.quota.holds {
            if !hold.settled {
                return Err(stuck(format!("minutes are still held for an ended job ({id})")));
            }
        }
        if let Some(why) = self.engine.busy_reason(self.now) {
            return Err(stuck(format!("the alarm never rests: {why}; {}", self.engine.unacknowledged())));
        }
        Ok(())
    }
}

pub struct Jobs {
    pub steps: usize,
}

impl Model for Jobs {
    type Step = Step;
    type Kind = Kind;

    fn script(&self, seed: u64) -> Vec<Step> {
        let mut r = Rng(seed);
        let faults = r.swarm(0b111111);
        (0..self.steps)
            .map(|_| {
                let (b, job) = (r.below(BOXES), r.below(JOBS));
                match r.below(100) {
                    0..=3 if faults & 1 != 0 => Step::Lose { b, reached: r.chance(500) },
                    4..=5 if faults & 1 != 0 => Step::Replay { b },
                    6..=8 if faults & 2 != 0 => Step::AgentRestart { b },
                    9..=10 if faults & 2 != 0 => Step::DieApplying { b },
                    11..=13 if faults & 4 != 0 => Step::Reboot { b },
                    14 if faults & 8 != 0 => Step::TakeOut { b },
                    15..=17 if faults & 16 != 0 => Step::ControllerRestart,
                    18..=20 if faults & 16 != 0 => Step::DieSaving { writes: r.below(6) },
                    21..=23 if faults & 32 != 0 => Step::Wait { seconds: 200 + r.below(400) },
                    _ => match r.below(100) {
                        0..=9 => Step::Submit { job },
                        10..=15 => Step::Renew { job },
                        16..=18 => Step::Cancel { job },
                        19..=32 => Step::Start { job },
                        33..=44 => Step::Approve { job },
                        45..=72 => Step::Report { b },
                        73..=84 => Step::Finish { b },
                        85..=90 => Step::Alarm,
                        _ => Step::Wait { seconds: r.below(120) },
                    },
                }
            })
            .collect()
    }

    fn run(&self, _seed: u64, steps: &[Step], run: &mut Run) -> Result<(), Fail<Kind>> {
        let mut w = World::new().map_err(|e| fail(Kind::Ledger, e))?;
        for (i, step) in steps.iter().enumerate() {
            run.step(i);
            run.say(|| format!("{step:?}"));
            w.step(step, run)?;
        }
        run.step(steps.len());
        w.settle(run)?;
        run.spanned((w.now - START) * 1000);
        Ok(())
    }
}
