//! CI on boxes, sent and collected by this device (docs/design/ci.md,
//! Carrying a private job, Carrying a public job): the jobs it queued, each
//! sealed to a box, and their results stored as runs of the repository.
use crate::beside::GitStorage;
use commonty_app_device::control::{Added, Control, PENDING_LOCK};
use commonty_app_device::device::{now, Device};
use commonty_ci_workflow::images::{Capacity, Load, Size};
use commonty_control_worker::wire::Envelope;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

/// The device, as its CI jobs see it
struct Ci<'a>(&'a Device);

impl std::ops::Deref for Ci<'_> {
    type Target = Device;
    fn deref(&self) -> &Device {
        self.0
    }
}

/// What ci.rs adds to the device
pub trait CiExt {
    fn ask_runner_owners(&self);
    fn run_private_job(&self, repo: &str, branch: &str, workflow: &str, job_name: &str, box_key: &str) -> Result<String, String>;
    fn stop_private_job(&self, job: &str) -> Result<(), String>;
    fn collect_private_jobs(&self) -> Result<serde_json::Value, String>;
    fn follow_run(&self, repo: &str, commit: &str, workflow: &str) -> Result<serde_json::Value, String>;
    fn ci_tick(&self, scan: bool) -> Result<(), String>;
}

impl CiExt for Device {
    fn ask_runner_owners(&self) {
        Ci(self).ask_runner_owners()
    }
    fn run_private_job(&self, repo: &str, branch: &str, workflow: &str, job_name: &str, box_key: &str) -> Result<String, String> {
        Ci(self).run_private_job(repo, branch, workflow, job_name, box_key)
    }
    fn stop_private_job(&self, job: &str) -> Result<(), String> {
        Ci(self).stop_private_job(job)
    }
    fn follow_run(&self, repo: &str, commit: &str, workflow: &str) -> Result<serde_json::Value, String> {
        Ci(self).follow_run(repo, commit, workflow)
    }
    fn collect_private_jobs(&self) -> Result<serde_json::Value, String> {
        Ci(self).collect_private_jobs()
    }
    fn ci_tick(&self, scan: bool) -> Result<(), String> {
        Ci(self).ci_tick(scan)
    }
}

/// A private job this device sent and waits on
#[derive(Clone, Serialize, Deserialize)]
struct Pending {
    kept: commonty_ci_client::private::Kept,
    repo: String,
    box_key: String,
    revision: String,
    workflow: String,
    job_name: String,
    sent: u64,
    /// the queued job it was, for its run and its check; None for one run by
    /// hand
    #[serde(default)]
    spec: Option<commonty_git::dispatch::JobSpec>,
    /// what it takes of its box, and whether it holds the Windows slot; none
    /// (sent by hand, or by an older app) is the whole box
    #[serde(default)]
    takes: Option<(Size, bool)>,
}
const PENDING: &str = "control-jobs";

// the controller has this job from another device
fn taken(e: &str) -> bool {
    e.contains("job-taken")
}

