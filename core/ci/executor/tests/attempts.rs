use commonty_ci_client::start::{Evidence, Permit, Pins};
use commonty_ci_client::{
    digest, sign_grant, sign_input, Architecture, Grant, Input, Network, Os, Output, Target,
    Verdict, ENGINE_REV,
};
use commonty_ci_executor::{AttemptStore, AuthorizedInput, State};
use commonty_control_worker::protocol::{EffectClass, JobAssignment, ResourceRequest};
use commonty_control_worker::wire::Envelope;
use ed25519_dalek::{Signer, SigningKey};

fn fixture() -> (AuthorizedInput, SigningKey) {
    let (authorized, key, _, _, _, _) = fixture_data("22".repeat(32));
    (authorized, key)
}
fn fixture_data(
    source: String,
) -> (
    AuthorizedInput,
    SigningKey,
    Evidence,
    JobAssignment,
    Pins,
    Vec<u8>,
) {
    let key = SigningKey::from_bytes(&[3; 32]);
    let input = Input {
        version: 1,
        job: "11".repeat(32),
        source,
        revision: "33".repeat(20),
        workflow: ".commonty/workflows/check.yml".into(),
        workflow_digest: "44".repeat(32),
        job_name: "test".into(),
        engine_revision: ENGINE_REV.into(),
        target: Target {
            os: Os::Linux,
            architecture: Architecture::X86_64,
            image: "55".repeat(32),
            entitlements: vec![],
        },
        requirements: ResourceRequest {
            cpu_millis: 1000,
            memory_bytes: 512 * 1024 * 1024,
            scratch_bytes: 1024 * 1024 * 1024,
            named: vec![],
        },
        timeout_seconds: 60,
        private: true,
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
    };
    let signed = sign_input(&input, &key).unwrap();
    let bytes = serde_json::to_vec(&signed).unwrap();
    let manifest = commonty_ci_client::seal_input(&bytes, &[12; 32], &input.job).unwrap();
    let assignment = JobAssignment {
        id: 1,
        job: input.job.clone(),
        attempt: 1,
        generation: 3,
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
        budget_minutes: 1,
        subject: hex::encode(key.verifying_key().as_bytes()),
    };
    // a private job: the permit is signed by the box's owner, whose key the
    // box learned when it joined
    let owner = SigningKey::from_bytes(&[4; 32]);
    let controller = SigningKey::from_bytes(&[5; 32]);
    let scope = commonty_control_worker::protocol::start_scope(&assignment, &digest(&bytes)).unwrap();
    let box9 = hex::encode(SigningKey::from_bytes(&[9; 32]).verifying_key().as_bytes());
    let permit_for = |signer: &SigningKey, operation: &str, target: &str, sequence: u64| {
        Envelope {
            fleet: hex::encode([6; 32]),
            audience: assignment.subject.clone(),
            sender: 0,
            epoch: 1,
            sequence: 1,
            expires: 130,
            operation: operation.into(),
            payload: serde_json::to_string(&Permit {
                execute: true,
                assignment: assignment.id,
                input: digest(&bytes),
                scope: scope.clone(),
                target: Some(target.into()),
                box_epoch: Some(assignment.box_epoch),
                sequence: Some(sequence),
            })
            .unwrap(),
            signature: String::new(),
        }
        .sign(signer)
        .unwrap()
    };
    let permit_with = |signer: &SigningKey, operation: &str| permit_for(signer, operation, &box9, 7);
    let permit = permit_with(&owner, "owner-direct");
    let grant = sign_grant(
        &Grant {
            assignment: assignment.clone(),
            input_digest: digest(&bytes),
            target_key: hex::encode(SigningKey::from_bytes(&[9; 32]).verifying_key().as_bytes()),
            issued: 100,
            expires: 130,
            eligibility_receipt: digest(permit.payload.as_bytes()),
        },
        &key,
    )
    .unwrap();
    let evidence = Evidence {
        permit: permit.clone(),
        input: signed.clone(),
        grant: grant.clone(),
    };
    let pins = Pins {
        fleet: hex::encode([6; 32]),
        controller: hex::encode(controller.verifying_key().as_bytes()),
        controller_epoch: 1,
        target: hex::encode(SigningKey::from_bytes(&[9; 32]).verifying_key().as_bytes()),
    };
    let owner_key = Some(hex::encode(owner.verifying_key().as_bytes()));
    let authorized = AuthorizedInput::verify(&evidence, &assignment, &pins, owner_key.clone(), 115).unwrap();
    let mut wrong = pins.clone();
    wrong.target = "ab".repeat(32);
    assert!(AuthorizedInput::verify(&evidence, &assignment, &wrong, owner_key.clone(), 115).is_err());
    assert!(AuthorizedInput::verify(&evidence, &assignment, &pins, owner_key.clone(), 130).is_err());
    // another owner's key, or none, does not open a private job
    assert!(AuthorizedInput::verify(&evidence, &assignment, &pins, Some("cd".repeat(32)), 115).is_err());
    assert!(AuthorizedInput::verify(&evidence, &assignment, &pins, None, 115).is_err());
    // the controller places public jobs only: its permit cannot run private code
    let placed = Evidence { permit: permit_with(&controller, "client-v2"), input: signed.clone(), grant: grant.clone() };
    assert!(AuthorizedInput::verify(&placed, &assignment, &pins, owner_key.clone(), 115).is_err());
    // an owner permit for another box does not run here
    let elsewhere = Evidence { permit: permit_for(&owner, "owner-direct", &"ab".repeat(32), 7), input: signed, grant };
    assert!(AuthorizedInput::verify(&elsewhere, &assignment, &pins, owner_key, 115).is_err());
    (authorized, key, evidence, assignment, pins, manifest)
}

