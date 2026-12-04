// Saving while locked (docs/design/app.md, Using it): a locked device holds
// no secret, so it seals a new file to the inbox key of the generation it
// last saw, a public key, and keeps it until it is unlocked and takes it in.

// The generation a locked device seals to: the one its inbox key is for,
// only while the account it holds is still at that generation. A moved
// account (a revoke seen while unlocked last) means a key it does not know
// yet: it waits to be unlocked.
pub fn seal_gen(inbox: u64, account: u64) -> Option<u64> {
    if inbox == account {
        Some(inbox)
    } else {
        None
    }
}

// An item sealed at `item` opens with the keys a device holds for that very
// generation; it is then saved anew under the current one.
pub fn takes(held_newest: u64, item: u64) -> bool {
    item <= held_newest
}