impl Ci<'_> {
    /// Pins the controller for statements of who owns a check's runner and
    /// lets git ask it with this device's key (commonty_git::checks)
    pub fn ask_runner_owners(&self) {
        let Ok(control) = Control::from_fleet() else { return };
        commonty_git::checks::pin_controller(&control.key, &control.fleet);
        let Ok((me, subject)) = self.device_signer() else { return };
        commonty_git::checks::set_asker(Box::new(move |runner: &str, author: &str| {
            let control = Control::from_fleet()?;
            let sign = |m: &[u8]| me.sign(m);
            let ask = serde_json::json!({ "runner": runner, "author": author }).to_string();
            serde_json::from_str(&control.call(&sign, &subject, "runner-owner", ask)?).map_err(|e| e.to_string())
        }));
    }

    fn pending(&self) -> Result<Vec<Pending>, String> {
        let (key, _) = self.device_signer()?;
        match self.ownership_open(key.as_ref(), PENDING)? {
            Some(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            None => Ok(vec![]),
        }
    }
    fn save_pending(&self, list: &[Pending]) -> Result<(), String> {
        let (key, _) = self.device_signer()?;
        let bytes = Zeroizing::new(serde_json::to_vec(list).map_err(|e| e.to_string())?);
        self.ownership_save(key.as_ref(), PENDING, &bytes)
    }

    /// A private repository's workflow job run on one of this account's own
    /// boxes (docs/design/ci.md, Carrying a private job): the repository at
    /// the branch's tip bundled, sealed to the box with a new key for the
    /// job's results, put in the owner's space on the boxes, and the box told
    /// through the controller. Returns the job's id
    pub fn run_private_job(&self, repo: &str, branch: &str, workflow: &str, job_name: &str, box_key: &str) -> Result<String, String> {
        use commonty_ci_client::{Architecture, Input, Os, Target};
        let control = Control::from_fleet()?;
        let a = self.added()?.into_iter().find(|a| a.box_key == box_key).ok_or("not a box this device added")?;
        let offer = self.job_offer(&control, &a)?;

        // the repository at the branch's tip, from this device's mirror
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
        let local = crate::local::local(self, &self.dir.join("git"), &me);
        // the copy is read below: not taken away meanwhile (mirrors.rs)
        let _use = commonty_git::mirrors::using();
        let (_, refs) = self.git_beside(|c| local.mirror(c, repo))?;
        let revision = refs.get(&format!("refs/heads/{branch}")).or_else(|| refs.get(branch)).cloned().ok_or("no such branch")?;
        let bare = local.bare(repo);
        let workflow_bytes = git_in(&bare, &["show", &format!("{revision}:{workflow}")])?;
        // the image the job's runs-on names, as the box has it ready
        let parsed = commonty_ci_workflow::workflow::parse(workflow, &workflow_bytes)?;
        let job = parsed.jobs.iter().find(|j| j.id == job_name).ok_or("no such job in the workflow")?;
        let all = commonty_ci_workflow::images::builtin();
        let image = commonty_ci_workflow::images::pick(&all, &job.runs_on).ok_or("no runner image answers the job's runs-on")?;
        let input = Input {
            version: 1,
            job: String::new(),
            source: String::new(),
            revision: revision.clone(),
            workflow: workflow.into(),
            workflow_digest: commonty_ci_client::digest(&workflow_bytes),
            job_name: job_name.into(),
            engine_revision: commonty_ci_client::ENGINE_REV.into(),
            target: Target { os: Os::Linux, architecture: Architecture::X86_64, image: image.name.clone(), entitlements: vec![] },
            requirements: Default::default(),
            timeout_seconds: OWN_SECONDS,
            private: true,
            deployment: false,
            fork: false,
            network: commonty_ci_client::Network::Outbound,
            effect: commonty_control_worker::protocol::EffectClass::Unknown,
            event: "workflow_dispatch".into(),
            branch: branch.into(),
            secrets: vec![],
            context: None,
            actions: None,
            resolved: None, cache: None,
        };
        let input = for_box(input, image, &job.runs_on, &offer, box_key)?;
        let (kept, sent) = self.send_to_box(&control, &a, &offer, input, &bare, String::new(), &[], false)?;
        let job = kept.job.clone();
        self.remember(Pending {
            kept, repo: repo.into(), box_key: box_key.into(), revision,
            workflow: workflow.into(), job_name: job_name.into(), sent, spec: None, takes: None,
        })?;
        Ok(job)
    }

    /// Stops a job sent by hand: its box ends it and nothing it made is
    /// collected. A queued job stops with its run
    pub fn stop_private_job(&self, job: &str) -> Result<(), String> {
        let control = Control::from_fleet()?;
        let _held = PENDING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = self.pending()?;
        let at = list.iter().position(|p| p.kept.job == job).ok_or("no such job waiting")?;
        if list[at].spec.is_some() {
            return Err("a queued job stops with its run".into());
        }
        // a box taken out since runs nothing for this account
        if let Some(a) = self.added()?.into_iter().find(|a| a.box_key == list[at].box_key) {
            let body = serde_json::to_string(&(&a.box_key, job)).map_err(|e| e.to_string())?;
            self.owner_call(&control, &a, "job-stop", body)?;
        }
        list.remove(at);
        self.save_pending(&list)
    }

    fn remember(&self, pending: Pending) -> Result<(), String> {
        let _held = PENDING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = self.pending()?;
        list.push(pending);
        self.save_pending(&list)
    }

    /// The box's CI key, the images it has ready and the most it gives a
    /// job, as it published them for its owner
    fn job_offer(&self, control: &Control, a: &Added) -> Result<Offer, String> {
        let status: serde_json::Value = serde_json::from_str(&self.owner_call(control, a, "job-status",
            serde_json::to_string(&a.box_key).map_err(|e| e.to_string())?)?).map_err(|e| e.to_string())?;
        let transport: serde_json::Value = serde_json::from_str(status["transport"].as_str().ok_or("the box has not published its CI key")?)
            .map_err(|e| e.to_string())?;
        Offer::read(&transport)
    }

    /// Seals the job and its source to the box, puts them in the owner's space
    /// there and tells the box; returns what opens its results, and when
    #[allow(clippy::too_many_arguments)]
    fn send_to_box(
        &self,
        control: &Control,
        a: &Added,
        offer: &Offer,
        input: commonty_ci_client::Input,
        bare: &std::path::Path,
        assignment: String,
        secrets: &[(String, Zeroizing<String>, String)],
        once: bool,
    ) -> Result<(commonty_ci_client::private::Kept, u64), String> {
        use commonty_ci_client::private;
        let box_key = a.box_key.as_str();
        let seed: [u8; 32] = commonty_accounts::users::hex32(&a.seed)?;
        let owner = SigningKey::from_bytes(&seed);
        let tmp = self.dir.join("ci-tmp");
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let bundle_path = tmp.join(format!("{}.bundle", std::process::id()));
        // a bundle names refs, and the commit may be no branch's tip now
        let named = "refs/heads/commonty-ci-send";
        git_in(bare, &["update-ref", named, &input.revision])?;
        // and what the run's earlier jobs uploaded, when the job is told of it
        let inherited = "refs/heads/commonty-ci-artifacts";
        let artifacts = input.resolved.as_ref().and_then(|r| r.artifacts.clone());
        let mut create = vec!["bundle".to_string(), "create".into(), bundle_path.to_string_lossy().into_owned(), named.into()];
        if let Some(commit) = &artifacts {
            git_in(bare, &["update-ref", inherited, commit])?;
            create.push(inherited.into());
        }
        let made = git_in(bare, &create.iter().map(String::as_str).collect::<Vec<_>>());
        if artifacts.is_some() {
            let _ = git_in(bare, &["update-ref", "-d", inherited]);
        }
        let _ = git_in(bare, &["update-ref", "-d", named]);
        let bundle = made.and_then(|_| std::fs::read(&bundle_path).map_err(|e| e.to_string()));
        let _ = std::fs::remove_file(&bundle_path);
        let pins = commonty_ci_client::start::Pins {
            fleet: control.fleet.clone(),
            controller: control.key.clone(),
            controller_epoch: control.epoch,
            target: box_key.into(),
        };
        let mut subject_seed = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(subject_seed.as_mut()).map_err(|e| e.to_string())?;
        let subject = SigningKey::from_bytes(&subject_seed);
        let at = now();
        let prepared = private::prepare(input, &bundle?, &subject, &owner, &offer.info, &pins, at, at, secrets)?;
        let (delivery, source, space) = self.with_client(|c| {
            let stores: Vec<_> = c.places().iter().filter_map(|p| c.store(p.id).cloned()).collect();
            let refs: Vec<&dyn commonty_storage::boxes::PieceStore> = stores.iter().map(|s| s.as_ref()).collect();
            Ok((
                commonty_ci_client::objects::put(&refs, &prepared.deliveries)?,
                commonty_ci_client::objects::put(&refs, &prepared.source)?,
                hex::encode(c.owner()),
            ))
        })?;
        let notice = commonty_control_worker::jobs::JobNotice {
            job: prepared.kept.job.clone(), box_key: box_key.into(), space, delivery, source, assignment, sent: 0, once,
        };
        self.owner_call(control, a, "job-send", serde_json::to_string(&notice).map_err(|e| e.to_string())?)?;
        Ok((prepared.kept.clone(), at))
    }

    /// What a queued job may read: the secrets its text names that its ref
    /// and workflow may have. None for a fork's pull request
    fn secret_names(&self, local: &commonty_git::app::Local, spec: &commonty_git::dispatch::JobSpec) -> Result<std::collections::BTreeSet<String>, String> {
        let source = git_in(&local.bare(&spec.repo), &["show", &format!("{}:{}", spec.commit, spec.workflow)])?;
        commonty_ci_workflow::secrets::referenced(&source, &spec.job_name)
    }

    /// What a job about to be sent gets. The caller has passed it through
    /// `gated`, which is what lets it have its environment's
    fn secrets_of(&self, local: &commonty_git::app::Local, spec: &commonty_git::dispatch::JobSpec) -> Result<Vec<(String, Zeroizing<String>, String)>, String> {
        if spec.fork || spec.secrets == "none" {
            return Ok(vec![]);
        }
        let names = self.secret_names(local, spec)?;
        let git_ref = spec.context.github["ref"].as_str().unwrap_or_default();
        let given = self.git_beside(|c| commonty_git::secrets::for_job(c, &spec.repo, &names, git_ref, &spec.workflow, spec.fork, spec.environment.as_deref()))?;
        Ok(given.into_iter().map(|g| (g.name, g.value, g.reference)).collect())
    }

    /// The waiting jobs that may be sent (environments.rs). A refused one
    /// fails, saying why
    fn gated(&self, queue: &commonty_git::dispatch::Queue, waiting: Vec<commonty_git::dispatch::JobSpec>) -> Result<Vec<commonty_git::dispatch::JobSpec>, String> {
        if waiting.iter().all(|s| s.environment.is_none()) {
            return Ok(waiting);
        }
        let (go, refused) = self.git_change(|c| commonty_git::environments::sift(c, queue, waiting.clone()))?;
        for (spec, why) in refused {
            self.unrun_run(&spec, "failure", &why)?;
            queue.take(&spec.job)?;
            self.report_run(&spec, false, BTreeMap::new())?;
        }
        Ok(go)
    }

    /// The queued jobs that run on this account's own hardware, each sent to
    /// a box that has its image and nothing of ours to run
    fn send_queued(&self, control: &Control, local: &commonty_git::app::Local) -> Result<(), String> {
        let queue = commonty_git::dispatch::Queue::at(&local.dir);
        let runs = queue.runs();
        let waiting = self.gated(&queue, queue.list().into_iter().filter(goes_home).filter(|s| !runs.waits(s)).collect())?;
        if waiting.is_empty() {
            return Ok(());
        }
        let (key, _) = self.device_signer()?;
        let sign = |m: &[u8]| key.sign(m);
        let mut loads: BTreeMap<String, Load> = BTreeMap::new();
        for p in self.pending()? {
            // the whole box for one of unknown size
            let (size, windows) = p.takes.unwrap_or((Size { cpu_millis: u64::MAX, memory_bytes: u64::MAX, scratch_bytes: 0 }, false));
            loads.entry(p.box_key).or_default().add(size, windows);
        }
        let mut free = Vec::new();
        for a in self.added()? {
            match self.job_offer(control, &a) {
                Ok(offer) => free.push((a, offer)),
                Err(e) => eprintln!("CI on a box: {e}"),
            }
        }
        let images = commonty_ci_workflow::images::builtin();
        for spec in waiting {
            // the image asked for on any free box, before one standing in
            let mut wanted = commonty_ci_workflow::images::candidates(&images, &spec.runs_on);
            // an image the steps chose, not the labels (the emulator's)
            if !wanted.iter().any(|i| Some(&i.name) == spec.image.as_ref()) {
                wanted = images.iter().filter(|i| Some(&i.name) == spec.image.as_ref()).collect();
            }
            let Some((image, a, offer)) = wanted.into_iter().find_map(|image| {
                // the emptiest box it fits: jobs spread before they share
                let (a, offer) = free
                    .iter()
                    .filter(|(a, o)| {
                        let load = loads.get(&a.box_key).copied().unwrap_or_default();
                        o.named.contains_key(&image.name) && load.takes(o.capacity, size_on(image, &spec.runs_on, o), image.box_licence)
                    })
                    .min_by_key(|(a, _)| loads.get(&a.box_key).map_or(0, |l| l.jobs))?;
                Some((image, a, offer))
            }) else { continue };
            let spec = commonty_git::dispatch::JobSpec { image: Some(image.name.clone()), ..spec };
            let sent = (|| -> Result<(), String> {
                let _use = commonty_git::mirrors::using();
                let fork = spec.pull.filter(|_| spec.fork);
                let bare = match fork {
                    Some(n) => {
                        if !commonty_git::pulls::fork_head_is(local, &spec.repo, n, &spec.commit) {
                            return Err("the fork's branch has moved on".into());
                        }
                        commonty_git::pulls::fork_copy(local, &spec.repo, n)
                    }
                    None => {
                        self.git_beside(|c| local.mirror(c, &spec.repo))?;
                        local.bare(&spec.repo)
                    }
                };
                let mut input = public_input(&spec).ok_or("no runner image")?;
                if spec.once.is_some() {
                    input.job = spec.job.clone();
                }
                input.private = true;
                input.cache = cache_of(&spec);
                input.network = commonty_ci_client::Network::Outbound;
                input.effect = commonty_control_worker::protocol::EffectClass::Unknown;
                input.target.os = os_of(image.os);
                input.timeout_seconds = spec.timeout_minutes.map_or(OWN_SECONDS, |m| m.saturating_mul(60).min(24 * 3600));
                let mut input = for_box(input, image, &spec.runs_on, offer, &a.box_key)?;
                if let Some(r) = input.resolved.as_mut().filter(|r| r.artifacts.is_some()) {
                    r.artifacts = queue.runs().artifacts_commit(&spec, &bare)?;
                }
                // the run's check, for the box to sign
                let check = commonty_git::dispatch::assignment(&spec, &local.username, &a.box_key, now()).sign_with(key.public(), &sign)?;
                let stub = serde_json::json!({ "assignment": check, "event": spec.event }).to_string();
                let secrets = self.secrets_of(local, &spec)?;
                let (kept, sent) = self.send_to_box(control, a, offer, input, &bare, stub, &secrets, spec.once.is_some())?;
                self.remember(Pending {
                    kept, repo: spec.repo.clone(), box_key: a.box_key.clone(), revision: spec.commit.clone(),
                    workflow: spec.workflow.clone(), job_name: spec.job_name.clone(), sent, spec: Some(spec.clone()),
                    takes: Some((size_on(image, &spec.runs_on, offer), image.box_licence)),
                })
            })();
            match sent {
                Ok(()) => {
                    loads.entry(a.box_key.clone()).or_default().add(size_on(image, &spec.runs_on, offer), image.box_licence);
                    queue.take(&spec.job)?;
                    commonty_git::app::tell_moved(&spec.repo);
                }
                // another device sent it: the run is that device's
                Err(e) if spec.once.is_some() && taken(&e) => queue.runs().leave(&spec, &queue)?,
                Err(e) => eprintln!("job {} of {}: not sent: {e}", spec.job_name, spec.repo),
            }
        }
        Ok(())
    }

    /// The log so far of a job this device sent and still waits on, read from
    /// the box running it and opened with the job's own key. `text` is null
    /// while there is none: it waits for a box, printed nothing yet, or its
    /// box is of a release that does not say; `here` is false for a job
    /// another device sent, whose key only that device has
    pub fn follow_run(&self, repo: &str, commit: &str, workflow: &str) -> Result<serde_json::Value, String> {
        let its = |s: &commonty_git::dispatch::JobSpec| s.repo == repo && s.commit == commit && s.workflow == workflow;
        let private = self.pending()?.into_iter().find(|p| p.spec.as_ref().is_some_and(its)).map(|p| (p.kept, None));
        let job = match private {
            Some(j) => Some(j),
            None => self.public_pending()?.into_iter().find(|p| its(&p.spec)).and_then(|p| {
                let (assignment, _, name) = p.placed?;
                Some((p.made.kept(&assignment), Some(name)))
            }),
        };
        let Some((kept, name)) = job else { return Ok(serde_json::json!({ "here": false, "text": null, "cut": false })) };
        // a public job's box is known by name; one's own may be any of one's
        // boxes. The client is let go before they are asked
        let stores: Vec<_> = self.with_client(|c| {
            Ok(c.cat.boxes.iter().filter(|b| name.as_ref().is_none_or(|n| *n == b.name)).filter_map(|b| c.store(b.place).cloned()).collect())
        })?;
        let at = commonty_ci_client::objects::live(&kept.job);
        let said: Vec<_> = stores.iter().map(|s| s.get(&at)).collect();
        let live = said.iter().flatten().find_map(|b| commonty_ci_client::private::open_live(&kept, b).ok());
        let gone = said.iter().any(|r| r.as_ref().is_err_and(commonty_storage::boxes::says_absent));
        // a box takes the log away once it has reported the job's end: the
        // results are fetched now, not with the sender's next look
        let ended = self.this_sitting().and_then(|s| s.memory(|f: &mut Followed| f.ended(&kept.job, live.is_some(), gone)));
        if ended == Some(true) {
            commonty_git::changes::tell_queued();
        }
        Ok(match live {
            Some(l) => serde_json::json!({ "here": true, "text": l.text, "cut": l.cut }),
            None => serde_json::json!({ "here": true, "text": null, "cut": false }),
        })
    }

    /// The private jobs this device waits on: each one the box reported done
    /// is opened and stored as a CI run of its repository (its log and
    /// artifacts, encrypted like the repository); returns what is still out
    pub fn collect_private_jobs(&self) -> Result<serde_json::Value, String> {
        let control = Control::from_fleet()?;
        let mut still = Vec::new();
        let mut done = Vec::new();
        let _held = PENDING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for p in self.pending()? {
            let Some(a) = self.added()?.into_iter().find(|a| a.box_key == p.box_key) else {
                self.moved_on(&p, false, Default::default())?;
                continue;
            };
            let status: serde_json::Value = serde_json::from_str(&self.owner_call(&control, &a, "job-status",
                serde_json::to_string(&p.box_key).map_err(|e| e.to_string())?)?).map_err(|e| e.to_string())?;
            let report = status["reports"].as_array().into_iter().flatten().find(|r| r["job"] == p.kept.job.as_str()).cloned();
            let Some(report) = report else {
                // a box that never took it, or went away, is not waited on
                // for ever
                if now().saturating_sub(p.sent) < GIVE_UP_SECONDS {
                    still.push(p);
                } else {
                    done.push(serde_json::json!({ "job": p.kept.job, "conclusion": "failure" }));
                    self.moved_on(&p, false, Default::default())?;
                }
                continue;
            };
            let report: commonty_control_worker::jobs::JobReport = serde_json::from_value(report).map_err(|e| e.to_string())?;
            match report.state.as_str() {
                "candidate" => {
                    let run = self.store_private_run(&p, &report)?;
                    done.push(run);
                }
                "failing" => {
                    if let Some(spec) = &p.spec {
                        self.failing_run(spec)?;
                    }
                    still.push(p);
                }
                "failed" => {
                    done.push(serde_json::json!({ "job": p.kept.job, "conclusion": "failure" }));
                    self.moved_on(&p, false, Default::default())?;
                }
                _ => still.push(p),
            }
        }
        // jobs a failure stops: their boxes are freed at once
        let mut kept = Vec::new();
        for p in still {
            let stop = p.spec.as_ref().and_then(|s| Some((s, self.run_queue().ok()?.runs().to_stop(s)?)));
            let Some((spec, because)) = stop else {
                kept.push(p);
                continue;
            };
            let Some(a) = self.added()?.into_iter().find(|a| a.box_key == p.box_key) else {
                self.halt(spec, because.as_deref())?;
                continue;
            };
            let body = serde_json::to_string(&(&p.box_key, &p.kept.job)).map_err(|e| e.to_string())?;
            match self.owner_call(&control, &a, "job-stop", body) {
                Ok(_) => {
                    done.push(serde_json::json!({ "job": p.kept.job, "conclusion": "stopped" }));
                    self.halt(spec, because.as_deref())?;
                }
                Err(e) => {
                    eprintln!("CI: a job not stopped: {e}");
                    kept.push(p);
                }
            }
        }
        self.save_pending(&kept)?;
        Ok(serde_json::json!({ "done": done, "waiting": kept.len() }))
    }

    fn store_private_run(&self, p: &Pending, report: &commonty_control_worker::jobs::JobReport) -> Result<serde_json::Value, String> {
        let get = |name: &str| -> Result<Vec<u8>, String> {
            let o = report.outputs.iter().find(|o| o.name == name).ok_or("an output is missing")?;
            self.with_client(|c| {
                let mut last = "no box gives it back".to_string();
                for p in c.places() {
                    if let Some(s) = c.store(p.id) {
                        match commonty_ci_client::objects::get(s.as_ref(), &o.object) {
                            Ok(bytes) => return Ok(bytes),
                            Err(e) => last = e,
                        }
                    }
                }
                Err(last)
            })
        };
        let (output, log, artifacts) =
            commonty_ci_client::private::open_results(&p.kept, &get("result")?, &get("log")?, &get("artifacts")?)?;
        let name = p.spec.as_ref().and_then(|s| s.name.as_deref()).unwrap_or(&p.job_name);
        // the log is masked again here, before it is stored; an output that
        // holds a secret is not passed on (GitHub drops it too)
        let held: Vec<String> = match &p.spec {
            Some(spec) => {
                let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
                let local = crate::local::local(self, &self.dir.join("git"), &me);
                if spec.fork || spec.secrets == "none" {
                    vec![]
                } else {
                    let names = self.secret_names(&local, spec)?;
                    let values = self.with_client_mut(|c| commonty_git::secrets::values(c, &spec.repo, &names, spec.environment.as_deref()))?;
                    values.into_iter().map(|v| v.to_string()).collect()
                }
            }
            None => vec![],
        };
        let mut masked = Vec::new();
        commonty_git::ci::mask(&log[..], &mut masked, &held)?;
        // a public repository's artifacts are public: ones that hold a
        // secret are not kept
        let leaked = held.iter().any(|s| s.len() >= 4 && artifacts.windows(s.len()).any(|w| w == s.as_bytes()));
        let kept_artifacts: &[u8] = if leaked {
            masked.extend_from_slice(b"\ncommonty: the job's artifacts and summaries held a secret and were not kept\n");
            &[]
        } else {
            &artifacts
        };
        let passed = output.verdict == commonty_ci_client::Verdict::Verified;
        let mut refused = None;
        if let Some(spec) = p.spec.as_ref().filter(|_| passed) {
            let (said, why) = self.deploy_site(spec, kept_artifacts, true);
            masked.extend_from_slice(said.as_bytes());
            refused = why;
        }
        let run = self.store_run(&p.repo, &p.kept.job, &p.revision, &p.workflow, name, p.sent, &output, &masked, kept_artifacts, refused)?;
        if report.outputs.iter().any(|o| o.name == "check") {
            self.keep_check(&p.repo, &p.box_key, &get("check")?)?;
        }
        let mut outputs = commonty_git::runs::report_of(&artifacts).outputs;
        outputs.retain(|_, v| !held.iter().any(|s| !s.is_empty() && v.contains(s.as_str())));
        if let Some(spec) = &p.spec {
            self.keep_artifacts(spec, &artifacts)?;
        }
        self.moved_on(p, passed, outputs)?;
        Ok(run)
    }

    /// The box's check of a run kept beside the repository's records, when it
    /// is this box's
    fn keep_check(&self, repo: &str, box_key: &str, bytes: &[u8]) -> Result<(), String> {
        let check: commonty_ci_workflow::checks::Check = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if check.assignment.runner != box_key {
            return Ok(());
        }
        self.git_ahead(repo, false);
        self.git_change(|c| {
            let fresh = commonty_git::repo::Fresh::sync(c, 0);
            commonty_git::checks::store(c, repo, &check, &fresh)
        })
    }

    /// A queued job is done: its run queues what may start now
    fn moved_on(&self, p: &Pending, passed: bool, outputs: BTreeMap<String, String>) -> Result<(), String> {
        let Some(spec) = &p.spec else { return Ok(()) };
        self.report_run(spec, passed, outputs)
    }

    fn keep_artifacts(&self, spec: &commonty_git::dispatch::JobSpec, artifacts: &[u8]) -> Result<(), String> {
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
        let queue = commonty_git::dispatch::Queue::at(&crate::local::local(self, &self.dir.join("git"), &me).dir);
        queue.runs().keep_artifacts(spec, artifacts)
    }

    fn run_queue(&self) -> Result<commonty_git::dispatch::Queue, String> {
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("not signed in")?;
        Ok(commonty_git::dispatch::Queue::at(&crate::local::local(self, &self.dir.join("git"), &me).dir))
    }

    /// A step of a running job failed: its run has failed now
    fn failing_run(&self, spec: &commonty_git::dispatch::JobSpec) -> Result<(), String> {
        let queue = self.run_queue()?;
        let moved = queue.runs().failing(spec, &queue, now())?;
        self.act_on(&queue, moved)
    }

    /// A job ended by us, not by its own doing
    fn halt(&self, spec: &commonty_git::dispatch::JobSpec, because: Option<&str>) -> Result<(), String> {
        use commonty_ci_workflow::graph::Conclusion;
        let queue = self.run_queue()?;
        if let Some(job) = because {
            self.stopped_run(spec, job)?;
        }
        let moved = queue.runs().report(spec, Conclusion::Cancelled, BTreeMap::new(), &queue, now())?;
        self.act_on(&queue, moved)
    }

    /// What a run's move asks of the queue: queued legs to drop (one on a box
    /// is stopped by the next collection) and jobs that never start
    fn act_on(&self, queue: &commonty_git::dispatch::Queue, moved: commonty_git::runs::Moved) -> Result<(), String> {
        if let Some(job) = &moved.because {
            for spec in &moved.stopped {
                self.stopped_run(spec, job)?;
            }
        }
        for job in moved.cancel {
            if let Some(waiting) = queue.list().into_iter().find(|s| s.job == job) {
                queue.take(&job)?;
                self.halt(&waiting, queue.runs().to_stop(&waiting).flatten().or_else(|| moved.because.clone()).as_deref())?;
            }
        }
        Ok(())
    }

    /// The record of a job stopped for another's failure: neither cancelled
    /// nor failed, so nobody looks for a second fault
    fn stopped_run(&self, spec: &commonty_git::dispatch::JobSpec, because: &str) -> Result<(), String> {
        self.unrun_run(spec, "stopped", &format!("stopped, because {because} failed"))
    }

    /// The record of a job that was never sent, its log saying why
    fn unrun_run(&self, spec: &commonty_git::dispatch::JobSpec, conclusion: &str, why: &str) -> Result<(), String> {
        let tmp = self.dir.join("ci-tmp");
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let log = tmp.join(format!("{}.stopped", &spec.job[..16]));
        std::fs::write(&log, format!("{why}\n")).map_err(|e| e.to_string())?;
        let run = commonty_git::ci::Run {
            run: spec.job[..32].to_string(),
            commit: spec.commit.clone(),
            workflow: spec.workflow.clone(),
            job: spec.name.clone().unwrap_or_else(|| spec.job_name.clone()),
            conclusion: conclusion.into(),
            started: now(),
            finished: now(),
        };
        let files = [commonty_git::ci::File { name: "log".into(), kind: commonty_git::record::OutputKind::Log, path: log.clone() }];
        self.git_ahead(&spec.repo, false);
        let stored = self.git_change(|c| {
            let fresh = commonty_git::repo::Fresh::sync(c, 0);
            commonty_git::ci::store(c, &spec.repo, run.clone(), &files, &[], &fresh)
        });
        let _ = std::fs::remove_file(log);
        stored.map(|_| ())
    }

    fn report_run(&self, spec: &commonty_git::dispatch::JobSpec, passed: bool, outputs: BTreeMap<String, String>) -> Result<(), String> {
        use commonty_ci_workflow::graph::Conclusion;
        let queue = self.run_queue()?;
        let conclusion = if passed { Conclusion::Success } else { Conclusion::Failure };
        let moved = queue.runs().report(spec, conclusion, outputs, &queue, now())?;
        self.act_on(&queue, moved)
    }

    /// The files a passed job left for the repository's site, kept as a
    /// deployment (docs/design/sites.md). What came of it, for the end of the
    /// run's log, and why it was not deployed: that fails no run. `at_home`: it
    /// ran on a box of the owner's own
    fn deploy_site(&self, spec: &commonty_git::dispatch::JobSpec, artifacts: &[u8], at_home: bool) -> (String, Option<String>) {
        let Some(mut built) = built_for_site(spec) else { return Default::default() };
        built.at_home = at_home;
        built.after = match self.run_queue().and_then(|q| q.runs().from_away(spec)) {
            Ok(away) => away,
            Err(e) => return (format!("\ncommonty: the site was not deployed: {e}\n"), Some(e)),
        };
        self.git_ahead(&spec.repo, false);
        let kept = self.git_change(|c| {
            if commonty_git::sites::now(c, &spec.repo)?.is_none() {
                return Ok(None);
            }
            let fresh = commonty_git::repo::Fresh::sync(c, 0);
            commonty_git::sites::deploy(c, &spec.repo, &built, &mut &artifacts[..], commonty_sites::way::TUNNEL, &fresh)
        });
        match kept {
            Ok(None) => Default::default(),
            Ok(Some(d)) => {
                let shown = match crate::sites::show(self, &spec.repo) {
                    Ok(said) => said,
                    Err(e) => format!("not on the boxes yet, and tried again: {e}"),
                };
                (format!("\ncommonty: kept as the site's deployment {}, {} files\ncommonty: {shown}\n", &d.id[..12], d.files), None)
            }
            Err(e) => (format!("\ncommonty: the site was not deployed: {e}\n"), Some(e)),
        }
    }

    /// A job's opened results stored as the repository's CI run (Logs)
    #[allow(clippy::too_many_arguments)]
    fn store_run(&self, repo: &str, job: &str, revision: &str, workflow: &str, job_name: &str, started: u64,
        output: &commonty_ci_client::Output, log: &[u8], artifacts: &[u8], refused: Option<String>) -> Result<serde_json::Value, String> {
        let tmp = self.dir.join("ci-tmp");
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let log_path = tmp.join(format!("{}.log", &job[..16]));
        let art_path = tmp.join(format!("{}.tar", &job[..16]));
        std::fs::write(&log_path, log).map_err(|e| e.to_string())?;
        std::fs::write(&art_path, artifacts).map_err(|e| e.to_string())?;
        let conclusion = if output.verdict == commonty_ci_client::Verdict::Verified { "success" } else { "failure" };
        let run = commonty_git::ci::Run {
            run: job[..32].to_string(),
            commit: revision.to_string(),
            workflow: workflow.to_string(),
            job: job_name.to_string(),
            conclusion: conclusion.into(),
            started,
            finished: now(),
        };
        let mut files = vec![
            commonty_git::ci::File { name: "log".into(), kind: commonty_git::record::OutputKind::Log, path: log_path.clone() },
            commonty_git::ci::File { name: "artifacts.tar".into(), kind: commonty_git::record::OutputKind::Artifact, path: art_path.clone() },
        ];
        let summary_path = tmp.join(format!("{}.md", &job[..16]));
        if let Some(page) = commonty_git::runs::summary(log, artifacts) {
            std::fs::write(&summary_path, page).map_err(|e| e.to_string())?;
            files.push(commonty_git::ci::File { name: "summary.md".into(), kind: commonty_git::record::OutputKind::Artifact, path: summary_path.clone() });
        }
        // for the Site tab (siteapp.rs)
        let refused_path = tmp.join(format!("{}.txt", &job[..16]));
        if let Some(why) = refused {
            std::fs::write(&refused_path, why).map_err(|e| e.to_string())?;
            files.push(commonty_git::ci::File { name: commonty_git::siteapp::REFUSED.into(), kind: commonty_git::record::OutputKind::Artifact, path: refused_path.clone() });
        }
        self.git_ahead(repo, false);
        let r = self.git_change(|c| {
            let fresh = commonty_git::repo::Fresh::sync(c, 0);
            commonty_git::ci::store(c, repo, run.clone(), &files, &[], &fresh)
        });
        let _ = std::fs::remove_file(&log_path);
        let _ = std::fs::remove_file(&art_path);
        let _ = std::fs::remove_file(&summary_path);
        let _ = std::fs::remove_file(&refused_path);
        let rec = r?;
        Ok(serde_json::json!({ "job": job, "run": rec.run, "conclusion": conclusion, "image": output.image }))
    }
}