fn output(store: &AttemptStore, input: &AuthorizedInput) -> Output {
    let journal = store.journal();
    let a = &journal.assignment;
    Output {
        job: a.job.clone(),
        assignment: a.id,
        attempt: a.attempt,
        generation: a.generation,
        box_epoch: a.box_epoch,
        input_digest: journal.input_digest.clone(),
        target: input.input().target.clone(),
        image: input.input().target.image.clone(),
        engine_revision: ENGINE_REV.into(),
        verdict: Verdict::Verified,
        artifacts: "bb".repeat(32),
        log: "cc".repeat(32),
    }
}

#[test]
fn process_loss_never_reexecutes_the_same_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let (input, _) = fixture();
    {
        let mut store = AttemptStore::open(dir.path(), &input).unwrap();
        assert!(AttemptStore::open(dir.path(), &input).is_err());
        store.start(&input, &"55".repeat(32), 115).unwrap();
    }
    let mut recovered = AttemptStore::open(dir.path(), &input).unwrap();
    assert_eq!(recovered.journal().state, State::Unknown);
    assert!(recovered.start(&input, &"55".repeat(32), 115).is_err());
    assert!(recovered
        .candidate(output(&recovered, &input), &input)
        .is_err());
}

#[test]
fn candidate_survives_restart_and_requires_matching_approval() {
    let dir = tempfile::tempdir().unwrap();
    let (input, key) = fixture();
    let candidate;
    {
        let mut store = AttemptStore::open(dir.path(), &input).unwrap();
        store.start(&input, &"55".repeat(32), 115).unwrap();
        candidate = output(&store, &input);
        store.candidate(candidate.clone(), &input).unwrap();
    }
    let mut store = AttemptStore::open(dir.path(), &input).unwrap();
    assert_eq!(store.journal().state, State::Candidate);
    assert_eq!(store.journal().output.as_ref(), Some(&candidate));
    assert!(store.start(&input, &"55".repeat(32), 115).is_err());
    let mut wrong = candidate.clone();
    wrong.artifacts = "dd".repeat(32);
    let signed = commonty_ci_client::sign_approval(&wrong, &key).unwrap();
    assert!(store.accepted(&signed, &key.verifying_key()).is_err());
    let signed = commonty_ci_client::sign_approval(&candidate, &key).unwrap();
    store.accepted(&signed, &key.verifying_key()).unwrap();
    assert!(store.accepted(&signed, &key.verifying_key()).is_err());
    assert_eq!(store.journal().state, State::Accepted);
}

