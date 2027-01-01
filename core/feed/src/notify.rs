//! Previews for a locked phone (docs/design/feed.md, Notify-only key). A
//! phone keeps a notify key, a P-256 key of its own that the keystore holds
//! without the person; it opens previews and nothing else. Whoever has the
//! words seals them: the mail service to the phone's notify key; a member's
//! app to a shared space's preview key, which the storage Worker seals once
//! more to each phone's notify key as it wakes it. Boxes, the Worker and
//! Google carry only ciphertext.
//!
//! One seal for all three (Rust here, JavaScript in the Workers, Kotlin on
//! the phone): an ephemeral P-256 key, ECDH, HKDF-SHA256 over the two public
//! keys, AES-256-GCM under a key used once. Each use has its label, bound in
//! the key and the associated data, so a seal made for one never opens as
//! another.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use p256::elliptic_curve::ops::Reduce;
use p256::elliptic_curve::{Field, PrimeField};
use p256::elliptic_curve::sec1::{FromSec1Point, ToSec1Point};
use p256::{AffinePoint, FieldBytes, ProjectivePoint, Scalar, Sec1Point};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// an uncompressed SEC1 point
pub type Public = [u8; 65];
pub const PUBLIC_LEN: usize = 65;
/// the seal's overhead: the ephemeral key and the tag
pub const OVERHEAD: usize = PUBLIC_LEN + 16;
/// a preview's sealed size at most, with its key id; boxes keep nothing longer
pub const MOST_NOTE: usize = 768;
/// a key's id in a preview: the first bytes of SHA-256 of its public key
pub const ID_LEN: usize = 8;

/// What each seal is for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    /// a member's app to a shared space's preview key
    Preview,
    /// the mail service to a phone's notify key
    Mail,
    /// the storage Worker to a phone's notify key, around a preview
    Wake,
}

impl Label {
    fn word(self) -> &'static str {
        match self {
            Label::Preview => "preview",
            Label::Mail => "mail",
            Label::Wake => "wake",
        }
    }
}

fn kdf(shared: &[u8], eph: &[u8], to: &[u8], label: Label) -> Zeroizing<[u8; 32]> {
    let mut salt = Vec::with_capacity(130);
    salt.extend_from_slice(eph);
    salt.extend_from_slice(to);
    let info = format!("commonty notify v1 {}", label.word());
    let mut out = Zeroizing::new([0u8; 32]);
    hkdf::Hkdf::<Sha256>::new(Some(&salt), shared).expand(info.as_bytes(), &mut *out).expect("32 bytes");
    out
}

fn point(public: &[u8]) -> Option<ProjectivePoint> {
    let p = Sec1Point::from_bytes(public).ok()?;
    if p.is_compressed() || p.is_identity() {
        return None;
    }
    Option::<AffinePoint>::from(AffinePoint::from_sec1_point(&p)).map(ProjectivePoint::from)
}

fn scalar(secret: &[u8; 32]) -> Option<Scalar> {
    let s = Option::<Scalar>::from(Scalar::from_repr(FieldBytes::from(*secret)))?;
    (!bool::from(s.is_zero())).then_some(s)
}

fn encode(p: &ProjectivePoint) -> Public {
    let mut out = [0u8; 65];
    out.copy_from_slice(p.to_affine().to_sec1_point(false).as_bytes());
    out
}

fn shared_x(s: &Scalar, p: &ProjectivePoint) -> Zeroizing<[u8; 32]> {
    let e = (*p * s).to_affine().to_sec1_point(false);
    let mut x = Zeroizing::new([0u8; 32]);
    x.copy_from_slice(e.x().expect("not the identity"));
    x
}

/// A secret's public key; None for a secret that is no key
pub fn public(secret: &[u8; 32]) -> Option<Public> {
    Some(encode(&(ProjectivePoint::GENERATOR * scalar(secret)?)))
}

/// A new key: its secret (big-endian) and public key
pub fn generate() -> (Zeroizing<[u8; 32]>, Public) {
    loop {
        let secret = Zeroizing::new(crate::random::<32>());
        if let Some(p) = public(&secret) {
            return (secret, p);
        }
    }
}

