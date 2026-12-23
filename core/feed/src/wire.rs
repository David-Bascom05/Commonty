//! The feed's frames: a little-endian length, then a tag and its fields.
//! A device's `follow` is signed by its device key (and, for each shared
//! space, by the space's current reader key): it is the access proof the
//! box checks, and what binds the device's seal key and push handle to it.

use crate::{SpaceId, Topic};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MOST: usize = 64 << 10;
pub const MOST_SPACES: usize = 256;
pub const MOST_HANDLE: usize = 1024;
/// how far a follow's clock may be from the box's
pub const SKEW: u64 = 300;
const FOLLOW_CONTEXT: &[u8] = b"commonty feed follow v1\0";
const PROOF_CONTEXT: &[u8] = b"commonty feed reader v1\0";

pub type Key = [u8; 32];
/// a shared space's reader key signing its proof: (prefix, message)
pub type ReaderSigns = dyn Fn(&str, &[u8]) -> Option<[u8; 64]>;

/// One space a device wants, with where it got to on this box
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Want {
    pub prefix: String,
    pub run: u64,
    pub seq: u64,
    /// a shared space: its reader key and that key's signature over the
    /// follow (`Follow::proof_message`)
    pub proof: Option<(Key, [u8; 64])>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Follow {
    pub to: Key,
    pub device: Key,
    /// X25519: what goes through Cloudflare is sealed to it
    pub seal: Key,
    pub time: u64,
    pub nonce: [u8; 16],
    /// the Worker's opaque handle for this phone's push token; empty for none
    pub push: Vec<u8>,
    pub wants: Vec<Want>,
    pub sig: [u8; 64],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    Follow(Follow),
    /// the box's word on one space: let in with its run and seq, or refused
    Followed { space: SpaceId, ok: bool, run: u64, seq: u64 },
    Signal { space: SpaceId, seq: u64, topic: Topic },
    /// the device's cursor is gone: look at the whole space once
    Gap { space: SpaceId, run: u64, seq: u64 },
    /// box to box: the spaces this box has followers of, and the devices
    /// following it (their parked entries elsewhere can go)
    Interest { spaces: Vec<SpaceId>, present: Vec<Key> },
    /// box to box: a change stored there, in a space this box was
    /// interested in
    Origin { prefix: String, topic: Topic, change: [u8; 16] },
    /// signed records the feed only carries (the private networks' records,
    /// docs/design/compute.md): either way, between a box and a device or
    /// two boxes; each is checked on arrival by whoever takes it
    Records(Vec<Vec<u8>>),
    /// box to box: send every record held again (some came before what they
    /// need and could not be held); a box that does not know it closes the
    /// link, and the link made again sends them all the same
    Again,
}

/// records in one `Records` frame, at most
pub const MOST_RECORDS: usize = 64;

struct W(Vec<u8>);
impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v)
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn raw(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b)
    }
    fn bytes(&mut self, b: &[u8]) {
        self.0.extend_from_slice(&(b.len() as u32).to_le_bytes());
        self.0.extend_from_slice(b)
    }
}

struct R<'a>(&'a [u8]);
impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.0.len() < n {
            return Err(bad("short frame"));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().map_err(|_| bad("u64"))?))
    }
    fn arr<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| bad("array"))
    }
    fn bytes(&mut self, most: usize) -> io::Result<&'a [u8]> {
        let n = u32::from_le_bytes(self.arr()?) as usize;
        if n > most {
            return Err(bad("field too long"));
        }
        self.take(n)
    }
    fn count(&mut self, most: usize) -> io::Result<usize> {
        let n = u32::from_le_bytes(self.arr()?) as usize;
        if n > most {
            return Err(bad("too many"));
        }
        Ok(n)
    }
    fn end(&self) -> io::Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(bad("trailing bytes"))
        }
    }
}

fn bad(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s.to_string())
}