/// The deployment a passed job may make: a push to a branch, or a pull request
/// of the repository's own. A stranger's pages are not shown at a member's
/// address
fn built_for_site(spec: &commonty_git::dispatch::JobSpec) -> Option<commonty_git::sites::Built<'_>> {
    let git_ref = spec.context.github["ref"].as_str().unwrap_or("");
    let pull = match (spec.event.as_str(), spec.pull) {
        ("push" | "schedule", None) if !git_ref.starts_with("refs/tags/") => None,
        ("pull_request", Some(n)) => Some(n.try_into().ok()?),
        _ => return None,
    };
    let built = commonty_git::sites::Built { commit: &spec.commit, branch: &spec.branch, pull, turn: spec.run_id, now: now(), at_home: false, after: Default::default(), again: spec.event == "schedule" };
    (!spec.fork).then_some(built)
}

/// A public job this device submitted (docs/design/ci.md, Carrying a public
/// job) and waits on
#[derive(Clone, Serialize, Deserialize)]
struct PublicPending {
    spec: commonty_git::dispatch::JobSpec,
    made: commonty_ci_client::public::Made,
    submitted: u64,
    /// when the deliveries were last sent, 0 not yet
    sent: u64,
    /// where they were sent: the assignment, the box's key and name
    placed: Option<(commonty_control_worker::protocol::JobAssignment, String, String)>,
}
const PUBLIC: &str = "control-public-jobs";
/// A public job's run, at most (its minutes are reserved from the account's)
const PUBLIC_SECONDS: u64 = 1800;
/// The deliveries are sent again when the box has not taken them by then
/// (the permits stand 90 seconds)
const RESEND_SECONDS: u64 = 150;
/// A public job is given up a day after it was submitted
const GIVE_UP_SECONDS: u64 = 86_400;

