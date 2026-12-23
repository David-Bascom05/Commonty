// A device's allowance tokens against the users service in-process
// (commonty-accounts-local)

use commonty_accounts::users::Users;
use commonty_accounts_local::Local;
use commonty_accounts_wire::allowance as al;
use commonty_accounts_worker::service::Service;

const SEED: [u8; 32] = [6; 32];

// a key the Worker shows this device but not the boxes: no tokens
#[test]
fn a_key_the_boxes_did_not_see_makes_no_tokens() {
    let mut s = Service::new([1; 32], vec![]);
    s.set_allowance(Some(SEED), None);
    let local = Local::new(s);
    *local.now.lock().unwrap() = 1_797_724_800;
    let users = Users::new(Box::new(local), [1; 32], vec![]);
    let month = al::month_of(1_797_724_800);
    let key = al::month_key(&SEED, month).unwrap();
    assert_eq!(users.allowance_key(month).unwrap(), key);
    let device = ed25519_dalek::SigningKey::from_bytes(&[2; 32]);
    let p = al::blind(month, al::MONTH_UNITS as usize, &mut rand_core::OsRng).unwrap();
    let told = al::month_key(&[7; 32], month).unwrap();
    let e = users.allowance_issue(&[3; 32], &device, &p, &told).unwrap_err();
    assert!(e.contains("another allowance key"), "{e}");
    // with the key the boxes saw it goes on to the Worker (which refuses
    // an account it does not hold, for another reason)
    let e = users.allowance_issue(&[3; 32], &device, &p, &key).unwrap_err();
    assert!(!e.contains("another allowance key"), "{e}");
}