impl Follow {
    /// everything the device signs: all but the signatures
    fn body(&self) -> Vec<u8> {
        let mut w = W(FOLLOW_CONTEXT.to_vec());
        w.raw(&self.to);
        w.raw(&self.device);
        w.raw(&self.seal);
        w.u64(self.time);
        w.raw(&self.nonce);
        w.bytes(&self.push);
        w.0.extend_from_slice(&(self.wants.len() as u32).to_le_bytes());
        for want in &self.wants {
            w.bytes(want.prefix.as_bytes());
            w.u64(want.run);
            w.u64(want.seq);
            w.u8(want.proof.is_some() as u8);
            if let Some((k, _)) = &want.proof {
                w.raw(k);
            }
        }
        w.0
    }

    /// what a shared space's reader key signs: the follow, bound to the
    /// space, so a proof for one space or one box is good for no other
    pub fn proof_message(&self, prefix: &str) -> Vec<u8> {
        let mut m = PROOF_CONTEXT.to_vec();
        m.extend_from_slice(blake3::hash(&self.body()).as_bytes());
        m.extend_from_slice(prefix.as_bytes());
        m
    }

    /// signed by the device; each shared space's proof signed beside it
    pub fn sign(&mut self, device: &dyn Fn(&[u8]) -> [u8; 64], readers: &ReaderSigns) {
        let msgs: Vec<(usize, Vec<u8>)> = self
            .wants
            .iter()
            .enumerate()
            .filter(|(_, w)| w.proof.is_some())
            .map(|(i, w)| (i, self.proof_message(&w.prefix)))
            .collect();
        for (i, m) in msgs {
            let prefix = self.wants[i].prefix.clone();
            match readers(&prefix, &m) {
                Some(sig) => {
                    if let Some((_, s)) = &mut self.wants[i].proof {
                        *s = sig;
                    }
                }
                None => self.wants[i].proof = None,
            }
        }
        self.sig = device(&self.body());
    }

    /// the device's signature, and each proof's; a want whose proof does
    /// not verify loses it (and so is refused for a shared space)
    pub fn verify(&mut self) -> bool {
        let Ok(k) = VerifyingKey::from_bytes(&self.device) else {
            return false;
        };
        if k.verify(&self.body(), &Signature::from_bytes(&self.sig)).is_err() {
            return false;
        }
        let checks: Vec<bool> = self
            .wants
            .iter()
            .map(|w| match &w.proof {
                Some((key, sig)) => VerifyingKey::from_bytes(key)
                    .is_ok_and(|k| k.verify(&self.proof_message(&w.prefix), &Signature::from_bytes(sig)).is_ok()),
                None => true,
            })
            .collect();
        for (w, ok) in self.wants.iter_mut().zip(checks) {
            if !ok {
                w.proof = None;
            }
        }
        true
    }
}

