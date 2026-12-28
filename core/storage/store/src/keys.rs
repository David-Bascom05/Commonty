use crate::Error;
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};

pub type Key = [u8; 32];

// Something that signs with an Ed25519 key: a key in a file today, the
// device's secure hardware later.
pub trait KeySigner: Send + Sync {
    fn public(&self) -> Key;
    fn sign(&self, message: &[u8]) -> [u8; 64];
}

impl KeySigner for SigningKey {
    fn public(&self) -> Key {
        self.verifying_key().to_bytes()
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        Signer::sign(self, message).to_bytes()
    }
}

// A device's own key pair: it signs the device's records and requests, and
// opens what is sealed to it (the owner key generations). The seam for keys
// kept in secure hardware.
pub trait DeviceKey: KeySigner {
    fn seal_public(&self) -> Key;
    fn unseal(&self, sealed: &[u8]) -> Result<Vec<u8>, Error>;
}

/// The key of what a service keeps on this device in `dir`, sealed to the
/// device's own: made the first time, and only then. One that cannot be read
/// or opened is an error, since all in `dir` is under it
pub fn key_in(dir: &std::path::Path, device: &dyn DeviceKey) -> Result<zeroize::Zeroizing<Key>, Error> {
    let at = dir.join("key.sealed");
    let open = |b: &[u8]| {
        let plain = zeroize::Zeroizing::new(device.unseal(b).ok()?);
        Key::try_from(plain.as_slice()).ok().map(zeroize::Zeroizing::new)
    };
    if let Some(k) = crate::kept::read_twice(&at, open)? {
        return Ok(k);
    }
    let k = zeroize::Zeroizing::new(crate::crypto::random_bytes::<32>()?);
    let sealed = seal_to(&device.seal_public(), &k[..])?;
    // an earlier release reads the one, without a hash
    crate::kept::write(&at, &sealed)?;
    crate::kept::write_twice(&at, &sealed)?;
    Ok(k)
}

// A device key kept in a file (`device-key`, 32 bytes, readable by the
// device alone): the X25519 secret, and the Ed25519 key derived from it.
pub struct FileDeviceKey {
    seal: crypto_box::SecretKey,
    signing: SigningKey,
}

const CONTEXT_DEVICE_SIGNING: &str = "commonty storage 2026-12 device signing";

impl FileDeviceKey {
    pub fn from_secret(secret: [u8; 32]) -> FileDeviceKey {
        FileDeviceKey {
            signing: SigningKey::from_bytes(&blake3::derive_key(CONTEXT_DEVICE_SIGNING, &secret)),
            seal: crypto_box::SecretKey::from_bytes(secret),
        }
    }

    pub fn signing_key(&self) -> SigningKey {
        self.signing.clone()
    }
}

impl KeySigner for FileDeviceKey {
    fn public(&self) -> Key {
        self.signing.public()
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        KeySigner::sign(&self.signing, message)
    }
}

impl DeviceKey for FileDeviceKey {
    fn seal_public(&self) -> Key {
        self.seal.public_key().to_bytes()
    }
    fn unseal(&self, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        self.seal
            .unseal(sealed)
            .map_err(|_| Error::Tampered("sealed to another key"))
    }
}

// anything sealed to an X25519 public key (libsodium's sealed box)
pub fn seal_to(public: &Key, plain: &[u8]) -> Result<Vec<u8>, Error> {
    crypto_box::PublicKey::from_bytes(*public)
        .seal(&mut crypto_box::aead::OsRng, plain)
        .map_err(|_| Error::Crypto)
}

// A box's signing key as an X25519 key (its Montgomery form), so anything
// can be sealed to a box knowing only its public key
pub fn box_seal_public(box_key: &Key) -> Result<Key, Error> {
    VerifyingKey::from_bytes(box_key)
        .map(|k| k.to_montgomery().to_bytes())
        .map_err(|_| Error::Crypto)
}

pub fn box_unseal(key: &SigningKey, sealed: &[u8]) -> Result<Vec<u8>, Error> {
    crypto_box::SecretKey::from_bytes(key.to_scalar_bytes())
        .unseal(sealed)
        .map_err(|_| Error::Tampered("sealed to another key"))
}

