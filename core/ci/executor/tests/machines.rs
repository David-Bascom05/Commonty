//! A run on the box from its pack to its end, with the box's own staging,
//! journals and units; only systemd and the guest are stood in for.
#![cfg(unix)]
use commonty_ci_client::{
    blob, digest, output_matches,
    pack::{self, Pack, Source},
    private::output_scope,
    start::Pins,
    transport::{self as sealed, Delivery, Stage},
    Architecture, Os, Output, Verdict, ENGINE_REV,
};
use commonty_ci_executor::{
    adapter::{self, Config},
    host,
    machines::Machines,
    runner::{Here, Runner},
    transport, vm, AttemptStore, AuthorizedInput, State,
};
use commonty_ci_workflow::{
    context::Context,
    graph::Conclusion,
    warrant::{Job, Warrant},
};
use commonty_control_worker::protocol::JobAssignment;
use ed25519_dalek::SigningKey;
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const FLOW: &str = ".commonty/workflows/ci.yml";
static UPLOAD: [u8; 5 << 20] = [3; 5 << 20];

fn git(at: &Path, args: &[&str]) {
    let who = ["-c", "user.name=t", "-c", "user.email=t@t.invalid", "-c", "init.defaultBranch=main"];
    let o = Command::new("git").arg("-C").arg(at).args(who).args(args).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

// the repository at the commit, which no disk of the box holds in the clear
// when it is private
fn plain() -> &'static [u8] {
    static MADE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    MADE.get_or_init(|| {
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q"]);
        fs::write(d.path().join("file"), "what the repository holds").unwrap();
        git(d.path(), &["add", "-A"]);
        git(d.path(), &["commit", "-qm", "x"]);
        git(d.path(), &["bundle", "create", "-q", "b", "main"]);
        fs::read(d.path().join("b")).unwrap()
    })
}

// what a job finds of the earlier ones, laid out by git as in the guest
fn uploads(bundle: &[u8], commit: &str) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q"]);
    fs::write(d.path().join(".git/b"), bundle).unwrap();
    for from in ["main", commit] {
        git(d.path(), &["fetch", "-q", ".git/b", from]);
    }
    git(d.path(), &["checkout", "-q", commit]);
    d
}

fn device() -> SigningKey {
    SigningKey::from_bytes(&[1; 32])
}
fn hers(k: &[u8; 32]) -> bool {
    *k == device().verifying_key().to_bytes()
}
fn hex_key(n: u8) -> String {
    hex::encode(SigningKey::from_bytes(&[n; 32]).verifying_key().as_bytes())
}

// written by a child process, so that no other test's spawn holds it open for
// writing while it is run
fn program(path: &Path, body: &str) {
    let mut sh = Command::new("/bin/sh").args(["-c", "cat >\"$1\" && chmod 700 \"$1\"", "sh"]).arg(path).stdin(Stdio::piped()).spawn().unwrap();
    sh.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
    assert!(sh.wait().unwrap().success());
}

struct Box_ {
    dir: tempfile::TempDir,
    config: Config,
    now: u64,
    own: bool,
}

