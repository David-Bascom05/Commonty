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
