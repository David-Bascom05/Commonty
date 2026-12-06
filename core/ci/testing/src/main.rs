//! Test-only owner/controller fixture. Fixed signing keys never enter an
//! installed package. The execution side is the real installed CLI and QEMU.
use base64::{engine::general_purpose::STANDARD, Engine};
use commonty_accounts_worker::fleet::{
    authorization_bytes, Authorization, Quota, Target as Eligible,
};
use commonty_ci_client::{
    self as ci,
    start::{Evidence, Permit},
    transport::{self, Delivery, Stage},
    *,
};
use commonty_ci_executor::{adapter, host};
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
    let scope = commonty_control_worker::protocol::start_scope(a, &hash).unwrap();
    let mut scope_bytes = [0; 32];
    hex::decode_to_slice(scope, &mut scope_bytes).unwrap();
    let mut auth = Authorization {
        fleet: [6; 32],
        subject: key(3).verifying_key().to_bytes(),
        scope: scope_bytes,
        targets: vec![Eligible {
            box_key: key(9).verifying_key().to_bytes(),
            epoch: a.box_epoch,
            grant_digest: [0xaa; 32],
        }],
        policy_revision: 1,
        issued_at: now,
        expires_at: now + 30,
        nonce: [7; 32],
        quota: Some(Quota {
            bucket: [8; 32],
            period: 1,
            limit_minutes: 1000,
            reserved_minutes: 10,
            owner_only: true,
        }),
        signature: String::new(),
    };
    auth.signature = hex::encode(key(4).sign(&authorization_bytes(&auth)).to_bytes());
    let grant = sign_grant(
        &Grant {
            assignment: a.clone(),
            input_digest: hash.clone(),
            target_key: public(9),
            issued: now,
            expires: now + 30,
            eligibility_receipt: digest(&serde_json::to_vec(&auth).unwrap()),
        },
        &key(3),
    )
    .unwrap();
    let permit = Envelope {
        fleet: hex::encode([6; 32]),
        audience: public(3),
        sender: 0,
        epoch: 1,
        sequence: now,
        expires: now + 30,
        operation: "client-v2".into(),
        payload: serde_json::to_string(&Permit {
            assignment: a.id,
            execute,
            input: hash,
            authorization: auth,
        })
        .unwrap(),
        signature: String::new(),
    }
    .sign(&key(5))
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
        host::now().unwrap(),
    )
    .unwrap();
    raw("secure-stage", &sealed);
}
fn prepare(root: &Path, repo: &Path, image: &str) {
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
        &[0x11; 32],
    )
    .unwrap();
    let source_hash =
        commonty_ci_executor::guest::stream_hash(File::open(&source).unwrap()).unwrap();
    let input = Input {
        version: 1,
        job: "11".repeat(32),
        source: source_hash,
        revision,
        workflow: ".commonty/workflows/check.yml".into(),
        workflow_digest: digest(&fs::read(repo.join(".commonty/workflows/check.yml")).unwrap()),
        job_name: "test".into(),
        engine_revision: ENGINE_REV.into(),
        target: Target {
            os: Os::Linux,
            architecture: Architecture::X86_64,
            image: image.into(),
            entitlements: vec![],
        },
        requirements: ResourceRequest {
            cpu_millis: 1000,
            memory_bytes: 1536 * 1024 * 1024,
            scratch_bytes: 32 * 1024 * 1024 * 1024,
            named: vec![],
        },
        timeout_seconds: 300,
        private: true,
        deployment: false,
        fork: false,
        network: Network::None,
        effect: EffectClass::Pure,
        event: "push".into(),
        branch: "main".into(),
        secrets: vec![],
    };
    let manifest = ci::seal_input(
        &serde_json::to_vec(&sign_input(&input, &key(3)).unwrap()).unwrap(),
        &[12; 32],
        &input.job,
    )
    .unwrap();
    let assignment = JobAssignment {
        id: 1,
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
        budget_minutes: 5,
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
    let input = sign_input(&saved.input, &key(3)).unwrap();
    assert!(output.matches(
        &saved.assignment,
        &saved.input,
        &digest(&serde_json::to_vec(&input).unwrap())
    ));
    assert_eq!(output.verdict, Verdict::Verified);
    let artifacts = download(&saved, &output.artifacts);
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
    let log = download(&saved, &output.log);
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
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "pins" => println!(
            "{}",
            serde_json::json!({"fleet":hex::encode([6;32]),"controller":public(5),"controller_epoch":1,"authority":public(4),"minimum_policy_revision":1,"target":public(9)})
        ),
        [cmd, root, repo, image] if cmd == "prepare" => {
            prepare(&PathBuf::from(root), &PathBuf::from(repo), image)
        }
        [cmd, root] if cmd == "verify" => verify(&PathBuf::from(root)),
        _ => panic!("test fixture: pins | prepare ROOT REPO IMAGE | verify ROOT"),
    }
}
