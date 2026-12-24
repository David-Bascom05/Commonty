//! commonty-ci-public-fixture: a public job end to end (docs/design/ci.md, Carrying a public job), for
//! tests/ci/public-ci-vm: the controller (the real engine and a real names
//! log, served on /v2/client), and the device (the client library: the
//! input signed by the device, submitted, placed, both permits, the
//! deliveries sealed to the placed box and put in the device's space on it,
//! the notice; then the results read back, opened, and the box's check).
use commonty_ci_client::{self as ci, digest, public::Made, Architecture, Input, Network, Os, Target, Verdict, ENGINE_REV};
use commonty_control_worker::{
    authority::{Challenge, ClientRequest},
    contracts::*,
    engine::{Config, Engine},
    protocol::{EffectClass, JobAssignment, ResourceRequest},
    scheduler::{Lifecycle, Node, Service},
    wire::Envelope,
};
use ed25519_dalek::{Signer, SigningKey};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
};

const URL: &str = "http://127.0.0.1:8790";
const RELEASE: &str = "7777777777777777777777777777777777777777777777777777777777777777";

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}
fn public(n: u8) -> String {
    hex::encode(key(n).verifying_key().as_bytes())
}
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

fn contract() -> ServiceContract {
    ServiceContract {
        schema: 2,
        id: commonty_control_worker::protocol::CI_SERVICE,
        adapter: Adapter::Ci,
        mode: Mode::Job,
        // what the box gives CI, as the box's release installs it
        resources: ResourceRequest { cpu_millis: 2000, memory_bytes: 4 << 30, scratch_bytes: 64 << 30, named: vec![] },
        architectures: vec!["x86_64".into()],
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

/// The names log: "ann", whose device is key 3 (the device fixture's)
fn names(fleet: [u8; 32]) -> (commonty_accounts_wire::state::State, u64, String) {
    use commonty_accounts_local::Local;
    use commonty_accounts::{Speaker, Users};
    use commonty_accounts_core::log::{Action, Entry};
    use commonty_accounts_wire::wire::{Act, SSH_NAMESPACE};
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let admins = vec![admin.public_key().to_openssh().unwrap()];
    let local = Local::new(commonty_accounts_worker::service::Service::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = now();
    let u = Users::new(Box::new(local), fleet, admins);
    let st = u.state().unwrap();
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(Speaker::public(&key(200))), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], serde_json::json!({})).unwrap();
    let account = u.sign_up(&key(200), "ann", &key(201), &key(3), None).unwrap();
    (u.state().unwrap(), u.records().len() as u64, hex::encode(account))
}

/// The controller, on 127.0.0.1:8790: one box (key 9) in placement, never
/// claimed; the account's id written to STATE/account
fn controller(state: &Path) {
    fs::create_dir_all(state).unwrap();
    let fleet = [6u8; 32];
    let (accounts, count, account) = names(fleet);
    fs::write(state.join("account"), &account).unwrap();
    let config = Config { fleet: hex::encode(fleet), controller: public(5), epoch: 1 };
    let t = now();
    let mut e = Engine::new(1, t).unwrap();
    e.state.recovery_until = t;
    e.state.authority_until = u64::MAX;
    let c = contract();
    c.validate().unwrap();
    let id = c.id;
    e.state.services.insert(id, Service {
        contract: c, digest: "44".repeat(32), release: RELEASE.into(), release_counter: 1, desired: 1, demand: 0,
        window_start: t, window_count: 0, low_since: None, paused: false, bounds: None,
    });
    let big = ResourceRequest { cpu_millis: 4000, memory_bytes: 8 << 30, scratch_bytes: 64 << 30, named: vec![] };
    e.state.nodes.insert(1, Node {
        id: 1, epoch: 2, key: public(9), name: "box".into(), endpoint: None, origins: BTreeMap::new(),
        legacy_home: Default::default(), architecture: "x86_64".into(), capabilities: vec!["ci-image:nixos".into()],
        capacity: big.clone(), headroom: ResourceRequest { cpu_millis: 0, memory_bytes: 0, scratch_bytes: 0, named: vec![] },
        installed: BTreeMap::from([(id, "44".repeat(32))]), release: RELEASE.into(), release_counter: 1,
        lifecycle: Lifecycle::Active, sequence: 0, seen: t, admission_backoff: 0, observed: Default::default(),
        report_minute: 0, reports: 0,
    });
    let listener = std::net::TcpListener::bind("127.0.0.1:8790").unwrap();
    println!("controller ready");
    std::io::stdout().flush().unwrap();
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        eprintln!("controller: a connection");
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        let mut length = 0usize;
        loop {
            let mut h = String::new();
            if reader.read_line(&mut h).is_err() || h == "\r\n" || h.is_empty() {
                break;
            }
            if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                length = v.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; length.min(1 << 20)];
        if reader.read_exact(&mut body).is_err() {
            continue;
        }
        let (code, out) = if line.starts_with("POST /v2/client ") {
            let at = now();
            for n in e.state.nodes.values_mut() {
                n.seen = at;
            }
            match serde_json::from_slice::<ClientRequest>(&body) {
                Ok(req) => match e.client(&config, &req, Some((&accounts, count)), &format!("net{}", e.challenges.counter), at, &key(5)) {
                    Ok(reply) => {
                        eprintln!("controller: {} ok", req.operation);
                        (200, serde_json::to_vec(&reply).unwrap())
                    }
                    Err(why) => {
                        eprintln!("controller: {} refused: {why}", req.operation);
                        (400, why.into_bytes())
                    }
                },
                Err(_) => (400, b"request encoding".to_vec()),
            }
        } else {
            (404, b"not found".to_vec())
        };
        let _ = write!(stream, "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", out.len());
        let _ = stream.write_all(&out);
    }
}