/// What a public job asks when its workflow says nothing: GitHub's smaller
/// standard runner, for half an hour (the minutes are reserved from the
/// account's month on other people's boxes)
const PUBLIC_SIZE: Size = Size { cpu_millis: 2000, memory_bytes: 7 << 30, scratch_bytes: 16 << 30 };
/// The most a public job runs, whatever its workflow says
const PUBLIC_MOST_SECONDS: u64 = 6 * 3600;
/// What a job asks of the owner's own box when its workflow says nothing:
/// GitHub's standard runner and time limit, held to the box's limits
const OWN_SIZE: Size = Size { cpu_millis: 4000, memory_bytes: 16 << 30, scratch_bytes: 32 << 30 };
const OWN_SECONDS: u64 = 6 * 3600;
/// for a box whose release publishes no limits
const UNSTATED: Size = Size { cpu_millis: 1000, memory_bytes: 1536 << 20, scratch_bytes: 64 << 30 };

fn requirements(size: Size, named: Vec<commonty_control_worker::protocol::ResourceUse>) -> commonty_control_worker::protocol::ResourceRequest {
    commonty_control_worker::protocol::ResourceRequest {
        cpu_millis: size.cpu_millis,
        memory_bytes: size.memory_bytes,
        scratch_bytes: size.scratch_bytes,
        named,
    }
}

