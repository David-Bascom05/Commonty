// A sealed message (docs/design/email.md, Receiving), as the mail Worker's
// hold writes it (workers/mail/worker.js, sealMessage) and as a member's app
// writes mail to another member:
//
//   head   = "CTYMAIL1" | id (16) | generation (u64) | enc (32) | summary (u64 length, bytes)
//   pieces = count (u64) | each: length (u64), bytes
//
// enc is an HPKE encapsulation (RFC 9180, base mode, DHKEM(X25519,
// HKDF-SHA256), HKDF-SHA256, AES-256-GCM) to the recipient's mail key for
// that generation, with info "commonty mail v1\0" | id. The message's two
// keys are HPKE exports of it: the body's, and the summary's. Piece i of n is
// AES-256-GCM under the body key, nonce stream::nonce(i, i == n - 1), aad
// "CTYMAIL1" | id: a piece moved, dropped, cut off or taken from another
// message does not open. Integers are little-endian, as the boxes write them.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use commonty_mail_core::stream::{self, nonce, MOST, MOST_PIECES, PIECE};
use hpke::aead::AesGcm256;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem as _, OpModeR, OpModeS, Serializable};

pub type Key = [u8; 32];
pub type Id = [u8; 16];

pub const MAGIC: &[u8; 8] = b"CTYMAIL1";
const INFO: &[u8] = b"commonty mail v1\0";
const BODY: &[u8] = b"commonty mail body";
const SUMMARY: &[u8] = b"commonty mail summary";
const TAG: usize = 16;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Malformed(&'static str),
    // does not open: changed, moved, cut short, another message's, or not
    // sealed to this key
    Tampered(&'static str),
    TooLarge,
    Crypto,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub id: Id,
    pub gen: u64,
    pub enc: Key,
    pub summary: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    pub head: Head,
    pub pieces: Vec<Vec<u8>>,
}

pub struct Keys {
    body: Key,
    summary: Key,
}

fn info(id: &Id) -> Vec<u8> {
    [INFO, id.as_slice()].concat()
}

fn aad(id: &Id) -> Vec<u8> {
    [MAGIC.as_slice(), id.as_slice()].concat()
}

fn summary_aad(id: &Id) -> Vec<u8> {
    [MAGIC.as_slice(), id.as_slice(), b"summary".as_slice()].concat()
}

// the X25519 public key of a 32-byte secret, as HPKE takes it
pub fn public_of(secret: &Key) -> Result<Key, Error> {
    let sk = <X25519HkdfSha256 as hpke::Kem>::PrivateKey::from_bytes(secret)
        .map_err(|_| Error::Crypto)?;
    let mut out = [0u8; 32];
    out.copy_from_slice(&X25519HkdfSha256::sk_to_pk(&sk).to_bytes());
    Ok(out)
}

fn export<C>(export: C) -> Result<Keys, Error>
where
    C: Fn(&[u8], &mut [u8]) -> Result<(), hpke::HpkeError>,
{
    let mut body = [0u8; 32];
    let mut summary = [0u8; 32];
    export(BODY, &mut body).map_err(|_| Error::Crypto)?;
    export(SUMMARY, &mut summary).map_err(|_| Error::Crypto)?;
    Ok(Keys { body, summary })
}

// a new message's keys, and the encapsulation the recipient opens them with
pub fn keys_to(public: &Key, id: &Id) -> Result<(Key, Keys), Error> {
    let pk = <X25519HkdfSha256 as hpke::Kem>::PublicKey::from_bytes(public)
        .map_err(|_| Error::Crypto)?;
    let (enc, ctx) = hpke::setup_sender::<AesGcm256, HkdfSha256, X25519HkdfSha256>(
        &OpModeS::Base,
        &pk,
        &info(id),
    )
    .map_err(|_| Error::Crypto)?;
    let mut e = [0u8; 32];
    e.copy_from_slice(&enc.to_bytes());
    Ok((e, export(|c, o| ctx.export(c, o))?))
}

pub fn keys_from(secret: &Key, head: &Head) -> Result<Keys, Error> {
    let sk = <X25519HkdfSha256 as hpke::Kem>::PrivateKey::from_bytes(secret)
        .map_err(|_| Error::Crypto)?;
    let enc = <X25519HkdfSha256 as hpke::Kem>::EncappedKey::from_bytes(&head.enc)
        .map_err(|_| Error::Crypto)?;
    let ctx = hpke::setup_receiver::<AesGcm256, HkdfSha256, X25519HkdfSha256>(
        &OpModeR::Base,
        &sk,
        &enc,
        &info(&head.id),
    )
    .map_err(|_| Error::Tampered("not sealed to this key"))?;
    export(|c, o| ctx.export(c, o))
}

fn cipher(key: &Key) -> Aes256Gcm {
    // a 32-byte key always fits
    Aes256Gcm::new(key.into())
}

pub fn random_id() -> Result<Id, Error> {
    let mut id = [0u8; 16];
    getrandom::getrandom(&mut id).map_err(|_| Error::Crypto)?;
    Ok(id)
}

// Seals as it reads: pieces of PIECE bytes, the last held back until the
// end is known, as the hold does with a message streaming in.
pub struct Sealer {
    head: Head,
    keys: Keys,
    buf: Vec<u8>,
    pieces: Vec<Vec<u8>>,
    size: u64,
}

impl Sealer {
    pub fn new(public: &Key, gen: u64, summary: &[u8]) -> Result<Sealer, Error> {
        let id = random_id()?;
        let (enc, keys) = keys_to(public, &id)?;
        Sealer::with_keys(id, gen, enc, keys, summary)
    }

    pub fn with_keys(
        id: Id,
        gen: u64,
        enc: Key,
        keys: Keys,
        summary: &[u8],
    ) -> Result<Sealer, Error> {
        let summary = cipher(&keys.summary)
            .encrypt(
                Nonce::from_slice(&[0u8; 12]),
                Payload {
                    msg: summary,
                    aad: &summary_aad(&id),
                },
            )
            .map_err(|_| Error::Crypto)?;
        Ok(Sealer {
            head: Head {
                id,
                gen,
                enc,
                summary,
            },
            keys,
            buf: Vec::new(),
            pieces: Vec::new(),
            size: 0,
        })
    }

    pub fn id(&self) -> Id {
        self.head.id
    }

    fn seal_piece(&mut self, plain: &[u8], last: bool) -> Result<(), Error> {
        let i = self.pieces.len() as u64;
        if i >= MOST_PIECES {
            return Err(Error::TooLarge);
        }
        let ct = cipher(&self.keys.body)
            .encrypt(
                Nonce::from_slice(&nonce(i, last)),
                Payload {
                    msg: plain,
                    aad: &aad(&self.head.id),
                },
            )
            .map_err(|_| Error::Crypto)?;
        self.pieces.push(ct);
        Ok(())
    }

    pub fn write(&mut self, mut data: &[u8]) -> Result<(), Error> {
        self.size += data.len() as u64;
        if self.size > MOST {
            return Err(Error::TooLarge);
        }
        while !data.is_empty() {
            // a full buffer is sealed only once more follows: it may be the last
            if self.buf.len() as u64 == PIECE {
                let full = std::mem::take(&mut self.buf);
                self.seal_piece(&full, false)?;
            }
            let room = PIECE as usize - self.buf.len();
            let n = room.min(data.len());
            self.buf.extend_from_slice(&data[..n]);
            data = &data[n..];
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<Sealed, Error> {
        let rest = std::mem::take(&mut self.buf);
        self.seal_piece(&rest, true)?;
        debug_assert_eq!(self.pieces.len() as u64, stream::pieces_for(self.size));
        Ok(Sealed {
            head: self.head,
            pieces: self.pieces,
        })
    }
}

pub fn seal(public: &Key, gen: u64, summary: &[u8], raw: &[u8]) -> Result<Sealed, Error> {
    let mut s = Sealer::new(public, gen, summary)?;
    s.write(raw)?;
    s.finish()
}

// The summary alone: what the inbox list shows, without the body.
pub fn open_summary(secret: &Key, head: &Head) -> Result<Vec<u8>, Error> {
    let keys = keys_from(secret, head)?;
    cipher(&keys.summary)
        .decrypt(
            Nonce::from_slice(&[0u8; 12]),
            Payload {
                msg: &head.summary,
                aad: &summary_aad(&head.id),
            },
        )
        .map_err(|_| Error::Tampered("summary"))
}

// Opens piece after piece in the order core::stream allows, and only a
// message whose last piece opened as the last.
pub struct Opener {
    id: Id,
    body: Key,
    at: stream::Opening,
}

impl Opener {
    pub fn new(secret: &Key, head: &Head) -> Result<Opener, Error> {
        let keys = keys_from(secret, head)?;
        Ok(Opener {
            id: head.id,
            body: keys.body,
            at: stream::start(),
        })
    }

    // the next piece, and whether it was the last
    pub fn next(&mut self, piece: &[u8]) -> Result<(Vec<u8>, bool), Error> {
        let c = cipher(&self.body);
        let payload = |last| (Nonce::clone_from_slice(&nonce(self.at.next, last)), last);
        for last in [false, true] {
            let (n, last) = payload(last);
            if let Ok(plain) = c.decrypt(
                &n,
                Payload {
                    msg: piece,
                    aad: &aad(&self.id),
                },
            ) {
                self.at = stream::take(&self.at, last)
                    .map_err(|_| Error::Tampered("a piece after the last"))?;
                return Ok((plain, last));
            }
        }
        Err(Error::Tampered(
            "a piece changed, moved or from another message",
        ))
    }

    pub fn done(&self) -> bool {
        self.at.done
    }
}

pub fn open(secret: &Key, sealed: &Sealed) -> Result<(Vec<u8>, Vec<u8>), Error> {
    let summary = open_summary(secret, &sealed.head)?;
    let mut o = Opener::new(secret, &sealed.head)?;
    let mut raw = Vec::new();
    for p in &sealed.pieces {
        let (plain, _) = o.next(p)?;
        raw.extend_from_slice(&plain);
    }
    if !o.done() {
        return Err(Error::Tampered("cut short: no last piece"));
    }
    Ok((summary, raw))
}

struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    fn raw(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.b.len() {
            return Err(Error::Malformed("truncated"));
        }
        let (a, rest) = self.b.split_at(n);
        self.b = rest;
        Ok(a)
    }
    fn u64(&mut self) -> Result<u64, Error> {
        let mut a = [0u8; 8];
        a.copy_from_slice(self.raw(8)?);
        Ok(u64::from_le_bytes(a))
    }
    fn bytes(&mut self, most: u64) -> Result<&'a [u8], Error> {
        let n = self.u64()?;
        if n > most {
            return Err(Error::Malformed("too long"));
        }
        self.raw(n as usize)
    }
}

const MOST_SUMMARY: u64 = 64 * 1024;

impl Head {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(72 + self.summary.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.id);
        out.extend_from_slice(&self.gen.to_le_bytes());
        out.extend_from_slice(&self.enc);
        out.extend_from_slice(&(self.summary.len() as u64).to_le_bytes());
        out.extend_from_slice(&self.summary);
        out
    }

    fn read(r: &mut Reader) -> Result<Head, Error> {
        if r.raw(8)? != MAGIC {
            return Err(Error::Malformed("not a sealed message"));
        }
        let mut id = [0u8; 16];
        id.copy_from_slice(r.raw(16)?);
        let gen = r.u64()?;
        let mut enc = [0u8; 32];
        enc.copy_from_slice(r.raw(32)?);
        let summary = r.bytes(MOST_SUMMARY)?.to_vec();
        Ok(Head {
            id,
            gen,
            enc,
            summary,
        })
    }

    pub fn decode(b: &[u8]) -> Result<Head, Error> {
        let mut r = Reader { b };
        let h = Head::read(&mut r)?;
        if !r.b.is_empty() {
            return Err(Error::Malformed("trailing bytes"));
        }
        Ok(h)
    }
}

impl Sealed {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.head.encode();
        out.extend_from_slice(&(self.pieces.len() as u64).to_le_bytes());
        for p in &self.pieces {
            out.extend_from_slice(&(p.len() as u64).to_le_bytes());
            out.extend_from_slice(p);
        }
        out
    }

    pub fn decode(b: &[u8]) -> Result<Sealed, Error> {
        let mut r = Reader { b };
        let head = Head::read(&mut r)?;
        let n = r.u64()?;
        if n > MOST_PIECES {
            return Err(Error::TooLarge);
        }
        let mut pieces = Vec::with_capacity(n as usize);
        for _ in 0..n {
            pieces.push(r.bytes(PIECE + TAG as u64)?.to_vec());
        }
        if !r.b.is_empty() {
            return Err(Error::Malformed("trailing bytes"));
        }
        Ok(Sealed { head, pieces })
    }
}