#[test]
fn stale_attempt_and_wrong_os_cannot_be_reported_as_candidate() {
    let dir = tempfile::tempdir().unwrap();
    let (input, _) = fixture();
    let mut store = AttemptStore::open(dir.path(), &input).unwrap();
    store.start(&input, &"55".repeat(32), 115).unwrap();
    let mut wrong = output(&store, &input);
    wrong.attempt += 1;
    assert!(store.candidate(wrong, &input).is_err());
    let mut wrong = output(&store, &input);
    wrong.target.os = Os::Windows;
    assert!(store.candidate(wrong, &input).is_err());
}

// the image in the result is the one the host chose and recorded at the
// start, whatever the guest reports
#[test]
fn a_guest_naming_another_image_than_the_host_chose_is_not_a_candidate() {
    let dir = tempfile::tempdir().unwrap();
    let (input, _) = fixture();
    let mut store = AttemptStore::open(dir.path(), &input).unwrap();
    assert!(store.start(&input, "commonty", 115).is_err(), "an attempt starts on a hash, never a label");
    store.start(&input, &"55".repeat(32), 115).unwrap();
    assert_eq!(store.journal().image.as_deref(), Some("55".repeat(32).as_str()));
    let mut lying = output(&store, &input);
    lying.image = "56".repeat(32);
    assert!(store.candidate(lying, &input).is_err());
    store.candidate(output(&store, &input), &input).unwrap();
}

#[test]
fn genuine_failure_is_terminal_without_becoming_a_pass() {
    let dir = tempfile::tempdir().unwrap();
    let (input, key) = fixture();
    let mut store = AttemptStore::open(dir.path(), &input).unwrap();
    store.start(&input, &"55".repeat(32), 115).unwrap();
    let mut failed = output(&store, &input);
    failed.verdict = Verdict::Failed;
    store.candidate(failed.clone(), &input).unwrap();
    let signed = commonty_ci_client::sign_approval(&failed, &key).unwrap();
    store.accepted(&signed, &key.verifying_key()).unwrap();
    assert_eq!(store.journal().state, State::Accepted);
    assert_eq!(
        store.journal().output.as_ref().unwrap().verdict,
        Verdict::Failed
    );
}

