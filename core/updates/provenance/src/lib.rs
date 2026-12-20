//! Build provenance: a Sigstore bundle saying that GitHub built a file in one
//! workflow of one repository, from one commit (docs/design/repository-ci.md,
//! Build provenance). A release signed with a key the fleet marks as CI's
//! (fleet.json releaseProvenance.keys) is taken only with one, so the key
//! alone builds nothing a box takes.
//!
//! Checked here, all of it, and nothing is taken on the bundle's word:
//! - the signing certificate chains to Sigstore's Fulcio CA as fleet.json
//!   pins it, and was valid when Rekor took the entry;
//! - the entry is in Rekor: its signed entry timestamp (which vouches for that
//!   time), its inclusion proof up to a checkpoint Rekor signed, and that its
//!   body is this very envelope's payload and signature by this certificate;
//! - the envelope's signature, by the certificate's key;
//! - the statement names the file by its SHA-256;
//! - the certificate's identity: GitHub's token issuer, the workflow at its
//!   ref, the repository, the commit, the trigger, the environment, and a
//!   GitHub-hosted runner.
//!
//! Not checked: the certificate's SCTs (the Rekor entry is the public record
//! relied on), and Rekor v2 entries, which are refused.
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use x509_parser::prelude::*;

const BUNDLE: &str = "application/vnd.dev.sigstore.bundle.v0.3+json";
const IN_TOTO: &str = "application/vnd.in-toto+json";
const STATEMENT: &str = "https://in-toto.io/Statement/v1";
const SLSA: &str = "https://slsa.dev/provenance/v1";
const MOST_BUNDLE: usize = 256 * 1024;

/// Fulcio's certificate extensions (github.com/sigstore/fulcio, oid-info.md)
mod oid {
    pub const ISSUER: &str = "1.3.6.1.4.1.57264.1.8";
    pub const SIGNER: &str = "1.3.6.1.4.1.57264.1.9";
    pub const RUNNER: &str = "1.3.6.1.4.1.57264.1.11";
    pub const REPOSITORY: &str = "1.3.6.1.4.1.57264.1.12";
    pub const COMMIT: &str = "1.3.6.1.4.1.57264.1.13";
    pub const REF: &str = "1.3.6.1.4.1.57264.1.14";
    pub const TRIGGER: &str = "1.3.6.1.4.1.57264.1.20";
    pub const ENVIRONMENT: &str = "1.3.6.1.4.1.57264.1.23";
}

