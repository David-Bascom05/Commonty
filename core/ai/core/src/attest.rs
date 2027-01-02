//! A box's evidence, checked before a prompt goes to it (docs/design/ai.md,
//! Attestation). David (answer 1): build around attestation, do not wait
//! for it. The check is here and the router calls it on every box that is
//! not the member's own; it answers attested, promised (no evidence yet)
//! or refused. Refused is never used. Promised is used until the fleet
//! turns `ai.requireAttestation` on, and every answer says which.
//!
//! The evidence is a TPM 2.0 quote (`TPMS_ATTEST`, type quote) signed by the
//! box's attestation key (ECDSA P-256 over SHA-256), over SHA-256 PCRs, its
//! `extraData` binding the device's fresh nonce and the box's transport
//! key, and its PCRs those the release log measured for that release.
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const MAGIC: u32 = 0xff54_4347;
const ST_ATTEST_QUOTE: u16 = 0x8018;
const ALG_SHA256: u16 = 0x000b;
const ALG_ECDSA: u16 = 0x0018;
/// what `extraData` is the hash of, before the nonce and the key
pub const CONTEXT: &[u8] = b"commonty-ai-attest-v1";
pub const MOST_QUOTE: usize = 2048;

/// What a member's device knows of where an answer ran
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Proof {
    /// the member's own device or box: nothing to prove to themselves
    Own,
    /// the box's quote checked
    Attested,
    /// the signed-image promise, without proof (no evidence yet)
    Promised,
}

/// A box's evidence, as it sends it with its offer
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    /// the release the box says it runs (its counter)
    pub release: u64,
    /// TPMS_ATTEST, hex
    pub quote: String,
    /// TPMT_SIGNATURE (ECDSA, SHA-256), hex
    pub signature: String,
    /// the quoted PCRs' SHA-256 values, hex, by index
    pub pcrs: BTreeMap<u8, String>,
}

/// What the release log measured, per release: each PCR's expected value
pub type Measurements = BTreeMap<u64, BTreeMap<u8, String>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Format(&'static str),
    Signature,
    Nonce,
    UnknownRelease(u64),
    Pcr(u8),
    Selection,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Format(w) => write!(f, "the box's quote is not a TPM quote ({w})"),
            Refused::Signature => write!(f, "the box's quote is not signed by its attestation key"),
            Refused::Nonce => write!(f, "the box's quote is not for this request or this box"),
            Refused::UnknownRelease(r) => write!(f, "release {r} is not one the release log measured"),
            Refused::Pcr(i) => write!(f, "PCR {i} is not what the release measured"),
            Refused::Selection => write!(f, "the quote does not cover the measured PCRs"),
        }
    }
}

/// What the router does with a box
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Use(Proof),
    Skip(String),
}