impl Box_ {
    fn new() -> Box_ {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        for d in ["units", "credentials", "private", "run"] {
            fs::create_dir(at.join(d)).unwrap();
        }
        // systemd: a unit is a file, its credentials a folder
        program(&at.join("systemd-run"), &format!("#!/bin/sh
for a in \"$@\"; do case \"$a\" in commonty-ci-*.service) u=$a;; esac; done
mkdir -p {0}/credentials/$u
for a in \"$@\"; do case \"$a\" in --property=LoadCredential=*) c=${{a#--property=LoadCredential=}}; cp \"${{c#*:}}\" \"{0}/credentials/$u/${{c%%:*}}\";; esac; done
touch {0}/units/$u
", at.display()));
        program(&at.join("systemctl"), &format!("#!/bin/sh
for a in \"$@\"; do u=$a; done
case \"$1\" in
show) if [ -e {0}/units/$u ]; then echo active; else echo inactive; fi;;
stop) rm -f {0}/units/$u;;
list-units) ls {0}/units;;
esac
", at.display()));
        let image = vm::Image {
            path: "/nonexistent".into(),
            os: Os::Linux,
            architecture: Architecture::X86_64,
            firmware: None,
            virtual_size: 1 << 30,
            name: Some("nixos".into()),
            previous: false,
            engines: commonty_vmm::qemu_only(),
        };
        let config = Config {
            spool: at.join("spool"),
            private_dir: at.join("private"),
            runtime: at.join("runtime"),
            target_key: hex_key(9),
            start_pins: Pins { fleet: "66".repeat(32), controller: hex_key(5), controller_epoch: 1, target: hex_key(9) },
            installed: vm::Installed {
                qemu: "/nonexistent".into(),
                qemu_img: "/nonexistent".into(),
                images: [("55".repeat(32), image)].into(),
                host_os: Os::Linux,
                host_architecture: Architecture::X86_64,
                apple_hardware: false,
                nested_virtualization: true,
                maximum_cpu_millis: 1000,
                maximum_memory_bytes: 1 << 30,
                maximum_scratch_bytes: 1 << 30,
                windows: None,
                cloud_hypervisor: None,
                engines: Default::default(),
            },
            systemd_run: at.join("systemd-run"),
            systemctl: at.join("systemctl"),
            executable: "/nonexistent".into(),
            user: "ci".into(),
            installed_dir: None,
            zfs: None,
            disks: None,
            caches: None,
            jobs_at_once: None,
        };
        let b = Box_ { dir, config, now: host::now().unwrap(), own: true };
        b.owner(4);
        b
    }

    // the control agent's word on whose box this is
    fn owner(&self, n: u8) {
        let word = serde_json::json!({ "key": hex_key(n), "version": n, "box_epoch": 2, "at": self.now });
        fs::write(self.config.private_dir.join("owner-key"), word.to_string()).unwrap();
    }

    fn source(&self) -> PathBuf {
        self.dir.path().join("source")
    }

    // `public`: from the repository itself, else sealed beside the pack
    fn pack(&self, file: &str, jobs: &[&str], public: bool) -> Pack {
        let github = serde_json::json!({
            "sha": "a".repeat(40), "repository": "ann/tool", "event_name": "push", "ref": "refs/heads/main", "ref_name": "main",
            "event": { "repository": { "default_branch": "main" } },
        });
        let job = |j: &&str| Job { workflow: FLOW.into(), job: j.to_string(), secrets: BTreeSet::new(), writes: BTreeSet::new() };
        let warrant = Warrant {
            repository: "ann/tool".into(),
            public,
            commit: "a".repeat(40),
            number: "0f".repeat(16),
            boxes: [hex_key(9)].into(),
            workflows: [(FLOW.to_string(), digest(file.as_bytes()))].into(),
            jobs: jobs.iter().map(job).collect(),
            outsider: false,
            issued: self.now - 1_000,
            ends: self.now + 1_000_000,
            signer: [0; 32],
            sig: String::new(),
        }
        .sign(&device());
        let context = Context { github, origin: "https://git.commonty.org/ann/tool".into(), actor: "ann".into(), ..Default::default() };
        let flow = pack::Flow { path: FLOW.into(), file: file.into(), context, stop_on_failure: false };
        let mut p = Pack { warrant, sequence: 1, standing: false, flows: vec![flow], actions: None, waits: BTreeSet::new(), source: None, key: None };
        fs::write(self.source(), plain()).unwrap();
        if !public {
            let mut bytes = Vec::new();
            blob::seal(plain(), &mut bytes, &[7; 32], &p.source_scope()).unwrap();
            fs::write(self.source(), &bytes).unwrap();
            p.source = Some(Source { digest: digest(&bytes), length: bytes.len() as u64, key: [7; 32] });
            p.key = Some([8; 32]);
        }
        p
    }

    // one look at the run, as the box takes it every so often
    fn tick<'p>(&self, p: &'p Pack, counts: &dyn Fn(&[u8; 32]) -> bool) -> (Runner<'p>, Result<(), String>) {
        let dir = self.dir.path().join("run");
        let source = self.source();
        let mut m = Machines { config: &self.config, pack: p, dir: &dir, source: &source, own_box: self.own, box_epoch: 2, release: &"77".repeat(32), now: self.now };
        let mut r = Runner::open(&dir, p).unwrap();
        let this_box = hex_key(9);
        let done = r.tick(&mut m, &Here { this_box: &this_box, own_box: self.own, now: self.now, up: 0, counts });
        (r, done)
    }
    fn ends(&self, p: &Pack) -> Option<Conclusion> {
        let (r, done) = self.tick(p, &hers);
        done.unwrap();
        r.conclusion().unwrap()
    }

