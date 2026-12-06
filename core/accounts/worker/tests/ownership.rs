use commonty_accounts_worker::ownership::*;
use rand_core::OsRng;

fn secret(n: u8) -> Secret { let mut b = [0; 32]; b[0] = n; Secret::from_bytes(b).unwrap() }
fn context() -> Context { Context { fleet: [1; 32], roster_revision: 2, admin_epoch: 3, box_key: [4; 32], box_revision: 0, purpose: [5; 32], nonce: [6; 32], expires_at: 100 } }
fn members() -> Vec<Member> {
    let mut v: Vec<_> = (1..=4).map(|n| Member { device: secret(n).public(), account: [n; 32] }).collect();
    v.sort_by_key(|m| m.device); v
}

#[test]
fn full_roster_hides_each_device_and_only_admin_opens_stable_owner() {
    let ctx = context(); let admin = secret(99); let entries = members();
    for n in 1..=4 {
        let opening = Secret::random(&mut OsRng);
        let ct = encrypt(&ctx.fleet, &[n; 32], &admin.public(), &opening).unwrap();
        let p = prove(&ctx, &entries, &admin.public(), &ct, &secret(n), &opening, &mut OsRng).unwrap();
        verify(&ctx, &entries, &admin.public(), &p).unwrap();
        assert_eq!(open(&admin, &ct).unwrap(), account_point(&ctx.fleet, &[n; 32]));
        assert_ne!(open(&secret(98), &ct).unwrap(), account_point(&ctx.fleet, &[n; 32]));
        assert_eq!(Proof::from_bytes(&p.bytes(), entries.len()).unwrap(), p);
        let ct2 = encrypt(&ctx.fleet, &[n; 32], &admin.public(), &Secret::random(&mut OsRng)).unwrap();
        assert_ne!(ct, ct2); assert_eq!(open(&admin, &ct2).unwrap(), open(&admin, &ct).unwrap());
    }
}

#[test]
fn ciphertext_cannot_frame_another_account_or_escape_admin_key() {
    let ctx = context(); let admin = secret(99); let entries = members(); let opening = secret(42);
    let ct = encrypt(&ctx.fleet, &[2; 32], &admin.public(), &opening).unwrap();
    assert_eq!(prove(&ctx, &entries, &admin.public(), &ct, &secret(1), &opening, &mut OsRng), Err(Error::Witness));
    let ct = encrypt(&ctx.fleet, &[1; 32], &admin.public(), &opening).unwrap();
    let mut p = prove(&ctx, &entries, &admin.public(), &ct, &secret(1), &opening, &mut OsRng).unwrap();
    p.ciphertext = encrypt(&ctx.fleet, &[2; 32], &admin.public(), &opening).unwrap();
    assert!(verify(&ctx, &entries, &admin.public(), &p).is_err());
    p.ciphertext = ct;
    assert!(verify(&ctx, &entries, &secret(98).public(), &p).is_err());
}

#[test]
fn scoped_equal_owner_proof_crosses_epochs_but_not_owners_or_jobs() {
    let fleet = [1; 32]; let ya = secret(90); let yb = secret(91); let ra = secret(60); let rb = secret(61);
    let a = encrypt(&fleet, &[2; 32], &ya.public(), &ra).unwrap();
    let b = encrypt(&fleet, &[2; 32], &yb.public(), &rb).unwrap();
    let p = prove_same(&a, &b, &ya.public(), &yb.public(), &ra, &rb, b"job/box/nonce/epoch", &mut OsRng).unwrap();
    verify_same(&a, &b, &ya.public(), &yb.public(), b"job/box/nonce/epoch", &p).unwrap();
    assert!(verify_same(&a, &b, &ya.public(), &yb.public(), b"another job", &p).is_err());
    let other = encrypt(&fleet, &[3; 32], &yb.public(), &rb).unwrap();
    assert!(prove_same(&a, &other, &ya.public(), &yb.public(), &ra, &rb, b"job/box/nonce/epoch", &mut OsRng).is_err());
    assert!(verify_same(&a, &other, &ya.public(), &yb.public(), b"job/box/nonce/epoch", &p).is_err());
    assert!(verify_same(&a, &b, &yb.public(), &ya.public(), b"job/box/nonce/epoch", &p).is_err());
    let mut malformed = p.clone(); malformed.left_response = [255; 32];
    assert!(verify_same(&a, &b, &ya.public(), &yb.public(), b"job/box/nonce/epoch", &malformed).is_err());
}

