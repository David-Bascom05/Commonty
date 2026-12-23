// The users Worker's half of mail (docs/internal/mail.md, Interfaces): it
// publishes the names table the mail Worker routes by, signed with the names
// key, and asks it for notices to members' outside addresses, signed with
// the users key. Both keys are Ed25519 seeds held as Worker secrets
// (NAMES_SEED, USERS_SEED). The outbox holds what is still to be asked; a
// notice to an address not confirmed yet waits and is asked again, and is
// dropped after GIVE_UP. The Durable Object's alarm (or the local service's
// pump) sends what is due: `mail_due`, then `mail_answered` per answer.

use commonty_accounts_core::log::Key;
pub const MAILKEY_DOMAIN: &[u8] = b"commonty-accounts-mail-key/v1\0";

// what a way signs to publish its account's mail key
pub fn mail_key_bytes(owner: &Key, account: &Key, by: &Key, seq: u64, gen: u64, key: &Key) -> Vec<u8> {
    let mut b = MAILKEY_DOMAIN.to_vec();
    b.extend_from_slice(owner);
    b.extend_from_slice(account);
    b.extend_from_slice(by);
    b.extend_from_slice(&seq.to_be_bytes());
    b.extend_from_slice(&gen.to_be_bytes());
    b.extend_from_slice(key);
    b
}