    fn units(&self) -> Vec<String> {
        let name = |e: std::io::Result<fs::DirEntry>| e.unwrap().file_name().into_string().unwrap();
        fs::read_dir(self.dir.path().join("units")).unwrap().map(name).map(|n| n["commonty-ci-".len()..n.len() - ".service".len()].to_string()).collect()
    }
    fn only_unit(&self) -> String {
        let units = self.units();
        assert_eq!(units.len(), 1, "{units:?}");
        units[0].clone()
    }
    fn gone(&self, id: &str) {
        fs::remove_file(self.dir.path().join("units").join(format!("commonty-ci-{id}.service"))).unwrap();
    }
    fn credentials(&self, id: &str) -> PathBuf {
        self.dir.path().join("credentials").join(format!("commonty-ci-{id}.service"))
    }
    // the unit itself, as far as a machine without a pool takes it
    fn unit(&self, id: &str) -> Result<(), String> {
        host::run(&self.config, id, &self.credentials(id), &self.dir.path().join("unit"))
    }

    // the unit goes on to its guest
    fn begin(&self, id: &str) -> (AttemptStore, AuthorizedInput, Stage) {
        assert_eq!(self.unit(id).unwrap_err(), "this box gives CI no disk directory", "all it was given is accepted");
        let at = self.credentials(id);
        let (a, stage): (JobAssignment, Stage) = (adapter::read_json(&at.join("assignment")).unwrap(), adapter::read_json(&at.join("stage")).unwrap());
        let input = AuthorizedInput::verify_run(&stage.evidence, &a, &self.config.start_pins, at.join("owner").exists(), self.now).unwrap();
        let mut store = AttemptStore::open(&self.config.spool, &input).unwrap();
        store.start(&input, &"55".repeat(32), self.now).unwrap();
        (store, input, stage)
    }

    // and the guest to its end; the job it ran
    fn finish(&self, id: &str, verdict: Verdict, outputs: &str) -> String {
        let (mut store, input, stage) = self.begin(id);
        let a = store.journal().assignment.clone();
        let mut given = Vec::new();
        if input.input().private {
            let mut job = [0u8; 32];
            hex::decode_to_slice(&a.job, &mut job).unwrap();
            blob::open(&fs::read(self.config.spool.join("inputs").join(&input.input().source)).unwrap()[..], &mut given, &stage.source_key, &job).unwrap();
        } else {
            given = fs::read(transport::bundle_path(&self.config, id)).unwrap();
        }
        match input.input().resolved.as_ref().and_then(|r| r.artifacts.as_ref()) {
            Some(commit) => {
                assert!(!input.input().resolved.as_ref().unwrap().needs.is_empty());
                let d = uploads(&given, commit);
                assert_eq!(fs::read(d.path().join("app/big")).unwrap(), UPLOAD);
                assert!(!d.path().join(".commonty-report").exists());
            }
            None => assert_eq!(given, plain()),
        }
        let mut tar = tar::Builder::new(Vec::new());
        let body = format!("{{\"outputs\":{outputs}}}");
        for (path, bytes) in [(".commonty-report/report.json", body.as_bytes()), ("app/big", &UPLOAD[..])] {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            tar.append_data(&mut header, path, bytes).unwrap();
        }
        let folder = self.config.spool.join("outputs").join(id);
        fs::create_dir_all(&folder).unwrap();
        let keep = |purpose: &str, plain: &[u8]| {
            let mut bytes = Vec::new();
            blob::seal(plain, &mut bytes, &stage.output_key, &output_scope(&a.job, purpose)).unwrap();
            fs::write(folder.join(digest(&bytes)), &bytes).unwrap();
            digest(&bytes)
        };
        let output = Output {
            job: a.job.clone(),
            assignment: a.id,
            attempt: a.attempt,
            generation: a.generation,
            box_epoch: a.box_epoch,
            input_digest: store.journal().input_digest.clone(),
            target: input.input().target.clone(),
            image: "55".repeat(32),
            engine_revision: ENGINE_REV.into(),
            verdict,
            artifacts: keep("artifacts", &tar.into_inner().unwrap()),
            log: keep("log", b"done\n"),
        };
        assert!(output_matches(&output, &a, input.input(), &store.journal().input_digest, &"55".repeat(32)));
        store.candidate(output, &input).unwrap();
        self.gone(id);
        input.input().job_name.clone()
    }
}

