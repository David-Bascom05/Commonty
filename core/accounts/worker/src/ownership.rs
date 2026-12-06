//! Verifiable encryption of an account identity without disclosing which
//! current device enrolled the box. CDS OR composition of generalized Schnorr
//! statements, made noninteractive with Fiat–Shamir over the entire statement.
//! See docs/design/ownership-protocol.md for assumptions and transport leakage.
//! This is NOT a proof that a host is honest, or anonymous network transport.

use commonty_accounts_core::log::Key;
use curve25519_dalek::{constants::RISTRETTO_BASEPOINT_POINT as G, ristretto::{CompressedRistretto, RistrettoPoint}, scalar::Scalar, traits::Identity};
use rand_core::{CryptoRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};
use zeroize::Zeroize;

// Explicit implementation bound, not a caller-selected anonymity subset. The
// authority returns an observable RosterTooLarge error above it; it must never
// truncate the current roster. Proof bytes are 64 + 96*n, outside job envelopes.
pub const MAX_ROSTER: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error { Point, Scalar, Roster, RosterTooLarge, Witness, Proof, Encoding }

// Never Debug/Serialize. Device-local secrets and owner opening randomness are
// persisted only via the installed client's protected/encrypted key storage.
pub struct Secret(Scalar);
impl Drop for Secret { fn drop(&mut self) { self.0.zeroize(); } }
impl Secret {
    pub fn random(rng: &mut (impl CryptoRng + RngCore)) -> Self {
        loop { let s = Scalar::random(rng); if s != Scalar::ZERO { return Self(s); } }
    }
    pub fn from_bytes(bytes: Key) -> Result<Self, Error> {
        let s = scalar(bytes)?;
        if s == Scalar::ZERO { return Err(Error::Scalar); }
        Ok(Self(s))
    }
    pub fn bytes(&self) -> Key { self.0.to_bytes() }
    pub fn public(&self) -> Key { (self.0 * G).compress().to_bytes() }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub device: Key,
    pub account: Key,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub fleet: Key,
    pub roster_revision: u64,
    pub admin_epoch: u64,
    pub box_key: Key,
    pub box_revision: u64,
    // Enrollment, pause, retire, resume, or scoped job consent: distinct
    // digests of their complete canonical requests, never a freeform label.
    pub purpose: Key,
    pub nonce: Key,
    pub expires_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ciphertext { pub c1: Key, pub c2: Key }

/// Scoped equality of two hidden owners, including different admin epochs.
/// Generalized Schnorr proves C1a=ra*G, C1b=rb*G and
/// C2a-C2b=ra*Ya-rb*Yb. Neither plaintext nor a reusable owner tag is released.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SameOwner { pub challenge: Key, pub left_response: Key, pub right_response: Key }

fn same_challenge(left: &Ciphertext, right: &Ciphertext, ya: &Key, yb: &Key, context: &[u8], commitments: &[RistrettoPoint; 3]) -> Scalar {
    let mut h = Sha512::new(); h.update(b"commonty scoped equal encrypted owners v1\0");
    for p in [ya, yb, &left.c1, &left.c2, &right.c1, &right.c2] { h.update(p); }
    h.update((context.len() as u64).to_be_bytes()); h.update(context);
    for p in commitments { h.update(p.compress().as_bytes()); }
    Scalar::from_bytes_mod_order_wide(&h.finalize().into())
}

#[allow(clippy::too_many_arguments)]
pub fn prove_same(left: &Ciphertext, right: &Ciphertext, ya: &Key, yb: &Key, ra: &Secret, rb: &Secret, context: &[u8], rng: &mut (impl CryptoRng + RngCore)) -> Result<SameOwner, Error> {
    let a = point(*ya)?; let b = point(*yb)?;
    if left.c1 != ra.public() || right.c1 != rb.public() || point(left.c2)? - point(right.c2)? != ra.0 * a - rb.0 * b { return Err(Error::Witness); }
    let ka = Secret::random(rng); let kb = Secret::random(rng);
    let c = same_challenge(left, right, ya, yb, context, &[ka.0 * G, kb.0 * G, ka.0 * a - kb.0 * b]);
    Ok(SameOwner { challenge: c.to_bytes(), left_response: (ka.0 + c * ra.0).to_bytes(), right_response: (kb.0 + c * rb.0).to_bytes() })
}

pub fn verify_same(left: &Ciphertext, right: &Ciphertext, ya: &Key, yb: &Key, context: &[u8], proof: &SameOwner) -> Result<(), Error> {
    let c = scalar(proof.challenge)?; let za = scalar(proof.left_response)?; let zb = scalar(proof.right_response)?;
    let a = point(*ya)?; let b = point(*yb)?;
    let commitments = [za * G - c * point(left.c1)?, zb * G - c * point(right.c1)?, za * a - zb * b - c * (point(left.c2)? - point(right.c2)?)];
    if same_challenge(left, right, ya, yb, context, &commitments) == c { Ok(()) } else { Err(Error::Proof) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch { pub challenge: Key, pub device_response: Key, pub random_response: Key }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof { pub ciphertext: Ciphertext, pub branches: Vec<Branch> }

fn point(b: Key) -> Result<RistrettoPoint, Error> {
    let p = CompressedRistretto(b).decompress().ok_or(Error::Point)?;
    if p == RistrettoPoint::identity() { return Err(Error::Point); }
    Ok(p)
}
fn scalar(b: Key) -> Result<Scalar, Error> { Option::from(Scalar::from_canonical_bytes(b)).ok_or(Error::Scalar) }

pub fn account_point(fleet: &Key, account: &Key) -> Key {
    let mut h = Sha512::new();
    h.update(b"commonty moderation stable account v1\0"); h.update(fleet); h.update(account);
    RistrettoPoint::from_uniform_bytes(&h.finalize().into()).compress().to_bytes()
}

fn roster(entries: &[Member]) -> Result<Vec<RistrettoPoint>, Error> {
    if entries.is_empty() { return Err(Error::Roster); }
    if entries.len() > MAX_ROSTER { return Err(Error::RosterTooLarge); }
    if entries.windows(2).any(|w| w[0].device >= w[1].device) { return Err(Error::Roster); }
    entries.iter().map(|m| point(m.device)).collect()
}

fn challenge(ctx: &Context, entries: &[Member], admin: &Key, ct: &Ciphertext, commitments: &[[RistrettoPoint; 3]]) -> Scalar {
    let mut h = Sha512::new();
    h.update(b"commonty box owner OR encryption proof v1\0");
    h.update(ctx.fleet); h.update(ctx.roster_revision.to_be_bytes()); h.update(ctx.admin_epoch.to_be_bytes());
    h.update(ctx.box_key); h.update(ctx.box_revision.to_be_bytes()); h.update(ctx.purpose);
    h.update(ctx.nonce); h.update(ctx.expires_at.to_be_bytes());
    h.update(admin); h.update(ct.c1); h.update(ct.c2); h.update((entries.len() as u64).to_be_bytes());
    for m in entries { h.update(m.device); h.update(m.account); }
    for triple in commitments { for p in triple { h.update(p.compress().as_bytes()); } }
    Scalar::from_bytes_mod_order_wide(&h.finalize().into())
}

pub fn encrypt(fleet: &Key, account: &Key, admin: &Key, random: &Secret) -> Result<Ciphertext, Error> {
    let y = point(*admin)?;
    let q = point(account_point(fleet, account))?;
    let c2 = (q + random.0 * y).compress().to_bytes();
    point(c2)?;
    Ok(Ciphertext { c1: random.public(), c2 })
}

/// Prove knowledge of (x,r) in ONE branch, simultaneously:
/// P_i=xG; C1=rG; C2-H(fleet,account_i)=rY. The same r response
/// occurs in both encryption equations. Omitting either enables framing.
#[allow(clippy::too_many_arguments)]
pub fn prove(
    ctx: &Context, entries: &[Member], admin: &Key, ct: &Ciphertext,
    device: &Secret, opening: &Secret, rng: &mut (impl CryptoRng + RngCore),
) -> Result<Proof, Error> {
    let points = roster(entries)?;
    let y = point(*admin)?; let c1 = point(ct.c1)?; let c2 = point(ct.c2)?;
    let own = entries.iter().position(|m| m.device == device.public()).ok_or(Error::Witness)?;
    if encrypt(&ctx.fleet, &entries[own].account, admin, opening)? != *ct { return Err(Error::Witness); }
    let kx = Secret::random(rng); let kr = Secret::random(rng);
    let mut branches = Vec::with_capacity(entries.len());
    let mut commitments = Vec::with_capacity(entries.len());
    let mut sum = Scalar::ZERO;
    for (i, m) in entries.iter().enumerate() {
        if i == own {
            branches.push(Branch { challenge: [0; 32], device_response: [0; 32], random_response: [0; 32] });
            commitments.push([kx.0 * G, kr.0 * G, kr.0 * y]);
        } else {
            let c = Scalar::random(rng); let zx = Scalar::random(rng); let zr = Scalar::random(rng);
            let q = point(account_point(&ctx.fleet, &m.account))?;
            commitments.push([zx * G - c * points[i], zr * G - c * c1, zr * y - c * (c2 - q)]);
            branches.push(Branch { challenge: c.to_bytes(), device_response: zx.to_bytes(), random_response: zr.to_bytes() });
            sum += c;
        }
    }
    let c = challenge(ctx, entries, admin, ct, &commitments) - sum;
    branches[own] = Branch { challenge: c.to_bytes(), device_response: (kx.0 + c * device.0).to_bytes(), random_response: (kr.0 + c * opening.0).to_bytes() };
    Ok(Proof { ciphertext: ct.clone(), branches })
}

/// The authority supplies its full canonical CURRENT roster and exact issued
/// context. A proof's own roster or caller-chosen subset is never accepted.
pub fn verify(ctx: &Context, entries: &[Member], admin: &Key, proof: &Proof) -> Result<(), Error> {
    let points = roster(entries)?;
    if proof.branches.len() != entries.len() { return Err(Error::Roster); }
    let y = point(*admin)?; let c1 = point(proof.ciphertext.c1)?; let c2 = point(proof.ciphertext.c2)?;
    let mut commitments = Vec::with_capacity(entries.len());
    let mut sum = Scalar::ZERO;
    for ((m, p), branch) in entries.iter().zip(points).zip(&proof.branches) {
        let c = scalar(branch.challenge)?; let zx = scalar(branch.device_response)?; let zr = scalar(branch.random_response)?;
        let q = point(account_point(&ctx.fleet, &m.account))?;
        commitments.push([zx * G - c * p, zr * G - c * c1, zr * y - c * (c2 - q)]);
        sum += c;
    }
    if sum != challenge(ctx, entries, admin, &proof.ciphertext, &commitments) { return Err(Error::Proof); }
    Ok(())
}

/// Locally on an admin client only. The returned group point is matched to
/// public stable account IDs locally; the Worker never receives this key.
pub fn open(admin: &Secret, ct: &Ciphertext) -> Result<Key, Error> {
    Ok((point(ct.c2)? - admin.0 * point(ct.c1)?).compress().to_bytes())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Knowledge { pub challenge: Key, pub response: Key }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Different { pub blinded_difference: Key, pub challenge: Key, pub scale_response: Key, pub product_response: Key }

/// Proves that this ciphertext does NOT contain the targeted account point,
/// without revealing which other account it contains. Used only in an
/// exhaustive, revision-bound moderation partition, never as an owner tag.
pub fn prove_different(admin: &Secret, ct: &Ciphertext, target: &Key, context: &[u8], rng: &mut (impl CryptoRng + RngCore)) -> Result<Different, Error> {
    let y = admin.0 * G; let c1 = point(ct.c1)?; let c2 = point(ct.c2)?; let q = point(*target)?;
    let t = Secret::random(rng); let z = t.0 * admin.0;
    let v = t.0 * (c2 - q) - z * c1;
    if v == RistrettoPoint::identity() { return Err(Error::Witness); }
    let kt = Secret::random(rng); let kz = Secret::random(rng);
    let c = knowledge_challenge(b"commonty moderation non-target v1\0", context,
        &[y, c1, c2, q, v, kt.0 * y - kz.0 * G, kt.0 * (c2 - q) - kz.0 * c1]);
    Ok(Different { blinded_difference: v.compress().to_bytes(), challenge: c.to_bytes(), scale_response: (kt.0 + c * t.0).to_bytes(), product_response: (kz.0 + c * z).to_bytes() })
}

pub fn verify_different(admin: &Key, ct: &Ciphertext, target: &Key, context: &[u8], proof: &Different) -> Result<(), Error> {
    let y = point(*admin)?; let c1 = point(ct.c1)?; let c2 = point(ct.c2)?; let q = point(*target)?;
    let v = point(proof.blinded_difference)?; let c = scalar(proof.challenge)?;
    let t = scalar(proof.scale_response)?; let z = scalar(proof.product_response)?;
    if c != knowledge_challenge(b"commonty moderation non-target v1\0", context,
        &[y, c1, c2, q, v, t * y - z * G, t * (c2 - q) - z * c1 - c * v]) { return Err(Error::Proof); }
    Ok(())
}

fn knowledge_challenge(domain: &[u8], context: &[u8], points: &[RistrettoPoint]) -> Scalar {
    let mut h = Sha512::new(); h.update(domain); h.update((context.len() as u64).to_be_bytes()); h.update(context);
    for p in points { h.update(p.compress().as_bytes()); }
    Scalar::from_bytes_mod_order_wide(&h.finalize().into())
}

// Separate device privacy keys require possession, not merely a named
// account's signature over somebody else's public point.
pub fn possess(secret: &Secret, context: &[u8], rng: &mut (impl CryptoRng + RngCore)) -> Knowledge {
    let nonce = Secret::random(rng);
    let c = knowledge_challenge(b"commonty privacy key possession v1\0", context, &[secret.0 * G, nonce.0 * G]);
    Knowledge { challenge: c.to_bytes(), response: (nonce.0 + c * secret.0).to_bytes() }
}

pub fn verify_possession(public: &Key, context: &[u8], proof: &Knowledge) -> Result<(), Error> {
    let p = point(*public)?; let c = scalar(proof.challenge)?; let z = scalar(proof.response)?;
    if c != knowledge_challenge(b"commonty privacy key possession v1\0", context, &[p, z * G - c * p]) { return Err(Error::Proof); }
    Ok(())
}

// Chaum–Pedersen proof of opening: y is shared by Y=yG and C2-Q=yC1.
// context binds the exact administrative action, not a general decryption API.
pub fn prove_opening(admin: &Secret, ct: &Ciphertext, context: &[u8], rng: &mut (impl CryptoRng + RngCore)) -> Result<(Key, Knowledge), Error> {
    let c1 = point(ct.c1)?; let c2 = point(ct.c2)?; let y = admin.0 * G;
    let q = c2 - admin.0 * c1; let k = Secret::random(rng);
    let c = knowledge_challenge(b"commonty moderation opening v1\0", context, &[y, c1, c2, q, k.0 * G, k.0 * c1]);
    Ok((q.compress().to_bytes(), Knowledge { challenge: c.to_bytes(), response: (k.0 + c * admin.0).to_bytes() }))
}

pub fn verify_opening(admin: &Key, ct: &Ciphertext, account: &Key, context: &[u8], proof: &Knowledge) -> Result<(), Error> {
    let y = point(*admin)?; let c1 = point(ct.c1)?; let c2 = point(ct.c2)?; let q = point(*account)?;
    let c = scalar(proof.challenge)?; let z = scalar(proof.response)?;
    if c != knowledge_challenge(b"commonty moderation opening v1\0", context, &[y, c1, c2, q, z * G - c * y, z * c1 - c * (c2 - q)]) { return Err(Error::Proof); }
    Ok(())
}

impl Proof {
    pub fn bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(64 + 96 * self.branches.len());
        b.extend_from_slice(&self.ciphertext.c1); b.extend_from_slice(&self.ciphertext.c2);
        for p in &self.branches { b.extend_from_slice(&p.challenge); b.extend_from_slice(&p.device_response); b.extend_from_slice(&p.random_response); }
        b
    }
    #[allow(clippy::chunks_exact_to_as_chunks)] // as_chunks requires newer than the pure protocol's Rust 1.85 baseline.
    pub fn from_bytes(bytes: &[u8], members: usize) -> Result<Self, Error> {
        if members == 0 || members > MAX_ROSTER { return Err(Error::RosterTooLarge); }
        if bytes.len() != 64 + 96 * members { return Err(Error::Encoding); }
        let key = |s: &[u8]| -> Key { let mut k = [0; 32]; k.copy_from_slice(s); k };
        let ciphertext = Ciphertext { c1: key(&bytes[..32]), c2: key(&bytes[32..64]) };
        let branches = bytes[64..].chunks_exact(96).map(|p| Branch {
            challenge: key(&p[..32]), device_response: key(&p[32..64]), random_response: key(&p[64..]),
        }).collect();
        Ok(Self { ciphertext, branches })
    }
}
