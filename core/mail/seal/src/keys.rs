// The mail key of a key generation (docs/design/storage.md, Keys): an X25519
// key pair derived from the generation, as the locked inbox's is, under a
// context of its own. Mail is sealed to the public half of the account's
// current generation (published in the names table); a device opens it with
// whichever generation the message names, so newer keys read older mail.

use crate::sealed::{public_of, Error, Key};
use commonty_storage::keys::{GenKeys, Ring};

const CONTEXT_MAIL: &str = "commonty mail 2026-12 inbox";

pub fn mail_secret(g: &GenKeys) -> Key {
    blake3::derive_key(CONTEXT_MAIL, &g.to_bytes())
}

pub fn mail_public(g: &GenKeys) -> Result<Key, Error> {
    public_of(&mail_secret(g))
}

// the secret for a message sealed at generation `gen`, if this device has it
pub fn secret_for(ring: &Ring, gen: u64) -> Option<Key> {
    ring.gens.get(&gen).map(mail_secret)
}