fn everything_under(at: &Path, look: &mut dyn FnMut(&Path)) {
    for e in fs::read_dir(at).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            everything_under(&p, look)
        } else {
            look(&p)
        }
    }
}

const TWO: &str = "on: push
jobs:
  build:
    runs-on: nixos
    outputs: {v: x}
    steps: [{run: make}]
  test:
    needs: build
    runs-on: nixos
    timeout-minutes: 5
    steps: [{run: 'echo ${{ needs.build.outputs.v }}'}]
";

#[test]
fn a_private_run_goes_through_the_boxs_machines() {
    let b = Box_::new();
    let p = b.pack(TWO, &["build", "test"], false);
    assert_eq!(b.ends(&p), None);
    let first = b.only_unit();
    // asked again while it goes on: the same one, once
    assert_eq!(b.ends(&p), None);
    assert_eq!(b.only_unit(), first);
    everything_under(b.dir.path(), &mut |f| {
        let bytes = fs::read(f).unwrap();
        assert!(!bytes.windows(plain().len()).any(|w| w == plain()), "{}", f.display());
    });
    // the power goes while it runs: another attempt, never the same again
    let (store, ..) = b.begin(&first);
    assert_eq!(b.ends(&p), None);
    assert_eq!(b.only_unit(), first);
    drop(store);
    b.gone(&first);
    assert_eq!(b.ends(&p), None);
    let second = b.only_unit();
    assert_ne!(first, second);
    assert_eq!(b.finish(&second, Verdict::Verified, "{\"v\":\"7\"}"), "build");
    // the next has what the first said, and the time its workflow gives it
    assert_eq!(b.ends(&p), None);
    let third = b.only_unit();
    let stage: Stage = adapter::read_json(&b.credentials(&third).join("stage")).unwrap();
    let input: commonty_ci_client::Input = serde_json::from_slice(&stage.evidence.input.payload).unwrap();
    let resolved = input.resolved.unwrap();
    assert_eq!((resolved.needs["build"]["outputs"]["v"].as_str(), resolved.artifacts.is_some()), (Some("7"), true));
    // nor is the source, or what the first uploaded, in the clear anywhere
    let pack = &plain()[plain().len() - 60..plain().len() - 20];
    everything_under(b.dir.path(), &mut |f| {
        let bytes = fs::read(f).unwrap();
        assert!(!bytes.windows(40).any(|w| w == pack || w == &UPLOAD[..40]), "{}", f.display());
    });
    assert_eq!((input.timeout_seconds, input.private, input.cache.map(|c| (c.repo, c.write))), (300, true, Some(("tool".into(), true))));
    assert_eq!(b.finish(&third, Verdict::Verified, "{}"), "test");
    assert_eq!(b.ends(&p), Some(Conclusion::Success));
    // the jobs' copies of the source are gone with them
    assert_eq!(fs::read_dir(b.config.spool.join("inputs")).unwrap().count(), 0);
}

#[test]
fn a_public_run_on_another_members_box() {
    let mut b = Box_::new();
    b.own = false;
    let p = b.pack(TWO, &["build", "test"], true);
    assert_eq!(b.ends(&p), None);
    let id = b.only_unit();
    assert!(!b.credentials(&id).join("owner").exists());
    b.finish(&id, Verdict::Failed, "{}");
    assert_eq!(b.ends(&p), Some(Conclusion::Failure));
    assert_eq!(b.units().len(), 0);
}

