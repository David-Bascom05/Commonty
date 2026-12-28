//! One run on the box, with no device there (docs/design/ci.md, Runs on the
//! box): the pack's workflows as graphs, their jobs started in order, and what
//! a device orders of them. Every step is on the disk before it is done, so a
//! power cut at any moment leaves a run that goes on. A job that may have had
//! an effect outside the box is never started a second time by itself.
use commonty_ci_client::pack::{Ask, Order, Pack};
use commonty_ci_core::warrant::replaces;
use commonty_ci_workflow::{
    context::roots,
    graph::{Conclusion, Graph, Progress, Resolved},
    warrant::Start as Asked,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// How often one job is started again after power cuts
const MOST_TRIES: u32 = 3;
/// How long a job waits for a machine while the box is on
const MOST_WAIT: u64 = 86_400;

/// One leg of a job for the box's machines
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    /// this attempt's name: asked for twice, it is the same one
    pub id: String,
    pub workflow: String,
    pub job: String,
    pub leg: usize,
    pub name: String,
    pub runs_on: Vec<String>,
    pub environment: Option<String>,
    pub timeout_minutes: Option<u64>,
    /// what it may ask for, by the warrant
    pub secrets: BTreeSet<String>,
    pub resolved: Resolved,
    /// the attempts whose uploads it may download, the newest last
    pub after: Vec<String>,
    tries: u32,
    /// when it could first begin
    since: u64,
}

/// Where an attempt is, as the box's machines know it
#[derive(Clone, Debug, PartialEq)]
pub enum At {
    /// never begun: nothing of it ran
    Never,
    Running,
    /// begun, and cut off with the box
    Lost,
    Done(Conclusion, BTreeMap<String, String>),
    /// begun, and over without a result though the box stayed on: why
    Ended(String),
}

/// What came of asking for a machine
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Begun {
    Yes,
    /// not now: why. Asked again
    Waits(String),
    /// never here: why
    No(String),
}

/// The box's machines
pub trait Jobs {
    /// Begins an attempt; one begun already is left as it is. An error is
    /// tried again
    fn start(&mut self, s: &Start) -> Result<Begun, String>;
    fn at(&mut self, id: &str) -> Result<At, String>;
    fn stop(&mut self, id: &str) -> Result<(), String>;
    /// The run never asks for this attempt again: what was made for it alone
    /// goes. Told again after a cut
    fn over(&mut self, id: &str) -> Result<(), String>;
}

/// What the box knows by itself while a run goes on
pub struct Here<'a> {
    pub this_box: &'a str,
    pub own_box: bool,
    pub now: u64,
    /// since when the box is on
    pub up: u64,
    /// whether a key is a device the repository's owner lets start runs now
    pub counts: &'a dyn Fn(&[u8; 32]) -> bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Flow {
    progress: Progress,
    /// handed to the machines, or about to be, in the workflow's order
    out: Vec<Start>,
    /// waiting to be let into their environment
    held: Vec<Start>,
    /// why a job failed that never ran, by its name
    why: BTreeMap<String, String>,
    /// the attempts that came to a result, each leg's last one, in the order
    /// they ended
    ended: Vec<(String, usize, String)>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    run: String,
    /// how often a device had it run again
    round: u32,
    /// the last order followed
    order: u64,
    approved: BTreeSet<String>,
    flows: BTreeMap<String, Flow>,
    /// attempts the machines are still to be told are over
    over: BTreeSet<String>,
}

pub struct Runner<'a> {
    at: PathBuf,
    pack: &'a Pack,
    graphs: BTreeMap<String, Graph>,
    kept: Kept,
    waiting: BTreeMap<String, String>,
}

fn attempt(run: &str, workflow: &str, job: &str, leg: usize, round: u32, tries: u32) -> String {
    let mut h = Sha256::new();
    for part in ["commonty/ci/attempt/v1", run, workflow, job, &leg.to_string(), &round.to_string(), &tries.to_string()] {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part);
    }
    hex::encode(h.finalize())
}

