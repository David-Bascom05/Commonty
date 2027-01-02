//! OIDC tokens for CI jobs (docs/design/ci.md, Secrets): short-lived JWTs
//! naming the repository, ref, commit, workflow and environment in GitHub's
//! claim names, so a cloud's trust policy written for GitHub carries over.
//! Discovery and keys are at a stable issuer URL.
//!
//! A job does not hold its owner's keys. When the owner's device sends a job
//! that asks for `id-token: write`, it signs a grant naming the claims and
//! how long the job may redeem it; the job presents that grant (GitHub's
//! ACTIONS_ID_TOKEN_REQUEST_TOKEN) and gets a token for the audience it
//! asks. The grant counts only while its device speaks for the account that
//! owns the repository's username in the names log. A grant is material like
//! a secret: it follows the owner's secret mode.
use crate::authority::key;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine as _};
use commonty_accounts_worker::service::State as Accounts;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rsa::{
    pkcs1v15::SigningKey as RsaSigner,
    pkcs8::DecodePrivateKey,
    signature::{SignatureEncoding, Signer as _},
    traits::PublicKeyParts,
    PrivateKey as RsaPrivateKey,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const ISSUER: &str = "https://oidc.commonty.org";
/// Long enough to swap at the cloud, no longer.
pub const TOKEN_SECONDS: u64 = 300;
/// Tokens one grant may give: a job asks once or twice per cloud it deploys to.
pub const MOST_REDEMPTIONS: u64 = 20;
pub const MOST_AUDIENCES: usize = 8;
/// A grant may be redeemed for as long as a job may run, and no longer.
pub const LONGEST_GRANT: u64 = 24 * 3600 + 3600;
const GRANT_DOMAIN: &[u8] = b"commonty-oidc/grant/v1\0";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Claims {
    /// owner/name
    pub repository: String,
    pub repository_owner: String,
    pub repository_visibility: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
    pub ref_type: String,
    pub sha: String,
    pub workflow: String,
    pub workflow_ref: String,
    pub job_workflow_ref: String,
    pub environment: Option<String>,
    pub event_name: String,
    pub run_id: String,
    pub run_number: String,
    pub run_attempt: String,
    pub actor: String,
    pub head_ref: String,
    pub base_ref: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    /// hex: the account, and the device that signed
    pub account: String,
    pub device: String,
    pub claims: Claims,
    /// the job it was made for (hex): its tokens stop when the job ends
    pub job: String,
    /// the audiences the workflow names (`with: audience:`); none: the
    /// default (the owner's address) only
    pub audiences: Vec<String>,
    /// the job goes through the controller (a public job placed on any
    /// box): its tokens need the controller to know it running
    pub placed: bool,
    pub issued: u64,
    pub expires: u64,
    /// hex of 16 random bytes: the token's jti
    pub nonce: String,
    pub signature: String,
}

// a username or repository name: no `/`, `:` or anything that would make
// a subject read differently
fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

fn plain(s: &str, most: usize) -> bool {
    s.len() <= most && !s.chars().any(char::is_control)
}

impl Claims {
    pub fn valid(&self) -> bool {
        let (owner, _) = self.repository.split_once('/').unwrap_or(("", ""));
        !owner.is_empty()
            && owner == self.repository_owner
            && matches!(self.repository_visibility.as_str(), "public" | "private")
            && matches!(self.ref_type.as_str(), "branch" | "tag")
            && self.sha.len() == 40
            && self.sha.bytes().all(|b| b.is_ascii_hexdigit())
            && self.git_ref.starts_with("refs/")
            && [
                &self.repository,
                &self.git_ref,
                &self.workflow,
                &self.workflow_ref,
                &self.job_workflow_ref,
                &self.event_name,
                &self.run_id,
                &self.run_number,
                &self.run_attempt,
                &self.actor,
                &self.head_ref,
                &self.base_ref,
            ]
            .iter()
            .all(|s| plain(s, 1024))
            && self.environment.as_deref().is_none_or(|e| !e.is_empty() && plain(e, 255) && !e.contains(':'))
            && self.repository.split_once('/').is_some_and(|(o, r)| name_ok(o) && name_ok(r))
            && !self.git_ref.contains(':')
    }

    /// GitHub's subject: the environment if any, else the pull request, else the ref
    pub fn subject(&self) -> String {
        match (&self.environment, self.event_name.as_str()) {
            (Some(env), _) => format!("repo:{}:environment:{env}", self.repository),
            (None, "pull_request" | "pull_request_target") => format!("repo:{}:pull_request", self.repository),
            _ => format!("repo:{}:ref:{}", self.repository, self.git_ref),
        }
    }
}

impl Grant {
    fn message(&self) -> Result<Vec<u8>, String> {
        let mut unsigned = self.clone();
        unsigned.signature.clear();
        let mut m = GRANT_DOMAIN.to_vec();
        m.extend_from_slice(&serde_json::to_vec(&unsigned).map_err(|e| e.to_string())?);
        Ok(m)
    }

    pub fn sign(mut self, device: &SigningKey) -> Result<Grant, String> {
        self.device = hex::encode(device.verifying_key().as_bytes());
        self.signature.clear();
        self.signature = hex::encode(device.sign(&self.message()?).to_bytes());
        Ok(self)
    }

    /// The grant's own id: the hash of its signed bytes and signature, so no
    /// other grant (another account's with the same nonce) shares its record.
    pub fn id(&self) -> Result<String, String> {
        let mut h = Sha256::new();
        h.update(self.message()?);
        h.update(self.signature.as_bytes());
        Ok(hex::encode(h.finalize()))
    }

    pub fn encode(&self) -> Result<String, String> {
        Ok(B64.encode(serde_json::to_vec(self).map_err(|e| e.to_string())?))
    }

    pub fn decode(text: &str) -> Result<Grant, String> {
        if text.len() > 16 * 1024 {
            return Err("grant too large".into());
        }
        let bytes = B64.decode(text.trim()).map_err(|_| "grant encoding")?;
        serde_json::from_slice(&bytes).map_err(|_| "grant encoding".into())
    }

    /// Signature, time and shape; the caller checks the account (verify).
    pub fn check(&self, now: u64) -> Result<(), String> {
        if !self.claims.valid()
            || !crate::protocol::reference(&self.job)
            || self.audiences.len() > MOST_AUDIENCES
            || !self.audiences.iter().all(|a| audience_ok(a))
            || self.nonce.len() != 32
            || !self.nonce.bytes().all(|b| b.is_ascii_hexdigit())
            || self.issued > now + 60
            || self.expires <= now
            || self.expires <= self.issued
            || self.expires - self.issued > LONGEST_GRANT
        {
            return Err("grant is invalid or expired".into());
        }
        let sig = Signature::from_slice(&hex::decode(&self.signature).map_err(|_| "signature encoding")?)
            .map_err(|_| "signature length")?;
        VerifyingKey::from_bytes(&key(&self.device)?)
            .map_err(|_| "device key")?
            .verify_strict(&self.message()?, &sig)
            .map_err(|_| "grant signature".into())
    }
}

/// The grant holds: signed by a device speaking for the account, and the
/// repository's owner is that account's username. Asked at every token of a
/// grant already begun; beginning one asks `authority::member` too.
pub fn verify(grant: &Grant, accounts: &Accounts, now: u64) -> Result<(), String> {
    grant.check(now)?;
    crate::authority::began(
        accounts,
        &grant.account,
        &grant.device,
        commonty_accounts_core::policy::Purpose::JobSubmit,
        now,
    )?;
    if accounts.username(&key(&grant.account)?).as_deref() != Some(grant.claims.repository_owner.as_str()) {
        return Err("the repository is not this account's".into());
    }
    Ok(())
}

fn audience_declared(grant: &Grant, audience: Option<&str>) -> bool {
    match audience {
        None => true,
        Some(a) => a == default_audience(&grant.claims) || grant.audiences.iter().any(|x| x == a),
    }
}

/// A grant's use as the controller keeps it, keyed by the grant's nonce:
/// written when the owner's device begins the job's grant, ended by the
/// owner's device or when the controller sees its placed job finish, kept
/// until the grant expires (at most LONGEST_GRANT from when it was begun).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Use {
    pub account: String,
    pub job: String,
    pub ended: bool,
    pub count: u64,
    pub expires: u64,
}