#[test]
fn a_public_run_hands_uploads_on_too() {
    let mut b = Box_::new();
    b.own = false;
    let p = b.pack(TWO, &["build", "test"], true);
    assert_eq!(b.ends(&p), None);
    b.finish(&b.only_unit(), Verdict::Verified, "{}");
    assert_eq!(b.ends(&p), None);
    let second = b.only_unit();
    // nothing is left of making it
    assert!(!b.dir.path().join("run/with-uploads.bundle").exists());
    assert_eq!(b.finish(&second, Verdict::Verified, "{}"), "test");
    assert_eq!(b.ends(&p), Some(Conclusion::Success));
}

// what the CI user's folder holds of an earlier job is not taken on trust
#[test]
fn an_upload_that_was_changed_ends_the_job() {
    let b = Box_::new();
    let p = b.pack(TWO, &["build", "test"], false);
    assert_eq!(b.ends(&p), None);
    let first = b.only_unit();
    b.finish(&first, Verdict::Verified, "{}");
    let folder = b.config.spool.join("outputs").join(&first);
    let big = fs::read_dir(&folder).unwrap().map(|e| e.unwrap().path()).max_by_key(|p| fs::metadata(p).unwrap().len()).unwrap();
    // its end is cut off: the report before it can still be read
    let bytes = fs::read(&big).unwrap();
    fs::write(&big, &bytes[..bytes.len() - 100]).unwrap();
    let (r, done) = b.tick(&p, &hers);
    done.unwrap();
    assert_eq!(r.conclusion().unwrap(), Some(Conclusion::Failure));
    assert!(r.why(FLOW, "test").unwrap().starts_with("what an earlier job uploaded cannot be handed on"), "{:?}", r.why(FLOW, "test"));
    assert_eq!((b.units().len(), inputs(&b)), (0, 0));
}

// The warrant is asked again for every start: a job that was let start and
// did not in two minutes has lost its leave, and gets no other once its device
// is removed
#[test]
fn a_leave_to_start_is_not_kept() {
    let mut b = Box_::new();
    let p = b.pack(TWO, &["build", "test"], false);
    let real = b.now;
    b.now = real - 200;
    assert_eq!(b.ends(&p), None);
    b.now = real;
    let id = b.only_unit();
    assert!(b.unit(&id).unwrap_err().contains("expired"));
    b.gone(&id);
    let (r, done) = b.tick(&p, &|_| false);
    done.unwrap();
    assert_eq!((r.conclusion().unwrap(), b.units().len()), (Some(Conclusion::Failure), 0));
}

#[test]
fn private_code_starts_only_while_the_box_is_its_owners() {
    // staged, and the box is another's before it starts
    let b = Box_::new();
    let p = b.pack(TWO, &["build", "test"], false);
    fs::write(b.config.private_dir.join("draining"), b"").unwrap();
    let (r, done) = b.tick(&p, &hers);
    done.unwrap();
    assert_eq!((b.units().len(), r.waiting()["build"].as_str()), (0, "the box is about to be updated"));
    fs::remove_file(b.config.private_dir.join("draining")).unwrap();
    fs::write(b.config.private_dir.join("owner-key"), "").unwrap();
    assert!(b.tick(&p, &hers).1.is_err());
    assert_eq!(b.units().len(), 0);
    // begun under one owner, begun again under the next
    b.owner(4);
    assert_eq!(b.ends(&p), None);
    let id = b.only_unit();
    b.gone(&id);
    // what the unit was given does for this box's own runs alone
    let at = b.credentials(&id);
    let (a, stage): (JobAssignment, Stage) = (adapter::read_json(&at.join("assignment")).unwrap(), adapter::read_json(&at.join("stage")).unwrap());
    let checked = |own, pins: &Pins| AuthorizedInput::verify_run(&stage.evidence, &a, pins, own, b.now).is_ok();
    assert!(checked(true, &b.config.start_pins));
    assert!(!checked(false, &b.config.start_pins), "private code on another's box");
    assert!(!checked(true, &Pins { target: hex_key(3), ..b.config.start_pins.clone() }), "another box");
    // and is no authority to a box it is delivered to, whoever its owner is
    let owner = Some(a.subject.clone());
    assert!(AuthorizedInput::verify(&stage.evidence, &a, &b.config.start_pins, owner, b.now).is_err());
    transport::initialize(&b.config).unwrap();
    let to: [u8; 32] = hex::decode(transport::info(&b.config).unwrap().encryption_key).unwrap().try_into().unwrap();
    let made = fs::read_dir(b.dir.path().join("run")).unwrap().map(|e| e.unwrap().path()).find(|p| !p.ends_with("run.json")).unwrap();
    let subject: [u8; 32] = serde_json::from_value(adapter::read_json::<serde_json::Value>(&made).unwrap()["subject"].clone()).unwrap();
    let delivery = signed_delivery(&Delivery { assignment: a, stage }, &SigningKey::from_bytes(&subject));
    let bytes = crypto_box::PublicKey::from_bytes(to).seal(&mut crypto_box::aead::OsRng, &delivery).unwrap();
    assert!(sealed::open(&bytes, &secret(&b.config)).is_ok(), "it reads, and still");
    assert!(transport::stage(&b.config, &bytes, b.now).is_err());
}

