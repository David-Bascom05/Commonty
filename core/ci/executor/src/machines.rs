//! The box's machines for a run it holds the pack of (docs/design/ci.md, Runs
//! on the box): each job leg `Runner` lets start becomes one attempt of the
//! executor, in a VM of its own, as a job a device sends does. What the
//! device would have made for it (the signed input, the sealed source, the
//! keys) the box makes itself, once. The source goes when the job is over, the
//! keys stay with its result, which they open; the
//! permit to start it is made anew each time, right after the warrant was
//! asked, and stands for two minutes at most.
use crate::{
    adapter::{self, Action, Config},
    atomic_write, guest,
    handed::Handed,
    runner::{At, Begun, Jobs, Start},
    transport, Journal,
};
use commonty_ci_client::{
    blob, digest, machine,
    pack::{Flow, Pack, Source},
    private::{output_scope, PERMIT_SECONDS},
    sign_grant, sign_input,
    start::{Evidence, Permit, RUN},
    transport::Stage,
    Architecture, Grant, Input, Network, Signed, Target, Verdict, ENGINE_REV,
};
use commonty_ci_workflow::{
    graph::{Conclusion, Resolved},
    images::{self, Image},
    report,
};
use commonty_control_worker::{
    protocol::{start_scope, EffectClass, JobAssignment},
    wire::Envelope,
};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Seek},
    path::{Path, PathBuf},
};
use zeroize::{Zeroize, Zeroizing};

/// Beside the job's own time: its disk made before, its results kept after.
/// The host ends a job that is over its time and says so; the unit's limit
/// is for a host that hangs
const MARGIN_MINUTES: u64 = 10;

pub struct Machines<'a> {
    pub config: &'a Config,
    pub pack: &'a Pack,
    /// the run's folder, where its `Runner` keeps its state: root's alone
    pub dir: &'a Path,
    /// what the pack's `source` names; for a run without one, a git bundle of
    /// the commit, made from the public repository
    pub source: &'a Path,
    pub own_box: bool,
    pub box_epoch: u64,
    /// the box's OS release, as its CI record names it
    pub release: &'a str,
    pub now: u64,
}

/// What the box made for one attempt, the same each time it is asked for
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Made {
    assignment: JobAssignment,
    input: Signed,
    #[serde(with = "commonty_ci_client::b64")]
    manifest: Vec<u8>,
    manifest_key: [u8; 32],
    source: String,
    source_length: u64,
    source_key: [u8; 32],
    output_key: [u8; 32],
    subject: [u8; 32],
}
impl Drop for Made {
    fn drop(&mut self) {
        for key in [&mut self.manifest_key, &mut self.source_key, &mut self.output_key, &mut self.subject] {
            key.zeroize();
        }
    }
}

/// The uploads a job is handed: whose they are, and where they lie sealed
struct Earlier {
    from: Vec<(Made, PathBuf)>,
    handed: Handed,
}
impl Earlier {
    fn join(&self, bundle: impl Read, out: impl std::io::Write) -> Result<(), String> {
        self.handed.join(bundle, out, &|i, read| unsealed(&self.from[i], read))
    }
}

/// A job's artifacts opened as they are read, on no disk; refused at the end
/// when they were not whole
fn unsealed((made, path): &(Made, PathBuf), read: &mut dyn FnMut(&mut dyn Read) -> Result<(), String>) -> Result<(), String> {
    let said = |e: String| format!("what an earlier job uploaded cannot be handed on: {e}");
    let file = theirs(path).map_err(|e| said(e.to_string()))?;
    let (mut reader, writer) = std::io::pipe().map_err(|e| e.to_string())?;
    std::thread::scope(|t| {
        let open = t.spawn(move || blob::open(std::io::BufReader::new(file), writer, &made.output_key, &output_scope(&made.assignment.job, "artifacts")));
        let done = read(&mut reader).and_then(|()| std::io::copy(&mut reader, &mut std::io::sink()).map(drop).map_err(|e| e.to_string()));
        // one that stopped early lets the other end end too
        drop(reader);
        let opened = open.join().unwrap_or_else(|_| Err("it could not be opened".into()));
        done.and(opened).map_err(said)
    })
}