// The keys of one owner key generation. Generation 0 comes from the master
// key, as every key did before generations; later ones from a random secret.
// The naming key is the same in every generation: chunk names stay, so a
// file saved again after a revoke still shares its chunks.
#[derive(Clone, PartialEq, Eq)]
pub struct GenKeys {
    pub naming: Key,
    pub data: Key,
    pub index: Key,
}

// wiped from memory when dropped: the client's, and a read copy's once the
// last read under way lets it go after a lock
impl Drop for GenKeys {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.naming.zeroize();
        self.data.zeroize();
        self.index.zeroize();
    }
}

impl GenKeys {
    pub fn from_secret(naming: Key, secret: &Key) -> GenKeys {
        GenKeys {
            naming,
            data: blake3::derive_key(CONTEXT_DATA, secret),
            index: blake3::derive_key(CONTEXT_INDEX, secret),
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        [self.naming, self.data, self.index].concat()
    }

    pub fn from_bytes(b: &[u8]) -> Result<GenKeys, Error> {
        if b.len() != 96 {
            return Err(Error::Corrupt("generation keys"));
        }
        let k = |i: usize| -> Key { b[i * 32..i * 32 + 32].try_into().unwrap_or_default() };
        Ok(GenKeys {
            naming: k(0),
            data: k(1),
            index: k(2),
        })
    }

    // the key the next generation seals this one under
    pub fn wrap(&self) -> Key {
        blake3::derive_key(CONTEXT_WRAP, &self.to_bytes())
    }

    // What a locked device seals new files to (inbox.rs): the public half
    // needs no secret, the secret half comes with the generation.
    pub fn inbox_public(&self) -> Key {
        self.inbox_secret().public_key().to_bytes()
    }

    pub fn inbox_open(&self, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        self.inbox_secret()
            .unseal(sealed)
            .map_err(|_| Error::Tampered("not sealed to this generation's inbox"))
    }

    /// What mail to the account is sealed to (core/mail/seal): the secret,
    /// and the public half the device publishes
    pub fn mail_secret(&self) -> Key {
        blake3::derive_key(CONTEXT_MAIL, &self.to_bytes())
    }

    pub fn mail_public(&self) -> Key {
        crypto_box::SecretKey::from_bytes(self.mail_secret()).public_key().to_bytes()
    }

    fn inbox_secret(&self) -> crypto_box::SecretKey {
        crypto_box::SecretKey::from_bytes(blake3::derive_key(CONTEXT_INBOX, &self.to_bytes()))
    }
}

// Every generation a device can open, newest last.
#[derive(Clone, Default)]
pub struct Ring {
    pub gens: std::collections::BTreeMap<u64, GenKeys>,
}

impl Ring {
    pub fn current(&self) -> (u64, &GenKeys) {
        match self.gens.iter().next_back() {
            Some((g, k)) => (*g, k),
            None => (0, &EMPTY),
        }
    }

    pub fn gen(&self, g: u64) -> Result<&GenKeys, Error> {
        self.gens.get(&g).ok_or(Error::Refused(format!(
            "no keys for generation {g} on this device"
        )))
    }

    pub fn naming(&self) -> &Key {
        &self.current().1.naming
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = b"CTYRING1".to_vec();
        for (g, k) in &self.gens {
            out.extend_from_slice(&g.to_le_bytes());
            out.extend_from_slice(&k.to_bytes());
        }
        out
    }

    pub fn decode(b: &[u8]) -> Result<Ring, Error> {
        let body = b
            .strip_prefix(b"CTYRING1")
            .ok_or(Error::Corrupt("key ring"))?;
        if body.len() % 104 != 0 {
            return Err(Error::Corrupt("key ring"));
        }
        let mut gens = std::collections::BTreeMap::new();
        for e in body.chunks(104) {
            let g = u64::from_le_bytes(e[..8].try_into().unwrap_or_default());
            gens.insert(g, GenKeys::from_bytes(&e[8..])?);
        }
        Ok(Ring { gens })
    }
}

static EMPTY: GenKeys = GenKeys {
    naming: [0; 32],
    data: [0; 32],
    index: [0; 32],
};

// Who signs for an owner: the root in force, and the devices of its account.
// `owner` names the account (its first root); after a hand-over it signs
// nothing that counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signers {
    pub owner: Key,
    // none: no root counts (a box that held the account and lost it)
    pub root: Option<Key>,
    pub devices: Vec<Key>,
    // what counts of devices that left (left.rs); nothing, unless read
    pub left: crate::left::Stays,
}