/// What a box offers its owner's jobs
struct Offer {
    info: commonty_ci_client::transport::TransportInfo,
    /// image name -> the hash of the current one
    named: BTreeMap<String, String>,
    most: Option<Size>,
    capacity: Option<Capacity>,
}

impl Offer {
    fn read(transport: &serde_json::Value) -> Result<Offer, String> {
        Ok(Offer {
            info: serde_json::from_value(transport["info"].clone()).map_err(|e| e.to_string())?,
            named: serde_json::from_value(transport["named"].clone()).unwrap_or_default(),
            most: serde_json::from_value(transport["limits"].clone()).ok(),
            capacity: serde_json::from_value(transport["capacity"].clone()).ok(),
        })
    }
}

fn os_of(os: commonty_ci_workflow::images::Os) -> commonty_ci_client::Os {
    use commonty_ci_workflow::images::Os;
    match os {
        Os::Linux => commonty_ci_client::Os::Linux,
        Os::Windows => commonty_ci_client::Os::Windows,
        Os::MacOs => commonty_ci_client::Os::MacOs,
        // the emulator runs in a Linux guest
        Os::Android => commonty_ci_client::Os::Linux,
    }
}

fn size_on(image: &commonty_ci_workflow::images::Image, runs_on: &[String], offer: &Offer) -> Size {
    let standard = if offer.most.is_some() { OWN_SIZE } else { UNSTATED };
    commonty_ci_workflow::images::size(image, runs_on, standard, offer.most)
}

/// The job sized for the owner's box: what its labels ask within the box's
/// limits, and for Windows the box's licence and its one Windows slot
fn for_box(
    mut input: commonty_ci_client::Input,
    image: &commonty_ci_workflow::images::Image,
    runs_on: &[String],
    offer: &Offer,
    box_key: &str,
) -> Result<commonty_ci_client::Input, String> {
    if !offer.named.contains_key(&image.name) {
        return Err(format!("the box has no {} image ready yet", image.name));
    }
    let size = size_on(image, runs_on, offer);
    let mut named = vec![];
    input.target.os = os_of(image.os);
    if image.box_licence {
        let grant = commonty_ci_client::digest(format!("commonty-ci/windows-licence/v1\0{box_key}").as_bytes());
        input.target.entitlements = vec![grant.clone()];
        named.push(commonty_control_worker::protocol::ResourceUse {
            id: commonty_control_worker::protocol::windows_slot(box_key),
            units: 1,
            grant: Some(grant),
        });
    }
    input.requirements = requirements(size, named);
    Ok(input)
}

/// The repository's cache on the owner's box for a queued job: none for a
/// fork's, a tag's or a release's (what ships is built from its commit
/// alone), and written only by the default branch's own runs
fn cache_of(spec: &commonty_git::dispatch::JobSpec) -> Option<commonty_ci_client::Cache> {
    let git_ref = spec.context.github["ref"].as_str().unwrap_or_default();
    if spec.fork || spec.event == "release" || git_ref.starts_with("refs/tags/") {
        return None;
    }
    let default = spec.context.github["event"]["repository"]["default_branch"].as_str();
    let own = matches!(spec.event.as_str(), "push" | "schedule" | "workflow_dispatch");
    let write = own && default.is_some_and(|b| git_ref.strip_prefix("refs/heads/") == Some(b));
    Some(commonty_ci_client::Cache { repo: spec.repo.clone(), write })
}

fn git_in(dir: &std::path::Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let o = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).into_owned());
    }
    Ok(o.stdout)
}

fn public_input(spec: &commonty_git::dispatch::JobSpec) -> Option<commonty_ci_client::Input> {
    use commonty_ci_client::{Architecture, Input, Os, Target};
    let images = commonty_ci_workflow::images::builtin();
    let image = images.iter().find(|i| Some(&i.name) == spec.image.as_ref())?;
    let size = commonty_ci_workflow::images::size(image, &spec.runs_on, PUBLIC_SIZE, None);
    Some(Input {
        version: 1,
        job: String::new(),
        source: String::new(),
        revision: spec.commit.clone(),
        workflow: spec.workflow.clone(),
        workflow_digest: spec.workflow_digest.clone(),
        job_name: spec.job_name.clone(),
        engine_revision: commonty_ci_client::ENGINE_REV.into(),
        target: Target { os: Os::Linux, architecture: Architecture::X86_64, image: image.name.clone(), entitlements: vec![] },
        requirements: requirements(size, vec![]),
        timeout_seconds: spec.timeout_minutes.map_or(PUBLIC_SECONDS, |m| m.saturating_mul(60).min(PUBLIC_MOST_SECONDS)),
        private: false,
        deployment: false,
        // a fork's pull request: never a secret (the input refuses one)
        fork: spec.fork,
        // public jobs reach the network outward (the job VM's rule); what they
        // did outside is not known, so the controller charges the whole hold
        network: commonty_ci_client::Network::Outbound,
        effect: commonty_control_worker::protocol::EffectClass::Unknown,
        event: spec.event.clone(),
        branch: spec.branch.clone(),
        secrets: vec![],
        context: Some(spec.context.clone()),
        actions: spec.actions.clone(),
        resolved: spec.resolved.clone(),
        cache: None,
    })
}

/// Whether the dispatcher's spec goes to any box: a public repository's Linux
/// job with no secret, OIDC token or environment
fn goes_public(spec: &commonty_git::dispatch::JobSpec) -> bool {
    use commonty_ci_workflow::images::{builtin, Os};
    spec.public && spec.runs == "any-box" && spec.secrets == "none" && !spec.oidc && spec.environment.is_none()
        // only the owner's own box runs a job's virtual machines
        && !spec.kvm
        // nor makes the files the member's device signs as their site
        && spec.workflow != commonty_git::siteapp::FILE
        // a box building from the public repository has no earlier job's files
        && spec.resolved.as_ref().is_none_or(|r| r.artifacts.is_none())
        && builtin().iter().any(|i| Some(&i.name) == spec.image.as_ref() && i.os == Os::Linux)
}

/// Whether it goes to the owner's own hardware now: approved, with a runner
/// image, and needing nothing the sender cannot give yet (an OIDC token). A
/// secret goes only this way. One that names an environment then passes
/// `gated`
fn goes_home(spec: &commonty_git::dispatch::JobSpec) -> bool {
    spec.runs != "wait" && !goes_public(spec) && !spec.oidc && spec.image.is_some()
}

