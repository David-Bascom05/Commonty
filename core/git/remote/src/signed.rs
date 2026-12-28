// A repository's signed JSON records that are not git's own (releases,
// caches): each file is the record and its signature, named by its hash,
// kept where the repository is (in the clear on the boxes for a public
// repository, encrypted in the owner's storage for a private one). A record
// counts only when its signer may sign for the owner (the account chain);
// the newest by sequence of each name counts.

use crate::area::Area;
use crate::record::{hex, id_of, Key};
use commonty_storage::keys::{KeySigner, Signers};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize)]
struct Envelope {
    // the record's JSON as signed, kept as text so no reader reorders it
    body: String,
    signer: String,
    sig: String,
}

fn message(context: &str, body: &[u8]) -> Vec<u8> {
    let mut m = format!("commonty git {context} v1\0").into_bytes();
    m.extend_from_slice(body);
    m
}

pub trait Record: Serialize + DeserializeOwned + Clone {
    const DIR: &'static str;
    fn owner(&self) -> Key;
    fn repo(&self) -> &str;
    /// what versions of it share: the newest of each counts
    fn name(&self) -> String;
    fn seq(&self) -> u64;
    fn shape_ok(&self) -> bool;
    /// the stored objects it names: oid, size
    fn objects(&self) -> Vec<(String, u64)>;
    /// the same record under another repository name
    fn renamed(&self, to: &str) -> Self;
}

pub fn encode<R: Record>(r: &R, key: &dyn KeySigner) -> Result<Vec<u8>, String> {
    let body = serde_json::to_vec(r).map_err(|e| e.to_string())?;
    let sig = key.sign(&message(R::DIR, &body));
    let sig_hex = hex(&sig);
    serde_json::to_vec(&Envelope {
        body: String::from_utf8(body).map_err(|e| e.to_string())?,
        signer: hex(&key.public()),
        sig: sig_hex,
    })
    .map_err(|e| e.to_string())
}

pub fn decode<R: Record>(bytes: &[u8], owner: &Key, repo: &str, signers: &Signers) -> Option<R> {
    decode_signed(bytes, owner, repo, signers).map(|(r, _)| r)
}

// the record, and the key that signed it
fn decode_signed<R: Record>(bytes: &[u8], owner: &Key, repo: &str, signers: &Signers) -> Option<(R, Key)> {
    if bytes.len() > 1 << 20 {
        return None;
    }
    let e: Envelope = serde_json::from_slice(bytes).ok()?;
    let body = e.body.into_bytes();
    let r: R = serde_json::from_slice(&body).ok()?;
    let signer: Key = hex_bytes(&e.signer)?.try_into().ok()?;
    let sig: [u8; 64] = hex_bytes(&e.sig)?.try_into().ok()?;
    let ok = r.owner() == *owner
        && commonty_git_core::name::same_repo(r.repo(), repo)
        && r.shape_ok()
        && signers.accepts(&signer)
        && VerifyingKey::from_bytes(&signer)
            .and_then(|k| k.verify_strict(&message(R::DIR, &body), &Signature::from_bytes(&sig)))
            .is_ok();
    ok.then_some((r, signer))
}

fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// Every valid record in the place, newest of each name.
pub fn newest<R: Record>(a: &mut dyn Area, owner: &Key, repo: &str, signers: &Signers) -> BTreeMap<String, R> {
    newest_of(a, owner, repo, signers, usize::MAX)
}

/// The same, reading at most `most` files (a box, which anyone may fill).
pub fn newest_of<R: Record>(a: &mut dyn Area, owner: &Key, repo: &str, signers: &Signers, most: usize) -> BTreeMap<String, R> {
    newest_by(a, owner, repo, signers, most).into_iter().map(|(k, (r, _))| (k, r)).collect()
}

/// Every one, with the key that signed it
pub fn newest_signed<R: Record>(a: &mut dyn Area, owner: &Key, repo: &str, signers: &Signers) -> BTreeMap<String, (R, Key)> {
    newest_by(a, owner, repo, signers, usize::MAX)
}

fn newest_by<R: Record>(a: &mut dyn Area, owner: &Key, repo: &str, signers: &Signers, most: usize) -> BTreeMap<String, (R, Key)> {
    let mut out: BTreeMap<String, (R, String, Key)> = BTreeMap::new();
    for n in a.names(R::DIR).into_iter().take(most) {
        let Ok(b) = a.get(&format!("{}/{n}", R::DIR)) else { continue };
        if hex(&id_of(&b)) != n {
            continue;
        }
        let Some((r, signer)) = decode_signed::<R>(&b, owner, repo, signers) else { continue };
        let k = r.name();
        match out.get(&k) {
            Some((have, id, _)) if (have.seq(), id.as_str()) >= (r.seq(), n.as_str()) => {}
            _ => {
                out.insert(k, (r, n, signer));
            }
        }
    }
    out.into_iter().map(|(k, (r, _, signer))| (k, (r, signer))).collect()
}

pub fn put<R: Record>(a: &mut dyn Area, r: &R, key: &dyn KeySigner) -> Result<(), String> {
    let b = encode(r, key)?;
    a.put_all(None, &[(format!("{}/{}", R::DIR, hex(&id_of(&b))), b)])?;
    a.done()
}

/// Whether a record was changed under both names of one repository, neither
/// change being the newer: what differs otherwise goes by its sequence
pub fn differ<R: Record>(c: &mut dyn crate::storage::Storage, repo: &str, to: &str, public: bool) -> bool {
    let (owner, signers) = (c.owner(), c.signers());
    let there = newest::<R>(crate::repo::area(c, to, public).as_mut(), &owner, to, &signers);
    let here = newest::<R>(crate::repo::area(c, repo, public).as_mut(), &owner, repo, &signers);
    let said = |r: &R| serde_json::to_vec(&r.renamed(to)).ok();
    here.iter().any(|(k, r)| there.get(k).is_some_and(|t| t.seq() == r.seq() && said(t) != said(r)))
}

/// Record files (name, bytes) and the objects they name, oid -> size
pub type Moved = (Vec<(String, Vec<u8>)>, BTreeMap<String, u64>);

/// The newest records of a place, for moving the repository (going private,
/// renaming): their files signed again for `to` (the same name when only
/// moving), and the objects they name, oid -> size.
pub fn for_move<R: Record>(
    a: &mut dyn Area,
    owner: &Key,
    repo: &str,
    signers: &Signers,
    to: &str,
    key: &dyn KeySigner,
) -> Result<Moved, String> {
    let mut files = Vec::new();
    let mut objects = BTreeMap::new();
    for r in newest::<R>(a, owner, repo, signers).into_values() {
        let moved = r.renamed(to);
        for (oid, size) in moved.objects() {
            objects.insert(oid, size);
        }
        let b = encode(&moved, key)?;
        files.push((format!("{}/{}", R::DIR, hex(&id_of(&b))), b));
    }
    Ok((files, objects))
}