#[cfg(unix)]
// A script to run, written by a child process: were this process to hold it open
// for writing, another test's spawn could inherit that for a moment, and running
// the script then fails ("Text file busy").
#[cfg(unix)]
fn program(path: &std::path::Path, body: &str) {
    use std::{io::Write, process::{Command, Stdio}};
    let mut sh = Command::new("/bin/sh")
        .args(["-c", "cat >\"$1\" && chmod 700 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    sh.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
    assert!(sh.wait().unwrap().success());
}

#[test]
fn status_recovers_a_dead_unit_without_mutating_a_live_supervisor() {
    use commonty_ci_executor::{adapter, vm};
    use std::collections::BTreeMap;
    let dir = tempfile::tempdir().unwrap();
    let (input, _) = fixture();
    let script = dir.path().join("systemctl");
    program(
        &script,
        "#!/bin/sh\ncase \"$1\" in show) echo inactive;; stop) exit 5;; *) exit 99;; esac\n",
    );
    let config = adapter::Config {
        spool: dir.path().join("spool"),
        private_dir: dir.path().join("private"),
        runtime: dir.path().join("runtime"),
        target_key: hex::encode(SigningKey::from_bytes(&[9; 32]).verifying_key().as_bytes()),
        start_pins: Pins {
            fleet: "66".repeat(32),
            controller: "77".repeat(32),
            controller_epoch: 1,
            target: hex::encode(SigningKey::from_bytes(&[9; 32]).verifying_key().as_bytes()),
        },
        installed: vm::Installed {
            qemu: "/nonexistent".into(),
            qemu_img: "/nonexistent".into(),
            images: BTreeMap::new(),
            host_os: Os::Linux,
            host_architecture: Architecture::X86_64,
            apple_hardware: false, nested_virtualization: true,
            maximum_cpu_millis: 1000,
            maximum_memory_bytes: 1 << 30,
            maximum_scratch_bytes: 1 << 30, windows: None, cloud_hypervisor: None, engines: Default::default(),
        },
        systemd_run: "/nonexistent".into(),
        systemctl: script,
        executable: "/nonexistent".into(),
        user: "ci".into(),
        installed_dir: None, zfs: None, disks: None, caches: None, jobs_at_once: None,
    };
    let mut store = AttemptStore::open(&config.spool, &input).unwrap();
    store.start(&input, &"55".repeat(32), 115).unwrap();
    let a = store.journal().assignment.clone();
    let mut request = adapter::Request {
        subject: a.subject.clone(),
        assignment: a,
        action: adapter::Action::Status,
    };
    // the end of its log so far, one of it half written, and another attempt's
    let live = adapter::live_log(&config, &adapter::id(&request.assignment));
    let (partial, other) = (live.with_extension("live-partial"), adapter::live_log(&config, "other"));
    for file in [&live, &partial, &other] {
        std::fs::write(file, b"sealed").unwrap();
    }
    // Even with a stale/inactive unit observation the process lock is decisive.
    assert_eq!(
        adapter::reconcile(&config, &request).unwrap().state,
        "running"
    );
    assert!(live.exists() && partial.exists());
    drop(store);
    assert_eq!(
        adapter::reconcile(&config, &request).unwrap().state,
        "unknown"
    );
    assert!(!live.exists() && !partial.exists() && other.exists());
    request.action = adapter::Action::Ensure;
    assert_eq!(
        adapter::reconcile(&config, &request).unwrap().state,
        "unknown"
    );
    request.action = adapter::Action::Cancel;
    assert_eq!(
        adapter::reconcile(&config, &request).unwrap().state,
        "unknown"
    );
    // Cancelling an unstarted, absent unit is a completed cancellation.
    request.assignment.id += 1;
    assert_eq!(
        adapter::reconcile(&config, &request).unwrap().state,
        "cancelled"
    );
}

#[test]
fn delivery_and_chunks_are_bound_to_the_assigned_subject_and_exact_bytes() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use commonty_ci_client::transport::{self as wire, Chunk, Delivery, Stage, TransportInfo};
    use commonty_ci_executor::{adapter, transport, vm};
    use std::{collections::BTreeMap, fs};
    let bytes = b"encrypted source fixture";
    let (input, key, evidence, assignment, pins, manifest) = fixture_data(digest(bytes));
    let dir = tempfile::tempdir().unwrap();
    let config = adapter::Config {
        spool: dir.path().join("spool"),
        private_dir: dir.path().join("private"),
        runtime: dir.path().join("runtime"),
        target_key: pins.target.clone(),
        start_pins: pins.clone(),
        installed: vm::Installed {
            qemu: "/not-invoked".into(),
            qemu_img: "/not-invoked".into(),
            images: BTreeMap::from([(
                input.input().target.image.clone(),
                vm::Image {
                    path: "/installed".into(),
                    os: Os::Linux,
                    architecture: Architecture::X86_64,
                    firmware: None,
                    virtual_size: 512,
                    name: None,
                    previous: false,
                    engines: commonty_vmm::qemu_only(),
                },
            )]),
            host_os: Os::Linux,
            host_architecture: Architecture::X86_64,
            apple_hardware: false, nested_virtualization: true,
            maximum_cpu_millis: 1000,
            maximum_memory_bytes: 1 << 30,
            maximum_scratch_bytes: 1 << 30, windows: None, cloud_hypervisor: None, engines: Default::default(),
        },
        systemd_run: "/not-invoked".into(),
        systemctl: "/not-invoked".into(),
        executable: "/not-invoked".into(),
        user: "ci".into(),
        installed_dir: None, zfs: None, disks: None, caches: None, jobs_at_once: None,
    };
    transport::initialize(&config).unwrap();
    let info = transport::info(&config).unwrap();
    transport::initialize(&config).unwrap();
    assert_eq!(
        info.encryption_key,
        transport::info(&config).unwrap().encryption_key
    );
    let mut public = TransportInfo {
        fleet: pins.fleet.clone(),
        box_key: pins.target.clone(),
        box_epoch: assignment.box_epoch,
        release: assignment.release.clone(),
        encryption_key: info.encryption_key,
        protocol: 1,
        signature: String::new(),
    };
    public.signature = hex::encode(
        SigningKey::from_bytes(&[9; 32])
            .sign(&public.bytes().unwrap())
            .to_bytes(),
    );
    let mut delivery = Delivery {
        assignment: assignment.clone(),
        stage: Stage {
            manifest,
            manifest_key: [12; 32],
            evidence,
            source_length: bytes.len() as u64,
            source_key: [10; 32],
            output_key: [11; 32],
            secrets: vec![],
        },
    };
    // Even a legitimately signed replacement cannot change the submitted
    // ciphertext commitment or the input opened by that commitment.
    delivery.stage.manifest_key[0] ^= 1;
    assert!(wire::seal(&delivery, &key, &public, &pins, Some(&owner_hex()), 115).is_err());
    delivery.stage.manifest_key[0] ^= 1;
    delivery.stage.manifest[0] ^= 1;
    assert!(wire::seal(&delivery, &key, &public, &pins, Some(&owner_hex()), 115).is_err());
    delivery.stage.manifest[0] ^= 1;
    let sealed = wire::seal(&delivery, &key, &public, &pins, Some(&owner_hex()), 115).unwrap();
    std::fs::create_dir_all(&config.private_dir).unwrap();
    std::fs::write(config.private_dir.join("owner-key"), serde_json::json!({ "key": owner_hex(), "version": 1, "box_epoch": 2, "at": commonty_ci_executor::host::now().unwrap() }).to_string()).unwrap();
    // A valid signed grant alone does not create an unplaced transfer inbox.
    assert!(transport::stage(&config, &sealed, 115).is_err());
    let req = adapter::Request {
        assignment: assignment.clone(),
        subject: assignment.subject.clone(),
        action: adapter::Action::Ensure,
    };
    assert_eq!(
        adapter::reconcile(&config, &req).unwrap().state,
        "awaiting_input"
    );
    let staged = transport::stage(&config, &sealed, 115).unwrap();
    assert_eq!(staged.source, digest(bytes));
    // the job may start while the box keeps the owner it was staged under
    let epoch = assignment.box_epoch;
    adapter::owner_still_current(&config, &staged.id, epoch).unwrap();
    // the owner revoked (the agent clears the record) between staging and
    // running: it does not start
    let record = std::fs::read(config.private_dir.join("owner-key")).unwrap();
    std::fs::write(config.private_dir.join("owner-key"), "null").unwrap();
    assert!(adapter::owner_still_current(&config, &staged.id, epoch).is_err());
    // another owner now: nor does it
    std::fs::write(config.private_dir.join("owner-key"), serde_json::json!({ "key": "cd".repeat(32), "version": 1, "box_epoch": epoch, "at": commonty_ci_executor::host::now().unwrap() }).to_string()).unwrap();
    assert!(adapter::owner_still_current(&config, &staged.id, epoch).is_err());
    std::fs::write(config.private_dir.join("owner-key"), record).unwrap();
    let mut tampered = sealed.clone();
    tampered[60] ^= 1;
    assert!(transport::stage(&config, &tampered, 115).is_err());
    assert!(transport::stage(&config, &sealed, 130).is_err());
    let mut substituted = public.clone();
    substituted.encryption_key = "00".repeat(32);
    assert!(wire::seal(&delivery, &key, &substituted, &pins, Some(&owner_hex()), 115).is_err());
    let mut chunk = Chunk {
        attempt: staged.id.clone(),
        offset: 0,
        bytes: STANDARD.encode(&bytes[..8]),
        expires: 130,
        signature: String::new(),
    };
    chunk.sign(&key).unwrap();
    assert_eq!(transport::store(&config, &chunk, 115).unwrap().offset, 8);
    assert_eq!(transport::store(&config, &chunk, 115).unwrap().offset, 8);
    let mut forged = chunk.clone();
    forged.bytes = STANDARD.encode(b"different");
    assert!(transport::store(&config, &forged, 115).is_err());
    forged.sign(&key).unwrap();
    assert!(transport::store(&config, &forged, 115).is_err());
    chunk.offset = 8;
    chunk.bytes = STANDARD.encode(&bytes[8..]);
    chunk.sign(&key).unwrap();
    assert!(transport::store(&config, &chunk, 115).unwrap().complete);
    assert_eq!(
        fs::read(config.spool.join("inputs").join(digest(bytes))).unwrap(),
        bytes
    );
    // A stale/lost-response repeat cannot overwrite the completed source.
    assert!(transport::store(&config, &chunk, 130).is_err());
    chunk.sign(&SigningKey::from_bytes(&[12; 32])).unwrap();
    assert!(transport::store(&config, &chunk, 115).is_err());
    let mut store = AttemptStore::open(&config.spool, &input).unwrap();
    store.start(&input, &"55".repeat(32), 115).unwrap();
    assert!(transport::stage(&config, &sealed, 115).is_err());
}

#[cfg(unix)]
#[test]
fn update_drain_survives_restart_and_blocks_new_starts_without_stopping_jobs() {
    use commonty_ci_executor::{adapter, vm};
    use std::{collections::BTreeMap, fs};
    let (_, _, _, a, pins, _) = fixture_data("22".repeat(32));
    let dir = tempfile::tempdir().unwrap();
    let ctl = dir.path().join("systemctl");
    program(
        &ctl,
        "#!/bin/sh\nprintf '%s\\n' 'commonty-ci-transport.service loaded active exited identity'\n",
    );
    let config = adapter::Config {
        spool: dir.path().join("spool"),
        private_dir: dir.path().join("private"),
        runtime: dir.path().join("runtime"),
        target_key: pins.target.clone(),
        start_pins: pins,
        installed: vm::Installed {
            qemu: "/not-run".into(),
            qemu_img: "/not-run".into(),
            images: BTreeMap::new(),
            host_os: Os::Linux,
            host_architecture: Architecture::X86_64,
            apple_hardware: false, nested_virtualization: true,
            maximum_cpu_millis: 1000,
            maximum_memory_bytes: 1 << 30,
            maximum_scratch_bytes: 1 << 30, windows: None, cloud_hypervisor: None, engines: Default::default(),
        },
        systemd_run: "/must-not-run".into(),
        systemctl: ctl.clone(),
        executable: "/not-run".into(),
        user: "ci".into(),
        installed_dir: None, zfs: None, disks: None, caches: None, jobs_at_once: None,
    };
    assert!(
        !adapter::busy(&config, None).unwrap().busy,
        "transport service is not a job"
    );
    assert!(adapter::busy(&config, Some(true)).unwrap().draining);
    let id = adapter::id(&a);
    fs::create_dir_all(config.runtime.join("inbox")).unwrap();
    fs::write(
        config.runtime.join("inbox").join(format!("{id}.json")),
        b"staged",
    )
    .unwrap();
    let req = adapter::Request {
        subject: a.subject.clone(),
        assignment: a,
        action: adapter::Action::Ensure,
    };
    // Would call nonexistent systemd-run if drain did not gate the launch.
    assert_eq!(
        adapter::reconcile(&config, &req).unwrap().state,
        "awaiting_input"
    );
    let restored: adapter::Config =
        serde_json::from_slice(&serde_json::to_vec(&config).unwrap()).unwrap();
    assert!(adapter::busy(&restored, None).unwrap().draining);
    program(
        &ctl,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' 'commonty-ci-{id}.service loaded active running attempt'\n"
        ),
    );
    assert!(adapter::busy(&restored, None).unwrap().busy);
    assert!(
        adapter::busy(&restored, Some(true)).unwrap().busy,
        "drain never stops an existing job"
    );
    program(&ctl, "#!/bin/sh\nexit 1\n");
    assert!(
        adapter::busy(&restored, None).is_err(),
        "failed observation cannot permit an update"
    );
    program(&ctl, "#!/bin/sh\nexit 0\n");
    assert!(!adapter::busy(&restored, Some(false)).unwrap().draining);
}

