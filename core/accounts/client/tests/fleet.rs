use commonty_accounts::{fleet::{self, DevicePrivacy}, transport::{Local, Transport}, Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::{admission, service::Service, wire::{Act, SSH_NAMESPACE}};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};

fn key(i: u8) -> SigningKey { SigningKey::from_bytes(&[i; 32]) }
fn post(local: &Local, path: &str, value: Value) -> Value {
    let r = local.call("POST", path, value.to_string().as_bytes()).unwrap();
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body)); serde_json::from_slice(&r.body).unwrap()
}

#[test]
fn protected_admin_epoch_opens_only_for_its_recipient_and_backend_key_substitution_fails() {
    let fleet = key(200).public();
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let admins = vec![admin.public_key().to_openssh().unwrap()];
    let local = Local::new(Service::new(fleet, admins.clone())); local.service.lock().unwrap().set_names_key(key(77));
    *local.now.lock().unwrap() = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let users = Users::new(Box::new(local.clone()), fleet, admins.clone());
    let invite = Act::Names(Entry { signer: fleet, seq: 1, action: Action::Invite(key(1).public()), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &users.admin_bytes(&invite)).unwrap();
    users.submit(vec![users.admin_signed(&invite, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let account = users.sign_up(&key(1), "david", &key(5), &key(2), None).unwrap();
    let device = DevicePrivacy::generate(); device.register(&users, &account, &key(2)).unwrap();
    let state = users.state().unwrap();
    let (epoch, secret) = fleet::make_epoch(&state, &fleet, 1).unwrap();
    let command = fleet::command(fleet, account, &key(2), users.records().len() as u64, 1, admission::epoch_scope(&fleet, &epoch), *local.now.lock().unwrap()).unwrap();
    post(&local, "/v1/fleet/epoch", json!({ "epoch": epoch, "command": command }));
    let epoch = local.service.lock().unwrap().fleet().epochs[0].clone();
    fleet::verify_epoch(&fleet, &admins, &users.records(), &epoch).unwrap();
    assert_eq!(device.open_epoch(&fleet, &key(2).public(), &epoch).unwrap().public(), secret.public());
    let restored = DevicePrivacy::from_protected(&device.protected_bytes()).unwrap();
    assert_eq!(restored.open_epoch(&fleet, &key(2).public(), &epoch).unwrap().public(), secret.public());
    assert!(DevicePrivacy::generate().open_epoch(&fleet, &key(2).public(), &epoch).is_err());
    assert!(device.open_epoch(&key(201).public(), &key(2).public(), &epoch).is_err());
    let mut substituted = epoch.clone(); substituted.public = DevicePrivacy::generate().signing.public();
    assert!(fleet::verify_epoch(&fleet, &admins, &users.records(), &substituted).is_err());
    let mut moved = epoch.clone(); moved.grants[0].way = key(3).public();
    assert!(device.open_epoch(&fleet, &key(3).public(), &moved).is_err());

    let mut anonymous = commonty_accounts::enrollment::Enrollment::new(Box::new(local.clone()), fleet, admins, key(77).public(), (0, [0; 32]));
    let clock = *local.now.lock().unwrap();
    let snapshot = anonymous.snapshot_at(clock).unwrap();
    let prepared = anonymous.prepare(&snapshot, &device, &key(31), admission::Operation::EnrollBox, [10; 32]).unwrap();
    let restored = commonty_accounts::enrollment::Prepared::from_protected(&prepared.protected_bytes().unwrap()).unwrap();
    assert!(!anonymous.is_enrolled(&snapshot, &restored).unwrap());
    let enrolled = anonymous.submit(&restored).unwrap();
    assert!(anonymous.is_enrolled(&snapshot, &restored).unwrap());
    let mut conflicting = commonty_accounts::enrollment::Prepared::from_protected(&restored.protected_bytes().unwrap()).unwrap();
    conflicting.submission.action.scope = [99; 32];
    assert!(anonymous.is_enrolled(&snapshot, &conflicting).is_err());
    assert_eq!(enrolled.key, key(31).public());
    assert_eq!(commonty_accounts_worker::ownership::open(&secret, &enrolled.ciphertext).unwrap(), commonty_accounts_worker::ownership::account_point(&fleet, &account));
    assert!(anonymous.submit(&restored).is_err(), "enrollment replay cannot reset lifecycle");

    let clock = *local.now.lock().unwrap();
    let snapshot = anonymous.snapshot_at(clock).unwrap();
    let job = anonymous.prepare(&snapshot, &device, &key(32), admission::Operation::EnrollJob, [11; 32]).unwrap();
    let job_record = anonymous.submit(&job).unwrap();
    use commonty_accounts_worker::{authorization, ownership};
    let book = local.service.lock().unwrap().fleet().clone(); let clock = *local.now.lock().unwrap();
    let mut request = authorization::Request { subject: job_record.key, scope: [11; 32], enrollment_scope: [11; 32], minutes: 60, names_count: snapshot.checkpoint.count,
        registry_revision: book.revision, nonce: [22; 32], issued_at: clock, expires_at: clock + 30, targets: vec![], signature: String::new() };
    let same = ownership::prove_same(&job_record.ciphertext, &enrolled.ciphertext, &epoch.public, &epoch.public, job.opening(), restored.opening(),
        &authorization::equality_context(&fleet, &request, &enrolled), &mut rand_core::OsRng).unwrap();
    request.targets.push(authorization::OwnerTarget { box_key: enrolled.key, proof: same });
    request.signature = hex::encode(key(32).sign(&authorization::request_bytes(&fleet, &request)));
    let receipt: commonty_accounts_worker::fleet::Authorization = serde_json::from_value(post(&local, "/v1/fleet/authorize", json!(request))).unwrap();
    let checked = commonty_accounts_worker::fleet::verify_authorization(&receipt, &key(77).public(), &fleet, &job_record.key, &[11; 32], &[22; 32], clock, book.revision).unwrap();
    assert_eq!(checked, vec![authorization::target(&enrolled)]);
    assert!(receipt.quota.unwrap().owner_only);
    let mut revoked = book.clone(); revoked.records.get_mut(&hex::encode(job_record.key)).unwrap().lifecycle = admission::Lifecycle::Revoked;
    assert!(revoked.authorize_owner(&fleet, &request, &key(77), clock).is_err(), "submitter ban stops work even on an eligible target");
    let mut paused = book.clone(); paused.records.get_mut(&hex::encode(enrolled.key)).unwrap().lifecycle = admission::Lifecycle::Paused;
    assert!(paused.authorize_owner(&fleet, &request, &key(77), clock).is_err());
    let mut wrong = request.clone(); wrong.nonce[0] ^= 1;
    assert!(book.authorize_owner(&fleet, &wrong, &key(77), clock).is_err());
    assert!(book.authorize_owner(&fleet, &request, &key(77), clock + 30).is_err());
    let mut box_request = authorization::BoxRequest { subject: enrolled.key, scope: [33; 32], names_count: book.names_count,
        registry_revision: book.revision, nonce: [34; 32], issued_at: clock, expires_at: clock + 30, signature: String::new() };
    box_request.signature = hex::encode(key(31).sign(&authorization::box_request_bytes(&fleet, &box_request)));
    let box_receipt: commonty_accounts_worker::fleet::Authorization = serde_json::from_value(post(&local, "/v1/fleet/box-authorize", json!(box_request))).unwrap();
    assert_eq!(box_receipt.targets, vec![authorization::target(&enrolled)]);
    assert!(paused.authorize_box(&fleet, &box_request, &key(77), clock).is_err());
    let snapshot: authorization::LifecycleSnapshot = serde_json::from_value(post(&local, "/v1/fleet/lifecycle", json!({ "nonce": ([35; 32]) }))).unwrap();
    authorization::verify_lifecycle(&snapshot, &fleet, &key(77).public(), &[35; 32], clock, book.revision, book.names_count).unwrap();
    assert_eq!(snapshot.subjects.len(), 2, "complete snapshot includes jobs and offline boxes");
    let mut missing = snapshot.clone(); missing.subjects.pop();
    assert!(authorization::verify_lifecycle(&missing, &fleet, &key(77).public(), &[35; 32], clock, book.revision, book.names_count).is_err());
    assert!(authorization::verify_lifecycle(&snapshot, &fleet, &key(77).public(), &[36; 32], clock, book.revision, book.names_count).is_err());
    assert!(authorization::verify_lifecycle(&snapshot, &fleet, &key(77).public(), &[35; 32], clock, book.revision + 1, book.names_count).is_err());
    let current = anonymous.snapshot_at(clock).unwrap();
    let helper = anonymous.authorize_owner(&current, &job, &key(32), &[&restored], [42; 32], [43; 32], 60).unwrap();
    assert_eq!(helper.targets, checked);
    let mut next = request.clone(); next.scope = [40; 32]; next.nonce = [41; 32];
    next.targets[0].proof = ownership::prove_same(&job_record.ciphertext, &enrolled.ciphertext, &epoch.public, &epoch.public,
        job.opening(), restored.opening(), &authorization::equality_context(&fleet, &next, &enrolled), &mut rand_core::OsRng).unwrap();
    next.signature = hex::encode(key(32).sign(&authorization::request_bytes(&fleet, &next)));
    let start = book.authorize_owner(&fleet, &next, &key(77), clock).unwrap();
    assert_eq!(start.targets, checked, "new action scope preserves the stable admission digest");
    assert_eq!(start.quota.unwrap().reserved_minutes, 60);
    next.minutes = 0; next.signature = hex::encode(key(32).sign(&authorization::request_bytes(&fleet, &next)));
    assert!(book.authorize_owner(&fleet, &next, &key(77), clock).is_err());
    // End-to-end common-key provisioning, sealed mint retry, and anonymous
    // spend use the real lazy Users routes rather than a fake quota oracle.
    let schedule = users.prepare_quota_schedule(&account, &key(2)).unwrap().unwrap();
    let schedule = commonty_accounts::quota::PreparedSchedule::from_protected(&schedule.protected_bytes().unwrap()).unwrap();
    users.install_quota_schedule(&schedule).unwrap();
    users.install_quota_schedule(&schedule).unwrap();
    assert!(users.prepare_quota_schedule(&account, &key(2)).unwrap().is_none());
    let mut wallet = users.quota_wallet().unwrap();
    let mint = users.prepare_quota_mint(&account, &key(2), &wallet, 2).unwrap();
    let mint = commonty_accounts::quota::PreparedMint::from_protected(&mint.protected_bytes().unwrap()).unwrap();
    let answer = users.mint_quota(&account, &key(2), &mint).unwrap();
    wallet.finish(&fleet, &mint, &answer).unwrap();
    let reservation = wallet.reserve(2).unwrap();
    wallet.finish(&fleet, &mint, &users.mint_quota(&account, &key(2), &mint).unwrap()).unwrap();
    assert_eq!(wallet.available(), 0, "retrying an old mint cannot resurrect reserved wallet tokens");
    // RSA generation advances real client time; advance the deterministic
    // authority clock too before checking fresh action receipts.
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    *local.now.lock().unwrap() = clock;
    let snapshot = anonymous.snapshot_at(clock).unwrap();
    let foreign = anonymous.authorize_foreign(&snapshot, &job, &key(32), &[enrolled.key], [44;32], [45;32], &reservation).unwrap();
    assert_eq!(foreign.quota.as_ref().unwrap().bucket, reservation.bucket);
    assert!(!foreign.quota.unwrap().owner_only);
    let refreshed = anonymous.authorize_foreign(&snapshot, &job, &key(32), &[enrolled.key], [46;32], [47;32], &reservation).unwrap();
    assert_eq!(refreshed.scope, [46;32]);
    let mut stolen = reservation.clone(); stolen.bucket = [48;32];
    assert!(anonymous.authorize_foreign(&snapshot, &job, &key(32), &[enrolled.key], [44;32], [49;32], &stolen).is_err());
    let snapshot = anonymous.snapshot_at(clock).unwrap();
    assert_eq!(anonymous.lifecycle(&restored, &snapshot, &device, admission::Operation::Pause).unwrap().lifecycle, admission::Lifecycle::Paused);
    assert!(anonymous.is_enrolled(&snapshot, &restored).is_err());
    assert!(local.service.lock().unwrap().fleet().authorize_box(&fleet, &box_request, &key(77), clock).is_err());
    assert_eq!(anonymous.lifecycle(&restored, &snapshot, &device, admission::Operation::Retire).unwrap().lifecycle, admission::Lifecycle::Retired);
    assert!(anonymous.lifecycle(&restored, &snapshot, &device, admission::Operation::Resume).is_err(), "retired never resumes");
    let moderation = users.moderation(&account, &key(2)).unwrap();
    let checked = users.verify_moderation(&account, &key(2), moderation).unwrap();
    assert_eq!(users.resolve_moderation(&checked, &[(1, device.open_epoch(&fleet, &key(2).public(), &epoch).unwrap())]).unwrap().len(), 2);
    // Evidence was evicted by the first read: the second read must actually
    // reload the retained proof through Reply.need, not trust metadata alone.
    let moderation = users.moderation(&account, &key(2)).unwrap();
    users.verify_moderation(&account, &key(2), moderation).unwrap();
}