/// What fleet.json's releaseProvenance says: who may have built a release, and
/// the Sigstore keys that vouch for it
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Policy {
    /// release keys whose releases need provenance (OpenSSH public keys)
    pub keys: Vec<String>,
    /// the OIDC issuer: https://token.actions.githubusercontent.com
    pub issuer: String,
    /// the workflow's file: https://github.com/<owner>/<repo>/.github/workflows/<file>.
    /// The certificate names it at `ref` (`<workflow>@<ref>`); fleet.json keeps
    /// the two apart, holding no `@` (tests/default.nix, public-facts)
    pub workflow: String,
    pub repository: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
    /// the events the workflow may have run for (schedule)
    pub triggers: Vec<String>,
    /// the GitHub environment the job ran in, when it must have
    #[serde(default)]
    pub environment: Option<String>,
    pub trust: Trust,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Trust {
    /// Fulcio's chain, base64 DER: the intermediate first, the root last
    pub fulcio: Vec<String>,
    /// Rekor's public key, base64 DER SubjectPublicKeyInfo (P-256)
    pub rekor: String,
    /// the checkpoint's origin line starts with this
    pub rekor_origin: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bundle {
    media_type: String,
    verification_material: Material,
    dsse_envelope: Envelope,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Material {
    certificate: Raw,
    tlog_entries: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    raw_bytes: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    log_index: String,
    log_id: KeyId,
    kind_version: KindVersion,
    integrated_time: String,
    inclusion_promise: Promise,
    inclusion_proof: Proof,
    canonicalized_body: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyId {
    key_id: String,
}

#[derive(Deserialize)]
struct KindVersion {
    kind: String,
    version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Promise {
    signed_entry_timestamp: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Proof {
    log_index: String,
    root_hash: String,
    tree_size: String,
    hashes: Vec<String>,
    checkpoint: Checkpoint,
}

#[derive(Deserialize)]
struct Checkpoint {
    envelope: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    payload: String,
    payload_type: String,
    signatures: Vec<Signature>,
}

#[derive(Deserialize)]
struct Signature {
    sig: String,
}

/// The point of an EC public key
fn ec_point<'a>(spki: &'a SubjectPublicKeyInfo) -> &'a [u8] {
    &spki.subject_public_key.data
}

/// ECDSA over P-256 with SHA-256, the signature in DER
fn p256_ok(point: &[u8], message: &[u8], der: &[u8]) -> bool {
    use p256::ecdsa::signature::Verifier;
    let (Ok(key), Ok(sig)) = (
        p256::ecdsa::VerifyingKey::from_sec1_bytes(point),
        p256::ecdsa::Signature::from_der(der),
    ) else {
        return false;
    };
    key.verify(message, &sig).is_ok()
}

/// ECDSA over P-384 with SHA-384, the signature in DER
fn p384_ok(point: &[u8], message: &[u8], der: &[u8]) -> bool {
    use p384::ecdsa::signature::Verifier;
    let (Ok(key), Ok(sig)) = (
        p384::ecdsa::VerifyingKey::from_sec1_bytes(point),
        p384::ecdsa::Signature::from_der(der),
    ) else {
        return false;
    };
    key.verify(message, &sig).is_ok()
}

fn decode(s: &str, what: &str) -> Result<Vec<u8>> {
    B64.decode(s.trim())
        .with_context(|| format!("{what}: not base64"))
}

fn number(s: &str, what: &str) -> Result<u64> {
    s.parse().with_context(|| format!("{what}: not a number"))
}

/// An extension's value as Fulcio writes the newer ones: a DER UTF8String
fn utf8(value: &[u8]) -> Option<&str> {
    let (&tag, rest) = value.split_first()?;
    if tag != 0x0c {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = match first {
        n if n < 0x80 => (n as usize, rest),
        0x81 => (*rest.first()? as usize, &rest[1..]),
        0x82 => (
            (*rest.first()? as usize) << 8 | *rest.get(1)? as usize,
            rest.get(2..)?,
        ),
        _ => return None,
    };
    (rest.len() == len)
        .then(|| std::str::from_utf8(rest).ok())
        .flatten()
}

fn extension<'a>(cert: &'a X509Certificate, id: &str) -> Option<&'a str> {
    cert.extensions()
        .iter()
        .find(|e| e.oid.to_id_string() == id)
        .and_then(|e| utf8(e.value))
}

/// `child` signed by `parent`'s key, ECDSA over P-384 with SHA-384 (Fulcio's)
fn signed_by(child: &X509Certificate, parent: &X509Certificate) -> Result<()> {
    ensure!(
        child.issuer().as_raw() == parent.subject().as_raw(),
        "a certificate not issued by the next one in Fulcio's chain"
    );
    ensure!(
        p384_ok(
            ec_point(parent.public_key()),
            child.tbs_certificate.as_ref(),
            &child.signature_value.data
        ),
        "a certificate's signature does not check out against Fulcio's chain"
    );
    Ok(())
}

fn valid_at(cert: &X509Certificate, at: i64) -> bool {
    cert.validity().not_before.timestamp() <= at && at <= cert.validity().not_after.timestamp()
}

/// RFC 6962's inclusion proof: the root from the leaf, its index, the tree's
/// size and the path
fn root_from(leaf: [u8; 32], index: u64, size: u64, path: &[[u8; 32]]) -> Result<[u8; 32]> {
    ensure!(index < size, "the entry is outside the tree");
    let node = |l: &[u8; 32], r: &[u8; 32]| -> [u8; 32] {
        let mut h = Sha256::new();
        h.update([1]);
        h.update(l);
        h.update(r);
        h.finalize().into()
    };
    let (mut f, mut sn, mut r) = (index, size - 1, leaf);
    for p in path {
        ensure!(sn != 0, "the inclusion proof is too long");
        if f & 1 == 1 || f == sn {
            r = node(p, &r);
            if f & 1 == 0 {
                while f & 1 == 0 && f != 0 {
                    f >>= 1;
                    sn >>= 1;
                }
            }
        } else {
            r = node(&r, p);
        }
        f >>= 1;
        sn >>= 1;
    }
    ensure!(sn == 0, "the inclusion proof is too short");
    Ok(r)
}

/// A signed note (Rekor's checkpoint): its signed text, then each signature
/// line, "— <name> <base64 of a 4-byte key hint and the signature>"
fn checkpoint(note: &str, trust: &Trust, key: &[u8], size: u64, root: &[u8]) -> Result<()> {
    let (text, signatures) = note
        .split_once("\n\n")
        .context("a checkpoint with no signature")?;
    let text = format!("{text}\n");
    let mut lines = text.lines();
    let origin = lines.next().unwrap_or("");
    ensure!(
        origin == trust.rekor_origin || origin.starts_with(&format!("{} - ", trust.rekor_origin)),
        "a checkpoint from another log"
    );
    ensure!(
        lines.next() == Some(size.to_string().as_str()),
        "the checkpoint is of another tree size"
    );
    ensure!(
        lines
            .next()
            .map(|h| decode(h, "the checkpoint's root").ok())
            == Some(Some(root.to_vec())),
        "the checkpoint names another root"
    );
    let hint: [u8; 4] = Sha256::digest(key)[..4].try_into()?;
    for line in signatures.lines() {
        let Some(rest) = line.strip_prefix("\u{2014} ") else {
            continue;
        };
        let Some((_, sig)) = rest.split_once(' ') else {
            continue;
        };
        let Ok(sig) = B64.decode(sig) else { continue };
        if sig.len() > 4 && sig[..4] == hint {
            ensure!(
                p256_ok(&rekor_point(key)?, text.as_bytes(), &sig[4..]),
                "Rekor's signature on the checkpoint does not check out"
            );
            return Ok(());
        }
    }
    bail!("the checkpoint is not signed by Rekor's key")
}

fn rekor_point(spki: &[u8]) -> Result<Vec<u8>> {
    let (_, key) = SubjectPublicKeyInfo::from_der(spki)
        .map_err(|_| anyhow::anyhow!("Rekor's key is not a public key"))?;
    Ok(key.subject_public_key.data.to_vec())
}

/// Fails unless `bundle` proves `policy`'s workflow built a file whose SHA-256
/// is `artifact`, from `commit`
pub fn verify(bundle: &[u8], artifact: &[u8; 32], commit: &str, policy: &Policy) -> Result<()> {
    ensure!(bundle.len() <= MOST_BUNDLE, "the provenance is too big");
    ensure!(
        commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
        "not a full commit id"
    );
    let b: Bundle = serde_json::from_slice(bundle).context("not a Sigstore bundle")?;
    ensure!(
        b.media_type == BUNDLE,
        "a Sigstore bundle of another version: {}",
        b.media_type
    );

    let trust = &policy.trust;
    let chain: Vec<Vec<u8>> = trust
        .fulcio
        .iter()
        .map(|c| decode(c, "Fulcio's chain"))
        .collect::<Result<_>>()?;
    ensure!(!chain.is_empty(), "no Fulcio chain pinned");
    let chain: Vec<X509Certificate> = chain
        .iter()
        .map(|d| {
            X509Certificate::from_der(d)
                .map(|(_, c)| c)
                .map_err(|_| anyhow::anyhow!("a pinned Fulcio certificate does not parse"))
        })
        .collect::<Result<_>>()?;
    let leaf_der = decode(
        &b.verification_material.certificate.raw_bytes,
        "the certificate",
    )?;
    let (rest, leaf) = X509Certificate::from_der(&leaf_der)
        .map_err(|_| anyhow::anyhow!("the certificate does not parse"))?;
    ensure!(rest.is_empty(), "bytes after the certificate");

    // one Rekor v1 entry
    let [entry] = &b.verification_material.tlog_entries[..] else {
        bail!("not exactly one transparency log entry")
    };
    ensure!(
        entry.kind_version.kind == "dsse" && entry.kind_version.version == "0.0.1",
        "a Rekor entry of another kind"
    );
    let rekor = decode(&trust.rekor, "Rekor's key")?;
    let log_id = decode(&entry.log_id.key_id, "the log's id")?;
    ensure!(
        log_id == Sha256::digest(&rekor).to_vec(),
        "an entry in another log"
    );
    let body = decode(&entry.canonicalized_body, "the entry")?;
    let time = number(&entry.integrated_time, "the entry's time")?;
    let index = number(&entry.log_index, "the entry's index")?;
    // the signed entry timestamp vouches for the time, which the certificate is held to
    let promise = serde_json::to_vec(&serde_json::json!({
        "body": entry.canonicalized_body,
        "integratedTime": time,
        "logID": hex::encode(&log_id),
        "logIndex": index,
    }))?;
    ensure!(
        p256_ok(
            &rekor_point(&rekor)?,
            &promise,
            &decode(
                &entry.inclusion_promise.signed_entry_timestamp,
                "the entry timestamp"
            )?
        ),
        "Rekor's entry timestamp does not check out"
    );
    let proof = &entry.inclusion_proof;
    let leaf_hash: [u8; 32] = {
        let mut h = Sha256::new();
        h.update([0]);
        h.update(&body);
        h.finalize().into()
    };
    let path: Vec<[u8; 32]> = proof
        .hashes
        .iter()
        .map(|h| {
            B64.decode(h)
                .ok()
                .and_then(|v| v.try_into().ok())
                .context("a proof hash")
        })
        .collect::<Result<_>>()?;
    let size = number(&proof.tree_size, "the tree size")?;
    let root = root_from(
        leaf_hash,
        number(&proof.log_index, "the proof's index")?,
        size,
        &path,
    )?;
    ensure!(
        decode(&proof.root_hash, "the root")? == root,
        "the inclusion proof does not reach its root"
    );
    checkpoint(&proof.checkpoint.envelope, trust, &rekor, size, &root)?;

    // the certificate: Fulcio's, valid at Rekor's time, for code signing
    let at = i64::try_from(time)?;
    signed_by(&leaf, &chain[0])?;
    for pair in chain.windows(2) {
        signed_by(&pair[0], &pair[1])?;
    }
    let root_ca = chain.last().context("no root")?;
    signed_by(root_ca, root_ca)?;
    ensure!(
        valid_at(&leaf, at) && chain.iter().all(|c| valid_at(c, at)),
        "the certificate was not valid when Rekor took the entry"
    );
    let eku = leaf
        .extended_key_usage()
        .ok()
        .flatten()
        .context("the certificate says nothing of its use")?;
    ensure!(eku.value.code_signing, "a certificate not for code signing");

    // the envelope, signed by the certificate's key, and the entry is of it
    let env = &b.dsse_envelope;
    ensure!(env.payload_type == IN_TOTO, "not an in-toto statement");
    let [sig] = &env.signatures[..] else {
        bail!("not exactly one envelope signature")
    };
    let payload = decode(&env.payload, "the statement")?;
    let signature = decode(&sig.sig, "the envelope's signature")?;
    let pae = [
        format!("DSSEv1 {} {} {} ", IN_TOTO.len(), IN_TOTO, payload.len()).as_bytes(),
        &payload[..],
    ]
    .concat();
    ensure!(
        leaf.public_key().algorithm.algorithm.to_id_string() == "1.2.840.10045.2.1",
        "the certificate's key is not ECDSA"
    );
    ensure!(
        p256_ok(ec_point(leaf.public_key()), &pae, &signature),
        "the envelope's signature does not check out"
    );
    let recorded: serde_json::Value = serde_json::from_slice(&body).context("the entry's body")?;
    ensure!(
        recorded["kind"] == "dsse" && recorded["apiVersion"] == "0.0.1",
        "the entry's body is of another kind"
    );
    ensure!(
        recorded["spec"]["payloadHash"]["value"].as_str()
            == Some(&hex::encode(Sha256::digest(&payload))),
        "the entry is of another statement"
    );
    let sigs = recorded["spec"]["signatures"]
        .as_array()
        .context("the entry's signatures")?;
    let [one] = &sigs[..] else {
        bail!("the entry has more than one signature")
    };
    ensure!(
        one["signature"]
            .as_str()
            .map(|s| decode(s, "the entry's signature"))
            .transpose()?
            == Some(signature),
        "the entry is of another signature"
    );
    let pem = decode(
        one["verifier"]
            .as_str()
            .context("the entry's certificate")?,
        "the entry's certificate",
    )?;
    let (_, pem) = x509_parser::pem::parse_x509_pem(&pem)
        .map_err(|_| anyhow::anyhow!("the entry's certificate"))?;
    ensure!(
        pem.contents == leaf_der,
        "the entry is of another certificate"
    );

    // the statement names the file
    let statement: serde_json::Value = serde_json::from_slice(&payload).context("the statement")?;
    ensure!(
        statement["_type"] == STATEMENT && statement["predicateType"] == SLSA,
        "not SLSA provenance"
    );
    let want = hex::encode(artifact);
    let named = statement["subject"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|s| s["digest"]["sha256"].as_str() == Some(want.as_str()));
    ensure!(named, "the provenance is of another file");

    // who built it
    let san = leaf
        .subject_alternative_name()
        .ok()
        .flatten()
        .map(|s| {
            s.value
                .general_names
                .iter()
                .filter_map(|n| match n {
                    GeneralName::URI(u) => Some(u.to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let signer = format!("{}@{}", policy.workflow, policy.git_ref);
    ensure!(
        san == [signer.clone()],
        "built by another workflow: {san:?}"
    );
    let has = |id: &str, want: &str, what: &str| -> Result<()> {
        match extension(&leaf, id) {
            Some(v) if v == want => Ok(()),
            got => bail!("{what}: {got:?}, not {want:?}"),
        }
    };
    has(oid::ISSUER, &policy.issuer, "the token's issuer")?;
    has(oid::SIGNER, &signer, "the workflow")?;
    has(oid::REPOSITORY, &policy.repository, "the repository")?;
    has(oid::REF, &policy.git_ref, "the ref")?;
    has(oid::COMMIT, &commit.to_lowercase(), "the commit")?;
    has(oid::RUNNER, "github-hosted", "the runner")?;
    let trigger = extension(&leaf, oid::TRIGGER).unwrap_or("");
    ensure!(
        policy.triggers.iter().any(|t| t == trigger),
        "run for {trigger:?}, which may not release"
    );
    if let Some(env) = &policy.environment {
        has(oid::ENVIRONMENT, env, "the environment")?;
    }
    Ok(())
}

/// A real bundle and Sigstore's trust as copied, for tests here and in the
/// crates that use this one (their builds see only their own folder)
#[doc(hidden)]
pub mod testdata {
    /// GitHub's CLI's provenance for gh 2.108.0's linux_amd64 tarball
    pub const GH_CLI_BUNDLE: &str = include_str!("testdata/provenance-gh-cli.json");
    pub const GH_CLI_COMMIT: &str = "2f28d66fec4786d7e0fe6e549407932b73435b81";
    pub const GH_CLI_TARBALL: &str =
        "09e70fd99387e52be0194131aafbac111d3404970ccc0a936f77654bba5f691e";
    /// fleet.json's releaseProvenance.trust as of 2026-12-20
    pub const SIGSTORE_TRUST: &str = include_str!("testdata/sigstore-trust.json");
}

#[cfg(test)]
mod tests {
    use super::*;

    // GitHub's CLI's provenance for gh 2.108.0's linux_amd64 tarball (public,
    // 2026-12-16): a real bundle from public Sigstore, read as a box reads ours
    use super::testdata::{
        GH_CLI_BUNDLE as CLI_BUNDLE, GH_CLI_COMMIT as CLI_COMMIT, SIGSTORE_TRUST as TRUST,
    };

    fn artifact() -> [u8; 32] {
        hex::decode(super::testdata::GH_CLI_TARBALL)
            .unwrap()
            .try_into()
            .unwrap()
    }

    fn policy() -> Policy {
        Policy {
            keys: vec![],
            issuer: "https://token.actions.githubusercontent.com".into(),
            workflow: "https://github.com/cli/cli/.github/workflows/deployment.yml".into(),
            repository: "https://github.com/cli/cli".into(),
            git_ref: "refs/heads/trunk".into(),
            triggers: vec!["workflow_dispatch".into()],
            environment: Some("production".into()),
            trust: serde_json::from_str(TRUST).unwrap(),
        }
    }

    fn bundle() -> serde_json::Value {
        serde_json::from_str(CLI_BUNDLE).unwrap()
    }

    fn check(b: &serde_json::Value, p: &Policy) -> Result<()> {
        verify(&serde_json::to_vec(b).unwrap(), &artifact(), CLI_COMMIT, p)
    }

    #[test]
    fn a_real_bundle_from_public_sigstore_checks_out() {
        check(&bundle(), &policy()).unwrap();
    }

    #[test]
    fn another_file_commit_or_builder_is_refused() {
        let mut other = artifact();
        other[0] ^= 1;
        assert!(verify(CLI_BUNDLE.as_bytes(), &other, CLI_COMMIT, &policy()).is_err());
        let e = verify(
            CLI_BUNDLE.as_bytes(),
            &artifact(),
            &"a".repeat(40),
            &policy(),
        )
        .unwrap_err();
        assert!(e.to_string().contains("the commit"), "{e}");
        for change in [
            |p: &mut Policy| {
                p.workflow = "https://github.com/cli/cli/.github/workflows/other.yml".into()
            },
            |p: &mut Policy| p.repository = "https://github.com/someone/cli".into(),
            |p: &mut Policy| p.git_ref = "refs/heads/main".into(),
            |p: &mut Policy| p.triggers = vec!["schedule".into()],
            |p: &mut Policy| p.environment = Some("release".into()),
            |p: &mut Policy| p.issuer = "https://example.com".into(),
        ] {
            let mut p = policy();
            change(&mut p);
            assert!(check(&bundle(), &p).is_err());
        }
    }

    #[test]
    fn a_certificate_from_another_ca_is_refused() {
        let mut p = policy();
        // the chain without its intermediate: the leaf is not the root's
        p.trust.fulcio.remove(0);
        assert!(check(&bundle(), &p).is_err());
    }

    #[test]
    fn a_tampered_log_entry_is_refused() {
        let tlog = |b: &mut serde_json::Value| b["verificationMaterial"]["tlogEntries"][0].clone();
        // the time moved: the entry timestamp no longer checks out
        let mut b = bundle();
        let t: u64 = tlog(&mut b)["integratedTime"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        b["verificationMaterial"]["tlogEntries"][0]["integratedTime"] = (t + 1).to_string().into();
        assert!(check(&b, &policy())
            .unwrap_err()
            .to_string()
            .contains("timestamp"));
        // a proof hash changed
        let mut b = bundle();
        let h = b["verificationMaterial"]["tlogEntries"][0]["inclusionProof"]["hashes"][0]
            .as_str()
            .unwrap()
            .to_string();
        let mut raw = B64.decode(h).unwrap();
        raw[0] ^= 1;
        let flipped = B64.encode(raw);
        b["verificationMaterial"]["tlogEntries"][0]["inclusionProof"]["hashes"][0] = flipped.into();
        assert!(check(&b, &policy()).is_err());
        // a checkpoint for another root
        let mut b = bundle();
        let cp = b["verificationMaterial"]["tlogEntries"][0]["inclusionProof"]["checkpoint"]
            ["envelope"]
            .as_str()
            .unwrap()
            .replacen('\n', "\n9", 1);
        b["verificationMaterial"]["tlogEntries"][0]["inclusionProof"]["checkpoint"]["envelope"] =
            cp.into();
        assert!(check(&b, &policy()).is_err());
        // another log's key
        let mut p = policy();
        p.trust.rekor = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEHjRts0FB4+CbMeibQS8EuHBrYouqnNnK7NMq41mEDLw8MO2QGq/7hKx6kzkyDPfiAzswNxtfWhfpX+ZYij+LWg==".into();
        assert!(check(&bundle(), &p).is_err());
        // no entry at all
        let mut b = bundle();
        b["verificationMaterial"]["tlogEntries"] = serde_json::json!([]);
        assert!(check(&b, &policy()).is_err());
    }

    #[test]
    fn a_changed_statement_or_signature_is_refused() {
        let mut b = bundle();
        let payload = b["dsseEnvelope"]["payload"].as_str().unwrap();
        let mut statement: serde_json::Value =
            serde_json::from_slice(&B64.decode(payload).unwrap()).unwrap();
        statement["subject"][0]["digest"]["sha256"] = hex::encode([7u8; 32]).into();
        b["dsseEnvelope"]["payload"] = B64.encode(serde_json::to_vec(&statement).unwrap()).into();
        assert!(check(&b, &policy()).is_err());
        let mut b = bundle();
        let sig = B64
            .decode(b["dsseEnvelope"]["signatures"][0]["sig"].as_str().unwrap())
            .unwrap();
        let mut sig = sig.clone();
        let last = sig.len() - 1;
        sig[last] ^= 1;
        b["dsseEnvelope"]["signatures"][0]["sig"] = B64.encode(sig).into();
        assert!(check(&b, &policy()).is_err());
    }

    #[test]
    fn inclusion_proofs_follow_rfc_6962() {
        // a tree of three: leaves a, b, c; the root is h(h(a,b), c)
        let leaf = |x: u8| -> [u8; 32] { Sha256::digest([0, x]).into() };
        let node = |l: [u8; 32], r: [u8; 32]| -> [u8; 32] {
            Sha256::digest([&[1u8][..], &l, &r].concat()).into()
        };
        let (a, b, c) = (leaf(1), leaf(2), leaf(3));
        let root = node(node(a, b), c);
        assert_eq!(root_from(a, 0, 3, &[b, c]).unwrap(), root);
        assert_eq!(root_from(b, 1, 3, &[a, c]).unwrap(), root);
        assert_eq!(root_from(c, 2, 3, &[node(a, b)]).unwrap(), root);
        assert_ne!(root_from(c, 2, 3, &[node(b, a)]).unwrap(), root);
        assert!(root_from(c, 2, 3, &[]).is_err());
        assert!(root_from(a, 3, 3, &[]).is_err());
    }

    #[test]
    fn extensions_are_der_strings() {
        assert_eq!(utf8(b"\x0c\x03abc"), Some("abc"));
        assert_eq!(utf8(b"\x0c\x04abc"), None);
        assert_eq!(utf8(b"\x13\x03abc"), None);
    }
}