#[test]
fn full_roster_context_and_canonical_encodings_are_mandatory() {
    let ctx = context(); let admin = secret(99); let entries = members(); let opening = secret(42);
    let ct = encrypt(&ctx.fleet, &[1; 32], &admin.public(), &opening).unwrap();
    let p = prove(&ctx, &entries, &admin.public(), &ct, &secret(1), &opening, &mut OsRng).unwrap();
    let mut cases = Vec::new();
    let mut c = ctx.clone(); c.box_key[0] ^= 1; cases.push(c);
    let mut c = ctx.clone(); c.box_revision += 1; cases.push(c);
    let mut c = ctx.clone(); c.nonce[0] ^= 1; cases.push(c);
    let mut c = ctx.clone(); c.purpose[0] ^= 1; cases.push(c);
    let mut c = ctx.clone(); c.roster_revision += 1; cases.push(c);
    let mut c = ctx.clone(); c.admin_epoch += 1; cases.push(c);
    let mut c = ctx.clone(); c.fleet[0] ^= 1; cases.push(c);
    let mut c = ctx.clone(); c.expires_at += 1; cases.push(c);
    for c in cases { assert!(verify(&c, &entries, &admin.public(), &p).is_err()); }
    assert!(verify(&ctx, &entries[1..], &admin.public(), &p).is_err());
    let mut duplicate = entries.clone(); duplicate[1] = duplicate[0].clone();
    assert_eq!(verify(&ctx, &duplicate, &admin.public(), &p), Err(Error::Roster));
    let mut changed = entries.clone(); changed[0].account[0] ^= 1;
    assert!(verify(&ctx, &changed, &admin.public(), &p).is_err());
    let mut bad = p.clone(); bad.ciphertext.c1 = [0; 32]; assert!(verify(&ctx, &entries, &admin.public(), &bad).is_err());
    let mut bad = p.clone(); bad.branches[0].device_response = [255; 32]; assert_eq!(verify(&ctx, &entries, &admin.public(), &bad), Err(Error::Scalar));
    let mut bad = p.clone(); bad.branches[0].random_response[0] ^= 1; assert!(verify(&ctx, &entries, &admin.public(), &bad).is_err());
    assert!(Proof::from_bytes(&p.bytes()[1..], entries.len()).is_err());
}

#[test]
fn possession_and_admin_opening_are_bound_to_the_exact_action() {
    let admin = secret(99); let device = secret(1); let ctx = b"fleet/account/device/revision";
    let p = possess(&device, ctx, &mut OsRng); verify_possession(&device.public(), ctx, &p).unwrap();
    assert!(verify_possession(&device.public(), b"different account", &p).is_err());
    assert!(verify_possession(&secret(2).public(), ctx, &p).is_err());
    let ct = encrypt(&[1; 32], &[2; 32], &admin.public(), &secret(42)).unwrap();
    let (q, p) = prove_opening(&admin, &ct, ctx, &mut OsRng).unwrap();
    verify_opening(&admin.public(), &ct, &q, ctx, &p).unwrap();
    assert!(verify_opening(&admin.public(), &ct, &account_point(&[1; 32], &[3; 32]), ctx, &p).is_err());
    assert!(verify_opening(&admin.public(), &ct, &q, b"other sanction", &p).is_err());
}

#[test]
fn exhaustive_moderation_can_hide_other_owners_but_cannot_omit_target() {
    let admin = secret(99); let fleet = [1; 32];
    let target = account_point(&fleet, &[2; 32]);
    let target_ct = encrypt(&fleet, &[2; 32], &admin.public(), &secret(42)).unwrap();
    let other = encrypt(&fleet, &[3; 32], &admin.public(), &secret(43)).unwrap();
    assert_eq!(prove_different(&admin, &target_ct, &target, b"ban/registry-rev-8", &mut OsRng), Err(Error::Witness));
    let p = prove_different(&admin, &other, &target, b"ban/registry-rev-8", &mut OsRng).unwrap();
    verify_different(&admin.public(), &other, &target, b"ban/registry-rev-8", &p).unwrap();
    assert!(verify_different(&admin.public(), &target_ct, &target, b"ban/registry-rev-8", &p).is_err());
    assert!(verify_different(&admin.public(), &other, &target, b"ban/registry-rev-9", &p).is_err());
    let mut malformed = p.clone(); malformed.blinded_difference = [0; 32];
    assert_eq!(verify_different(&admin.public(), &other, &target, b"ban/registry-rev-8", &malformed), Err(Error::Point));
    let second = prove_different(&admin, &other, &target, b"ban/registry-rev-8", &mut OsRng).unwrap();
    assert_ne!(p.blinded_difference, second.blinded_difference);
}

#[test]
#[ignore = "explicit capacity measurement under the shared build resource lane"]
fn largest_admitted_roster_cost() {
    let admin = secret(99); let device = secret(1); let opening = secret(42); let ctx = context();
    let mut entries = vec![Member { device: device.public(), account: [1; 32] }];
    for i in 1..MAX_ROSTER {
        let d = Secret::random(&mut OsRng);
        let mut account = [0; 32]; account[..8].copy_from_slice(&(i as u64).to_be_bytes());
        entries.push(Member { device: d.public(), account });
    }
    entries.sort_by_key(|m| m.device);
    let ct = encrypt(&ctx.fleet, &[1; 32], &admin.public(), &opening).unwrap();
    let started = std::time::Instant::now();
    let p = prove(&ctx, &entries, &admin.public(), &ct, &device, &opening, &mut OsRng).unwrap();
    let generated = started.elapsed(); let started = std::time::Instant::now();
    verify(&ctx, &entries, &admin.public(), &p).unwrap();
    eprintln!("full roster={MAX_ROSTER}, bytes={}, prove={generated:?}, verify={:?}", p.bytes().len(), started.elapsed());
    let mut too_many = entries.clone(); too_many.push(entries[0].clone());
    assert_eq!(verify(&ctx, &too_many, &admin.public(), &p), Err(Error::RosterTooLarge));
}