impl Ci<'_> {
    fn public_pending(&self) -> Result<Vec<PublicPending>, String> {
        let (key, _) = self.device_signer()?;
        match self.ownership_open(key.as_ref(), PUBLIC)? {
            Some(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            None => Ok(vec![]),
        }
    }
    fn save_public_pending(&self, list: &[PublicPending]) -> Result<(), String> {
        let (key, _) = self.device_signer()?;
        let bytes = Zeroizing::new(serde_json::to_vec(list).map_err(|e| e.to_string())?);
        self.ownership_save(key.as_ref(), PUBLIC, &bytes)
    }

    /// The public CI sender, every tick while unlocked (docs/design/ci.md,
    /// Carrying a public job): the account's minutes left written for the
    /// dispatcher; each queued job that may go to any box submitted; once
    /// placed, its deliveries sealed to the placed box, put in this
    /// account's space on that box, and the box told; once the box reported,
    /// its results read back, the run stored, its check kept and the attempt
    /// approved.
    ///
    /// Public CI, behind the window: with `scan`, the repositories' pull
    /// requests read for jobs to queue (storage, so only as part of a sync);
    /// then queued and sent jobs moved on, which asks the controller only
    /// while there are any
    pub fn ci_tick(&self, scan: bool) -> Result<(), String> {
        let me = match self.bound().filter(|b| !b.joining) {
            Some(b) => b.username,
            None => return Ok(()),
        };
        let control = Control::from_fleet()?;
        let (key, subject) = self.device_signer()?;
        let sign = |m: &[u8]| key.sign(m);
        let account = hex::encode(self.account_key()?);
        let local = crate::local::local(self, &self.dir.join("git"), &me);
        let at = now();
        // a site's push whose build could not start: a folder of this device
        // says which, mostly none
        for repo in commonty_git::siteapp::unbuilts(&local).unwrap_or_else(|e| { eprintln!("{e}"); vec![] }) {
            if let Some(Err(e)) = self.git_behind(|c| commonty_git::siteapp::build_unbuilt(c, &local, &repo, at)) {
                eprintln!("the build of {repo}'s site: {e}");
            }
        }
        // the merge queues, on what a sync brought: the records and the
        // copies only, nothing asked of the controller (git.md, Merge queue)
        if scan {
            let repos: Vec<String> = self.git_beside(|c| Ok(commonty_git::repo::list(c).into_iter().filter(|m| m.rid.is_some()).map(|m| m.repo).collect()))?;
            for repo in repos {
                if let Some(Err(e)) = self.git_behind(|c| commonty_git::queue::run(c, &local, &repo)) {
                    eprintln!("merge queue of {repo}: {e}");
                }
                // one never opened here is not fetched whole to look for them
                if local.cold(&repo) {
                    continue;
                }
                if let Some(Err(e)) = self.git_behind(|c| commonty_git::schedules::tick(c, &local, &repo, at)) {
                    eprintln!("schedules of {repo}: {e}");
                }
            }
        }
        // the scan asks the controller and reads the names log, each a
        // Cloudflare request: at most every SCAN_EVERY, with a sync
        // (docs/internal/cloudflare-budget.md)
        let scan = scan && {
            use std::sync::atomic::Ordering;
            let due = at.saturating_sub(SCANNED.load(Ordering::SeqCst)) >= SCAN_EVERY;
            if due {
                SCANNED.store(at, Ordering::SeqCst);
            }
            due
        };
        if scan {
            let left: u64 = serde_json::from_str(&control.call(&sign, &subject, "allowance", serde_json::to_string(&account).map_err(|e| e.to_string())?)?)
                .map_err(|e| e.to_string())?;
            commonty_git::dispatch::save_allowance(&local.dir, left, at)?;
            // pull requests and their approvals, from the collaboration records
            let names = self.users().and_then(|u| u.state()).ok();
            let name_of = |k: &[u8; 32]| -> Option<String> {
                let st = names.as_ref()?;
                st.names.accounts.iter().find(|a| {
                    commonty_accounts_core::signin::find(&st.signin, &a.key).is_some_and(|i| st.signin.accounts[i].storage == *k)
                        && st.member_named(&String::from_utf8_lossy(a.name.bytes())) == Some(a.key)
                }).map(|a| String::from_utf8_lossy(a.name.bytes()).into_owned())
            };
            let repos: Vec<String> = self.git_beside(|c| Ok(commonty_git::repo::list(c).into_iter().filter(|m| m.rid.is_some()).map(|m| m.repo).collect()))?;
            for repo in &repos {
                if let Some(Err(e)) = self.git_behind(|c| commonty_git::siteapp::end_previews(c, &local, repo)) {
                    eprintln!("previews of {repo}: {e}");
                }
            }
            crate::sites::show_all(self, &repos);
            crate::sites::check_all(self, &local, &repos);
            if let Err(e) = crate::domains::keep_up(self) {
                eprintln!("sites' domains: {e}");
            }
            for repo in repos {
                if let Some(Err(e)) = self.git_behind(|c| commonty_git::pulls::queue(c, &local, &repo, &name_of, left > 0, at)) {
                    eprintln!("pull requests of {repo}: {e}");
                }
            }
        }
        let queue = commonty_git::dispatch::Queue::at(&local.dir);
        // nothing queued and nothing sent: nothing to ask anyone (a pending
        // list that cannot be opened counts as none here)
        let pending = self.public_pending();
        if !self.pending().map_or(true, |p| p.is_empty()) {
            self.collect_private_jobs()?;
        }
        if let Err(e) = self.send_queued(&control, &local) {
            eprintln!("CI on own boxes: {e}");
        }
        if pending.as_ref().map_or(true, |p| p.is_empty()) && !queue.list().into_iter().any(|s| goes_public(&s)) {
            return Ok(());
        }
        let mut list = pending?;
        let runs = queue.runs();
        for mut spec in queue.list().into_iter().filter(goes_public).filter(|s| !runs.waits(s)) {
            // another's box is asked for what boxes carry
            let images = commonty_ci_workflow::images::builtin();
            if let Some(image) = commonty_ci_workflow::images::candidates(&images, &spec.runs_on).last() {
                spec.image = Some(image.name.clone());
            }
            let Some(input) = public_input(&spec) else { continue };
            // gone private, or its commit no longer on a tip: not sent;
            // not known now: it stays queued for the next look
            let may = match self.may_send(&local, &spec.repo, &spec.commit, spec.pull.filter(|_| spec.fork)) {
                Ok(may) => may,
                Err(e) => {
                    eprintln!("public job {}: not sent now: {e}", spec.job_name);
                    continue;
                }
            };
            if !may {
                eprintln!("public job {}: the repository is not public now, or the commit is gone; not sent", spec.job_name);
                queue.take(&spec.job)?;
                self.report_run(&spec, false, BTreeMap::new())?;
                continue;
            }
            let made = commonty_ci_client::public::Made::new(input, key.as_ref())?;
            let submission = commonty_control_worker::protocol::JobSubmission {
                id: made.job.clone(),
                service: commonty_control_worker::protocol::CI_SERVICE,
                manifest: made.manifest_digest(),
                architecture: Some(made.input.architecture()),
                capabilities: made.input.capabilities(),
                requirements: made.input.requirements.clone(),
                effect: made.input.effect,
                account: account.clone(),
                minutes: made.input.timeout_seconds.div_ceil(60),
                needs: vec![],
            };
            match control.call(&sign, &subject, "submit", serde_json::to_string(&submission).map_err(|e| e.to_string())?) {
                Ok(_) => {
                    list.push(PublicPending { spec: spec.clone(), made, submitted: at, sent: 0, placed: None });
                    self.save_public_pending(&list)?;
                    queue.take(&spec.job)?;
                    commonty_git::app::tell_moved(&spec.repo);
                }
                Err(e) if spec.once.is_some() && taken(&e) => queue.runs().leave(&spec, &queue)?,
                Err(e) => eprintln!("public job {}: not submitted: {e}", spec.job_name),
            }
        }
        let mut still = Vec::new();
        for mut p in list {
            match self.public_step(&control, &sign, &subject, key.as_ref(), &me, &mut p, at) {
                Ok(true) => {}
                Ok(false) if at.saturating_sub(p.submitted) < GIVE_UP_SECONDS => still.push(p),
                Ok(false) => {
                    eprintln!("public job {}: given up", p.spec.job_name);
                    self.report_run(&p.spec, false, BTreeMap::new())?;
                }
                Err(e) => {
                    eprintln!("public job {}: {e}", p.spec.job_name);
                    if at.saturating_sub(p.submitted) < GIVE_UP_SECONDS {
                        still.push(p);
                    }
                }
            }
        }
        self.save_public_pending(&still)
    }

    /// One public job moved on; true once it is done with
    #[allow(clippy::too_many_arguments)]
    fn public_step(
        &self,
        control: &Control,
        sign: &dyn Fn(&[u8]) -> [u8; 64],
        subject: &str,
        key: &dyn commonty_storage::keys::DeviceKey,
        me: &str,
        p: &mut PublicPending,
        at: u64,
    ) -> Result<bool, String> {
        use commonty_control_worker::protocol::JobAssignment;
        // checked again before anything more goes out: gone private since,
        // the job is cancelled and dropped
        let local = crate::local::local(self, &self.dir.join("git"), me);
        if !self.may_send(&local, &p.spec.repo, &p.spec.commit, p.spec.pull.filter(|_| p.spec.fork))? {
            let _ = control.call(sign, subject, "cancel", serde_json::to_string(&p.made.job).map_err(|e| e.to_string())?);
            eprintln!("public job {}: the repository is not public now; cancelled", p.spec.job_name);
            self.report_run(&p.spec, false, BTreeMap::new())?;
            return Ok(true);
        }
        let placed: serde_json::Value =
            serde_json::from_str(&control.call(sign, subject, "job-placed", serde_json::to_string(&p.made.job).map_err(|e| e.to_string())?)?)
                .map_err(|e| e.to_string())?;
        if placed["assignment"].is_null() {
            return Ok(false);
        }
        let assignment: JobAssignment = serde_json::from_value(placed["assignment"].clone()).map_err(|e| e.to_string())?;
        let box_key = placed["box_key"].as_str().ok_or("no box")?.to_string();
        let name = placed["name"].as_str().unwrap_or_default().to_string();
        // placed again elsewhere, or as a new attempt: send it again
        let same = p.placed.as_ref().is_some_and(|(a, k, _)| a == &assignment && *k == box_key);
        let report = placed["report"].clone();
        if same && report["state"] == "candidate" {
            let report: commonty_control_worker::jobs::JobReport = serde_json::from_value(report).map_err(|e| e.to_string())?;
            self.collect_public(control, sign, subject, key, p, &assignment, &report)?;
            return Ok(true);
        }
        if same && report["state"] == "failed" {
            eprintln!("public job {}: the box could not run it", p.spec.job_name);
            self.report_run(&p.spec, false, BTreeMap::new())?;
            return Ok(true);
        }
        if same && report["state"] == "failing" {
            self.failing_run(&p.spec)?;
            return Ok(false);
        }
        // stopped for another job's failure: the box is told, the job over
        if let Some(because) = self.run_queue()?.runs().to_stop(&p.spec) {
            let _ = control.call(sign, subject, "cancel", serde_json::to_string(&p.made.job).map_err(|e| e.to_string())?);
            self.halt(&p.spec, because.as_deref())?;
            return Ok(true);
        }
        if same && (report["state"] == "running" || at.saturating_sub(p.sent) < RESEND_SECONDS) {
            return Ok(false);
        }
        let transport: serde_json::Value = serde_json::from_str(placed["transport"].as_str().ok_or("the box has not published its CI key")?)
            .map_err(|e| e.to_string())?;
        let info: commonty_ci_client::transport::TransportInfo =
            serde_json::from_value(transport["info"].clone()).map_err(|e| e.to_string())?;
        let input = p.made.input_digest()?;
        let permit = |op: &str| -> Result<Envelope, String> {
            let ask = serde_json::json!({ "assignment": assignment.id, "execute": op == "start", "input": input, "scope": "" });
            control.call_envelope(sign, subject, op, ask.to_string())
        };
        let (prepare, start) = (permit("prepare")?, permit("start")?);
        let pins = commonty_ci_client::start::Pins {
            fleet: control.fleet.clone(),
            controller: control.key.clone(),
            controller_epoch: control.epoch,
            target: box_key.clone(),
        };
        let deliveries = p.made.deliveries(&assignment, &prepare, &start, key, &info, &pins, now())?;
        // into this account's own space on the placed box, found by its name
        let (delivery, space) = self.with_client(|c| {
            let place = c.cat.boxes.iter().find(|b| b.name == name).map(|b| b.place).ok_or_else(|| format!("no box named {name} in storage"))?;
            let store = c.store(place).ok_or("that box is not reachable")?;
            Ok((commonty_ci_client::objects::put(&[store.as_ref()], &deliveries)?, hex::encode(c.owner())))
        })?;
        // the run's check assignment, for the box to sign its check with
        let check = commonty_git::dispatch::assignment(&p.spec, me, &box_key, at).sign_with(key.public(), sign)?;
        let notice = commonty_control_worker::jobs::PublicNotice {
            job: p.made.job.clone(),
            box_key: box_key.clone(),
            space,
            delivery,
            repo: p.spec.repo.clone(),
            commit: p.spec.commit.clone(),
            assignment: serde_json::json!({ "assignment": check, "event": p.spec.event }).to_string(),
            source: p.spec.source.as_ref().map(|(space, repo)| commonty_control_worker::jobs::Source { space: space.clone(), repo: repo.clone() }),
            sent: 0,
        };
        control.call(sign, subject, "job-public", serde_json::to_string(&notice).map_err(|e| e.to_string())?)?;
        p.sent = at;
        p.placed = Some((assignment, box_key, name));
        Ok(false)
    }

    /// The box's results: read from this account's space on the box, opened,
    /// stored as the repository's run, the box's check kept, and the attempt
    /// approved so the controller charges its minutes
    #[allow(clippy::too_many_arguments)]
    fn collect_public(
        &self,
        control: &Control,
        sign: &dyn Fn(&[u8]) -> [u8; 64],
        subject: &str,
        key: &dyn commonty_storage::keys::DeviceKey,
        p: &PublicPending,
        assignment: &commonty_control_worker::protocol::JobAssignment,
        report: &commonty_control_worker::jobs::JobReport,
    ) -> Result<(), String> {
        let name = p.placed.as_ref().map(|(_, _, n)| n.clone()).unwrap_or_default();
        let get = |what: &str| -> Result<Option<Vec<u8>>, String> {
            let Some(o) = report.outputs.iter().find(|o| o.name == what) else { return Ok(None) };
            self.with_client(|c| {
                let place = c.cat.boxes.iter().find(|b| b.name == name).map(|b| b.place).ok_or("the box is not in storage")?;
                let store = c.store(place).ok_or("that box is not reachable")?;
                commonty_ci_client::objects::get(store.as_ref(), &o.object).map(Some)
            })
        };
        let result = get("result")?.ok_or("no result")?;
        let (output, mut log, artifacts) = commonty_ci_client::private::open_results(
            &p.made.kept(assignment), &result, &get("log")?.ok_or("no log")?, &get("artifacts")?.ok_or("no artifacts")?,
        )?;
        let name = p.spec.name.as_deref().unwrap_or(&p.spec.job_name);
        let passed = output.verdict == commonty_ci_client::Verdict::Verified;
        let mut refused = None;
        if passed {
            let (said, why) = self.deploy_site(&p.spec, &artifacts, false);
            log.extend_from_slice(said.as_bytes());
            refused = why;
        }
        self.store_run(&p.spec.repo, &p.made.job, &p.spec.commit, &p.spec.workflow, name, p.submitted, &output, &log, &artifacts, refused)?;
        if let Some(bytes) = get("check")? {
            self.keep_check(&p.spec.repo, &assignment_runner(p), &bytes)?;
        }
        let mut attempt = commonty_control_worker::protocol::AttemptResult {
            job: output.job.clone(),
            assignment: output.assignment,
            attempt: output.attempt,
            generation: output.generation,
            result: commonty_ci_client::digest(&result),
            artifacts: output.artifacts.clone(),
            verification: vec![],
            effect_outcome: commonty_control_worker::protocol::EffectOutcome::Unknown,
        };
        commonty_ci_client::approve_candidate(&mut attempt, key)?;
        let approval = commonty_control_worker::engine::Approval { result: attempt };
        control.call(sign, subject, "approve", serde_json::to_string(&approval).map_err(|e| e.to_string())?)?;
        self.run_queue()?.runs().ran_away(&p.spec)?;
        self.keep_artifacts(&p.spec, &artifacts)?;
        self.report_run(&p.spec, passed, commonty_git::runs::report_of(&artifacts).outputs)
    }
}

