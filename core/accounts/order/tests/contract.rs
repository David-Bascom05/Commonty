//! What the users Worker, Git and every device lean on: the chain of a
//! repository's records only goes forward.
use commonty_accounts_order::{next, Refused};

#[test]
fn the_visibility_chain_only_goes_forward() {
    let m = [1; 32];
    let first = next(None, 1, &m, true, &[0; 32]).unwrap();
    assert_eq!(first.index, 1);
    // a retry answers the head as it is
    assert_eq!(next(Some(&first), 1, &m, true, &[9; 32]), Ok(first));
    let second = next(Some(&first), 2, &[2; 32], false, &[8; 32]).unwrap();
    assert_eq!(second.index, 2);
    assert_eq!(next(Some(&second), 1, &m, true, &[0; 32]), Err(Refused::Behind));
    assert_eq!(next(Some(&second), 2, &m, true, &[0; 32]), Err(Refused::Behind));
}