fn secret(config: &Config) -> crypto_box::SecretKey {
    let bytes: [u8; 32] = fs::read(config.private_dir.join("transport.key")).unwrap().try_into().unwrap();
    crypto_box::SecretKey::from_bytes(bytes)
}
fn signed_delivery(d: &Delivery, key: &SigningKey) -> Vec<u8> {
    use ed25519_dalek::Signer;
    let payload = serde_json::to_vec(d).unwrap();
    let message = [b"commonty-ci/delivery/v1\0", &payload[..]].concat();
    serde_json::to_vec(&commonty_ci_client::Signed { payload, signature: key.sign(&message).to_bytes().to_vec() }).unwrap()
}

#[test]
fn what_no_machine_takes_says_why() {
    let mut b = Box_::new();
    let file = "on: push
jobs:
  mac: {runs-on: macos-latest, steps: [{run: make}]}
  win: {runs-on: windows-latest, steps: [{run: make}]}
  one: {runs-on: nixos, steps: [{run: make}]}
  two: {runs-on: nixos, steps: [{run: make}]}
";
    b.config.jobs_at_once = Some(1);
    let p = b.pack(file, &["mac", "win", "one", "two"], false);
    let (r, done) = b.tick(&p, &hers);
    done.unwrap();
    assert_eq!(r.why(FLOW, "mac"), Some("there is no machine for macos-latest"));
    assert_eq!(r.waiting()["win"], "the box has no windows-lean image ready yet");
    assert_eq!(r.waiting()["two"], "the box runs other jobs");
    let one = b.only_unit();
    assert_eq!(b.finish(&one, Verdict::Verified, "{}"), "one");
    b.ends(&p);
    assert_eq!(b.finish(&b.only_unit(), Verdict::Verified, "{}"), "two");
}

#[test]
fn a_run_is_stopped_and_one_over_its_time_does_not_run_again() {
    let b = Box_::new();
    let p = b.pack(TWO, &["build", "test"], false);
    b.ends(&p);
    let id = b.only_unit();
    // the host saw it end without a result, and says why
    let (mut store, ..) = b.begin(&id);
    fs::write(adapter::ended_mark(&b.config, &id), "CI deadline elapsed").unwrap();
    store.lost().unwrap();
    drop(store);
    b.gone(&id);
    let (mut r, done) = b.tick(&p, &hers);
    done.unwrap();
    assert_eq!((r.conclusion().unwrap(), r.why(FLOW, "build"), b.units().len()), (Some(Conclusion::Failure), Some("CI deadline elapsed"), 0));
    let order = |sequence, ask| pack::Order { repository: "ann/tool".into(), run: "0f".repeat(16), sequence, ask, signer: [0; 32] };
    r.follow(&order(1, pack::Ask::RunAgain)).unwrap();
    b.ends(&p);
    let (store, ..) = b.begin(&b.only_unit());
    assert_eq!(store.journal().state, State::Running);
    let (mut r, _) = b.tick(&p, &hers);
    r.follow(&order(2, pack::Ask::Stop)).unwrap();
    // its unit goes, and the lock with it
    drop(store);
    b.ends(&p);
    assert_eq!((b.ends(&p), b.units().len()), (Some(Conclusion::Cancelled), 0));
}