// the box's owner in these tests (key 4), whose key the box keeps once joined
fn owner_hex() -> String {
    hex::encode(SigningKey::from_bytes(&[4; 32]).verifying_key().as_bytes())
}

#[test]
fn an_owner_permit_is_taken_once_and_only_while_the_box_has_that_owner() {
    let dir = tempfile::tempdir().unwrap();
    let config = commonty_ci_executor::adapter::Config {
        spool: dir.path().join("spool"),
        private_dir: dir.path().join("private"),
        runtime: dir.path().join("runtime"),
        target_key: hex::encode(SigningKey::from_bytes(&[9; 32]).verifying_key().as_bytes()),
        start_pins: Pins {
            fleet: "66".repeat(32),
            controller: "77".repeat(32),
            controller_epoch: 1,
            target: hex::encode(SigningKey::from_bytes(&[9; 32]).verifying_key().as_bytes()),
        },
        installed: commonty_ci_executor::vm::Installed {
            qemu: "/nonexistent".into(),
            qemu_img: "/nonexistent".into(),
            images: std::collections::BTreeMap::new(),
            host_os: Os::Linux,
            host_architecture: Architecture::X86_64,
            apple_hardware: false, nested_virtualization: true,
            maximum_cpu_millis: 1000,
            maximum_memory_bytes: 1 << 30,
            maximum_scratch_bytes: 1 << 30, windows: None, cloud_hypervisor: None, engines: Default::default(),
        },
        systemd_run: "/nonexistent".into(),
        systemctl: "/nonexistent".into(),
        executable: "/nonexistent".into(),
        user: "ci".into(),
        installed_dir: None, zfs: None, disks: None, caches: None, jobs_at_once: None,
    };
    std::fs::create_dir_all(&config.private_dir).unwrap();
    // no owner: the box has not joined, or has left
    assert_eq!(commonty_ci_executor::adapter::owner_key(&config), None);
    std::fs::write(config.private_dir.join("owner-key"), serde_json::json!({ "key": owner_hex(), "version": 1, "box_epoch": 2, "at": commonty_ci_executor::host::now().unwrap() }).to_string()).unwrap();
    assert_eq!(commonty_ci_executor::adapter::owner_key(&config), Some(owner_hex()));
    use commonty_ci_executor::adapter::take_owner_sequence as take;
    take(&config, 2, 5, "attempt-a").unwrap();
    // the same permit again, for the same attempt: a retried delivery
    take(&config, 2, 5, "attempt-a").unwrap();
    // replayed for another attempt, or an older one: refused
    assert!(take(&config, 2, 5, "attempt-b").is_err());
    assert!(take(&config, 2, 4, "attempt-c").is_err());
    take(&config, 2, 6, "attempt-b").unwrap();
    // a permit for another epoch than the agent's current one: refused
    assert!(take(&config, 3, 1, "attempt-d").is_err());
    // a new owner record (the box joined again, epoch 3): numbers start afresh
    std::fs::write(config.private_dir.join("owner-key"), serde_json::json!({ "key": "cd".repeat(32), "version": 9, "box_epoch": 3, "at": commonty_ci_executor::host::now().unwrap() }).to_string()).unwrap();
    take(&config, 3, 1, "attempt-e").unwrap();
    assert!(take(&config, 3, 1, "attempt-f").is_err());
    // an old permit of the first owner cannot come back and reset anything
    assert!(take(&config, 2, 1, "attempt-g").is_err());
    // a mark file that does not read is refused, not taken as empty
    std::fs::write(config.private_dir.join("owner-sequence"), b"{broken").unwrap();
    assert!(take(&config, 3, 2, "attempt-h").is_err());
    // the first format reads as the current owner's mark
    std::fs::write(config.private_dir.join("owner-sequence"), serde_json::json!({ "sequence": 5, "attempt": "attempt-i" }).to_string()).unwrap();
    assert!(take(&config, 3, 4, "attempt-j").is_err());
    take(&config, 3, 6, "attempt-j").unwrap();
    // a word on the owner the agent has not renewed in time admits nothing
    let old = commonty_ci_executor::host::now().unwrap() - commonty_ci_executor::adapter::OWNER_FRESH - 1;
    std::fs::write(config.private_dir.join("owner-key"), serde_json::json!({ "key": owner_hex(), "version": 1, "at": old }).to_string()).unwrap();
    assert_eq!(commonty_ci_executor::adapter::owner_key(&config), None);
    // many owners and epochs one after another: the current one is never
    // held up by marks of earlier ones
    for n in 0..100u64 {
        std::fs::write(config.private_dir.join("owner-key"), serde_json::json!({ "key": "ef".repeat(32), "version": 100 + n, "box_epoch": 10 + n, "at": commonty_ci_executor::host::now().unwrap() }).to_string()).unwrap();
        take(&config, 10 + n, 1, &format!("attempt-{n}")).unwrap();
    }
    // the agent clears the key when the box leaves or its owner is banned
    std::fs::write(config.private_dir.join("owner-key"), "").unwrap();
    assert_eq!(commonty_ci_executor::adapter::owner_key(&config), None);
}