impl Frame {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = W(Vec::new());
        match self {
            Frame::Follow(f) => {
                w.u8(1);
                let body = f.body();
                w.raw(&body[FOLLOW_CONTEXT.len()..]);
                w.raw(&f.sig);
                for want in &f.wants {
                    if let Some((_, s)) = &want.proof {
                        w.raw(s);
                    }
                }
            }
            Frame::Followed { space, ok, run, seq } => {
                w.u8(2);
                w.raw(&space.0);
                w.u8(*ok as u8);
                w.u64(*run);
                w.u64(*seq);
            }
            Frame::Signal { space, seq, topic } => {
                w.u8(3);
                w.raw(&space.0);
                w.u64(*seq);
                w.u8(*topic as u8);
            }
            Frame::Gap { space, run, seq } => {
                w.u8(4);
                w.raw(&space.0);
                w.u64(*run);
                w.u64(*seq);
            }
            Frame::Interest { spaces, present } => {
                w.u8(5);
                w.0.extend_from_slice(&(spaces.len() as u32).to_le_bytes());
                for s in spaces {
                    w.raw(&s.0);
                }
                w.0.extend_from_slice(&(present.len() as u32).to_le_bytes());
                for p in present {
                    w.raw(p);
                }
            }
            Frame::Origin { prefix, topic, change } => {
                w.u8(6);
                w.bytes(prefix.as_bytes());
                w.u8(*topic as u8);
                w.raw(change);
            }
            Frame::Records(recs) => {
                w.u8(7);
                w.0.extend_from_slice(&(recs.len() as u32).to_le_bytes());
                for r in recs {
                    w.bytes(r);
                }
            }
            Frame::Again => w.u8(8),
        }
        w.0
    }

    pub fn decode(b: &[u8]) -> io::Result<Frame> {
        let mut r = R(b);
        let f = match r.u8()? {
            1 => {
                let (to, device, seal) = (r.arr()?, r.arr()?, r.arr()?);
                let (time, nonce) = (r.u64()?, r.arr()?);
                let push = r.bytes(MOST_HANDLE)?.to_vec();
                let n = r.count(MOST_SPACES)?;
                let mut wants = Vec::with_capacity(n);
                for _ in 0..n {
                    let prefix = String::from_utf8(r.bytes(512)?.to_vec()).map_err(|_| bad("prefix"))?;
                    let (run, seq) = (r.u64()?, r.u64()?);
                    let proof = match r.u8()? {
                        0 => None,
                        1 => Some((r.arr()?, [0u8; 64])),
                        _ => return Err(bad("proof flag")),
                    };
                    wants.push(Want { prefix, run, seq, proof });
                }
                let sig = r.arr()?;
                for want in &mut wants {
                    if let Some((_, s)) = &mut want.proof {
                        *s = r.arr()?;
                    }
                }
                Frame::Follow(Follow { to, device, seal, time, nonce, push, wants, sig })
            }
            2 => {
                let space = SpaceId(r.arr()?);
                let ok = r.u8()? == 1;
                Frame::Followed { space, ok, run: r.u64()?, seq: r.u64()? }
            }
            3 => {
                let space = SpaceId(r.arr()?);
                let seq = r.u64()?;
                Frame::Signal { space, seq, topic: Topic::from(r.u8()?).ok_or_else(|| bad("topic"))? }
            }
            4 => Frame::Gap { space: SpaceId(r.arr()?), run: r.u64()?, seq: r.u64()? },
            5 => {
                let n = r.count(4096)?;
                let spaces = (0..n).map(|_| r.arr().map(SpaceId)).collect::<io::Result<_>>()?;
                let n = r.count(4096)?;
                let present = (0..n).map(|_| r.arr()).collect::<io::Result<_>>()?;
                Frame::Interest { spaces, present }
            }
            6 => {
                let prefix = String::from_utf8(r.bytes(512)?.to_vec()).map_err(|_| bad("prefix"))?;
                let topic = Topic::from(r.u8()?).ok_or_else(|| bad("topic"))?;
                Frame::Origin { prefix, topic, change: r.arr()? }
            }
            7 => {
                let n = r.count(MOST_RECORDS)?;
                let recs = (0..n).map(|_| r.bytes(MOST).map(|b| b.to_vec())).collect::<io::Result<_>>()?;
                Frame::Records(recs)
            }
            8 => Frame::Again,
            _ => return Err(bad("unknown frame")),
        };
        r.end()?;
        Ok(f)
    }
}

/// Records packed into frames that each stay under `MOST`; a record too
/// large for one frame is left out.
pub fn record_frames(recs: Vec<Vec<u8>>) -> Vec<Frame> {
    let mut out = vec![];
    let mut cur: Vec<Vec<u8>> = vec![];
    let mut size = 0;
    for r in recs {
        if r.len() + 16 > MOST {
            continue;
        }
        if !cur.is_empty() && (size + r.len() + 4 + 16 > MOST || cur.len() == MOST_RECORDS) {
            out.push(Frame::Records(std::mem::take(&mut cur)));
            size = 0;
        }
        size += r.len() + 4;
        cur.push(r);
    }
    if !cur.is_empty() {
        out.push(Frame::Records(cur));
    }
    out
}