fn inputs(b: &Box_) -> usize {
    fs::read_dir(b.config.spool.join("inputs")).map_or(0, |d| d.count())
}
// the attempts the run was given, by its own state
fn attempts(b: &Box_) -> Vec<String> {
    let run: serde_json::Value = adapter::read_json(&b.dir.path().join("run/run.json")).unwrap();
    run["flows"][FLOW]["out"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect()
}

// The spool is the CI user's: what is put there under a name the box uses is
// neither written through nor read
#[test]
fn the_box_follows_nothing_put_into_the_spool() {
    use std::os::unix::fs::symlink;
    let b = Box_::new();
    let p = b.pack(TWO, &["build", "test"], false);
    let kept = b.dir.path().join("kept");
    fs::write(&kept, "the box's own").unwrap();
    let sealed = fs::read(b.source()).unwrap();
    fs::write(b.source(), b"another").unwrap();
    assert!(b.tick(&p, &hers).1.is_err());
    let id = attempts(&b)[0].clone();
    fs::create_dir_all(b.config.spool.join("inputs")).unwrap();
    symlink(&kept, b.config.spool.join("inputs").join(format!("{id}.run.partial"))).unwrap();
    fs::write(b.source(), &sealed).unwrap();
    assert_eq!(b.ends(&p), None);
    assert_eq!(fs::read_to_string(&kept).unwrap(), "the box's own");

    // why it ended
    let id = b.only_unit();
    let (mut store, ..) = b.begin(&id);
    symlink(&kept, adapter::ended_mark(&b.config, &id)).unwrap();
    store.lost().unwrap();
    drop(store);
    b.gone(&id);
    let (r, done) = b.tick(&p, &hers);
    done.unwrap();
    assert_eq!(r.why(FLOW, "build"), Some("the job ended, and why cannot be read"));

    // its results
    let b = Box_::new();
    let p = b.pack(TWO, &["build", "test"], false);
    b.ends(&p);
    let id = b.only_unit();
    b.finish(&id, Verdict::Verified, "{}");
    let results = b.config.spool.join("outputs").join(&id);
    for f in fs::read_dir(&results).unwrap().map(|e| e.unwrap().path()) {
        let there = b.dir.path().join(f.file_name().unwrap());
        fs::rename(&f, &there).unwrap();
        symlink(&there, &f).unwrap();
    }
    let (r, done) = b.tick(&p, &hers);
    done.unwrap();
    assert!(r.why(FLOW, "build").unwrap().contains("results cannot be read"));
}

#[test]
fn a_long_reason_is_cut() {
    let b = Box_::new();
    let p = b.pack(TWO, &["build", "test"], false);
    b.ends(&p);
    let id = b.only_unit();
    let (mut store, ..) = b.begin(&id);
    fs::write(adapter::ended_mark(&b.config, &id), vec![b'x'; 1 << 20]).unwrap();
    store.lost().unwrap();
    drop(store);
    b.gone(&id);
    let (r, _) = b.tick(&p, &hers);
    assert_eq!(r.why(FLOW, "build").unwrap().len(), 4096);
}

// What was made for a job that never begins goes with it, and what was made
// for a try that failed goes before the next
#[test]
fn a_job_that_never_began_leaves_nothing() {
    let b = Box_::new();
    let p = b.pack(TWO, &["build", "test"], false);
    fs::write(b.source(), b"another").unwrap();
    assert!(b.tick(&p, &hers).1.is_err());
    let made = b.dir.path().join("run").join(format!("{}.json", attempts(&b)[0]));
    let p = b.pack(TWO, &["build", "test"], false);
    fs::create_dir(&made).unwrap();
    for _ in 0..3 {
        assert!(b.tick(&p, &hers).1.is_err());
        assert_eq!(inputs(&b), 0);
    }
    fs::remove_dir(&made).unwrap();
    assert_eq!(b.ends(&p), None);
    assert_eq!(inputs(&b), 1);
    b.gone(&b.only_unit());
    let (r, done) = b.tick(&p, &|_| false);
    done.unwrap();
    assert_eq!((r.conclusion().unwrap(), inputs(&b), made.exists()), (Some(Conclusion::Failure), 0, false));
}