impl Signers {
    // an owner with no account yet: its first root alone
    pub fn root(owner: Key) -> Signers {
        Signers {
            owner,
            root: Some(owner),
            devices: vec![],
            left: Default::default(),
        }
    }

    pub fn accepts(&self, signer: &Key) -> bool {
        match &self.root {
            Some(root) => commonty_storage_core::account::may_sign(root, &self.devices, signer),
            None => self.devices.contains(signer),
        }
    }

    // Whether a stored record counts: its signer is listed now, or left and
    // a listed device wrote down that this record of it stays. Only for what
    // was made; what may be done now is asked of `accepts`
    pub fn counts(&self, signer: &Key, record: impl FnOnce() -> [u8; 32]) -> bool {
        self.accepts(signer) || (self.left.devices().any(|d| d == signer) && self.left.has(signer, &record()))
    }
}

// The owner's root: the master key, which written out is the recovery key.
// Only the recovery key holds it; devices hold their own keys and the
// generations sealed to them. It signs the account's first link (and any
// link after, to take the account back), and opens every generation sealed
// to its recovery half.
#[derive(Clone)]
pub struct Keys {
    master: Key,
    signing: SigningKey,
}

const CONTEXT_CHUNK_ID: &str = "commonty storage 2026-12 chunk id";
const CONTEXT_DATA: &str = "commonty storage 2026-12 chunk encryption";
const CONTEXT_INDEX: &str = "commonty storage 2026-12 index encryption";
const CONTEXT_SIGNING: &str = "commonty storage 2026-12 stripe signing";
const CONTEXT_RECOVERY_SEAL: &str = "commonty storage 2026-12 recovery seal";
const CONTEXT_WRAP: &str = "commonty storage 2026-12 previous generation";
const CONTEXT_INBOX: &str = "commonty storage 2026-12 locked inbox";
const CONTEXT_MAIL: &str = "commonty mail 2026-12 inbox";
const RECOVERY_PREFIX: &str = "CRK1";
// Crockford's base32: no I, L, O or U to misread
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl Keys {
    pub fn from_master(master: Key) -> Keys {
        Keys {
            master,
            signing: SigningKey::from_bytes(&blake3::derive_key(CONTEXT_SIGNING, &master)),
        }
    }

    pub fn generate() -> Result<Keys, Error> {
        let mut master = [0u8; 32];
        getrandom::getrandom(&mut master)
            .map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
        Ok(Keys::from_master(master))
    }

    pub fn master(&self) -> &Key {
        &self.master
    }

    // generation 0: the keys every device used before generations
    pub fn gen0(&self) -> GenKeys {
        GenKeys {
            naming: blake3::derive_key(CONTEXT_CHUNK_ID, &self.master),
            data: blake3::derive_key(CONTEXT_DATA, &self.master),
            index: blake3::derive_key(CONTEXT_INDEX, &self.master),
        }
    }

    pub fn signer(&self) -> &SigningKey {
        &self.signing
    }

    fn recovery_secret(&self) -> crypto_box::SecretKey {
        crypto_box::SecretKey::from_bytes(blake3::derive_key(CONTEXT_RECOVERY_SEAL, &self.master))
    }

    // what each generation is sealed to, so the recovery key opens them all
    pub fn recovery_public(&self) -> Key {
        self.recovery_secret().public_key().to_bytes()
    }

    pub fn unseal(&self, sealed: &[u8]) -> Result<Vec<u8>, Error> {
        self.recovery_secret()
            .unseal(sealed)
            .map_err(|_| Error::Tampered("not sealed to the recovery key"))
    }

    pub fn owner(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }

    // a short form of the owner key, shown on both devices when one approves
    // the other, so a box swapping in another owner's answer is noticed
    pub fn fingerprint(&self) -> String {
        show_fingerprint(&fingerprint_bytes(&self.owner()))
    }

    pub fn fingerprint_bytes(&self) -> [u8; 16] {
        fingerprint_bytes(&self.owner())
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        Signer::sign(&self.signing, message).to_bytes()
    }

    // the master key and a 2-byte check, base32 in groups of five
    pub fn recovery_key(&self) -> String {
        let mut bytes = self.master.to_vec();
        bytes.extend_from_slice(&blake3::hash(&self.master).as_bytes()[..2]);
        let mut out = String::from(RECOVERY_PREFIX);
        for (i, c) in base32(&bytes).chars().enumerate() {
            if i % 5 == 0 {
                out.push('-');
            }
            out.push(c);
        }
        out
    }

    pub fn from_recovery(text: &str) -> Result<Keys, Error> {
        let body: String = text
            .trim()
            .strip_prefix(RECOVERY_PREFIX)
            .ok_or(Error::BadRecoveryKey)?
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect();
        let bytes = unbase32(&body).ok_or(Error::BadRecoveryKey)?;
        if bytes.len() != 34 {
            return Err(Error::BadRecoveryKey);
        }
        let mut master = [0u8; 32];
        master.copy_from_slice(&bytes[..32]);
        if blake3::hash(&master).as_bytes()[..2] != bytes[32..] {
            return Err(Error::BadRecoveryKey);
        }
        Ok(Keys::from_master(master))
    }
}

