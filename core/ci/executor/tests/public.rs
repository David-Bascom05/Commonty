// A public job's source (docs/design/ci.md, Carrying a public job): staged
// under the controller's permit with no sealed source, its bundle handed in
// by the box's agent for that commit only, and only before it runs.
use commonty_ci_client::start::{Evidence, Permit, Pins};
use commonty_ci_client::transport::{self as wire, Delivery, Stage, TransportInfo};
use commonty_ci_client::{digest, sign_grant, sign_input, Architecture, Grant, Input, Network, Os, Target, ENGINE_REV};
use commonty_ci_executor::{adapter, transport, vm, AttemptStore, AuthorizedInput};
use commonty_control_worker::protocol::{EffectClass, JobAssignment, ResourceRequest};
use commonty_control_worker::wire::Envelope;
use ed25519_dalek::{Signer, SigningKey};
use std::collections::BTreeMap;

fn input(source: &str, private: bool) -> Input {
    Input {
        version: 1,
        job: "11".repeat(32),
        source: source.into(),
        revision: "33".repeat(20),
        workflow: ".commonty/workflows/check.yml".into(),
        workflow_digest: "44".repeat(32),
        job_name: "test".into(),
        engine_revision: ENGINE_REV.into(),
        target: Target { os: Os::Linux, architecture: Architecture::X86_64, image: "55".repeat(32), entitlements: vec![] },
        requirements: ResourceRequest { cpu_millis: 1000, memory_bytes: 512 << 20, scratch_bytes: 1 << 30, named: vec![] },
        timeout_seconds: 60,
        private,
        deployment: false,
        fork: false,
        network: Network::None,
        effect: EffectClass::Pure,
        event: "push".into(),
        branch: "main".into(),
        secrets: vec![],
        context: None,
        actions: None,
        resolved: None, cache: None,
    }
}

#[test]
fn a_git_source_is_public_only_and_names_its_own_revision() {
    let key = SigningKey::from_bytes(&[3; 32]);
    let git = format!("git:{}", "33".repeat(20));
    assert!(sign_input(&input(&git, false), &key).is_ok());
    // a private job's source is always sealed
    assert!(sign_input(&input(&git, true), &key).is_err());
    // another commit than the revision, or no commit
    assert!(sign_input(&input(&format!("git:{}", "34".repeat(20)), false), &key).is_err());
    assert!(sign_input(&input("git:", false), &key).is_err());
}