fn assignment_runner(p: &PublicPending) -> String {
    p.placed.as_ref().map(|(_, k, _)| k.clone()).unwrap_or_default()
}

/// The jobs whose log so far was read on this device while they ran
#[derive(Default)]
struct Followed(std::collections::BTreeSet<String>);
impl commonty_app_device::sitting::OfSitting for Followed {
    const APP: &'static str = "git";
}

impl Followed {
    /// Whether the job ended, by what its boxes said of its log: it was there
    /// and is `gone`. Said once; a box that does not answer says nothing
    fn ended(&mut self, job: &str, there: bool, gone: bool) -> bool {
        if there {
            self.0.insert(job.into());
        }
        !there && gone && self.0.remove(job)
    }
}

static CI_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CI_LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// How often the public CI sender runs, at least this far apart
const CI_EVERY: u64 = 30;
/// how often the CI sender reads pull requests and the account's minutes,
/// at most (each sync otherwise)
const SCAN_EVERY: u64 = 30 * 60;
/// when it last did
static SCANNED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether the public CI sender is due: none running, the last a while ago;
/// true takes the turn
pub fn ci_due(now: u64) -> bool {
    use std::sync::atomic::Ordering;
    if now.saturating_sub(CI_LAST.load(Ordering::SeqCst)) < CI_EVERY {
        return false;
    }
    ci_turn(now)
}

/// Takes the sender's turn, however long ago the last was; false while one runs
fn ci_turn(now: u64) -> bool {
    use std::sync::atomic::Ordering;
    if CI_BUSY.swap(true, Ordering::SeqCst) {
        return false;
    }
    CI_LAST.store(now, Ordering::SeqCst);
    true
}

/// The jobs queued on this device, for the loop that sends them
pub struct Queued {
    seen: u64,
    /// some are queued, and the turn was not free yet
    waits: bool,
}

impl Queued {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Queued {
        Queued { seen: commonty_git::changes::wait_queued(None, std::time::Duration::ZERO), waits: false }
    }