impl<'a> Runner<'a> {
    /// The run of a pack the box took, begun now or gone on with. Its state
    /// is in `dir`, a folder of the box's own; a state that cannot be read is
    /// an error, never a run begun again
    pub fn open(dir: &Path, pack: &'a Pack) -> Result<Runner<'a>, String> {
        let run = &pack.warrant.number;
        let at = dir.join("run.json");
        let graphs = pack.flows.iter().map(|f| Ok((f.path.clone(), Graph::parse(&f.file)?))).collect::<Result<BTreeMap<_, _>, String>>()?;
        let kept = match std::fs::read(&at) {
            Ok(b) => serde_json::from_slice::<Kept>(&b).map_err(|e| format!("the run's state cannot be read: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut flows = BTreeMap::new();
                for f in &pack.flows {
                    let progress = Progress { stop_on_failure: f.stop_on_failure, ..graphs[&f.path].start()? };
                    flows.insert(f.path.clone(), Flow { progress, out: vec![], held: vec![], why: BTreeMap::new(), ended: vec![] });
                }
                let kept = Kept { run: run.clone(), round: 0, order: 0, approved: BTreeSet::new(), flows, over: BTreeSet::new() };
                let new = Runner { at, pack, graphs, kept, waiting: BTreeMap::new() };
                new.save()?;
                return Ok(new);
            }
            Err(e) => return Err(e.to_string()),
        };
        if kept.run != *run || !kept.flows.keys().eq(graphs.keys()) {
            return Err("the state here is another run's".into());
        }
        Ok(Runner { at, pack, graphs, kept, waiting: BTreeMap::new() })
    }

    fn save(&self) -> Result<(), String> {
        #[cfg(test)]
        tests::cut()?;
        crate::atomic_write(&self.at, &serde_json::to_vec(&self.kept).map_err(|e| e.to_string())?)?;
        #[cfg(test)]
        tests::cut()?;
        Ok(())
    }

    /// The number of the last order followed: `Order::take` wants a later one
    pub fn order(&self) -> u64 {
        self.kept.order
    }

    /// The run's result, once every job is over
    pub fn conclusion(&self) -> Result<Option<Conclusion>, String> {
        let mut all = Conclusion::Success;
        for (path, flow) in &self.kept.flows {
            match self.graphs[path].conclusion(&flow.progress)? {
                None => return Ok(None),
                Some(Conclusion::Failure) => all = Conclusion::Failure,
                Some(Conclusion::Cancelled) if all != Conclusion::Failure => all = Conclusion::Cancelled,
                Some(_) => {}
            }
        }
        Ok(Some(all))
    }

    /// Why a job of a workflow failed without running, if one did
    pub fn why(&self, workflow: &str, name: &str) -> Option<&str> {
        self.kept.flows.get(workflow)?.why.get(name).map(String::as_str)
    }

    /// The jobs that wait for a machine since the last `tick`, by their names,
    /// each with what it waits for
    pub fn waiting(&self) -> &BTreeMap<String, String> {
        &self.waiting
    }

    /// The jobs that wait to be let into an environment, by their names
    pub fn held(&self) -> Vec<(&str, &str)> {
        self.kept.flows.values().flat_map(|f| &f.held).map(|s| (s.name.as_str(), s.environment.as_deref().unwrap_or_default())).collect()
    }

    /// An order the box took (`Order::take`). Followed or not, its number is
    /// spent: one that comes too early does nothing later
    pub fn follow(&mut self, order: &Order) -> Result<(), String> {
        if order.run != self.kept.run || !replaces(self.kept.order, order.sequence) {
            return Err("not a newer order for this run".into());
        }
        let over = self.conclusion()?.is_some();
        let mut next = self.kept.clone();
        next.order = order.sequence;
        let again = matches!(order.ask, Ask::RunAgain | Ask::RunFailedAgain);
        match &order.ask {
            _ if again != over => {}
            Ask::Stop => next.flows.values_mut().for_each(|f| f.progress.cancelled = true),
            Ask::Environment(name) => drop(next.approved.insert(name.to_lowercase())),
            Ask::RunAgain | Ask::RunFailedAgain => {
                next.round += 1;
                next.approved.clear();
                for (path, flow) in &mut next.flows {
                    let graph = &self.graphs[path];
                    flow.progress = match order.ask {
                        Ask::RunAgain => Progress { stop_on_failure: flow.progress.stop_on_failure, ..graph.start()? },
                        _ => graph.again(&flow.progress)?,
                    };
                    flow.why.clear();
                    if order.ask == Ask::RunAgain {
                        flow.ended.clear();
                    }
                }
            }
        }
        self.kept = next;
        self.save()?;
        match again == over {
            true => Ok(()),
            false if over => Err("the run is over".into()),
            false => Err("the run is still going".into()),
        }
    }

    /// Moves the run on as far as it goes now. Asked again and again until
    /// `conclusion` answers; an error leaves the run as it was
    pub fn tick(&mut self, jobs: &mut dyn Jobs, here: &Here) -> Result<(), String> {
        loop {
            let mut moved = false;
            let mut begin = Vec::new();
            let mut next = self.kept.clone();
            for flow in &self.pack.flows {
                let graph = &self.graphs[&flow.path];
                let state = next.flows.get_mut(&flow.path).ok_or("a workflow the run does not have")?;
                let stops: BTreeSet<(String, usize)> = graph.to_cancel(&state.progress)?.into_iter().collect();
                let stopped = |s: &Start| stops.contains(&(s.job.clone(), s.leg));
                // what the machines say of the attempts they were given
                for s in std::mem::take(&mut state.out) {
                    let done = match jobs.at(&s.id)? {
                        At::Running => {
                            if stopped(&s) {
                                jobs.stop(&s.id)?;
                            }
                            state.out.push(s);
                            continue;
                        }
                        At::Done(c, outputs) => {
                            if c != Conclusion::Cancelled {
                                state.ended.retain(|(job, leg, _)| (job, *leg) != (&s.job, s.leg));
                                state.ended.push((s.job.clone(), s.leg, s.id.clone()));
                            }
                            (c, outputs)
                        }
                        At::Never | At::Lost | At::Ended(_) if stopped(&s) => (Conclusion::Cancelled, BTreeMap::new()),
                        At::Ended(why) => {
                            state.why.insert(s.name.clone(), why);
                            (Conclusion::Failure, BTreeMap::new())
                        }
                        At::Never => match self.may_start(&s, here) {
                            Ok(()) => {
                                begin.push(s.clone());
                                state.out.push(s);
                                continue;
                            }
                            Err(why) => {
                                state.why.insert(s.name.clone(), why);
                                (Conclusion::Failure, BTreeMap::new())
                            }
                        },
                        At::Lost if s.tries < MOST_TRIES && self.pack.warrant.may_try_again(&s.workflow, &s.job) => {
                            let tries = s.tries + 1;
                            let id = attempt(&next.run, &s.workflow, &s.job, s.leg, next.round, tries);
                            next.over.insert(s.id.clone());
                            state.out.push(Start { id, tries, since: here.now, ..s });
                            moved = true;
                            continue;
                        }
                        At::Lost => {
                            state.why.insert(s.name.clone(), "the box was cut off while it ran. It may have done its work already, so it runs again only when you say so".into());
                            (Conclusion::Failure, BTreeMap::new())
                        }
                    };
                    next.over.insert(s.id.clone());
                    // outputs too large for GitHub fail the job, and nothing
                    // of them is kept
                    if state.progress.report(&s.job, s.leg, done.0, done.1).is_err() {
                        state.progress.report(&s.job, s.leg, Conclusion::Failure, BTreeMap::new())?;
                    }
                    moved = true;
                }
                // those that waited for a device's word
                for s in std::mem::take(&mut state.held) {
                    if stopped(&s) {
                        state.progress.report(&s.job, s.leg, Conclusion::Cancelled, BTreeMap::new())?;
                        moved = true;
                    } else if s.environment.as_ref().is_some_and(|e| next.approved.contains(&e.to_lowercase())) {
                        state.out.push(Start { since: here.now, ..s });
                        moved = true;
                    } else {
                        state.held.push(s);
                    }
                }
                // and what may start now
                for r in graph.advance(&mut state.progress, &roots(&flow.context, &flow.file))? {
                    moved = true;
                    let secrets = self.pack.warrant.job(&flow.path, &r.job).map(|j| j.secrets.clone()).unwrap_or_default();
                    // one that waits for no other downloads nothing, as on
                    // GitHub
                    let after = match r.resolved.needs.is_empty() {
                        true => vec![],
                        false => state.ended.iter().map(|(.., id)| id.clone()).collect(),
                    };
                    let s = Start {
                        id: attempt(&next.run, &flow.path, &r.job, r.leg, next.round, 0),
                        workflow: flow.path.clone(),
                        job: r.job,
                        leg: r.leg,
                        name: r.name,
                        runs_on: r.runs_on,
                        environment: r.environment,
                        timeout_minutes: r.timeout_minutes,
                        secrets,
                        resolved: r.resolved,
                        after,
                        tries: 0,
                        since: here.now,
                    };
                    let waits = s.environment.as_ref().map(|e| e.to_lowercase()).is_some_and(|e| self.pack.waits.contains(&e) && !next.approved.contains(&e));
                    if waits {
                        state.held.push(s);
                    } else {
                        state.out.push(s);
                    }
                }
            }
            if moved {
                self.kept = next;
                self.save()?;
                continue;
            }
            // each is on the disk since an earlier turn of this loop, or
            // before a cut. One that fails keeps none of the others back
            self.waiting.clear();
            let (mut failed, mut refused) = (None, false);
            // first, for the room it gives
            let over = self.kept.over.len();
            self.kept.over.retain(|id| match jobs.over(id) {
                Ok(()) => false,
                Err(e) => {
                    failed.get_or_insert(e);
                    true
                }
            });
            if self.kept.over.len() != over {
                self.save()?;
            }
            for s in &begin {
                match jobs.start(s) {
                    Ok(Begun::Yes) => {}
                    Ok(Begun::Waits(why)) => drop(self.waiting.insert(s.name.clone(), why)),
                    Ok(Begun::No(why)) => {
                        let state = self.kept.flows.get_mut(&s.workflow).ok_or("a workflow the run does not have")?;
                        state.out.retain(|o| o.id != s.id);
                        self.kept.over.insert(s.id.clone());
                        state.why.insert(s.name.clone(), why);
                        state.progress.report(&s.job, s.leg, Conclusion::Failure, BTreeMap::new())?;
                        refused = true;
                    }
                    Err(e) => failed = failed.or(Some(e)),
                }
                #[cfg(test)]
                tests::cut()?;
            }
            if refused {
                self.save()?;
            }
            match failed {
                Some(e) => return Err(e),
                None if refused => continue,
                None => return Ok(()),
            }
        }
    }

    fn may_start(&self, s: &Start, here: &Here) -> Result<(), String> {
        let w = &self.pack.warrant;
        let given = w.job(&s.workflow, &s.job);
        if self.graphs[&s.workflow].computed(&s.job) && given.is_some_and(|j| !j.secrets.is_empty() || !j.writes.is_empty()) {
            return Err("its environment or matrix comes from another job, so it gets no secret and may write nothing".into());
        }
        let digest = self.pack.flows.iter().find(|f| f.path == s.workflow).map(|f| commonty_ci_client::digest(&f.file)).unwrap_or_default();
        if here.now.saturating_sub(s.since.max(here.up)) > MOST_WAIT {
            return Err("no machine of the box was free for it within a day".into());
        }
        w.may_start(
            &Asked {
                this_box: here.this_box,
                own_box: here.own_box,
                repository: &w.repository,
                commit: &w.commit,
                workflow: &s.workflow,
                workflow_digest: &digest,
                job: &s.job,
                secrets: &s.secrets,
                now: here.now,
            },
            here.counts,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_ci_client::{digest, pack};
    use commonty_ci_workflow::{context::Context, warrant::{Job, Warrant, Write}};
    use ed25519_dalek::SigningKey;
    use std::cell::Cell;

    thread_local!(static CUT: Cell<Option<u32>> = const { Cell::new(None) });
    // the power goes at the step this counts down to
    pub(super) fn cut() -> Result<(), String> {
        CUT.with(|c| match c.get() {
            Some(0) => Err("cut".into()),
            Some(n) => {
                c.set(Some(n - 1));
                Ok(())
            }
            None => Ok(()),
        })
    }

    const FLOW: &str = ".commonty/workflows/ci.yml";
    const BOX: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    fn device() -> SigningKey {
        SigningKey::from_bytes(&[1; 32])
    }
    fn hers(k: &[u8; 32]) -> bool {
        *k == device().verifying_key().to_bytes()
    }
    fn here() -> Here<'static> {
        Here { this_box: BOX, own_box: true, now: 1_500, up: 0, counts: &hers }
    }

    // `ships`: the jobs that publish
    fn pack(file: &str, jobs: &[&str], ships: &[&str]) -> Pack {
        let github = serde_json::json!({ "sha": "a".repeat(40), "repository": "ann/tool", "event": {} });
        let job = |j: &&str| Job {
            workflow: FLOW.into(),
            job: j.to_string(),
            secrets: [].into(),
            writes: if ships.contains(j) { [Write::Release("v1".into())].into() } else { [].into() },
        };
        let warrant = Warrant {
            repository: "ann/tool".into(),
            public: true,
            commit: "a".repeat(40),
            number: "0f".repeat(16),
            boxes: [BOX.to_string()].into(),
            workflows: [(FLOW.to_string(), digest(file.as_bytes()))].into(),
            jobs: jobs.iter().map(job).collect(),
            outsider: false,
            issued: 1_000,
            ends: 2_000,
            signer: [0; 32],
            sig: String::new(),
        }
        .sign(&device());
        let flow = pack::Flow { path: FLOW.into(), file: file.into(), context: Context { github, ..Default::default() }, stop_on_failure: false };
        Pack { warrant, sequence: 1, standing: false, flows: vec![flow], actions: None, waits: ["production".to_string()].into(), source: None, key: None }
    }

    // the box's machines: what they ran outlives the runner, as on a disk
    #[derive(Default)]
    struct Machines {
        at: BTreeMap<String, At>,
        // every beginning, in order
        ran: Vec<Start>,
        fails: BTreeSet<String>,
        outputs: BTreeMap<String, BTreeMap<String, String>>,
        stopped: Vec<String>,
        // the jobs no machine takes
        says: BTreeMap<String, Begun>,
        over: BTreeSet<String>,
    }
    impl Jobs for Machines {
        fn start(&mut self, s: &Start) -> Result<Begun, String> {
            if let Some(b) = self.says.get(&s.name) {
                return Ok(b.clone());
            }
            if !self.at.contains_key(&s.id) {
                self.at.insert(s.id.clone(), At::Running);
                self.ran.push(s.clone());
            }
            Ok(Begun::Yes)
        }
        fn at(&mut self, id: &str) -> Result<At, String> {
            Ok(self.at.get(id).cloned().unwrap_or(At::Never))
        }
        fn stop(&mut self, id: &str) -> Result<(), String> {
            self.stopped.push(id.into());
            self.at.insert(id.into(), At::Done(Conclusion::Cancelled, BTreeMap::new()));
            Ok(())
        }
        fn over(&mut self, id: &str) -> Result<(), String> {
            self.over.insert(id.into());
            Ok(())
        }
    }
    impl Machines {
        fn names(&self) -> Vec<&str> {
            self.ran.iter().map(|s| s.name.as_str()).collect()
        }
        fn end(&mut self) {
            for s in &self.ran {
                if self.at[&s.id] == At::Running {
                    let c = if self.fails.contains(&s.name) { Conclusion::Failure } else { Conclusion::Success };
                    self.at.insert(s.id.clone(), At::Done(c, self.outputs.get(&s.job).cloned().unwrap_or_default()));
                }
            }
        }
        fn power_cut(&mut self) {
            for at in self.at.values_mut().filter(|a| **a == At::Running) {
                *at = At::Lost;
            }
        }
    }

    fn to_the_end(r: &mut Runner, m: &mut Machines) -> Conclusion {
        for _ in 0..50 {
            r.tick(m, &here()).unwrap();
            if let Some(c) = r.conclusion().unwrap() {
                return c;
            }
            m.end();
        }
        panic!("the run did not end: {:?}", m.names());
    }

    fn order(sequence: u64, ask: Ask) -> Order {
        Order { repository: "ann/tool".into(), run: "0f".repeat(16), sequence, ask, signer: [0; 32] }
    }

    const FILE: &str = "on: push
jobs:
  build:
    runs-on: nixos
    outputs: {v: x}
    steps: [{run: make}]
  test:
    needs: build
    runs-on: nixos
    strategy: {matrix: {os: [a, b]}}
    steps: [{run: make}]
  ship:
    needs: test
    runs-on: nixos
    steps: [{run: make}]
";

    #[test]
    fn a_run_goes_through_its_jobs_in_order_by_itself() {
        let d = tempfile::tempdir().unwrap();
        let p = pack(FILE, &["build", "test", "ship"], &["ship"]);
        let mut m = Machines { outputs: [("build".to_string(), [("v".to_string(), "7".to_string())].into())].into(), ..Default::default() };
        let mut r = Runner::open(d.path(), &p).unwrap();
        assert_eq!(to_the_end(&mut r, &mut m), Conclusion::Success);
        assert_eq!(m.names(), ["build", "test (a)", "test (b)", "ship"]);
        assert_eq!(m.ran[1].resolved.needs["build"]["outputs"]["v"], "7");
        // over, and still over when it is opened again
        r.tick(&mut m, &here()).unwrap();
        drop(r);
        assert_eq!(to_the_end(&mut Runner::open(d.path(), &p).unwrap(), &mut m), Conclusion::Success);
        assert_eq!(m.ran.len(), 4);
    }

    // The power goes at every step in turn, the write before it done or not;
    // the box starts, and the run goes on to its end
    #[test]
    fn a_run_goes_on_after_a_cut() {
        let p = pack(FILE, &["build", "test", "ship"], &["ship"]);
        for step in 0.. {
            let d = tempfile::tempdir().unwrap();
            let mut m = Machines::default();
            CUT.with(|c| c.set(Some(step)));
            let whole = (|| -> Result<(), String> {
                let mut r = Runner::open(d.path(), &p)?;
                while r.conclusion()?.is_none() {
                    r.tick(&mut m, &here())?;
                    m.end();
                }
                Ok(())
            })();
            CUT.with(|c| c.set(None));
            m.power_cut();
            let mut r = Runner::open(d.path(), &p).unwrap();
            let end = to_the_end(&mut r, &mut m);
            let ships = m.ran.iter().filter(|s| s.job == "ship").count();
            assert_eq!(ships, 1, "step {step}: what publishes begins once: {:?}", m.names());
            r.tick(&mut m, &here()).unwrap();
            assert!(m.ran.iter().all(|s| m.over.contains(&s.id)), "step {step}: nothing of an attempt is kept for ever");
            let cut_off = r.why(FLOW, "ship").is_some();
            assert_eq!(end, if cut_off { Conclusion::Failure } else { Conclusion::Success }, "step {step}");
            for name in ["build", "test (a)", "test (b)"] {
                let done = m.ran.iter().filter(|s| s.name == name && matches!(m.at[&s.id], At::Done(..))).count();
                assert_eq!(done, 1, "step {step}: {name}");
            }
            if whole.is_ok() {
                assert!(step > 10, "{step}");
                return;
            }
        }
    }

    // what a job may download: what the run's jobs before it uploaded, the
    // last attempt of each, and nothing from before the whole run began again
    #[test]
    fn a_job_is_handed_what_ended_before_it() {
        let d = tempfile::tempdir().unwrap();
        let p = pack("on: push\njobs:\n  a: {runs-on: nixos, steps: [{run: make}]}\n  b: {needs: a, runs-on: nixos, steps: [{run: make}]}\n  c: {needs: b, runs-on: nixos, steps: [{run: make}]}\n", &["a", "b", "c"], &[]);
        let mut m = Machines { fails: ["b".to_string()].into(), ..Default::default() };
        let mut r = Runner::open(d.path(), &p).unwrap();
        assert_eq!(to_the_end(&mut r, &mut m), Conclusion::Failure);
        m.fails.clear();
        r.follow(&order(1, Ask::RunFailedAgain)).unwrap();
        assert_eq!(to_the_end(&mut r, &mut m), Conclusion::Success);
        r.follow(&order(2, Ask::RunAgain)).unwrap();
        assert_eq!(to_the_end(&mut r, &mut m), Conclusion::Success);
        assert_eq!(m.names(), ["a", "b", "b", "c", "a", "b", "c"]);
        let id = |n: usize| m.ran[n].id.clone();
        let after: Vec<Vec<String>> = m.ran.iter().map(|s| s.after.clone()).collect();
        assert_eq!(after, [vec![], vec![id(0)], vec![id(0), id(1)], vec![id(0), id(2)], vec![], vec![id(4)], vec![id(4), id(5)]]);
    }

    // begun, cut, begun: not for ever
    #[test]
    fn a_job_that_always_takes_the_box_down_ends() {
        let d = tempfile::tempdir().unwrap();
        let p = pack("on: push\njobs: {a: {runs-on: nixos, steps: [{run: make}]}}\n", &["a"], &[]);
        let mut m = Machines::default();
        for _ in 0..10 {
            Runner::open(d.path(), &p).unwrap().tick(&mut m, &here()).unwrap();
            m.power_cut();
        }
        assert_eq!(m.ran.len(), 1 + MOST_TRIES as usize);
        assert_eq!(Runner::open(d.path(), &p).unwrap().conclusion().unwrap(), Some(Conclusion::Failure));
    }

    #[test]
    fn a_state_that_cannot_be_read_begins_nothing_again() {
        let d = tempfile::tempdir().unwrap();
        let p = pack(FILE, &["build", "test", "ship"], &[]);
        drop(Runner::open(d.path(), &p).unwrap());
        std::fs::write(d.path().join("run.json"), b"{").unwrap();
        assert!(Runner::open(d.path(), &p).is_err());
        assert_eq!(std::fs::read(d.path().join("run.json")).unwrap(), b"{");
    }

    #[test]
    fn stopped_and_run_again() {
        let d = tempfile::tempdir().unwrap();
        let p = pack(FILE, &["build", "test", "ship"], &[]);
        let mut m = Machines { fails: ["test (b)".to_string()].into(), ..Default::default() };
        let mut r = Runner::open(d.path(), &p).unwrap();
        r.tick(&mut m, &here()).unwrap();
        // too early: its number is spent all the same
        assert!(r.follow(&order(1, Ask::RunAgain)).is_err());
        assert!(r.follow(&order(1, Ask::Stop)).is_err());
        assert_eq!(to_the_end(&mut r, &mut m), Conclusion::Failure);
        assert!(!m.names().contains(&"ship"));
        assert!(r.follow(&order(2, Ask::Stop)).is_err());
        // what failed and what comes after it, not what passed before
        m.fails.clear();
        let before = m.ran.len();
        r.follow(&order(3, Ask::RunFailedAgain)).unwrap();
        assert_eq!(to_the_end(&mut r, &mut m), Conclusion::Success);
        assert_eq!(m.names()[before..], ["test (a)", "test (b)", "ship"]);
        // all of it, and stopped this time: what runs is told, the rest
        // never begins
        let before = m.ran.len();
        r.follow(&order(4, Ask::RunAgain)).unwrap();
        r.tick(&mut m, &here()).unwrap();
        r.follow(&order(5, Ask::Stop)).unwrap();
        drop(r);
        let mut r = Runner::open(d.path(), &p).unwrap();
        assert_eq!(r.order(), 5);
        assert_eq!(to_the_end(&mut r, &mut m), Conclusion::Cancelled);
        assert_eq!((m.names()[before..].to_vec(), m.stopped.len()), (vec!["build"], 1));
        assert!(r.follow(&order(5, Ask::RunAgain)).is_err(), "sent twice");
    }

    #[test]
    fn a_job_waits_to_be_let_into_its_environment() {
        let file = "on: push\njobs:\n  a: {runs-on: nixos, environment: Production, steps: [{run: make}]}\n  b: {runs-on: nixos, environment: preview, steps: [{run: make}]}\n";
        let d = tempfile::tempdir().unwrap();
        let p = pack(file, &["a", "b"], &["a"]);
        let mut m = Machines::default();
        let mut r = Runner::open(d.path(), &p).unwrap();
        for _ in 0..3 {
            r.tick(&mut m, &here()).unwrap();
            m.end();
        }
        assert_eq!((m.names(), r.held(), r.conclusion().unwrap()), (vec!["b"], vec![("a", "Production")], None));
        r.follow(&order(1, Ask::Environment("other".into()))).unwrap();
        r.tick(&mut m, &here()).unwrap();
        assert_eq!(m.ran.len(), 1);
        r.follow(&order(2, Ask::Environment("production".into()))).unwrap();
        assert_eq!(to_the_end(&mut r, &mut m), Conclusion::Success);
        assert_eq!(m.names(), ["b", "a"]);
    }

    // An earlier job's output, which its own code writes, names a waiting
    // environment's neighbour, or a matrix, for a job that may publish: that
    // job starts nowhere. For one that may do nothing it is only a value
    #[test]
    fn an_output_never_widens_a_warrant() {
        let file = "on: push
jobs:
  a: {runs-on: nixos, outputs: {e: x}, steps: [{run: make}]}
  ship: {needs: a, runs-on: nixos, environment: '${{ needs.a.outputs.e }}', steps: [{run: make}]}
  many: {needs: a, runs-on: nixos, strategy: {matrix: {t: '${{ fromJSON(needs.a.outputs.m) }}'}}, steps: [{run: make}]}
  look: {needs: a, runs-on: nixos, name: 'look ${{ needs.a.outputs.e }}', environment: '${{ needs.a.outputs.e }}', steps: [{run: make}]}
";
        let d = tempfile::tempdir().unwrap();
        let mut p = pack(file, &["a", "ship", "many", "look"], &["ship", "many"]);
        let said = [("e".to_string(), "preview".to_string()), ("m".to_string(), "[1,2]".to_string())];
        let mut m = Machines { outputs: [("a".to_string(), said.clone().into())].into(), ..Default::default() };
        let mut r = Runner::open(d.path(), &p).unwrap();
        assert_eq!(to_the_end(&mut r, &mut m), Conclusion::Failure);
        assert_eq!(m.names(), ["a", "look preview"]);
        assert!(r.why(FLOW, "ship").unwrap().contains("comes from another job"));
        // and a job the warrant does not have starts for no one
        p.warrant.jobs.retain(|j| j.job != "look");
        p.warrant = p.warrant.clone().sign(&device());
        let d = tempfile::tempdir().unwrap();
        let mut m = Machines { outputs: [("a".to_string(), said.into())].into(), ..Default::default() };
        let mut r = Runner::open(d.path(), &p).unwrap();
        assert_eq!(to_the_end(&mut r, &mut m), Conclusion::Failure);
        assert_eq!(m.names(), ["a"]);
        assert_eq!(r.why(FLOW, "look preview"), Some("the run has no such job"));
    }

    #[test]
    fn nothing_more_starts_once_the_device_is_removed_or_the_time_is_over() {
        for then in [Here { counts: &|_| false, ..here() }, Here { now: 2_000, ..here() }] {
            let d = tempfile::tempdir().unwrap();
            let p = pack(FILE, &["build", "test", "ship"], &[]);
            let mut m = Machines::default();
            let mut r = Runner::open(d.path(), &p).unwrap();
            r.tick(&mut m, &here()).unwrap();
            m.end();
            r.tick(&mut m, &then).unwrap();
            assert_eq!((m.names(), r.conclusion().unwrap()), (vec!["build"], Some(Conclusion::Failure)));
        }
    }

    #[test]
    fn a_job_without_a_machine_waits_or_fails_and_keeps_no_other_back() {
        let file = "on: push\njobs:\n  mac: {runs-on: macos-latest, steps: [{run: make}]}\n  big: {runs-on: nixos, steps: [{run: make}]}\n  a: {runs-on: nixos, steps: [{run: make}]}\n";
        let d = tempfile::tempdir().unwrap();
        let mut p = pack(file, &["mac", "big", "a"], &[]);
        p.warrant.ends = 200_000;
        p.warrant = p.warrant.clone().sign(&device());
        let says = [("mac".to_string(), Begun::No("no such machine".into())), ("big".to_string(), Begun::Waits("full".into()))];
        let mut m = Machines { says: says.into(), ..Default::default() };
        let mut r = Runner::open(d.path(), &p).unwrap();
        r.tick(&mut m, &here()).unwrap();
        assert_eq!((m.names(), r.why(FLOW, "mac"), r.waiting()["big"].as_str()), (vec!["a"], Some("no such machine"), "full"));
        m.end();
        // a day that the box was off for is not one it waited
        let late = 1_500 + MOST_WAIT + 1;
        r.tick(&mut m, &Here { now: late, up: late, ..here() }).unwrap();
        assert_eq!(r.conclusion().unwrap(), None);
        r.tick(&mut m, &Here { now: late, ..here() }).unwrap();
        assert_eq!(r.conclusion().unwrap(), Some(Conclusion::Failure));
        assert!(r.why(FLOW, "big").unwrap().contains("within a day"));
    }

    // one the box itself saw end is not one that was cut off: it runs once
    #[test]
    fn a_job_that_ran_out_of_time_does_not_run_again() {
        let d = tempfile::tempdir().unwrap();
        let p = pack("on: push\njobs: {a: {runs-on: nixos, steps: [{run: make}]}}\n", &["a"], &[]);
        let mut m = Machines::default();
        let mut r = Runner::open(d.path(), &p).unwrap();
        r.tick(&mut m, &here()).unwrap();
        let id = m.ran[0].id.clone();
        m.at.insert(id, At::Ended("CI deadline elapsed".into()));
        r.tick(&mut m, &here()).unwrap();
        assert_eq!((m.ran.len(), r.conclusion().unwrap(), r.why(FLOW, "a")), (1, Some(Conclusion::Failure), Some("CI deadline elapsed")));
    }
}