impl Use {
    /// The row for a grant `verify` accepted, begun at `now`.
    pub fn begin(grant: &Grant, now: u64) -> Use {
        Use {
            account: grant.account.clone(),
            job: grant.job.clone(),
            ended: false,
            count: 0,
            expires: grant.expires.min(now.saturating_add(LONGEST_GRANT)),
        }
    }

    /// Ending: only the grant's own record, by a request speaking for its
    /// account (checked by the caller against the names log).
    pub fn end(&mut self, grant: &Grant) -> Result<(), String> {
        if self.account != grant.account || self.job != grant.job {
            return Err("not this grant's record".into());
        }
        self.ended = true;
        Ok(())
    }
}

/// Whether a grant may give a token now: commonty_ci_core::oidc::may_mint
/// over what the controller knows. `verified` is `verify`'s answer;
/// `scheduler` is the controller's placed job, if it knows it, and whether
/// it ended. Whether the job goes through the controller is signed in the
/// grant, so the order of begin and placement does not matter, and a placed
/// job the controller no longer knows (pruned) gives nothing.
pub fn may_redeem(verified: bool, row: Option<&Use>, grant: &Grant, scheduler: Option<bool>, audience: Option<&str>, now: u64) -> Result<(), String> {
    let facts = commonty_ci_core::oidc::Facts {
        grant_verified: verified,
        begun: row.is_some(),
        record_matches: row.is_some_and(|r| r.account == grant.account && r.job == grant.job),
        unexpired: row.is_some_and(|r| r.expires > now) && grant.expires > now,
        ended: row.is_none_or(|r| r.ended),
        placed: grant.placed,
        scheduler_knows: scheduler.is_some(),
        scheduler_ended: scheduler == Some(true),
        audience_declared: audience_declared(grant, audience),
        under_limit: row.is_some_and(|r| r.count < MOST_REDEMPTIONS),
    };
    if commonty_ci_core::oidc::may_mint(facts) {
        Ok(())
    } else {
        Err(if !facts.begun {
            "this grant was never begun"
        } else if facts.ended || (facts.placed && (!facts.scheduler_knows || facts.scheduler_ended)) {
            "the job has ended"
        } else if !facts.audience_declared {
            "the workflow does not name that audience"
        } else if !facts.under_limit {
            "this grant has given all its tokens"
        } else {
            "this grant gives no token"
        }
        .into())
    }
}