    /// Waits for `most`, or till a job is queued and can be sent: then true,
    /// with the sender's turn taken, once for all that was queued by then
    pub fn wait(&mut self, most: std::time::Duration) -> bool {
        use commonty_git::changes::wait_queued;
        let ends = std::time::Instant::now() + most;
        loop {
            let left = ends.saturating_duration_since(std::time::Instant::now());
            if !self.waits {
                let count = wait_queued(Some(self.seen), left);
                self.waits = count != self.seen;
            }
            // a round under way may have looked before the job was there
            if self.waits && ci_turn(now()) {
                self.waits = false;
                self.seen = wait_queued(None, std::time::Duration::ZERO);
                return true;
            }
            if left.is_zero() {
                return false;
            }
            if self.waits {
                std::thread::sleep(left.min(std::time::Duration::from_millis(200)));
            }
        }
    }
}

/// A round of the sender for this sitting, its turn taken by `Queued::wait`
pub fn send_now(device: &Device) {
    let began = device.behind("git", |s| {
        if let Err(e) = s.device().ci_tick(false) {
            eprintln!("CI: {e}");
        }
        ci_done();
    });
    if !began {
        ci_done();
    }
}

pub fn ci_done() {
    CI_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod sender_tests {
    use super::*;

    fn spec(runs_on: &[&str]) -> commonty_git::dispatch::JobSpec {
        let runs_on: Vec<String> = runs_on.iter().map(|l| l.to_string()).collect();
        let images = commonty_ci_workflow::images::builtin();
        let image = commonty_ci_workflow::images::pick(&images, &runs_on).map(|i| i.name.clone());
        serde_json::from_value(serde_json::json!({
            "job": "a".repeat(64), "repo": "tool", "public": true, "commit": "b".repeat(40),
            "workflow": ".commonty/workflows/ci.yml", "workflow_digest": "c".repeat(64), "workflow_name": "CI",
            "job_name": "test", "needs": [], "runs_on": runs_on, "image": image, "environment": null, "oidc": false,
            "audiences": [], "event": "push", "branch": "main", "runs": "any-box", "secrets": "none",
            "context": commonty_ci_workflow::context::Context::default(), "run_id": 1, "queued": 1,
        }))
        .unwrap()
    }

    #[test]
    fn only_the_repositorys_own_pushes_schedule_and_pull_requests_deploy_a_site() {
        let of = |event: &str, git_ref: &str, pull: Option<u64>, fork: bool| {
            let mut s = spec(&["ubuntu-24.04"]);
            (s.event, s.pull, s.fork) = (event.into(), pull, fork);
            s.context.github = serde_json::json!({ "ref": git_ref });
            built_for_site(&s).map(|b| (b.pull, b.again))
        };
        assert_eq!(of("push", "refs/heads/main", None, false), Some((None, false)));
        assert_eq!(of("pull_request", "refs/pull/7/head", Some(7), false), Some((Some(7), false)));
        assert_eq!(of("pull_request", "refs/pull/7/head", Some(7), true), None, "a fork's");
        assert_eq!(of("push", "refs/tags/main", None, false), None, "a tag named as the branch");
        assert_eq!(of("release", "refs/tags/v1", None, false), None);
        assert_eq!(of("schedule", "refs/heads/main", None, false), Some((None, true)));
    }

    #[test]
    fn a_public_linux_job_goes_to_any_box_and_the_rest_home() {
        let linux = spec(&["ubuntu-24.04"]);
        assert!(goes_public(&linux) && !goes_home(&linux));
        // the default branch's push writes the cache; a pull request only
        // reads it, a fork and a tag neither
        let mut on = spec(&["ubuntu-24.04"]);
        on.event = "push".into();
        on.context.github = serde_json::json!({ "ref": "refs/heads/main", "event": { "repository": { "default_branch": "main" } } });
        assert_eq!(cache_of(&on).map(|c| c.write), Some(true));
        on.event = "pull_request".into();
        assert_eq!(cache_of(&on).map(|c| c.write), Some(false));
        on.event = "push".into();
        on.context.github["ref"] = "refs/heads/topic".into();
        assert_eq!(cache_of(&on).map(|c| c.write), Some(false));
        on.context.github["ref"] = "refs/tags/v1".into();
        assert_eq!(cache_of(&on), None);
        on.context.github["ref"] = "refs/heads/main".into();
        on.fork = true;
        assert_eq!(cache_of(&on), None);
        // a job that reads a secret never goes to another's box
        let mut secret = spec(&["ubuntu-24.04"]);
        secret.secrets = "broker".into();
        assert!(!goes_public(&secret) && goes_home(&secret));
        // nor does one that runs virtual machines
        let mut vm = spec(&["ubuntu-24.04"]);
        vm.kvm = true;
        assert!(!goes_public(&vm) && goes_home(&vm));
        // nor the build of the repository's site
        let mut site = spec(&["ubuntu-24.04"]);
        site.workflow = commonty_git::siteapp::FILE.into();
        assert!(!goes_public(&site) && goes_home(&site));
        let windows = spec(&["windows-latest"]);
        assert!(!goes_public(&windows) && goes_home(&windows));
        // one that names an environment is never a public box's: it goes home,
        // where the environment's rules are asked
        let mut deploy = spec(&["ubuntu-24.04"]);
        deploy.environment = Some("production".into());
        assert!(!goes_public(&deploy) && goes_home(&deploy));
        for hold in ["wait", "oidc", "macos"] {
            let mut s = spec(if hold == "macos" { &["no-such-label"] } else { &["ubuntu-24.04"] });
            s.runs = "owner-hardware".into();
            match hold {
                "wait" => s.runs = "wait".into(),
                "oidc" => s.oidc = true,
                _ => {}
            }
            assert!(!goes_public(&s) && !goes_home(&s), "{hold}");
        }
    }

    #[test]
    fn a_job_has_ended_once_the_log_it_had_is_gone() {
        let mut f = Followed::default();
        assert!(!f.ended("a", false, true), "nothing printed yet");
        assert!(!f.ended("a", true, true), "one box has it, another never did");
        assert!(!f.ended("a", false, false), "its box did not answer");
        assert!(!f.ended("b", false, true), "another job's");
        assert!(f.ended("a", false, true));
        assert!(!f.ended("a", false, true), "said once");
    }

    #[test]
    fn a_queued_job_is_sent_at_once_and_after_a_round_under_way() {
        use std::time::{Duration, Instant};
        let long = Duration::from_secs(60);
        let mut queued = Queued::new();
        assert!(ci_turn(now()), "a round is under way");
        commonty_git::changes::tell_queued();
        assert!(!queued.wait(Duration::from_millis(300)), "not beside another round");
        ci_done();
        let began = Instant::now();
        assert!(queued.wait(long), "sent once the round is over, though told before");
        ci_done();
        assert!(!ci_due(now()), "and the next look is a while away");
        // while it waits, however short ago the last was
        let waits = std::thread::spawn(move || (queued.wait(long), queued));
        std::thread::sleep(Duration::from_millis(100));
        commonty_git::changes::tell_queued();
        let (sent, mut queued) = waits.join().unwrap();
        assert!(sent && began.elapsed() < long);
        ci_done();
        assert!(!queued.wait(Duration::from_millis(50)), "once for each");
    }

    #[test]
    fn size_and_time_come_from_the_workflow_within_the_boxs_limits() {
        let mut s = spec(&["ubuntu-24.04", "cpu-8"]);
        let public = public_input(&s).unwrap();
        assert_eq!((public.requirements.cpu_millis, public.requirements.memory_bytes), (8000, 7 << 30));
        assert_eq!(public.timeout_seconds, PUBLIC_SECONDS);
        s.timeout_minutes = Some(45);
        assert_eq!(public_input(&s).unwrap().timeout_seconds, 45 * 60);
        s.timeout_minutes = Some(u64::MAX);
        assert_eq!(public_input(&s).unwrap().timeout_seconds, PUBLIC_MOST_SECONDS);

        let images = commonty_ci_workflow::images::builtin();
        let offer = |limits: Option<Size>, ready: &str| Offer {
            info: serde_json::from_value(serde_json::json!({
                "fleet": "", "box_key": "", "box_epoch": 1, "release": "", "encryption_key": "", "protocol": 1, "signature": "",
            }))
            .unwrap(),
            named: [(ready.to_string(), "d".repeat(64))].into(),
            most: limits,
            capacity: None,
        };
        let image = |n: &str| images.iter().find(|i| i.name == n).unwrap();
        let limits = Size { cpu_millis: 6000, memory_bytes: 12 << 30, scratch_bytes: 100 << 30 };
        let sized = for_box(public.clone(), image("ubuntu-full"), &s.runs_on, &offer(Some(limits), "ubuntu-full"), "k").unwrap();
        assert_eq!((sized.requirements.cpu_millis, sized.requirements.memory_bytes), (6000, 12 << 30));
        // a box that says no limits is asked for little
        let old = for_box(public.clone(), image("ubuntu-full"), &[], &offer(None, "ubuntu-full"), "k").unwrap();
        assert_eq!(old.requirements.cpu_millis, 1000);
        assert!(for_box(public.clone(), image("ubuntu-full"), &[], &offer(None, "nixos"), "k").is_err());
        let windows = for_box(public, image("windows-lean"), &[], &offer(Some(limits), "windows-lean"), "k").unwrap();
        assert_eq!(windows.target.os, commonty_ci_client::Os::Windows);
        assert_eq!(windows.requirements.named[0].grant.as_ref(), Some(&windows.target.entitlements[0]));
    }
}