// 128 bits of the owner key's hash: what the fingerprint shows
pub fn fingerprint_bytes(owner: &Key) -> [u8; 16] {
    let h = blake3::hash(owner);
    let mut out = [0u8; 16];
    out.copy_from_slice(&h.as_bytes()[..16]);
    out
}

// strict: a small-order (weak) key, or a non-canonical signature, never verifies
// A point encoded the one way: y below the field's prime (2^255 - 19). A
// non-canonical key or R is refused here and by the Workers alike, so the two
// never disagree on a signature
pub fn canonical(b: &[u8; 32]) -> bool {
    // the prime, little-endian: ed ff .. ff 7f
    let mut y = *b;
    y[31] &= 0x7f;
    let mut i = 31;
    loop {
        let p = if i == 0 { 0xed } else if i == 31 { 0x7f } else { 0xff };
        if y[i] != p {
            return y[i] < p;
        }
        if i == 0 {
            return false;
        }
        i -= 1;
    }
}

// a signature's R and the key both canonical (see `canonical`)
pub fn canonical_sig(key: &[u8; 32], signature: &[u8; 64]) -> bool {
    let mut r = [0u8; 32];
    r.copy_from_slice(&signature[..32]);
    canonical(key) && canonical(&r)
}

pub fn verify(owner: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    if !canonical_sig(owner, signature) {
        return false;
    }
    match VerifyingKey::from_bytes(owner) {
        Ok(key) => key
            .verify_strict(message, &ed25519_dalek::Signature::from_bytes(signature))
            .is_ok(),
        Err(_) => false,
    }
}

pub fn show_fingerprint(fp: &[u8; 16]) -> String {
    grouped(&base32(fp))
}

pub(crate) fn grouped(text: &str) -> String {
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(c);
    }
    out
}