/// One signed client request under a fresh challenge: the controller's reply
fn call(op: &str, payload: String) -> Envelope {
    let fleet = hex::encode([6u8; 32]);
    let sign = |nonce: String, op: &str, payload: String| {
        let mut r = ClientRequest { subject: public(3), nonce, expires: now() + 25, operation: op.into(), payload, signature: String::new() };
        r.signature = hex::encode(key(3).sign(&r.bytes(&fleet).unwrap()).to_bytes());
        r
    };
    let post = |r: &ClientRequest| -> Envelope {
        let mut res = ureq::post(format!("{URL}/v2/client")).config().http_status_as_error(false).build()
            .send(serde_json::to_vec(r).unwrap()).unwrap();
        let status = res.status().as_u16();
        let body = res.body_mut().read_to_vec().unwrap();
        assert_eq!(status, 200, "{op}: {}", String::from_utf8_lossy(&body));
        let reply: Envelope = serde_json::from_slice(&body).unwrap();
        reply.verify(&public(5), &fleet, &public(3), now()).unwrap();
        reply
    };
    let ch: Challenge = serde_json::from_str(&post(&sign(hex::encode([now() as u8; 32]), "challenge", "null".into())).payload).unwrap();
    post(&sign(ch.nonce, op, payload))
}

fn store(store: &Path, space: &str) -> commonty_storage::boxes::Scoped {
    let space: [u8; 32] = hex::decode(space).unwrap().try_into().unwrap();
    let dir = commonty_storage::boxes::DirStore::open(store).unwrap();
    commonty_storage::boxes::Scoped::new(std::sync::Arc::new(dir), &space)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Sent {
    made: Made,
    assignment: JobAssignment,
    commit: String,
}

/// The device: the job made, submitted, sent once placed
fn send(root: &Path, at: &Path, space: &str, repo_dir: &Path, account: &str) {
    fs::create_dir_all(root).unwrap();
    let out = std::process::Command::new("git").arg("-C").arg(repo_dir).args(["rev-parse", "HEAD"]).output().unwrap();
    let commit = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let workflow = fs::read(repo_dir.join(".commonty/workflows/check.yml")).unwrap();
    let context = commonty_ci_workflow::context::Context {
        github: serde_json::json!({ "repository": "ann/demo", "event_name": "push", "sha": commit, "ref": "refs/heads/main" }),
        env: BTreeMap::new(),
        origin: "https://git.commonty.org/ann/demo.git".into(),
        actor: "ann".into(),
        tag: None,
        base_branch: None,
        activity: None,
        changed: None,
    };
    let input = Input {
        version: 1, job: String::new(), source: String::new(), revision: commit.clone(),
        workflow: ".commonty/workflows/check.yml".into(), workflow_digest: digest(&workflow), job_name: "test".into(),
        engine_revision: ENGINE_REV.into(),
        target: Target { os: Os::Linux, architecture: Architecture::X86_64, image: "nixos".into(), entitlements: vec![] },
        requirements: ResourceRequest { cpu_millis: 1000, memory_bytes: 1536 << 20, scratch_bytes: 32 << 30, named: vec![] },
        timeout_seconds: 300, private: false, deployment: false, fork: false,
        network: Network::None, effect: EffectClass::Pure, event: "push".into(), branch: "main".into(),
        secrets: vec![], context: Some(context), actions: None, resolved: None, cache: None,
    };
    let made = Made::new(input, &key(3)).unwrap();
    let submission = commonty_control_worker::protocol::JobSubmission {
        id: made.job.clone(), service: commonty_control_worker::protocol::CI_SERVICE, manifest: made.manifest_digest(),
        architecture: Some(made.input.architecture()), capabilities: made.input.capabilities(),
        requirements: made.input.requirements.clone(), effect: made.input.effect, account: account.into(), minutes: 10, needs: vec![],
    };
    call("submit", serde_json::to_string(&submission).unwrap());
    let placed: serde_json::Value = serde_json::from_str(&call("job-placed", serde_json::to_string(&made.job).unwrap()).payload).unwrap();
    let assignment: JobAssignment = serde_json::from_value(placed["assignment"].clone()).expect("placed");
    assert_eq!(placed["box_key"], public(9).as_str());
    assert_eq!(placed["name"], "box");
    let transport: serde_json::Value = serde_json::from_str(placed["transport"].as_str().expect("the box published its CI key")).unwrap();
    let info: ci::transport::TransportInfo = serde_json::from_value(transport["info"].clone()).unwrap();
    let input = made.input_digest().unwrap();
    let permit = |op: &str| call(op, serde_json::json!({ "assignment": assignment.id, "execute": op == "start", "input": input, "scope": "" }).to_string());
    let (prepare, start) = (permit("prepare"), permit("start"));
    let pins = ci::start::Pins { fleet: hex::encode([6u8; 32]), controller: public(5), controller_epoch: 1, target: public(9) };
    let deliveries = made.deliveries(&assignment, &prepare, &start, &key(3), &info, &pins, now()).unwrap();
    let delivery = ci::objects::put(&[&store(at, space)], &deliveries).unwrap();
    let check = commonty_ci_workflow::checks::Assignment {
        repository: "ann/demo".into(), commit: commit.clone(), workflow: ".commonty/workflows/check.yml".into(),
        name: "test".into(), run_id: 1, attempt: 1, runner: public(9), issued: now(), assigner: String::new(), sig: String::new(),
    }
    .sign(&key(3))
    .unwrap();
    let notice = commonty_control_worker::jobs::PublicNotice {
        job: made.job.clone(), box_key: public(9), space: space.into(), delivery, repo: "demo".into(), commit: commit.clone(),
        assignment: serde_json::json!({ "assignment": check, "event": "push" }).to_string(), source: None, sent: 0,
    };
    call("job-public", serde_json::to_string(&notice).unwrap());
    fs::write(root.join("sent.json"), serde_json::to_vec(&Sent { made, assignment, commit }).unwrap()).unwrap();
}

/// The device again: the box's report, its results read back and opened,
/// and the box's check of the run
fn check(root: &Path, at: &Path, space: &str) {
    let sent: Sent = serde_json::from_slice(&fs::read(root.join("sent.json")).unwrap()).unwrap();
    let placed: serde_json::Value = serde_json::from_str(&call("job-placed", serde_json::to_string(&sent.made.job).unwrap()).payload).unwrap();
    let report: commonty_control_worker::jobs::JobReport = serde_json::from_value(placed["report"].clone()).expect("a report");
    assert_eq!(report.state, "candidate");
    let s = store(at, space);
    let get = |name: &str| {
        let o = report.outputs.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no {name}"));
        ci::objects::get(&s, &o.object).unwrap()
    };
    let (output, log, _) = ci::private::open_results(&sent.made.kept(&sent.assignment), &get("result"), &get("log"), &get("artifacts")).unwrap();
    assert_eq!(output.verdict, Verdict::Verified);
    assert!(String::from_utf8_lossy(&log).contains("run_finished"), "{}", String::from_utf8_lossy(&log));
    let check: commonty_ci_workflow::checks::Check = serde_json::from_slice(&get("check")).unwrap();
    assert!(check.signatures_hold());
    assert_eq!((check.assignment.runner.as_str(), check.assignment.commit.as_str()), (public(9).as_str(), sent.commit.as_str()));
    assert_eq!(check.conclusion, commonty_ci_workflow::checks::Conclusion::Success);
    println!("checked {}", output.image);
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, state] if cmd == "controller" => controller(Path::new(state)),
        [cmd, root, store, space, repo, account] if cmd == "public-send" => {
            send(Path::new(root), Path::new(store), space, Path::new(repo), account)
        }
        [cmd, root, store, space] if cmd == "public-check" => check(Path::new(root), Path::new(store), space),
        _ => panic!("test fixture: controller STATE | public-send ROOT STORE SPACE REPO ACCOUNT | public-check ROOT STORE SPACE"),
    }
}