/// A public key's id
pub fn key_id(public: &Public) -> [u8; ID_LEN] {
    let mut id = [0u8; ID_LEN];
    id.copy_from_slice(&Sha256::digest(public)[..ID_LEN]);
    id
}

/// `plain` sealed to `to` for one use
pub fn seal(to: &[u8], label: Label, plain: &[u8]) -> Option<Vec<u8>> {
    let r = point(to)?;
    let (eph_secret, eph) = generate();
    let k = kdf(&*shared_x(&scalar(&eph_secret)?, &r), &eph, to, label);
    // a key used for one message only: the nonce may be the same every time
    let ct = Aes256Gcm::new_from_slice(&*k).ok()?.encrypt(Nonce::from_slice(&[0u8; 12]), Payload { msg: plain, aad: label.word().as_bytes() }).ok()?;
    let mut out = Vec::with_capacity(PUBLIC_LEN + ct.len());
    out.extend_from_slice(&eph);
    out.extend_from_slice(&ct);
    Some(out)
}

/// The other way, with the recipient's secret
pub fn open(secret: &[u8; 32], label: Label, sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    if sealed.len() < OVERHEAD {
        return None;
    }
    let s = scalar(secret)?;
    let to = encode(&(ProjectivePoint::GENERATOR * s));
    let (eph, ct) = sealed.split_at(PUBLIC_LEN);
    let e = point(eph)?;
    let k = kdf(&*shared_x(&s, &e), eph, &to, label);
    Aes256Gcm::new_from_slice(&*k)
        .ok()?
        .decrypt(Nonce::from_slice(&[0u8; 12]), Payload { msg: ct, aad: label.word().as_bytes() })
        .ok()
        .map(Zeroizing::new)
}

/// A shared space's preview secret, made one way from its current reader
/// key's seed (which itself comes from the space's key of this epoch): it
/// opens that space's previews and nothing of its storage, and it moves on
/// with the space's key, so a member taken out opens no newer preview
pub fn preview_secret(reader_seed: &[u8; 32], prefix: &str) -> Zeroizing<[u8; 32]> {
    let mut h = blake3::Hasher::new_derive_key("commonty notify preview v1");
    h.update(reader_seed);
    h.update(prefix.as_bytes());
    let mut counter = 0u8;
    loop {
        let mut x = h.clone();
        x.update(&[counter]);
        let bytes = Zeroizing::new(*x.finalize().as_bytes());
        let s = <Scalar as Reduce<FieldBytes>>::reduce(&FieldBytes::from(*bytes));
        if !bool::from(s.is_zero()) {
            let mut out = Zeroizing::new([0u8; 32]);
            out.copy_from_slice(&s.to_bytes());
            return out;
        }
        counter += 1;
    }
}