#[test]
fn a_public_job_takes_the_box_bundle_of_its_commit_before_it_runs() {
    let key = SigningKey::from_bytes(&[3; 32]);
    let controller = SigningKey::from_bytes(&[5; 32]);
    let box9 = SigningKey::from_bytes(&[9; 32]);
    let i = input(&format!("git:{}", "33".repeat(20)), false);
    let signed = sign_input(&i, &key).unwrap();
    let bytes = serde_json::to_vec(&signed).unwrap();
    let manifest = commonty_ci_client::seal_input(&bytes, &[12; 32], &i.job).unwrap();
    let assignment = JobAssignment {
        id: 1, job: i.job.clone(), attempt: 1, generation: 3, box_id: 5, box_epoch: 2,
        contract: "66".repeat(32), release: "77".repeat(32), manifest: digest(&manifest),
        architecture: Some(i.architecture()), capabilities: i.capabilities(), requirements: i.requirements.clone(),
        grants: vec![commonty_control_worker::authority::public_grant()], effect: i.effect, checkpoint: None,
        budget_minutes: 1, subject: hex::encode(key.verifying_key().as_bytes()),
    };
    let pins = Pins {
        fleet: hex::encode([6; 32]),
        controller: hex::encode(controller.verifying_key().as_bytes()),
        controller_epoch: 1,
        target: hex::encode(box9.verifying_key().as_bytes()),
    };
    let now = commonty_ci_executor::host::now().unwrap();
    let evidence = |execute: bool| {
        let permit = Envelope {
            fleet: pins.fleet.clone(), audience: assignment.subject.clone(), sender: 0, epoch: 1, sequence: 1,
            expires: now + 60, operation: "client-v2".into(),
            payload: serde_json::to_string(&Permit {
                execute, assignment: 1, input: digest(&bytes),
                scope: commonty_control_worker::protocol::start_scope(&assignment, &digest(&bytes)).unwrap(),
                target: None, box_epoch: None, sequence: None,
            }).unwrap(),
            signature: String::new(),
        }.sign(&controller).unwrap();
        let grant = sign_grant(&Grant {
            assignment: assignment.clone(), input_digest: digest(&bytes), target_key: pins.target.clone(),
            issued: now, expires: now + 60, eligibility_receipt: digest(permit.payload.as_bytes()),
        }, &key).unwrap();
        Evidence { permit, input: signed.clone(), grant }
    };
    // the controller's permit, no owner: a public job
    assert!(AuthorizedInput::verify(&evidence(true), &assignment, &pins, None, now).is_ok());
    let dir = tempfile::tempdir().unwrap();
    let config = adapter::Config {
        spool: dir.path().join("spool"),
        private_dir: dir.path().join("private"),
        runtime: dir.path().join("runtime"),
        target_key: pins.target.clone(),
        start_pins: pins.clone(),
        installed: vm::Installed {
            qemu: "/not-invoked".into(), qemu_img: "/not-invoked".into(),
            images: BTreeMap::from([(i.target.image.clone(), vm::Image {
                path: "/installed".into(), os: Os::Linux, architecture: Architecture::X86_64, firmware: None,
                virtual_size: 512, name: None, previous: false, engines: commonty_vmm::qemu_only(),
            })]),
            host_os: Os::Linux, host_architecture: Architecture::X86_64, apple_hardware: false, nested_virtualization: true,
            maximum_cpu_millis: 1000, maximum_memory_bytes: 1 << 30, maximum_scratch_bytes: 1 << 30, windows: None, cloud_hypervisor: None, engines: Default::default(),
        },
        systemd_run: "/not-invoked".into(), systemctl: "/not-invoked".into(), executable: "/not-invoked".into(),
        user: "ci".into(), installed_dir: None, zfs: None, disks: None, caches: None, jobs_at_once: None,
    };
    transport::initialize(&config).unwrap();
    let mut info = TransportInfo {
        fleet: pins.fleet.clone(), box_key: pins.target.clone(), box_epoch: 2, release: assignment.release.clone(),
        encryption_key: transport::info(&config).unwrap().encryption_key, protocol: 1, signature: String::new(),
    };
    info.signature = hex::encode(box9.sign(&info.bytes().unwrap()).to_bytes());
    let seal = |execute: bool, length: u64| {
        let d = Delivery {
            assignment: assignment.clone(),
            stage: Stage {
                manifest: manifest.clone(), manifest_key: [12; 32], evidence: evidence(execute),
                source_length: length, source_key: [0; 32], output_key: [11; 32], secrets: vec![],
            },
        };
        wire::seal(&d, &key, &info, &pins, None, now).unwrap()
    };
    let prepare = seal(false, 0);
    // the signed input is carried once, in the manifest: base64, no number arrays
    assert!(prepare.len() < 12_000, "{}", prepare.len());
    let req = adapter::Request { assignment: assignment.clone(), subject: assignment.subject.clone(), action: adapter::Action::Ensure };
    adapter::reconcile(&config, &req).unwrap();
    // sealed bytes are never named for a git source
    assert!(transport::stage(&config, &seal(false, 100), now).is_err());
    let staged = transport::stage(&config, &prepare, now).unwrap();
    assert_eq!(staged.source, format!("git:{}", "33".repeat(20)));
    // the job's own words, for the box's check
    let words = staged.public.as_ref().unwrap();
    assert_eq!((words.revision.as_str(), words.workflow.as_str(), words.job_name.as_str(), words.event.as_str()), ("33".repeat(20).as_str(), ".commonty/workflows/check.yml", "test", "push"));
    let bundle = dir.path().join("made.bundle");
    std::fs::write(&bundle, b"a git bundle").unwrap();
    let hand = |commit: String, path: &std::path::Path| {
        transport::local_bundle(&config, &transport::Bundle { attempt: staged.id.clone(), commit, path: path.into() }, now)
    };
    // only the commit the attempt was staged for, and a real file
    assert!(hand("34".repeat(20), &bundle).is_err());
    assert!(hand("33".repeat(20), &dir.path().join("missing")).is_err());
    assert!(hand("33".repeat(20), &bundle).unwrap().complete);
    assert_eq!(std::fs::read(transport::bundle_path(&config, &staged.id)).unwrap(), b"a git bundle");
    // no sealed chunks for it
    let chunk = commonty_ci_client::transport::Chunk { attempt: staged.id.clone(), offset: 0, bytes: "YQ==".into(), expires: now + 10, signature: String::new() };
    assert!(transport::store_local(&config, &chunk, now).is_err());
    // the start delivery keeps the bundle the box made
    transport::stage(&config, &seal(true, 0), now).unwrap();
    assert!(hand("33".repeat(20), &bundle).is_ok());
    // once it runs, no bundle replaces it
    let authorized = AuthorizedInput::verify(&evidence(true), &assignment, &pins, None, now).unwrap();
    let mut store = AttemptStore::open(&config.spool, &authorized).unwrap();
    store.start(&authorized, &"55".repeat(32), now).unwrap();
    assert!(hand("33".repeat(20), &bundle).is_err());
}