pub(crate) fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &b in bytes {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub(crate) fn unbase32(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in text.chars() {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        let v = ALPHABET.iter().position(|&a| a as char == c)? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_to_a_box_opens_with_its_signing_key_alone() {
        let k = SigningKey::from_bytes(&[7; 32]);
        let sealed = seal_to(&box_seal_public(&k.verifying_key().to_bytes()).unwrap(), b"whose").unwrap();
        assert_eq!(box_unseal(&k, &sealed).unwrap(), b"whose");
        assert!(box_unseal(&SigningKey::from_bytes(&[8; 32]), &sealed).is_err());
    }

    // The identity point as a key, with R the identity and S zero: a plain
    // Ed25519 check takes it for any message; the strict one never does
    #[test]
    fn a_small_order_key_signs_nothing() {
        use ed25519_dalek::Verifier;
        let mut identity = [0u8; 32];
        identity[0] = 1;
        let mut sig = [0u8; 64];
        sig[0] = 1;
        let k = VerifyingKey::from_bytes(&identity).unwrap();
        let s = ed25519_dalek::Signature::from_bytes(&sig);
        assert!(k.verify(b"anything", &s).is_ok(), "the plain check takes it");
        assert!(!verify(&identity, b"anything", &sig), "the strict one does not");
        // and nobody is the root in a Signers that holds none
        let nobody = Signers {
            owner: identity,
            root: None,
            devices: vec![],
            left: Default::default(),
        };
        assert!(!nobody.accepts(&identity) && !nobody.accepts(&[0; 32]));
    }

    // A signature whose R is the identity, made with a real key: a plain check
    // takes it, the strict one refuses it (the Workers do too, worker.test.mjs)
    #[test]
    fn a_small_order_r_signs_nothing() {
        use ed25519_dalek::Verifier;
        let unhex = |h: &str| -> Vec<u8> { (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect() };
        let mut key = [0u8; 32];
        key.copy_from_slice(&unhex("5205d287edc0e48a18528cc1cf2bde5a8aea3917244188c0fa8f0368826ff5bf"));
        let msg = unhex("636f6d6d6f6e747920736d616c6c2d6f726465722052");
        let mut sig = [0u8; 64];
        sig.copy_from_slice(&unhex("01000000000000000000000000000000000000000000000000000000000000000ed2c78d8e94fa0e28ce94f0947dea57b643fe8b5f998abc6a9e9bb4fb282a0b"));
        let k = VerifyingKey::from_bytes(&key).unwrap();
        assert!(k.verify(&msg, &ed25519_dalek::Signature::from_bytes(&sig)).is_ok(), "the plain check takes it");
        assert!(!verify(&key, &msg, &sig), "the strict one does not");
    }

    // y at or above the prime is a second encoding of a point: refused
    #[test]
    fn only_canonical_points_sign() {
        let mut p = [0xffu8; 32];
        p[0] = 0xed;
        p[31] = 0x7f;
        assert!(!canonical(&p));
        let mut below = p;
        below[0] = 0xec;
        assert!(canonical(&below));
        let mut high = p;
        high[0] = 0xee;
        assert!(!canonical(&high));
        assert!(canonical(&[0; 32]));
        let k = SigningKey::from_bytes(&[3; 32]);
        let sig = ed25519_dalek::Signer::sign(&k, b"m").to_bytes();
        assert!(verify(&k.verifying_key().to_bytes(), b"m", &sig));
    }

    #[test]
    fn recovery_key_round_trips_and_catches_typos() {
        let keys = Keys::generate().unwrap();
        let text = keys.recovery_key();
        let back = Keys::from_recovery(&text).unwrap();
        assert_eq!(back.master(), keys.master());
        assert_eq!(back.owner(), keys.owner());
        // lower case and misread letters still work
        assert!(Keys::from_recovery(&text.to_lowercase().replace("crk1", "CRK1")).is_ok());
        let mut typo: Vec<char> = text.chars().collect();
        let at = typo.len() - 3;
        typo[at] = if typo[at] == 'A' { 'B' } else { 'A' };
        let typo: String = typo.into_iter().collect();
        assert!(Keys::from_recovery(&typo).is_err());
    }
}

#[cfg(test)]
mod key_in_tests {
    use super::*;

    // All a service keeps here is under its key: no error, and no damage to
    // one file, makes another in its place
    #[test]
    fn a_key_that_does_not_read_is_never_made_again() {
        let dir = tempfile::TempDir::new().unwrap();
        let device = FileDeviceKey::from_secret([7; 32]);
        let k = key_in(dir.path(), &device).unwrap();
        let at = dir.path().join("key.sealed");
        let twins = crate::kept::twins(&at);
        let held = std::fs::read(&twins[0]).unwrap();
        for bad in crate::kept::every_damage(&held).step_by(7) {
            for t in &twins {
                std::fs::write(t, &bad).unwrap();
                assert_eq!(*key_in(dir.path(), &device).unwrap(), *k);
            }
            twins.iter().for_each(|t| std::fs::write(t, &bad).unwrap());
            assert!(key_in(dir.path(), &device).is_err());
            twins.iter().for_each(|t| std::fs::write(t, &held).unwrap());
        }
        // another device's key opens nothing, and changes nothing
        assert!(key_in(dir.path(), &FileDeviceKey::from_secret([8; 32])).is_err());
        assert_eq!(*key_in(dir.path(), &device).unwrap(), *k);
        // an earlier release's one file is taken over; one not to be read is an error
        let old = tempfile::TempDir::new().unwrap();
        std::fs::copy(&at, old.path().join("key.sealed")).unwrap();
        assert_eq!(*key_in(old.path(), &device).unwrap(), *k);
        let third = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(third.path().join("key.sealed")).unwrap();
        assert!(key_in(third.path(), &device).is_err());
    }
}