/// `extraData` for a request: binds the device's nonce and the box's key
pub fn binding(nonce: &[u8; 32], transport_key: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(CONTEXT);
    h.update(nonce);
    h.update(transport_key);
    h.finalize().into()
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Refused> {
        if self.0.len() < n {
            return Err(Refused::Format("short"));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8, Refused> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Refused> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, Refused> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn sized(&mut self) -> Result<&'a [u8], Refused> {
        let n = self.u16()? as usize;
        self.take(n)
    }
}

/// The parts of a quote the check reads
#[derive(Debug, PartialEq, Eq)]
pub struct Quote {
    pub extra: Vec<u8>,
    /// SHA-256 bank only: the selected PCR indexes
    pub selected: Vec<u8>,
    pub digest: Vec<u8>,
}

pub fn parse_quote(bytes: &[u8]) -> Result<Quote, Refused> {
    if bytes.len() > MOST_QUOTE {
        return Err(Refused::Format("too long"));
    }
    let mut c = Cursor(bytes);
    if c.u32()? != MAGIC {
        return Err(Refused::Format("magic"));
    }
    if c.u16()? != ST_ATTEST_QUOTE {
        return Err(Refused::Format("not a quote"));
    }
    c.sized()?; // qualifiedSigner
    let extra = c.sized()?.to_vec();
    c.take(17)?; // clockInfo
    c.take(8)?; // firmwareVersion
    let banks = c.u32()?;
    if banks != 1 {
        return Err(Refused::Selection);
    }
    if c.u16()? != ALG_SHA256 {
        return Err(Refused::Selection);
    }
    let n = c.u8()? as usize;
    if n == 0 || n > 4 {
        return Err(Refused::Format("selection size"));
    }
    let bits = c.take(n)?;
    let mut selected = vec![];
    for (byte, b) in bits.iter().enumerate() {
        for bit in 0..8 {
            if b & (1 << bit) != 0 {
                selected.push((byte * 8 + bit) as u8);
            }
        }
    }
    let digest = c.sized()?.to_vec();
    if !c.0.is_empty() {
        return Err(Refused::Format("trailing bytes"));
    }
    Ok(Quote { extra, selected, digest })
}

fn parse_signature(bytes: &[u8]) -> Result<Signature, Refused> {
    let mut c = Cursor(bytes);
    if c.u16()? != ALG_ECDSA || c.u16()? != ALG_SHA256 {
        return Err(Refused::Format("signature scheme"));
    }
    let pad = |b: &[u8]| -> Result<[u8; 32], Refused> {
        if b.len() > 32 {
            return Err(Refused::Format("signature size"));
        }
        let mut out = [0u8; 32];
        out[32 - b.len()..].copy_from_slice(b);
        Ok(out)
    };
    let r = pad(c.sized()?)?;
    let s = pad(c.sized()?)?;
    if !c.0.is_empty() {
        return Err(Refused::Format("trailing bytes"));
    }
    Signature::from_scalars(r, s).map_err(|_| Refused::Signature)
}

/// The evidence checked: signed by `ak` (the box's attestation key, SEC1),
/// for this nonce and this box's transport key, its PCRs the release log's
pub fn verify(e: &Evidence, ak: &[u8], nonce: &[u8; 32], transport_key: &[u8; 32], measured: &Measurements) -> Result<(), Refused> {
    let quote = hex::decode(&e.quote).map_err(|_| Refused::Format("hex"))?;
    let sig = hex::decode(&e.signature).map_err(|_| Refused::Format("hex"))?;
    let key = VerifyingKey::from_sec1_bytes(ak).map_err(|_| Refused::Signature)?;
    key.verify(&quote, &parse_signature(&sig)?).map_err(|_| Refused::Signature)?;
    let q = parse_quote(&quote)?;
    if q.extra != binding(nonce, transport_key) {
        return Err(Refused::Nonce);
    }
    let want = measured.get(&e.release).ok_or(Refused::UnknownRelease(e.release))?;
    let selected: Vec<u8> = want.keys().copied().collect();
    if q.selected != selected || e.pcrs.keys().copied().collect::<Vec<_>>() != selected {
        return Err(Refused::Selection);
    }
    let mut h = Sha256::new();
    for (i, v) in &e.pcrs {
        if want.get(i) != Some(v) {
            return Err(Refused::Pcr(*i));
        }
        let b = hex::decode(v).map_err(|_| Refused::Format("hex"))?;
        if b.len() != 32 {
            return Err(Refused::Format("PCR size"));
        }
        h.update(&b);
    }
    if q.digest != h.finalize().as_slice() {
        return Err(Refused::Selection);
    }
    Ok(())
}

/// What the router does with a box that is not the member's own
pub fn decide(
    require: bool,
    evidence: Option<&Evidence>,
    ak: Option<&[u8]>,
    nonce: &[u8; 32],
    transport_key: &[u8; 32],
    measured: &Measurements,
) -> Decision {
    match (evidence, ak) {
        (Some(e), Some(ak)) => match verify(e, ak, nonce, transport_key, measured) {
            Ok(()) => Decision::Use(Proof::Attested),
            Err(r) => Decision::Skip(r.to_string()),
        },
        // evidence with no registered key proves nothing, and claims something
        (Some(_), None) => Decision::Skip("the box has no attestation key on record".into()),
        (None, _) if require => Decision::Skip("the fleet needs boxes to attest, and this box cannot yet".into()),
        (None, _) => Decision::Use(Proof::Promised),
    }
}

/// A quote as a TPM writes it, for tests and for the box's side once it
/// quotes: `TPMS_ATTEST` with the SHA-256 bank's `pcrs` selected
pub fn quote_bytes(extra: &[u8], pcrs: &BTreeMap<u8, [u8; 32]>) -> Vec<u8> {
    let mut b = vec![];
    b.extend(MAGIC.to_be_bytes());
    b.extend(ST_ATTEST_QUOTE.to_be_bytes());
    b.extend(34u16.to_be_bytes());
    b.extend([0u8; 34]);
    b.extend((extra.len() as u16).to_be_bytes());
    b.extend(extra);
    b.extend([0u8; 17]);
    b.extend([0u8; 8]);
    b.extend(1u32.to_be_bytes());
    b.extend(ALG_SHA256.to_be_bytes());
    b.push(3);
    let mut bits = [0u8; 3];
    for i in pcrs.keys() {
        bits[(*i / 8) as usize] |= 1 << (i % 8);
    }
    b.extend(bits);
    let mut h = Sha256::new();
    for v in pcrs.values() {
        h.update(v);
    }
    b.extend(32u16.to_be_bytes());
    b.extend(h.finalize());
    b
}

pub fn signature_bytes(sig: &Signature) -> Vec<u8> {
    let (r, s) = sig.split_bytes();
    let mut b = vec![];
    b.extend(ALG_ECDSA.to_be_bytes());
    b.extend(ALG_SHA256.to_be_bytes());
    b.extend(32u16.to_be_bytes());
    b.extend(r.as_slice());
    b.extend(32u16.to_be_bytes());
    b.extend(s.as_slice());
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{signature::Signer, SigningKey};

    fn ak() -> SigningKey {
        SigningKey::from_slice(&[9u8; 32]).unwrap()
    }

    fn pcrs() -> BTreeMap<u8, [u8; 32]> {
        [(0u8, [1u8; 32]), (7, [2u8; 32]), (11, [3u8; 32])].into()
    }

    fn measured() -> Measurements {
        [(42u64, pcrs().into_iter().map(|(i, v)| (i, hex::encode(v))).collect())].into()
    }

    fn evidence(k: &SigningKey, nonce: &[u8; 32], key: &[u8; 32], release: u64, p: &BTreeMap<u8, [u8; 32]>) -> Evidence {
        let q = quote_bytes(&binding(nonce, key), p);
        let sig: Signature = k.sign(&q);
        Evidence {
            release,
            quote: hex::encode(&q),
            signature: hex::encode(signature_bytes(&sig)),
            pcrs: p.iter().map(|(i, v)| (*i, hex::encode(v))).collect(),
        }
    }

    fn public(k: &SigningKey) -> Vec<u8> {
        k.verifying_key().to_sec1_bytes().to_vec()
    }

    #[test]
    fn a_good_quote_is_attested() {
        let (n, t) = ([5u8; 32], [6u8; 32]);
        let e = evidence(&ak(), &n, &t, 42, &pcrs());
        assert_eq!(decide(false, Some(&e), Some(&public(&ak())), &n, &t, &measured()), Decision::Use(Proof::Attested));
        assert_eq!(decide(true, Some(&e), Some(&public(&ak())), &n, &t, &measured()), Decision::Use(Proof::Attested));
    }

    #[test]
    fn evidence_for_another_nonce_key_release_or_signer_is_refused_whatever_the_setting() {
        let (n, t) = ([5u8; 32], [6u8; 32]);
        let m = measured();
        let k = public(&ak());
        let cases = [
            (evidence(&ak(), &[0u8; 32], &t, 42, &pcrs()), "nonce"),
            (evidence(&ak(), &n, &[0u8; 32], 42, &pcrs()), "key"),
            (evidence(&ak(), &n, &t, 41, &pcrs()), "release"),
            (evidence(&SigningKey::from_slice(&[8u8; 32]).unwrap(), &n, &t, 42, &pcrs()), "signer"),
        ];
        for (e, what) in cases {
            for require in [false, true] {
                assert!(matches!(decide(require, Some(&e), Some(&k), &n, &t, &m), Decision::Skip(_)), "{what}");
            }
        }
        // a PCR the release did not measure
        let mut p = pcrs();
        p.insert(7, [9u8; 32]);
        let e = evidence(&ak(), &n, &t, 42, &p);
        assert_eq!(verify(&e, &k, &n, &t, &m), Err(Refused::Pcr(7)));
        // a PCR left out of the quote
        let mut p = pcrs();
        p.remove(&11);
        let e = evidence(&ak(), &n, &t, 42, &p);
        assert_eq!(verify(&e, &k, &n, &t, &m), Err(Refused::Selection));
        // values sent that are not the quoted ones
        let mut e = evidence(&ak(), &n, &t, 42, &pcrs());
        e.pcrs.insert(0, hex::encode([1u8; 32]));
        e.quote = hex::encode(quote_bytes(&binding(&n, &t), &[(0u8, [7u8; 32]), (7, [2u8; 32]), (11, [3u8; 32])].into()));
        assert!(verify(&e, &k, &n, &t, &m).is_err());
    }

    #[test]
    fn no_evidence_is_promised_until_the_fleet_requires_attestation() {
        let (n, t) = ([5u8; 32], [6u8; 32]);
        assert_eq!(decide(false, None, None, &n, &t, &measured()), Decision::Use(Proof::Promised));
        assert!(matches!(decide(true, None, None, &n, &t, &measured()), Decision::Skip(_)));
        // evidence with no key on record is a claim that proves nothing
        let e = evidence(&ak(), &n, &t, 42, &pcrs());
        assert!(matches!(decide(false, Some(&e), None, &n, &t, &measured()), Decision::Skip(_)));
    }

    #[test]
    fn a_garbled_quote_is_refused_not_a_panic() {
        for bytes in [vec![], vec![0xff; 3], vec![0u8; 100], vec![0xff, 0x54, 0x43, 0x47, 0x80, 0x18, 0xff, 0xff]] {
            assert!(parse_quote(&bytes).is_err());
        }
        let q = quote_bytes(&[1, 2], &pcrs());
        for cut in 0..q.len() {
            assert!(parse_quote(&q[..cut]).is_err());
        }
        assert!(parse_quote(&q).is_ok());
    }
}