/// The most that is shown of why a job ended
const MOST_WHY: u64 = 4096;

/// A file the CI user could have put there, opened by root: a plain file, not
/// what a link leads to, and no pipe to wait at
fn theirs(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    match file.metadata()?.is_file() {
        true => Ok(file),
        false => Err(std::io::ErrorKind::InvalidInput.into()),
    }
}

fn random() -> Result<[u8; 32], String> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
    Ok(b)
}

/// The images a job may run on, the one it asks for first
fn wanted<'i>(all: &'i [Image], flow: &Flow, s: &Start) -> Vec<&'i Image> {
    match images::uses_emulator(&flow.file, &s.job) {
        true => all.iter().filter(|i| i.name == "android").collect(),
        false => images::candidates(all, &s.runs_on),
    }
}

impl Machines<'_> {
    fn at_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn made(&self, id: &str) -> Result<Option<Made>, String> {
        match fs::read(self.at_path(id)).map(Zeroizing::new) {
            Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| format!("what was made for a job cannot be read: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn ask(&self, a: &JobAssignment, action: Action) -> Result<String, String> {
        let request = adapter::Request { assignment: a.clone(), subject: a.subject.clone(), action };
        Ok(adapter::reconcile(self.config, &request)?.state)
    }

    /// The job as its workflow and the pack have it, on an image this box has
    fn input(&self, s: &Start) -> Result<Result<Input, Begun>, String> {
        let no = |why: &str| Ok(Err(Begun::No(why.into())));
        let flow = self.pack.flows.iter().find(|f| f.path == s.workflow).ok_or("a workflow the run does not have")?;
        let w = &self.pack.warrant;
        if !s.secrets.is_empty() {
            return no("a run on the box cannot be given secrets yet");
        }
        let all = images::builtin();
        let mut wanted = wanted(&all, flow, s);
        // those without a definition are machines nobody has yet
        wanted.retain(|i| !i.definition.is_empty());
        if wanted.is_empty() {
            return Ok(Err(Begun::No(format!("there is no machine for {}", s.runs_on.join(", ")))));
        }
        if !self.own_box {
            wanted.retain(|i| i.os == images::Os::Linux);
            if wanted.is_empty() || images::needs_kvm(&flow.file, &s.job) {
                return no("such a job runs on its owner's own box only");
            }
        }
        let ready = |i: &&&Image| self.config.installed.images.values().any(|r| r.name.as_ref() == Some(&i.name) && !r.previous);
        let Some(image) = wanted.iter().find(ready) else {
            return Ok(Err(Begun::Waits(format!("the box has no {} image ready yet", wanted[0].name))));
        };
        let installed = &self.config.installed;
        let most = images::Size {
            cpu_millis: installed.maximum_cpu_millis,
            memory_bytes: installed.maximum_memory_bytes,
            scratch_bytes: installed.maximum_scratch_bytes,
        };
        let size = images::size(image, &s.runs_on, if self.own_box { machine::OWN_SIZE } else { machine::PUBLIC_SIZE }, Some(most));
        let github = &flow.context.github;
        let said = |name: &str| github[name].as_str().unwrap_or_default().to_string();
        let event = said("event_name");
        // the repository's cache goes by its name, as for a job a device sends
        let name = w.repository.split_once('/').map_or("", |(_, name)| name);
        let mut input = Input {
            version: 1,
            // no one can guess it, so no job sent to this box takes its place
            job: hex::encode(random()?),
            source: String::new(),
            revision: w.commit.clone(),
            workflow: s.workflow.clone(),
            workflow_digest: digest(&flow.file),
            job_name: s.job.clone(),
            engine_revision: ENGINE_REV.into(),
            target: Target { os: commonty_ci_client::Os::Linux, architecture: Architecture::X86_64, image: String::new(), entitlements: vec![] },
            requirements: Default::default(),
            timeout_seconds: machine::seconds(self.own_box, s.timeout_minutes),
            private: !w.public,
            deployment: false,
            fork: w.outsider,
            network: Network::Outbound,
            effect: EffectClass::Unknown,
            cache: if self.own_box && !w.public { machine::cache_of(name, &event, w.outsider, github) } else { None },
            event,
            branch: said("ref_name"),
            secrets: vec![],
            context: Some(flow.context.clone()),
            actions: self.pack.actions.clone(),
            resolved: Some(s.resolved.clone()).filter(|r| *r != Resolved::default()),
        };
        machine::on_own_box(&mut input, image, size, &self.config.target_key);
        Ok(Ok(input))
    }

    /// The run's source sealed anew for this one job, with a key of its own.
    /// Its plain bytes are on no disk
    fn seal_source(&self, job: &str, key: &[u8; 32], earlier: Option<&Earlier>) -> Result<(String, u64), String> {
        let source = self.pack.source.as_ref().ok_or("a private run without its source")?;
        let whole = File::open(self.source).map_err(|e| e.to_string())?;
        if whole.metadata().map_err(|e| e.to_string())?.len() != source.length || guest::stream_hash(&whole)? != source.digest {
            return Err("the run's source is not the one its device sealed".into());
        }
        // the CI user's folder: a new name each time, on an open file, so
        // nothing put there beforehand is written through
        let inputs = self.config.spool.join("inputs");
        fs::create_dir_all(&inputs).map_err(|e| e.to_string())?;
        let partial = inputs.join(format!("{}.run.partial", hex::encode(random()?)));
        let mut out = OpenOptions::new().read(true).write(true).create_new(true).open(&partial).map_err(|e| e.to_string())?;
        let done = self.seal_into(&mut out, source, job, key, earlier).and_then(|hash| {
            fs::rename(&partial, inputs.join(&hash)).map_err(|e| e.to_string())?;
            Ok((hash, out.metadata().map_err(|e| e.to_string())?.len()))
        });
        if done.is_err() {
            let _ = fs::remove_file(&partial);
        }
        let done = done?;
        File::open(&inputs).and_then(|f| f.sync_all()).map_err(|e| e.to_string())?;
        Ok(done)
    }

    fn seal_into(&self, out: &mut File, source: &Source, job: &str, key: &[u8; 32], earlier: Option<&Earlier>) -> Result<String, String> {
        let mut scope = [0u8; 32];
        hex::decode_to_slice(job, &mut scope).map_err(|e| e.to_string())?;
        let (reader, writer) = std::io::pipe().map_err(|e| e.to_string())?;
        let (opened, sealed) = std::thread::scope(|t| {
            let open = t.spawn(move || blob::open(std::io::BufReader::new(File::open(self.source).map_err(|e| e.to_string())?), writer, &source.key, &self.pack.source_scope()));
            let sealed = match earlier {
                None => blob::seal(reader, &*out, key, &scope),
                Some(e) => std::io::pipe().map_err(|e| e.to_string()).and_then(|(joined, writer)| {
                    let join = t.spawn(move || e.join(reader, writer));
                    let sealed = blob::seal(joined, &*out, key, &scope);
                    join.join().unwrap_or_else(|_| Err("the earlier jobs' uploads could not be added".into())).and(sealed)
                }),
            };
            (open.join().unwrap_or_else(|_| Err("the source could not be opened".into())), sealed)
        });
        // when both ended early, the later step knows why
        sealed.and(opened)?;
        // read by the CI user's attempt unit, as what a device delivers is
        out.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o644)).map_err(|e| e.to_string())?;
        out.sync_all().map_err(|e| e.to_string())?;
        out.rewind().map_err(|e| e.to_string())?;
        guest::stream_hash(&*out)
    }

    fn make(&self, s: &Start, mut input: Input, earlier: Option<&Earlier>) -> Result<Made, String> {
        let (manifest_key, source_key, output_key, subject) = (random()?, random()?, random()?, random()?);
        let source_length;
        (input.source, source_length) = match input.private {
            true => self.seal_source(&input.job, &source_key, earlier)?,
            false => (format!("git:{}", input.revision), 0),
        };
        let source = input.source.clone();
        // the next try seals another
        self.make_of(s, input, source_length, [manifest_key, source_key, output_key, subject]).inspect_err(|_| {
            if !source.starts_with("git:") {
                let _ = fs::remove_file(self.config.spool.join("inputs").join(&source));
            }
        })
    }

    fn make_of(&self, s: &Start, input: Input, source_length: u64, keys: [[u8; 32]; 4]) -> Result<Made, String> {
        let [manifest_key, source_key, output_key, subject] = keys;
        let key = SigningKey::from_bytes(&subject);
        let signed = sign_input(&input, &key)?;
        let manifest = commonty_ci_client::seal_input(&serde_json::to_vec(&signed).map_err(|e| e.to_string())?, &manifest_key, &input.job)?;
        let assignment = JobAssignment {
            id: 1,
            job: input.job.clone(),
            subject: hex::encode(key.verifying_key().as_bytes()),
            attempt: 1,
            generation: 1,
            box_id: 1,
            box_epoch: self.box_epoch,
            contract: digest(b"commonty ci run on the box v1"),
            release: self.release.into(),
            manifest: digest(&manifest),
            architecture: Some(input.architecture()),
            capabilities: input.capabilities(),
            requirements: input.requirements.clone(),
            grants: vec![],
            effect: input.effect,
            checkpoint: None,
            budget_minutes: input.timeout_seconds.div_ceil(60) + MARGIN_MINUTES,
        };
        let made = Made { assignment, input: signed, manifest, manifest_key, source: input.source.clone(), source_length, source_key, output_key, subject };
        atomic_write(&self.at_path(&s.id), &Zeroizing::new(serde_json::to_vec(&made).map_err(|e| e.to_string())?))?;
        Ok(made)
    }

    /// The box's word that this attempt may begin now
    fn evidence(&self, made: &Made) -> Result<Evidence, String> {
        let key = SigningKey::from_bytes(&made.subject);
        let (a, pins) = (&made.assignment, &self.config.start_pins);
        let input = digest(&serde_json::to_vec(&made.input).map_err(|e| e.to_string())?);
        // never past the warrant's own end
        let expires = (self.now + PERMIT_SECONDS).min(self.pack.warrant.ends);
        let permit = Envelope {
            fleet: pins.fleet.clone(),
            audience: a.subject.clone(),
            sender: 0,
            epoch: 1,
            sequence: self.now,
            expires,
            operation: RUN.into(),
            payload: serde_json::to_string(&Permit {
                assignment: a.id,
                execute: true,
                input: input.clone(),
                scope: start_scope(a, &input)?,
                target: Some(pins.target.clone()),
                box_epoch: Some(a.box_epoch),
                sequence: None,
            })
            .map_err(|e| e.to_string())?,
            signature: String::new(),
        }
        .sign(&key)?;
        let grant = Grant {
            assignment: a.clone(),
            input_digest: input,
            target_key: pins.target.clone(),
            issued: self.now,
            expires,
            eligibility_receipt: digest(permit.payload.as_bytes()),
        };
        Ok(Evidence { grant: sign_grant(&grant, &key)?, permit, input: made.input.clone() })
    }

    /// What the jobs before this one uploaded, if they did. An error is one
    /// that asking again does not mend
    fn earlier(&self, s: &Start) -> Result<Option<Earlier>, String> {
        let mut from = Vec::new();
        for id in &s.after {
            let made = self.made(id)?.ok_or("what an earlier job uploaded is not here any more")?;
            let journal: Journal = adapter::read_json(&adapter::journal_path(self.config, &made.assignment))?;
            let artifacts = journal.output.ok_or("an earlier job is over without its result")?.artifacts;
            if !commonty_control_worker::protocol::reference(&artifacts) {
                return Err("not a result's name".into());
            }
            let path = self.config.spool.join("outputs").join(adapter::id(&made.assignment)).join(artifacts);
            from.push((made, path));
        }
        let handed = Handed::look(from.len(), &|i, read| unsealed(&from[i], read))?;
        Ok(handed.map(|handed| Earlier { from, handed }))
    }

    /// A public job's source: the repository's bundle, with what the earlier
    /// jobs uploaded in it
    fn bundle(&self, s: &Start, made: &Made, id: &str) -> Result<(), String> {
        let input: Input = serde_json::from_slice(&made.input.payload).map_err(|e| e.to_string())?;
        let hand = |path: &Path| {
            let bundle = transport::Bundle { attempt: id.into(), commit: self.pack.warrant.commit.clone(), path: path.into() };
            transport::local_bundle(self.config, &bundle, self.now).map(drop)
        };
        let Some(commit) = input.resolved.and_then(|r| r.artifacts) else { return hand(self.source) };
        let earlier = self.earlier(s)?.filter(|e| e.handed.commit() == commit).ok_or("an earlier job's upload changed")?;
        // root's own folder; one a cut left there is written over
        let whole = self.dir.join("with-uploads.bundle");
        let done = File::create(&whole)
            .map_err(|e| e.to_string())
            .and_then(|out| earlier.join(File::open(self.source).map_err(|e| e.to_string())?, out))
            .and_then(|()| hand(&whole));
        let _ = fs::remove_file(&whole);
        done
    }

    /// The outputs a job said, read from its sealed artifacts as they are
    /// opened and no further than its report
    fn outputs(&self, made: &Made, id: &str, artifacts: &str) -> Result<BTreeMap<String, String>, String> {
        if artifacts.len() != 64 || !artifacts.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err("not a result's name".into());
        }
        let file = theirs(&self.config.spool.join("outputs").join(id).join(artifacts)).map_err(|e| e.to_string())?;
        let (reader, writer) = std::io::pipe().map_err(|e| e.to_string())?;
        std::thread::scope(|t| {
            t.spawn(move || {
                // ends early, with an error, once the report was read
                let _ = blob::open(std::io::BufReader::new(file), writer, &made.output_key, &output_scope(&made.assignment.job, "artifacts"));
            });
            Ok(report::of_archive(reader).outputs)
        })
    }

    /// The job's copy of the source, which nothing needs once it is over
    fn clear(&self, made: &Made, id: &str) -> Result<(), String> {
        let path = match made.source.starts_with("git:") {
            true => transport::bundle_path(self.config, id),
            false => self.config.spool.join("inputs").join(&made.source),
        };
        match fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

impl Jobs for Machines<'_> {
    fn start(&mut self, s: &Start) -> Result<Begun, String> {
        if self.config.private_dir.join("draining").exists() {
            return Ok(Begun::Waits("the box is about to be updated".into()));
        }
        let made = match self.made(&s.id)? {
            Some(made) => made,
            None => match self.input(s)? {
                Ok(mut input) => {
                    // the room is asked for before the source is sealed
                    if let Some(waits) = self.full(&input.requirements)? {
                        return Ok(waits);
                    }
                    if let Err(why) = (Input { source: "0".repeat(64), ..input.clone() }).validate() {
                        return Ok(Begun::No(why));
                    }
                    let earlier = match self.earlier(s) {
                        Ok(earlier) => earlier,
                        Err(why) => return Ok(Begun::No(why)),
                    };
                    let mut length = fs::metadata(self.source).map_err(|e| e.to_string())?.len();
                    if let Some(e) = &earlier {
                        input.resolved.get_or_insert_default().artifacts = Some(e.handed.commit());
                        // sealed, a little longer
                        length += e.handed.length() + e.handed.length() / 1024;
                    }
                    if length > input.requirements.scratch_bytes / 8 {
                        return Ok(Begun::No("the repository, with what the earlier jobs uploaded, is too large for the job's disk".into()));
                    }
                    self.make(s, input, earlier.as_ref())?
                }
                Err(not) => return Ok(not),
            },
        };
        if let Some(waits) = self.full(&made.assignment.requirements)? {
            return Ok(waits);
        }
        let a = &made.assignment;
        let id = adapter::id(a);
        // the box takes note of the attempt, then its material, then runs it
        self.ask(a, Action::Ensure)?;
        let stage = Stage {
            manifest: made.manifest.clone(),
            manifest_key: made.manifest_key,
            evidence: self.evidence(&made)?,
            source_length: made.source_length,
            source_key: made.source_key,
            output_key: made.output_key,
            secrets: vec![],
        };
        transport::stage_run(self.config, a, &stage, self.own_box, self.now)?;
        if made.source.starts_with("git:") && !transport::bundle_path(self.config, &id).exists() {
            self.bundle(s, &made, &id)?;
        }
        self.ask(a, Action::Ensure)?;
        Ok(Begun::Yes)
    }

    fn at(&mut self, id: &str) -> Result<At, String> {
        let Some(made) = self.made(id)? else { return Ok(At::Never) };
        let a = &made.assignment;
        let id = adapter::id(a);
        let at = match self.ask(a, Action::Status)?.as_str() {
            // its disk is being made, or it never came to run
            "awaiting_input" | "prepared" if adapter::unit_active(self.config, &id)? => return Ok(At::Running),
            "awaiting_input" | "prepared" => return Ok(At::Never),
            "running" => return Ok(At::Running),
            "cancelled" => At::Done(Conclusion::Cancelled, BTreeMap::new()),
            "candidate" | "accepted" => {
                let journal: Journal = adapter::read_json(&adapter::journal_path(self.config, a))?;
                let output = journal.output.ok_or("a job is over without its result")?;
                let conclusion = if output.verdict == Verdict::Verified { Conclusion::Success } else { Conclusion::Failure };
                match self.outputs(&made, &id, &output.artifacts) {
                    Ok(outputs) => At::Done(conclusion, outputs),
                    Err(e) => At::Ended(format!("the job's results cannot be read: {e}")),
                }
            }
            _ => {
                let mut why = Vec::new();
                match theirs(&adapter::ended_mark(self.config, &id)).and_then(|f| f.take(MOST_WHY).read_to_end(&mut why)) {
                    Ok(_) => At::Ended(String::from_utf8_lossy(&why).into_owned()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => At::Lost,
                    Err(_) => At::Ended("the job ended, and why cannot be read".into()),
                }
            }
        };
        Ok(at)
    }

    fn stop(&mut self, id: &str) -> Result<(), String> {
        match self.made(id)? {
            Some(made) => self.ask(&made.assignment, Action::Cancel).map(drop),
            None => Ok(()),
        }
    }

    fn over(&mut self, id: &str) -> Result<(), String> {
        let Some(made) = self.made(id)? else { return Ok(()) };
        self.clear(&made, &adapter::id(&made.assignment))?;
        // with a result its keys stay: they open it
        if matches!(self.ask(&made.assignment, Action::Status)?.as_str(), "candidate" | "accepted") {
            return Ok(());
        }
        match fs::remove_file(self.at_path(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

impl Machines<'_> {
    /// Whether the box is too busy for a job of this size, with all it runs
    fn full(&self, r: &commonty_control_worker::protocol::ResourceRequest) -> Result<Option<Begun>, String> {
        let size = images::Size { cpu_millis: r.cpu_millis, memory_bytes: r.memory_bytes, scratch_bytes: r.scratch_bytes };
        let room = adapter::load(self.config)?.takes(Some(transport::capacity_here(self.config)), size, !r.named.is_empty());
        Ok((!room).then(|| Begun::Waits("the box runs other jobs".into())))
    }
}
