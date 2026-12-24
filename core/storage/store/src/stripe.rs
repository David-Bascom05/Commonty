use crate::codec::{Reader, Writer};
use crate::keys::{verify, KeySigner, Signers};
use crate::Error;
use commonty_storage_core::durable::Holder;
use commonty_storage_core::order::Hash;

// What every holder of a stripe keeps beside its piece: the owner-signed
// facts (sizes and each piece's fingerprint) and the unsigned, changing list
// of where the pieces are. Pieces rebuilt by repair are byte-identical, so
// the signed part never changes; only `holders` and `rev` do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stripe {
    pub bundle: Hash,
    pub k: u32,
    pub m: u32,
    pub piece_len: u64,
    pub len: u64,
    pub fingerprints: Vec<Hash>,
    // each piece's Merkle root over its blocks, for spot checks
    pub roots: Vec<Hash>,
    // the owner's root key or one of its devices (keys::Signers)
    pub signer: [u8; 32],
    pub signature: [u8; 64],
    pub rev: u64,
    pub holders: Vec<Holder>,
}

pub fn hex(h: &[u8]) -> String {
    let mut s = String::with_capacity(h.len() * 2);
    for b in h {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn unhex(s: &str) -> Option<Hash> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// What a box says when it holds a sound piece under the name sent, with
/// other content: it keeps the one it has.
pub const OTHER_PIECE: &str = "another piece is held under this name";

pub fn piece_name(bundle: &Hash, k: u32, m: u32, index: u32) -> String {
    let h = hex(bundle);
    format!("pieces/{}/{}.{}-{}.{}", &h[..2], h, k, m, index)
}

pub fn stripe_name(bundle: &Hash, k: u32, m: u32) -> String {
    format!("stripes/{}.{}-{}", hex(bundle), k, m)
}

// "stripes/<hex>.<k>-<m>" back to its parts
pub fn parse_stripe_name(name: &str) -> Option<(Hash, u32, u32)> {
    let rest = name.strip_prefix("stripes/")?;
    let (h, ratio) = rest.split_once('.')?;
    let (k, m) = ratio.split_once('-')?;
    Some((unhex(h)?, k.parse().ok()?, m.parse().ok()?))
}

impl Stripe {
    // Immutable content only: repair can change holders/revision, not admit
    // a new payload under an export-only member's old signing credential.
    pub fn content_commitment(&self) -> [u8; 32] {
        *blake3::hash(&self.signed_part()).as_bytes()
    }

    pub fn n(&self) -> u32 {
        self.k.checked_add(self.m).unwrap_or(0)
    }

    fn signed_part(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(b"commonty stripe v2");
        w.raw(&self.bundle);
        w.u32(self.k);
        w.u32(self.m);
        w.u64(self.piece_len);
        w.u64(self.len);
        w.u64(self.fingerprints.len() as u64);
        for f in &self.fingerprints {
            w.raw(f);
        }
        w.u64(self.roots.len() as u64);
        for r in &self.roots {
            w.raw(r);
        }
        w.buf
    }

    pub fn sign(&mut self, by: &dyn KeySigner) {
        self.signer = by.public();
        self.signature = by.sign(&self.signed_part());
    }

    // signed by the owner or one of its devices, and shaped as the signature says
    pub fn valid(&self, signers: &Signers) -> bool {
        commonty_storage_core::ratio::valid_ratio(self.k as u64,self.m as u64)
            && signers.accepts(&self.signer)
            && self.fingerprints.len() == self.n() as usize
            && self.roots.len() == self.n() as usize
            && self.k >= 1
            && verify(&self.signer, &self.signed_part(), &self.signature)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(&self.signed_part());
        w.raw(&self.signer);
        w.raw(&self.signature);
        w.u64(self.rev);
        w.u64(self.holders.len() as u64);
        for h in &self.holders {
            w.u64(h.piece);
            w.u64(h.place);
            w.u64(h.gen);
        }
        w.buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Stripe, Error> {
        let mut r = Reader::new(bytes);
        if r.raw(18)? != b"commonty stripe v2" {
            return Err(Error::Corrupt("not a stripe record"));
        }
        let bundle = r.hash()?;
        let k = r.u32()?;
        let m = r.u32()?;
        let piece_len = r.u64()?;
        let len = r.u64()?;
        let n = r.count(32)?;
        let mut fingerprints = Vec::with_capacity(n);
        for _ in 0..n {
            fingerprints.push(r.hash()?);
        }
        let n = r.count(32)?;
        let mut roots = Vec::with_capacity(n);
        for _ in 0..n {
            roots.push(r.hash()?);
        }
        let signer = r.hash()?;
        let signature: [u8; 64] = r
            .raw(64)?
            .try_into()
            .map_err(|_| Error::Corrupt("signature"))?;
        let rev = r.u64()?;
        let count = r.count(24)?;
        let mut holders = Vec::with_capacity(count);
        for _ in 0..count {
            holders.push(Holder {
                piece: r.u64()?,
                place: r.u64()?,
                gen: r.u64()?,
            });
        }
        Ok(Stripe {
            bundle,
            k,
            m,
            piece_len,
            len,
            fingerprints,
            roots,
            signer,
            signature,
            rev,
            holders,
        })
    }
}

// Where the owner's device found each piece whole, signed by that device
// (or the owner's root key). The only thing that lets a box delete a good copy of its own: when the
// record leaves its copy out and keeps the piece at a higher place
// (core::repair::give_way_to). Neither the Worker nor a box can make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keep {
    pub bundle: Hash,
    pub k: u32,
    pub m: u32,
    pub rev: u64,
    // per piece, the newest receipt generation the device had seen when it
    // signed: information only, never a reason to keep a place. The Worker
    // takes the record as news about a rebuild only if it saw that rebuild.
    pub seen: Vec<u64>,
    // gen is always 0: only piece and place are signed
    pub kept: Vec<Holder>,
    pub signer: [u8; 32],
    pub signature: [u8; 64],
}

pub fn keep_name(bundle: &Hash, k: u32, m: u32) -> String {
    format!("keep/{}.{}-{}", hex(bundle), k, m)
}

impl Keep {
    fn signed_part(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(b"commonty keep v2");
        w.raw(&self.bundle);
        w.u32(self.k);
        w.u32(self.m);
        w.u64(self.rev);
        w.u64(self.seen.len() as u64);
        for g in &self.seen {
            w.u64(*g);
        }
        w.u64(self.kept.len() as u64);
        for h in &self.kept {
            w.u64(h.piece);
            w.u64(h.place);
        }
        w.buf
    }

    pub fn sign(&mut self, by: &dyn KeySigner) {
        self.signer = by.public();
        self.signature = by.sign(&self.signed_part());
    }

    pub fn valid(&self, signers: &Signers) -> bool {
        signers.accepts(&self.signer) && verify(&self.signer, &self.signed_part(), &self.signature)
    }

    // As `valid`, remembering in `checked` which signatures have held, so one
    // asked about again is not checked again. The record is named by all the
    // check reads; whether its signer still counts is asked every time
    pub(crate) fn valid_remembered(&self, signers: &Signers, checked: &mut std::collections::HashSet<Hash>) -> bool {
        if !signers.accepts(&self.signer) {
            return false;
        }
        let message = self.signed_part();
        let mut h = blake3::Hasher::new();
        h.update(&self.signer);
        h.update(&self.signature);
        h.update(&message);
        let name = *h.finalize().as_bytes();
        if checked.contains(&name) {
            return true;
        }
        let holds = verify(&self.signer, &message, &self.signature);
        if holds {
            // bounded: started over rather than grown past it
            if checked.len() >= 1 << 17 {
                checked.clear();
            }
            checked.insert(name);
        }
        holds
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.signed_part();
        b.extend_from_slice(&self.signer);
        b.extend_from_slice(&self.signature);
        b
    }

    pub fn decode(bytes: &[u8]) -> Result<Keep, Error> {
        let mut r = Reader::new(bytes);
        if r.raw(16)? != b"commonty keep v2" {
            return Err(Error::Corrupt("not a keep record"));
        }
        let bundle = r.hash()?;
        let k = r.u32()?;
        let m = r.u32()?;
        let rev = r.u64()?;
        let n = r.count(8)?;
        let mut seen = Vec::with_capacity(n);
        for _ in 0..n {
            seen.push(r.u64()?);
        }
        let count = r.count(16)?;
        let mut kept = Vec::with_capacity(count);
        for _ in 0..count {
            kept.push(Holder {
                piece: r.u64()?,
                place: r.u64()?,
                gen: 0,
            });
        }
        let signer = r.hash()?;
        let signature: [u8; 64] = r
            .raw(64)?
            .try_into()
            .map_err(|_| Error::Corrupt("signature"))?;
        if !r.done() {
            return Err(Error::Corrupt("keep record"));
        }
        Ok(Keep {
            bundle,
            k,
            m,
            rev,
            seen,
            kept,
            signer,
            signature,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn kept(by: &ed25519_dalek::SigningKey) -> Keep {
        let mut keep = Keep { bundle: [1; 32], k: 2, m: 1, rev: 1, seen: vec![0; 3], kept: vec![], signer: [0; 32], signature: [0; 64] };
        keep.sign(by);
        keep
    }

    // A signature remembered as holding answers only for the very bytes it
    // was over, and only while its signer counts
    #[test]
    fn threat_a_remembered_signature_vouches_for_nothing_else() {
        let by = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let signers = Signers::root(by.verifying_key().to_bytes());
        let mut checked = HashSet::new();
        let keep = kept(&by);
        assert!(keep.valid_remembered(&signers, &mut checked));
        assert!(keep.valid_remembered(&signers, &mut checked));
        assert_eq!(checked.len(), 1);

        let changed = |change: fn(&mut Keep)| {
            let mut other = keep.clone();
            change(&mut other);
            other
        };
        for other in [changed(|k| k.rev = 2), changed(|k| k.seen[0] = 1), changed(|k| k.bundle[0] = 2), changed(|k| k.signature[0] ^= 1)] {
            assert!(!other.valid_remembered(&signers, &mut checked));
            assert!(!other.valid_remembered(&signers, &mut checked), "a failure is not remembered as holding");
        }
        assert_eq!(checked.len(), 1);

        // the signer no longer counts
        let someone_else = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
        assert!(!keep.valid_remembered(&Signers::root(someone_else.verifying_key().to_bytes()), &mut checked));
    }
}