pub fn default_audience(c: &Claims) -> String {
    format!("https://git.commonty.org/{}", c.repository_owner)
}

pub struct Issuer {
    key: RsaPrivateKey,
    kid: String,
}

fn audience_ok(aud: &str) -> bool {
    !aud.is_empty() && aud.len() <= 256 && aud.bytes().all(|b| b.is_ascii_graphic())
}

impl Issuer {
    /// From the Worker secret OIDC_KEY: a PKCS#8 RSA key, base64 DER.
    pub fn from_secret(text: &str) -> Result<Issuer, String> {
        let der = base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .map_err(|_| "OIDC key encoding")?;
        let key = RsaPrivateKey::from_pkcs8_der(&der).map_err(|_| "OIDC key")?;
        if key.size() < 256 {
            return Err("OIDC key under 2048 bits".into());
        }
        let n = B64.encode(key.n_bytes());
        let e = B64.encode(key.e_bytes());
        // RFC 7638 thumbprint
        let thumb = format!(r#"{{"e":"{e}","kty":"RSA","n":"{n}"}}"#);
        let kid = B64.encode(Sha256::digest(thumb.as_bytes()));
        Ok(Issuer { key, kid })
    }

    pub fn jwks(&self) -> Value {
        json!({ "keys": [{
            "kty": "RSA", "use": "sig", "alg": "RS256", "kid": self.kid,
            "n": B64.encode(self.key.n_bytes()),
            "e": B64.encode(self.key.e_bytes()),
        }]})
    }

    /// A token for `audience` (default: the owner's address, as GitHub's
    /// default is the owner's URL) from a grant `verify` accepted.
    /// The `count`th token of a grant `verify` and `redeemable` accepted.
    pub fn token(&self, grant: &Grant, audience: Option<&str>, count: u64, now: u64) -> Result<String, String> {
        let c = &grant.claims;
        let default = default_audience(c);
        let aud = audience.unwrap_or(&default);
        if !audience_ok(aud) {
            return Err("invalid audience".into());
        }
        let header = json!({ "alg": "RS256", "typ": "JWT", "kid": self.kid });
        let mut payload = serde_json::to_value(c).map_err(|e| e.to_string())?;
        let p = payload.as_object_mut().ok_or("claims")?;
        if c.environment.is_none() {
            p.remove("environment");
        }
        p.insert("iss".into(), json!(ISSUER));
        p.insert("aud".into(), json!(aud));
        p.insert("sub".into(), json!(c.subject()));
        // every token its own id
        p.insert("jti".into(), json!(format!("{}-{count}", grant.nonce)));
        p.insert("iat".into(), json!(now));
        p.insert("nbf".into(), json!(now.saturating_sub(5)));
        p.insert("exp".into(), json!(now + TOKEN_SECONDS));
        p.insert("runner_environment".into(), json!("self-hosted"));
        let signing = format!(
            "{}.{}",
            B64.encode(serde_json::to_vec(&header).map_err(|e| e.to_string())?),
            B64.encode(serde_json::to_vec(&payload).map_err(|e| e.to_string())?)
        );
        let signer = RsaSigner::<rsa::sha2::Sha256>::new(self.key.clone());
        let sig = signer.try_sign(signing.as_bytes()).map_err(|_| "signing")?;
        Ok(format!("{signing}.{}", B64.encode(sig.to_bytes())))
    }
}

pub fn discovery() -> Value {
    json!({
        "issuer": ISSUER,
        "jwks_uri": format!("{ISSUER}/.well-known/jwks"),
        "subject_types_supported": ["public"],
        "response_types_supported": ["id_token"],
        "claims_supported": ["sub", "aud", "exp", "iat", "iss", "jti", "nbf", "ref", "sha",
            "repository", "repository_owner", "repository_visibility", "workflow", "workflow_ref",
            "job_workflow_ref", "environment", "event_name", "ref_type", "run_id", "run_number",
            "run_attempt", "actor", "head_ref", "base_ref", "runner_environment"],
        "id_token_signing_alg_values_supported": ["RS256"],
        "scopes_supported": ["openid"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn claims() -> Claims {
        Claims {
            repository: "david/tool".into(),
            repository_owner: "david".into(),
            repository_visibility: "public".into(),
            git_ref: "refs/heads/main".into(),
            ref_type: "branch".into(),
            sha: "a".repeat(40),
            workflow: "Deploy".into(),
            workflow_ref: "david/tool/.commonty/workflows/deploy.yml@refs/heads/main".into(),
            job_workflow_ref: "david/tool/.commonty/workflows/deploy.yml@refs/heads/main".into(),
            environment: Some("production".into()),
            event_name: "push".into(),
            run_id: "1".into(),
            run_number: "1".into(),
            run_attempt: "1".into(),
            actor: "david".into(),
            head_ref: String::new(),
            base_ref: String::new(),
        }
    }

    fn grant(now: u64) -> Grant {
        Grant {
            account: hex::encode([7; 32]),
            device: String::new(),
            claims: claims(),
            job: "e".repeat(64),
            audiences: vec!["sts.amazonaws.com".into()],
            placed: false,
            issued: now,
            expires: now + 3600,
            nonce: "0".repeat(32),
            signature: String::new(),
        }
        .sign(&SigningKey::from_bytes(&[9; 32]))
        .unwrap()
    }

    #[test]
    fn grants_are_signed_and_bounded() {
        let g = grant(1000);
        g.check(1001).unwrap();
        let back = Grant::decode(&g.encode().unwrap()).unwrap();
        assert_eq!(back, g);
        assert!(g.check(1000 + 3600).is_err());
        let mut forged = g.clone();
        forged.claims.repository = "david/other".into();
        assert!(forged.check(1001).is_err());
        let mut long = g.clone();
        long.expires = long.issued + LONGEST_GRANT + 1;
        assert!(long.sign(&SigningKey::from_bytes(&[9; 32])).unwrap().check(1001).is_err());
        let mut odd = claims();
        odd.repository_owner = "lingyun".into();
        assert!(!odd.valid());
        for bad in ["david/tool/x", "david/Tool", "david/", "david/tool:ref"] {
            let mut c = claims();
            c.repository = bad.into();
            assert!(!c.valid(), "{bad}");
        }
        // grants with the same nonce from different accounts are different records
        let mut other = g.clone();
        other.account = hex::encode([8; 32]);
        let other = other.sign(&SigningKey::from_bytes(&[9; 32])).unwrap();
        assert_ne!(other.id().unwrap(), g.id().unwrap());
    }

    #[test]
    fn redemption_is_bounded() {
        let g = grant(1000);
        let mut row = Use::begin(&g, 1000);
        may_redeem(true, Some(&row), &g, None, Some("sts.amazonaws.com"), 1001).unwrap();
        may_redeem(true, Some(&row), &g, None, None, 1001).unwrap();
        may_redeem(true, Some(&row), &g, None, Some("https://git.commonty.org/david"), 1001).unwrap();
        // an audience the workflow did not name
        assert!(may_redeem(true, Some(&row), &g, None, Some("api://AzureADTokenExchange"), 1001).is_err());
        // unverified, never begun, past its count, expired
        assert!(may_redeem(false, Some(&row), &g, None, None, 1001).is_err());
        assert!(may_redeem(true, None, &g, None, None, 1001).is_err());
        row.count = MOST_REDEMPTIONS;
        assert!(may_redeem(true, Some(&row), &g, None, None, 1001).is_err());
        row.count = 0;
        assert!(may_redeem(true, Some(&row), &g, None, None, g.expires).is_err());
        let mut bad = g.clone();
        bad.job = "nope".into();
        assert!(bad.sign(&SigningKey::from_bytes(&[9; 32])).unwrap().check(1001).is_err());
    }

    #[test]
    fn only_begun_unended_grants_redeem() {
        let g = grant(1000);
        let mut row = Use::begin(&g, 1000);
        // another grant (another account's) cannot end this record
        let mut other = g.clone();
        other.account = hex::encode([8; 32]);
        assert!(row.clone().end(&other).is_err());
        let mut other_job = g.clone();
        other_job.job = "f".repeat(64);
        assert!(row.clone().end(&other_job).is_err());
        // a record for another job does not serve this grant
        assert!(may_redeem(true, Some(&Use::begin(&other_job, 1000)), &g, None, None, 1001).is_err());
        row.end(&g).unwrap();
        assert!(may_redeem(true, Some(&row), &g, None, None, 1001).is_err());
        // the record outlives no grant
        assert!(Use::begin(&g, 0).expires <= LONGEST_GRANT);
    }

    #[test]
    fn placed_jobs_whatever_the_order() {
        let mut g = grant(1000);
        g.placed = true;
        let g = g.sign(&SigningKey::from_bytes(&[9; 32])).unwrap();
        // begun before the controller placed it: no token until it does
        let row = Use::begin(&g, 1000);
        assert!(may_redeem(true, Some(&row), &g, None, None, 1001).is_err());
        may_redeem(true, Some(&row), &g, Some(false), None, 1002).unwrap();
        // begun after placement: the same
        let late = Use::begin(&g, 1003);
        may_redeem(true, Some(&late), &g, Some(false), None, 1004).unwrap();
        // ended, then pruned: never again
        assert!(may_redeem(true, Some(&late), &g, Some(true), None, 1005).is_err());
        assert!(may_redeem(true, Some(&late), &g, None, None, 1006).is_err());
        // an owner-direct job's grant does not need the controller to know it
        let direct = grant(1000);
        may_redeem(true, Some(&Use::begin(&direct, 1000)), &direct, None, None, 1001).unwrap();
    }

    #[test]
    fn subjects_as_github() {
        let mut c = claims();
        assert_eq!(c.subject(), "repo:david/tool:environment:production");
        c.environment = None;
        assert_eq!(c.subject(), "repo:david/tool:ref:refs/heads/main");
        c.event_name = "pull_request".into();
        assert_eq!(c.subject(), "repo:david/tool:pull_request");
    }

    #[test]
    fn tokens_verify_against_the_published_key() {
        use rsa::pkcs8::EncodePrivateKey;
        use ring::signature::{RsaKeyPair, RsaPublicKeyComponents, RSA_PKCS1_2048_8192_SHA256, RSA_PKCS1_SHA256};
        // a fixed test key: generated with a seeded RNG
        use rand_chacha::rand_core::SeedableRng;
        let mut rng = rand_chacha::ChaCha20Rng::from_seed([5; 32]);
        let key = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let der = key.to_pkcs8_der().unwrap();
        let secret = base64::engine::general_purpose::STANDARD.encode(der.as_bytes());
        let issuer = Issuer::from_secret(&secret).unwrap();
        let jwt = issuer.token(&grant(1000), Some("sts.amazonaws.com"), 0, 1001).unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let jwks = issuer.jwks();
        // the published key and the signature, as another RS256 (ring) makes
        // them: PKCS#1 v1.5 signatures are deterministic, so they are the
        // bytes any implementation, the rsa crate's 0.9 included, signs
        let ring_key = RsaKeyPair::from_pkcs8(der.as_bytes()).unwrap();
        let public = ring_key.public().modulus_len();
        assert_eq!(public, 256);
        let n = B64.decode(jwks["keys"][0]["n"].as_str().unwrap()).unwrap();
        let e = B64.decode(jwks["keys"][0]["e"].as_str().unwrap()).unwrap();
        assert_eq!(jwks["keys"][0]["e"], "AQAB");
        let components: RsaPublicKeyComponents<Vec<u8>> = ring_key.public().into();
        assert_eq!((&components.n, &components.e), (&n, &e));
        let signing = format!("{}.{}", parts[0], parts[1]);
        let mut theirs = vec![0; public];
        ring_key.sign(&RSA_PKCS1_SHA256, &ring::rand::SystemRandom::new(), signing.as_bytes(), &mut theirs).unwrap();
        assert_eq!(B64.decode(parts[2]).unwrap(), theirs);
        RsaPublicKeyComponents { n: &n, e: &e }.verify(&RSA_PKCS1_2048_8192_SHA256, signing.as_bytes(), &theirs).unwrap();
        let payload: Value = serde_json::from_slice(&B64.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(payload["iss"], ISSUER);
        assert_eq!(payload["aud"], "sts.amazonaws.com");
        assert_eq!(payload["sub"], "repo:david/tool:environment:production");
        assert_eq!(payload["repository"], "david/tool");
        assert_eq!(payload["ref"], "refs/heads/main");
        assert_eq!(payload["exp"], 1001 + TOKEN_SECONDS);
        let header: Value = serde_json::from_slice(&B64.decode(parts[0]).unwrap()).unwrap();
        assert_eq!(header["kid"], jwks["keys"][0]["kid"]);
        assert!(issuer.token(&grant(1000), Some("bad aud"), 0, 1001).is_err());
        assert_eq!(payload["jti"], format!("{}-0", "0".repeat(32)));
        let second = issuer.token(&grant(1000), None, 1, 1001).unwrap();
        let p2: Value = serde_json::from_slice(&B64.decode(second.split('.').nth(1).unwrap()).unwrap()).unwrap();
        assert_ne!(p2["jti"], payload["jti"]);
        assert_eq!(p2["aud"], "https://git.commonty.org/david");
        assert_eq!(discovery()["jwks_uri"], "https://oidc.commonty.org/.well-known/jwks");
    }
}
