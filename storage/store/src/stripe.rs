use crate::codec::{Reader, Writer};
use crate::keys::{verify, Keys};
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
    pub owner: [u8; 32],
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
    pub fn n(&self) -> u32 {
        self.k + self.m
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

    pub fn sign(&mut self, keys: &Keys) {
        self.owner = keys.owner();
        self.signature = keys.sign(&self.signed_part());
    }

    // signed by `owner`, and shaped as the signature says
    pub fn valid(&self, owner: &[u8; 32]) -> bool {
        &self.owner == owner
            && self.fingerprints.len() == self.n() as usize
            && self.roots.len() == self.n() as usize
            && self.k >= 1
            && verify(owner, &self.signed_part(), &self.signature)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.raw(&self.signed_part());
        w.raw(&self.owner);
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
        let owner = r.hash()?;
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
            owner,
            signature,
            rev,
            holders,
        })
    }
}