pub async fn write(w: &mut (impl AsyncWrite + Unpin + ?Sized), f: &Frame) -> io::Result<()> {
    let b = f.encode();
    let mut out = Vec::with_capacity(4 + b.len());
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(&b);
    w.write_all(&out).await?;
    w.flush().await
}

pub async fn read(r: &mut (impl AsyncRead + Unpin + ?Sized)) -> io::Result<Frame> {
    let mut n = [0u8; 4];
    r.read_exact(&mut n).await?;
    let n = u32::from_le_bytes(n) as usize;
    if n > MOST {
        return Err(bad("frame too large"));
    }
    let mut b = vec![0u8; n];
    r.read_exact(&mut b).await?;
    Frame::decode(&b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn follow(device: &SigningKey, reader: &SigningKey) -> Follow {
        let mut f = Follow {
            to: [1; 32],
            device: device.verifying_key().to_bytes(),
            seal: [2; 32],
            time: 5,
            nonce: [3; 16],
            push: b"handle".to_vec(),
            wants: vec![
                Want { prefix: format!("o/{}/", "ab".repeat(32)), run: 4, seq: 9, proof: None },
                Want { prefix: "s/r/files/x/".into(), run: 0, seq: 0, proof: Some((reader.verifying_key().to_bytes(), [0; 64])) },
            ],
            sig: [0; 64],
        };
        let d = device.clone();
        let rd = reader.clone();
        f.sign(&move |m| d.sign(m).to_bytes(), &move |_, m| Some(rd.sign(m).to_bytes()));
        f
    }

    #[test]
    fn frames_round_trip_and_follows_verify() {
        let (d, rd) = (SigningKey::from_bytes(&[4; 32]), SigningKey::from_bytes(&[5; 32]));
        let f = follow(&d, &rd);
        let back = Frame::decode(&Frame::Follow(f.clone()).encode()).unwrap();
        assert_eq!(back, Frame::Follow(f.clone()));
        let Frame::Follow(mut g) = back else { unreachable!() };
        assert!(g.verify());
        assert!(g.wants[1].proof.is_some());
        // a proof made for another space is dropped, the follow still stands
        let mut h = f.clone();
        h.wants[1].prefix = "s/r/files/y/".into();
        assert!(!h.verify(), "the device signed the prefix too");
        // a changed seal key or push handle breaks the device's signature
        let mut h = f.clone();
        h.push = b"other".to_vec();
        assert!(!h.verify());
        for fr in [
            Frame::Followed { space: SpaceId([1; 32]), ok: true, run: 2, seq: 3 },
            Frame::Signal { space: SpaceId([1; 32]), seq: 3, topic: Topic::Git },
            Frame::Gap { space: SpaceId([1; 32]), run: 2, seq: 3 },
            Frame::Interest { spaces: vec![SpaceId([1; 32])], present: vec![[9; 32]] },
            Frame::Origin { prefix: "o/x/".into(), topic: Topic::Mail, change: [7; 16] },
            Frame::Records(vec![b"one".to_vec(), vec![], b"three".to_vec()]),
            Frame::Again,
        ] {
            assert_eq!(Frame::decode(&fr.encode()).unwrap(), fr);
        }
        assert!(Frame::decode(&[3, 0]).is_err());
        let mut long = Frame::Signal { space: SpaceId([1; 32]), seq: 3, topic: Topic::Git }.encode();
        long.push(0);
        assert!(Frame::decode(&long).is_err());
    }

    #[test]
    fn a_proof_only_counts_for_its_own_signer() {
        let (d, rd, other) = (SigningKey::from_bytes(&[4; 32]), SigningKey::from_bytes(&[5; 32]), SigningKey::from_bytes(&[6; 32]));
        let mut f = follow(&d, &rd);
        // claims another reader key: that proof goes, the device's stands
        if let Some((k, _)) = &mut f.wants[1].proof {
            *k = other.verifying_key().to_bytes();
        }
        let d2 = d.clone();
        f.sig = d2.sign(&f.body()).to_bytes();
        assert!(f.verify());
        assert!(f.wants[1].proof.is_none());
    }
}