/// What a preview says: a service's few words, put together by the phone.
/// For mail, who it is from as the mail service's checks proved it; for a
/// shared space, nothing of who: the phone names the author from the key
/// that signed the note and the names it kept of the space's members, and
/// the space from its own name for it
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Note {
    pub v: u8,
    /// "mail" or "photos"
    pub service: String,
    /// mail: the checked sender
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub who: String,
    /// photos: how many were added
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: u32,
    /// photos: somebody commented
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub comment: bool,
    /// mail: the subject
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// seconds since 1970: a phone drops one older than two days
    pub at: u64,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Note {
    pub fn photos_added(count: u32) -> Note {
        Note { v: 1, service: "photos".into(), who: String::new(), count, comment: false, text: String::new(), at: crate::now() }
    }

    /// Somebody commented in an album; never what they wrote
    pub fn photos_commented() -> Note {
        Note { comment: true, ..Note::photos_added(0) }
    }

    /// The words the phone shows, `author` the name it kept for the key that
    /// signed the note (none: "Someone"), `space` its own name for the space
    pub fn words(&self, author: Option<&str>, space: &str) -> (String, String) {
        match self.service.as_str() {
            "mail" => (format!("New mail from {}", self.who), self.text.clone()),
            "photos" if self.comment => (format!("{} commented in {space}", author.unwrap_or("Someone")), String::new()),
            "photos" => {
                let what = if self.count == 1 { "a photo".to_string() } else { format!("{} photos", self.count) };
                (format!("{} added {what} to {space}", author.unwrap_or("Someone")), String::new())
            }
            _ => ("Something new".into(), String::new()),
        }
    }
}

/// What a device signs once to make its note-signing key: the same
/// signature every time (Ed25519 is deterministic), so the same key, and only
/// that device makes it
pub const AUTHOR_MESSAGE: &[u8] = b"commonty note author v1";

/// The note-signing key made from that signature
pub fn author_secret(signature: &[u8; 64]) -> Zeroizing<[u8; 32]> {
    preview_secret(&blake3::derive_key("commonty note author v1", signature), "author")
}

fn note_message(id: &[u8; ID_LEN], json: &[u8]) -> Vec<u8> {
    let mut m = b"commonty note v1\n".to_vec();
    m.extend_from_slice(id);
    m.extend_from_slice(json);
    m
}

/// A preview of a shared space, signed with the author's note key and sealed
/// to the space's preview key, that key's id in front: what a member's app
/// stores as the space's `notes/<hash>`. Inside: the author's public key, the
/// signature's length and DER, then the note
pub fn seal_note(preview_public: &Public, author: &[u8; 32], note: &Note) -> Option<Vec<u8>> {
    use p256::ecdsa::{signature::Signer, Signature, SigningKey};
    let json = serde_json::to_vec(note).ok()?;
    let id = key_id(preview_public);
    let key = SigningKey::from_bytes(&FieldBytes::from(*author)).ok()?;
    let sig: Signature = key.sign(&note_message(&id, &json));
    let der = sig.to_der();
    let mut plain = public(author)?.to_vec();
    plain.push(u8::try_from(der.as_bytes().len()).ok()?);
    plain.extend_from_slice(der.as_bytes());
    plain.extend_from_slice(&json);
    let mut out = id.to_vec();
    out.extend_from_slice(&seal(preview_public, Label::Preview, &plain)?);
    (out.len() <= MOST_NOTE).then_some(out)
}

/// The other way, with the preview secrets a phone keeps: the note and the
/// public key whose signature over it checked
pub fn open_note(previews: &[([u8; ID_LEN], Zeroizing<[u8; 32]>)], sealed: &[u8]) -> Option<(Note, Public)> {
    use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
    if sealed.len() < ID_LEN + OVERHEAD || sealed.len() > MOST_NOTE {
        return None;
    }
    let (id, rest) = sealed.split_at(ID_LEN);
    let id: [u8; ID_LEN] = id.try_into().ok()?;
    let (_, secret) = previews.iter().find(|(i, _)| *i == id)?;
    let plain = open(secret, Label::Preview, rest)?;
    let author: Public = plain.get(..PUBLIC_LEN)?.try_into().ok()?;
    let n = *plain.get(PUBLIC_LEN)? as usize;
    let der = plain.get(PUBLIC_LEN + 1..PUBLIC_LEN + 1 + n)?;
    let json = plain.get(PUBLIC_LEN + 1 + n..)?;
    let key = VerifyingKey::from_sec1_bytes(&author).ok()?;
    key.verify(&note_message(&id, json), &Signature::from_der(der).ok()?).ok()?;
    Some((serde_json::from_slice(json).ok()?, author))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seal_opens_only_with_its_key_and_label() {
        let (secret, public) = generate();
        let sealed = seal(&public, Label::Wake, b"hello").unwrap();
        assert_eq!(open(&secret, Label::Wake, &sealed).unwrap().as_slice(), b"hello");
        assert!(open(&secret, Label::Mail, &sealed).is_none(), "made for another use");
        let (other, _) = generate();
        assert!(open(&other, Label::Wake, &sealed).is_none());
        let mut bent = sealed.clone();
        *bent.last_mut().unwrap() ^= 1;
        assert!(open(&secret, Label::Wake, &bent).is_none());
        assert!(seal(&[4u8; 65], Label::Wake, b"x").is_none(), "not a point");
    }

    #[test]
    fn a_preview_key_comes_from_the_reader_key_and_the_space() {
        let a = preview_secret(&[1; 32], "s/r/photos/a/");
        assert_eq!(*a, *preview_secret(&[1; 32], "s/r/photos/a/"));
        assert_ne!(*a, *preview_secret(&[2; 32], "s/r/photos/a/"), "a new epoch, a new key");
        assert_ne!(*a, *preview_secret(&[1; 32], "s/r/photos/b/"));
        let public = super::public(&a).unwrap();
        let author = author_secret(&[5; 64]);
        let note = Note::photos_added(3);
        let sealed = seal_note(&public, &author, &note).unwrap();
        let (opened, by) = open_note(&[(key_id(&public), a.clone())], &sealed).unwrap();
        assert_eq!(opened, note);
        assert_eq!(by, super::public(&author).unwrap(), "the key that signed it");
        assert_eq!(note.words(Some("Ann"), "Family").0, "Ann added 3 photos to Family");
        assert_eq!(note.words(None, "Family").0, "Someone added 3 photos to Family");
        assert_eq!(Note::photos_commented().words(Some("Ben"), "Family"), ("Ben commented in Family".to_string(), String::new()));
        let old = preview_secret(&[2; 32], "s/r/photos/a/");
        assert!(open_note(&[(key_id(&public), old)], &sealed).is_none(), "an old epoch's key opens nothing newer");
        // a reader who forges: the signature is over the note and the space's key id
        let mut plain = open(&a, Label::Preview, &sealed[ID_LEN..]).unwrap().to_vec();
        let last = plain.len() - 2;
        plain[last] ^= 1;
        let mut forged = key_id(&public).to_vec();
        forged.extend_from_slice(&seal(&public, Label::Preview, &plain).unwrap());
        assert!(open_note(&[(key_id(&public), a.clone())], &forged).is_none(), "a changed note does not verify");
    }

    // what the Workers (JavaScript) and the phone (Kotlin) seal and open the
    // same way: core/feed/tests/notify-fixture.json, sealed by workers/mail/push.js
    #[test]
    fn opens_what_javascript_sealed() {
        let f: serde_json::Value = serde_json::from_str(include_str!("../tests/notify-fixture.json")).unwrap();
        let secret: [u8; 32] = hex::decode(f["d"].as_str().unwrap()).unwrap().try_into().unwrap();
        assert_eq!(hex::encode(public(&secret).unwrap()), f["public"].as_str().unwrap());
        let sealed = hex::decode(f["wake"].as_str().unwrap()).unwrap();
        assert_eq!(open(&secret, Label::Wake, &sealed).unwrap().as_slice(), f["plain"].as_str().unwrap().as_bytes());
    }

    // the derivations as p256 0.13 made them, kept across upgrades: phones
    // hold these keys, and other devices check what they sign
    #[test]
    fn keys_and_signatures_as_before() {
        let preview = preview_secret(&[1; 32], "s/r/photos/a/");
        assert_eq!(hex::encode(*preview), "6142cb0b752ee804bcdcc657e97464c7b8c66e28b4ed8aaec2388c506e620bcd");
        assert_eq!(
            hex::encode(public(&preview).unwrap()),
            "044e99891affb9bc438979e2edd555bd3e7a8c346dab14fd4a68fd115ca894c66300744d4e41a11f8abf27ce8e2e4683cf8a05b23515fcf8baccc7ef9b15176e02"
        );
        let author = author_secret(&[5; 64]);
        assert_eq!(hex::encode(*author), "8309076fa8eb10545acb8b54701c0f438f1ed7e7a85849fa333ee7025ce890e0");
        use p256::ecdsa::{signature::Signer, Signature, SigningKey};
        let sig: Signature = SigningKey::from_bytes(&FieldBytes::from(*author)).unwrap().sign(b"commonty note v1\nvector");
        assert_eq!(
            hex::encode(sig.to_der().as_bytes()),
            "3045022021ba01b15ddc5b004787bcda8f975e78ad6803be4394a77091bee96718d0cc970221009ba25dcfbf0c181bc062a29cd342e9857c6804e25fdc831a71f083b1184af1ed"
        );
    }

    #[test]
    fn a_device_makes_the_same_author_key_every_time() {
        assert_eq!(*author_secret(&[1; 64]), *author_secret(&[1; 64]));
        assert_ne!(*author_secret(&[1; 64]), *author_secret(&[2; 64]));
        assert!(public(&author_secret(&[1; 64])).is_some());
    }
}
