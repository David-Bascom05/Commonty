//! Test-only owner/controller fixture. Fixed signing keys never enter an
//! installed package. The execution side is the real installed CLI and QEMU.
use base64::{engine::general_purpose::STANDARD, Engine};
use commonty_ci_client::{
    self as ci,
    start::{Evidence, Permit},
    transport::{self, Delivery, Stage},
    *,
};
use commonty_ci_executor::{adapter, host};
use commonty_ci_workflow::actions::Lock;
use commonty_control_worker::{
    protocol::{EffectClass, JobAssignment, ResourceRequest},
    wire::Envelope,
};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}
fn public(n: u8) -> String {
    hex::encode(key(n).verifying_key().as_bytes())
}
fn config() -> adapter::Config {
    adapter::read_json(Path::new("/etc/commonty-ci/config.json")).unwrap()
}
fn invoke<T: Serialize>(command: &str, input: &T) -> serde_json::Value {
    raw(command, &serde_json::to_vec(input).unwrap())
}
fn raw(command: &str, input: &[u8]) -> serde_json::Value {
    let mut child = Command::new(&config().executable)
        .arg(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "executor {command} failed");
    serde_json::from_slice(&out.stdout).unwrap()
}
#[derive(Serialize, Deserialize)]
struct Saved {
    manifest: Vec<u8>,
    input: Input,
    assignment: JobAssignment,
    length: u64,
}
fn evidence(saved: &Saved, execute: bool) -> Evidence {
    let now = host::now().unwrap();
    let a = &saved.assignment;
    let signed = sign_input(&saved.input, &key(3)).unwrap();
    let hash = digest(&serde_json::to_vec(&signed).unwrap());
    // a private job: its permit is signed by the box's owner (key 4), as the
    // owner's app does when it sends a job straight to its own box
    let permit = Envelope {
        fleet: hex::encode([6; 32]),
        audience: public(3),
        sender: 0,
        epoch: 1,
        sequence: now,
        expires: now + 30,
        operation: "owner-direct".into(),
        payload: serde_json::to_string(&Permit {
            assignment: a.id,
            execute,
            input: hash.clone(),
            scope: commonty_control_worker::protocol::start_scope(a, &hash).unwrap(),
            target: Some(public(9)),
            box_epoch: Some(a.box_epoch),
            // a new number for each permit: the box takes each once
            sequence: Some(now * 2 + u64::from(execute)),
        })
        .unwrap(),
        signature: String::new(),
    }
    .sign(&key(4))
    .unwrap();
    let grant = sign_grant(
        &Grant {
            assignment: a.clone(),
            input_digest: hash,
            target_key: public(9),
            issued: now,
            expires: now + 30,
            eligibility_receipt: digest(permit.payload.as_bytes()),
        },
        &key(3),
    )
    .unwrap();
    Evidence {
        permit,
        input: signed,
        grant,
    }
}
fn stage(saved: &Saved, execute: bool) {
    let info = raw("transport-info", b"");
    let mut info = transport::TransportInfo {
        fleet: hex::encode([6; 32]),
        box_key: public(9),
        box_epoch: saved.assignment.box_epoch,
        release: saved.assignment.release.clone(),
        encryption_key: info["encryption_key"].as_str().unwrap().into(),
        protocol: 1,
        signature: String::new(),
    };
    info.signature = hex::encode(key(9).sign(&info.bytes().unwrap()).to_bytes());
    let delivery = Delivery {
        assignment: saved.assignment.clone(),
        stage: Stage {
            manifest: saved.manifest.clone(),
            manifest_key: [12; 32],
            evidence: evidence(saved, execute),
            source_length: saved.length,
            source_key: [10; 32],
            output_key: [11; 32],
            secrets: vec![],
        },
    };
    let sealed = transport::seal(
        &delivery,
        &key(3),
        &info,
        &config().start_pins,
        Some(&public(4)),
        host::now().unwrap(),
    )
    .unwrap();
    raw("secure-stage", &sealed);
}
fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn prepare(root: &Path, repo: &Path, image: &str) {
    let windows = std::env::var("COMMONTY_CI_FIXTURE_OS").is_ok_and(|v| v == "Windows");
    let outbound = std::env::var("COMMONTY_CI_FIXTURE_NETWORK").is_ok_and(|v| v == "Outbound");
    fs::create_dir_all(root).unwrap();
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let revision = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let bundle = root.join("source.bundle");
    assert!(Command::new("git")
        .arg("-C")
        .arg(repo)
        .arg("bundle")
        .arg("create")
        .arg(&bundle)
        .arg("HEAD")
        .status()
        .unwrap()
        .success());
    let source = root.join("source.sealed");
    ci::blob::seal(
        File::open(&bundle).unwrap(),
        File::create(&source).unwrap(),
        &[10; 32],
        // sealed to the job (its id is the byte repeated)
        &[u8::from_str_radix(&job_byte(), 16).unwrap(); 32],
    )
    .unwrap();
    let source_hash =
        commonty_ci_executor::guest::stream_hash(File::open(&source).unwrap()).unwrap();
    let input = Input {
        version: 1,
        // a second job in the same box is another byte (ci-vm-thin)
        job: job_byte().repeat(32),
        source: source_hash,
        revision,
        workflow: ".commonty/workflows/check.yml".into(),
        workflow_digest: digest(&fs::read(repo.join(".commonty/workflows/check.yml")).unwrap()),
        job_name: "test".into(),
        engine_revision: ENGINE_REV.into(),
        // a Windows guest (the ci-vm-windows test): its own OS, memory,
        // disk and the time it takes to boot
        target: Target {
            os: if windows { Os::Windows } else { Os::Linux },
            architecture: Architecture::X86_64,
            image: image.into(),
            // a Windows job names the member's licence attestation, and
            // the assignment grants it (entitlement.rs)
            entitlements: if windows { vec!["77".repeat(32)] } else { vec![] },
        },
        requirements: ResourceRequest {
            cpu_millis: if windows { 2000 } else { 1000 },
            // an image that needs more (the full Ubuntu image's disk, Windows) says so
            memory_bytes: env_u64("COMMONTY_CI_FIXTURE_MEMORY_MIB", if windows { 3584 } else { 1536 }) * 1024 * 1024,
            scratch_bytes: env_u64("COMMONTY_CI_FIXTURE_SCRATCH_GIB", 32) * 1024 * 1024 * 1024,
            named: if windows {
                vec![commonty_control_worker::protocol::ResourceUse {
                    id: "88".repeat(32),
                    units: 1,
                    grant: Some("77".repeat(32)),
                }]
            } else {
                vec![]
            },
        },
        timeout_seconds: env_u64("COMMONTY_CI_FIXTURE_TIMEOUT", if windows { 1800 } else { 300 }),
        private: true,
        deployment: false,
        fork: false,
        // an outbound job (the egress test's) is not a pure one
        network: if outbound { Network::Outbound } else { Network::None },
        // a licence entitlement is a named resource: not a pure job
        effect: if windows || outbound { EffectClass::Unknown } else { EffectClass::Pure },
        event: "push".into(),
        branch: "main".into(),
        secrets: vec![],
        context: None,
        actions: None,
        resolved: None, cache: None,
    };
    let manifest = ci::seal_input(
        &serde_json::to_vec(&sign_input(&input, &key(3)).unwrap()).unwrap(),
        &[12; 32],
        &input.job,
    )
    .unwrap();
    let assignment = JobAssignment {
        id: u64::from_str_radix(&job_byte(), 16).unwrap() - 0x10,
        job: input.job.clone(),
        subject: public(3),
        attempt: 1,
        generation: 1,
        box_id: 5,
        box_epoch: 2,
        contract: "66".repeat(32),
        release: "77".repeat(32),
        manifest: digest(&manifest),
        architecture: Some(input.architecture()),
        capabilities: input.capabilities(),
        requirements: input.requirements.clone(),
        grants: vec!["aa".repeat(32)],
        effect: input.effect,
        checkpoint: None,
        budget_minutes: input.timeout_seconds.div_ceil(60),
    };
    let saved = Saved {
        manifest,
        input,
        assignment,
        length: fs::metadata(&source).unwrap().len(),
    };
    fs::write(root.join("owner.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
    let req = adapter::Request {
        assignment: saved.assignment.clone(),
        subject: public(3),
        action: adapter::Action::Ensure,
    };
    fs::write(
        root.join("reconcile.json"),
        serde_json::to_vec(&req).unwrap(),
    )
    .unwrap();
    assert_eq!(invoke("reconcile", &req)["state"], "awaiting_input");
    stage(&saved, false);
    let mut file = File::open(source).unwrap();
    let mut offset = 0;
    loop {
        let mut bytes = vec![0; transport::CHUNK];
        let n = file.read(&mut bytes).unwrap();
        if n == 0 {
            break;
        }
        bytes.truncate(n);
        let mut req = transport::Chunk {
            attempt: adapter::id(&saved.assignment),
            offset,
            bytes: STANDARD.encode(bytes),
            expires: host::now().unwrap() + 30,
            signature: String::new(),
        };
        req.sign(&key(3)).unwrap();
        let reply = invoke("blob-store", &req);
        offset = reply["offset"].as_u64().unwrap();
    }
    assert_eq!(offset, saved.length);
    stage(&saved, true);
    invoke("reconcile", &req);
    println!("{}", adapter::id(&saved.assignment));
}
fn download(saved: &Saved, hash: &str) -> Vec<u8> {
    let mut result = vec![];
    loop {
        let mut req = transport::Read {
            attempt: adapter::id(&saved.assignment),
            digest: hash.into(),
            offset: result.len() as u64,
            limit: transport::CHUNK as u32,
            expires: host::now().unwrap() + 30,
            signature: String::new(),
        };
        req.sign(&key(3)).unwrap();
        let reply = invoke("blob-read", &req);
        result.extend(STANDARD.decode(reply["bytes"].as_str().unwrap()).unwrap());
        if reply["eof"] == true {
            break;
        }
    }
    assert_eq!(digest(&result), hash);
    result
}
/// The job's id byte (two hex digits above 10): 11 unless the test runs more than one
fn job_byte() -> String {
    let byte = std::env::var("COMMONTY_CI_FIXTURE_JOB").unwrap_or_else(|_| "11".into());
    assert!(byte.len() == 2 && u8::from_str_radix(&byte, 16).is_ok_and(|b| b > 0x10), "COMMONTY_CI_FIXTURE_JOB: two hex digits above 10");
    byte
}

fn verify(root: &Path) {
    let saved: Saved = adapter::read_json(&root.join("owner.json")).unwrap();
    let req = adapter::Request {
        assignment: saved.assignment.clone(),
        subject: public(3),
        action: adapter::Action::Status,
    };
    let reply = invoke("reconcile", &req);
    assert_eq!(reply["state"], "candidate");
    let output: Output = serde_json::from_slice(&download(
        &saved,
        reply["candidate"]["result"].as_str().unwrap(),
    ))
    .unwrap();
    check_output(&saved, &output, |hash| download(&saved, hash));
}

/// What a job's output must show: it answers this assignment and input, the
/// job passed, its artifact survived and its log is whole
fn check_output(saved: &Saved, output: &Output, fetch: impl Fn(&str) -> Vec<u8>) {
    let input = sign_input(&saved.input, &key(3)).unwrap();
    assert!(commonty_ci_client::output_matches(
        output,
        &saved.assignment,
        &saved.input,
        &digest(&serde_json::to_vec(&input).unwrap()),
        &output.image
    ));
    if output.verdict != Verdict::Verified {
        // the job's own log, so a failed job says why
        let sealed = fetch(&output.log);
        let mut log = vec![];
        ci::blob::open(
            &sealed[..],
            &mut log,
            &[11; 32],
            &commonty_ci_executor::guest::blob_scope(&output.job, "log"),
        )
        .unwrap();
        eprintln!("{}", String::from_utf8_lossy(&log));
    }
    assert_eq!(output.verdict, Verdict::Verified);
    let artifacts = fetch(&output.artifacts);
    let mut plain = vec![];
    ci::blob::open(
        &artifacts[..],
        &mut plain,
        &[11; 32],
        &commonty_ci_executor::guest::blob_scope(&output.job, "artifacts"),
    )
    .unwrap();
    let mut archive = tar::Archive::new(&plain[..]);
    let mut found = false;
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        if entry.path().unwrap() == Path::new("proof/artifact.txt") {
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            assert_eq!(text, "actual isolated job\n");
            found = true;
        }
    }
    assert!(found, "engine artifact did not survive ephemeral workspace");
    let log = fetch(&output.log);
    let mut plain = vec![];
    ci::blob::open(
        &log[..],
        &mut plain,
        &[11; 32],
        &commonty_ci_executor::guest::blob_scope(&output.job, "log"),
    )
    .unwrap();
    assert!(String::from_utf8_lossy(&plain).contains("run_finished"));
    println!("actual encrypted VM output verified");
}
/// A Windows job's output disk, its guest run by hand one level down
/// (tests/ci/windows-one-level.sh): read as the executor reads it, then
/// checked as `verify` checks a job's output
fn read_output(root: &Path, disk: &Path) {
    use std::io::{Seek, SeekFrom};
    let saved: Saved = adapter::read_json(&root.join("owner.json")).unwrap();
    let mut file = File::open(disk).unwrap();
    let mut head = [0u8; 16];
    file.read_exact(&mut head).unwrap();
    assert_eq!(&head[..8], b"CMTCIOU1", "not a Windows output disk");
    let capacity = u64::from_le_bytes(head[8..16].try_into().unwrap());
    file.seek(SeekFrom::Start(512)).unwrap();
    let mut first = [0u8; 12];
    file.read_exact(&mut first).unwrap();
    if &first[..8] == b"CMTCIERR" {
        let length = (u32::from_le_bytes(first[8..].try_into().unwrap()) as usize).min(500);
        let mut message = vec![0u8; length];
        file.read_exact(&mut message).unwrap();
        panic!("the Windows guest failed: {}", String::from_utf8_lossy(&message));
    }
    file.seek(SeekFrom::Start(512)).unwrap();
    let directory = root.join("output");
    let output = commonty_ci_executor::guest::receive(file.take(capacity), &directory, capacity).unwrap();
    check_output(&saved, &output, |hash| fs::read(directory.join(hash)).unwrap());
}
// A private job as the owner's app sends it (docs/design/ci.md, Carrying a
// private job): sealed to this box, its objects in the owner's space of the
// store at ROOT/store, and the notice the controller would carry
const SPACE: [u8; 32] = [0x77; 32];
fn space_store(root: &Path) -> commonty_storage::boxes::Scoped {
    let dir = commonty_storage::boxes::DirStore::create(&root.join("store")).unwrap();
    commonty_storage::boxes::Scoped::new(std::sync::Arc::new(dir), &SPACE)
}
fn private_send(root: &Path, repo: &Path, image: &str, workflow: &str, job: &str, actions: Option<Lock>) {
    fs::create_dir_all(root).unwrap();
    let out = Command::new("git").arg("-C").arg(repo).args(["rev-parse", "HEAD"]).output().unwrap();
    let revision = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let bundle = root.join("source.bundle");
    assert!(Command::new("git").arg("-C").arg(repo).args(["bundle", "create"]).arg(&bundle).arg("HEAD").status().unwrap().success());
    let input = Input {
        version: 1,
        job: String::new(),
        source: String::new(),
        revision,
        workflow: workflow.into(),
        workflow_digest: digest(&fs::read(repo.join(workflow)).unwrap()),
        job_name: job.into(),
        engine_revision: ENGINE_REV.into(),
        target: Target { os: Os::Linux, architecture: Architecture::X86_64, image: image.into(), entitlements: vec![] },
        requirements: ResourceRequest { cpu_millis: 1000, memory_bytes: 1536 * 1024 * 1024, scratch_bytes: 32 * 1024 * 1024 * 1024, named: vec![] },
        timeout_seconds: 300,
        private: true,
        deployment: false,
        fork: false,
        network: Network::None,
        effect: EffectClass::Pure,
        event: "push".into(),
        branch: "main".into(),
        secrets: vec![],
        context: None,
        actions,
        resolved: None, cache: None,
    };
    // the box's CI transport record, signed with the box's key, as the agent
    // publishes it (ci-transport)
    let info = raw("transport-info", b"");
    let mut info = transport::TransportInfo {
        fleet: hex::encode([6; 32]),
        box_key: public(9),
        box_epoch: 2,
        release: "77".repeat(32),
        encryption_key: info["encryption_key"].as_str().unwrap().into(),
        protocol: 1,
        signature: String::new(),
    };
    info.signature = hex::encode(key(9).sign(&info.bytes().unwrap()).to_bytes());
    let now = host::now().unwrap();
    let prepared = ci::private::prepare(input, &fs::read(&bundle).unwrap(), &key(3), &key(4), &info, &config().start_pins, now, now, &[]).unwrap();
    let store = space_store(root);
    let delivery = ci::objects::put(&[&store], &prepared.deliveries).unwrap();
    let source = ci::objects::put(&[&store], &prepared.source).unwrap();
    let notice = commonty_control_worker::jobs::JobNotice {
        assignment: String::new(),
        job: prepared.kept.job.clone(),
        box_key: public(9),
        space: hex::encode(SPACE),
        delivery,
        source,
        sent: now,
        once: false,
    };
    fs::write(root.join("notice.json"), serde_json::to_vec(&notice).unwrap()).unwrap();
    fs::write(root.join("kept.json"), serde_json::to_vec(&prepared.kept).unwrap()).unwrap();
}
/// The site's workflow the app would write for the repository at `repo`
/// (docs/design/sites.md): what the build is, found in its files.
fn site_workflow(repo: &Path) {
    let names: Vec<String> = fs::read_dir(repo).unwrap().filter_map(|e| e.unwrap().file_name().into_string().ok()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let plan = commonty_sites::detect::detect(&names, |n| fs::read_to_string(repo.join(n)).ok()).unwrap_or_else(|_| panic!("no site found in {names:?}"));
    print!("{}", commonty_sites::build::workflow(&plan, "main").unwrap());
}
/// Sends that workflow's job as a push does: with the action lock of a
/// repository in which nothing had to be fetched.
fn site_send(root: &Path, repo: &Path, image: &str) {
    let file = ".commonty/workflows/site.yml";
    let uses = commonty_ci_workflow::actions::all_of(&fs::read(repo.join(file)).unwrap()).unwrap();
    assert!(uses.is_empty(), "a site's build waits for actions to be fetched: {uses:?}");
    let lock = Lock::empty(key(4).verifying_key().to_bytes(), "site").sign(&key(3));
    private_send(root, repo, image, file, "build", Some(lock));
}
fn private_check(root: &Path, wanted: &str) -> Vec<u8> {
    let report: commonty_control_worker::jobs::JobReport = adapter::read_json(&root.join("report.json")).unwrap();
    let kept: ci::private::Kept = adapter::read_json(&root.join("kept.json")).unwrap();
    assert_eq!(report.state, "candidate");
    let store = space_store(root);
    let get = |name: &str| {
        let o = report.outputs.iter().find(|o| o.name == name).unwrap();
        ci::objects::get(&store, &o.object).unwrap()
    };
    let (output, log, artifacts) = ci::private::open_results(&kept, &get("result"), &get("log"), &get("artifacts")).unwrap();
    assert_eq!(output.verdict, Verdict::Verified);
    assert!(String::from_utf8_lossy(&log).contains("run_finished"));
    let mut archive = tar::Archive::new(&artifacts[..]);
    let found = archive.entries().unwrap().any(|e| e.unwrap().path().unwrap() == Path::new(wanted));
    assert!(found, "the job's artifact did not come back");
    // nothing in the store is readable: only ciphertext went through it
    let mut all = Vec::new();
    for e in walk(&root.join("store")) {
        all.extend(fs::read(e).unwrap());
    }
    assert!(!all.windows(19).any(|w| w == b"actual isolated job"));
    // the label's image, named by its hash
    println!("ran on {}", output.image);
    artifacts
}
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { out.extend(walk(&p)) } else { out.push(p) }
    }
    out
}
mod public;

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        // tests/ci/public-ci-vm
        [cmd, state] if cmd == "controller" => public::controller(&PathBuf::from(state)),
        [cmd, root, store, space, repo, account] if cmd == "public-send" => {
            public::send(&PathBuf::from(root), &PathBuf::from(store), space, &PathBuf::from(repo), account)
        }
        [cmd, root, store, space] if cmd == "public-check" => public::check(&PathBuf::from(root), &PathBuf::from(store), space),
        [cmd] if cmd == "pins" => println!(
            "{}",
            serde_json::json!({"fleet":hex::encode([6;32]),"controller":public(5),"controller_epoch":1,"authority":public(4),"minimum_policy_revision":1,"target":public(9)})
        ),
        [cmd, root, repo, image] if cmd == "prepare" => {
            prepare(&PathBuf::from(root), &PathBuf::from(repo), image)
        }
        [cmd, root] if cmd == "verify" => verify(&PathBuf::from(root)),
        [cmd, root, disk] if cmd == "read-output" => read_output(&PathBuf::from(root), &PathBuf::from(disk)),
        [cmd, root, repo, image] if cmd == "private-send" => {
            private_send(&PathBuf::from(root), &PathBuf::from(repo), image, ".commonty/workflows/check.yml", "test", None)
        }
        [cmd, root] if cmd == "private-check" => drop(private_check(&PathBuf::from(root), "proof/artifact.txt")),
        // tests/ci/site-ci-vm
        [cmd, repo] if cmd == "site-workflow" => site_workflow(&PathBuf::from(repo)),
        [cmd, root, repo, image] if cmd == "site-send" => site_send(&PathBuf::from(root), &PathBuf::from(repo), image),
        [cmd, root, tar] if cmd == "site-check" => {
            let made = private_check(&PathBuf::from(root), &format!("{}/index.html", commonty_sites::build::ARTIFACT));
            fs::write(tar, made).unwrap()
        }
        _ => panic!("test fixture: pins | prepare ROOT REPO IMAGE | verify ROOT"),
    }
}
