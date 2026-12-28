//! An owner's standing, checked fresh at every owner request (os.md, What the
//! owner can do: "a key seen only at joining is not sufficient authority
//! forever"). The per-box key the app made at joining signs the request; a
//! current device of the owning account signs a proof bound to this request's
//! challenge, the box and that key. The controller checks the device against
//! the names log it just replayed and that the account's tag beside the box
//! is the one it keeps (fleet.rs, Tagger), then forgets the account: nothing
//! is stored. A device removed, an account banned or standing lost, or the
//! names log away: refused.
use crate::{admin::refuse, authority::key, engine::Engine};
use commonty_accounts_core::policy::Purpose;
use commonty_accounts_worker::service::State as Accounts;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    /// the owning account and the device of it that signs
    pub account: String,
    pub device: String,
    pub signature: String,
}

/// An owner request's payload: the proof, and the operation's own payload
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proven {
    pub proof: Proof,
    pub body: String,
}

/// What the device signs: this fleet, box, owner key, account and the
/// request's challenge nonce, so a proof is good for one request only
pub fn proof_bytes(fleet: &str, box_key: &str, owner_key: &str, account: &str, nonce: &str) -> Vec<u8> {
    let mut b = b"commonty-control/owner/v1\0".to_vec();
    for f in [fleet, box_key, owner_key, account, nonce] {
        b.extend_from_slice(&(f.len() as u64).to_be_bytes());
        b.extend_from_slice(f.as_bytes());
    }
    b
}

impl Engine {
    /// The owner of `box_key` asks, by its per-box key `owner_key` (who
    /// signed the request with challenge `nonce`), with `proof`; `purpose`
    /// what the account must still be allowed.
    #[allow(clippy::too_many_arguments)]
    pub fn owner_check(
        &self,
        fleet: &str,
        box_key: &str,
        owner_key: &str,
        nonce: &str,
        proof: &Proof,
        accounts: Option<&Accounts>,
        purpose: Purpose,
        open: bool,
        now: u64,
        tag: &crate::fleet::Tagger,
    ) -> Result<(), String> {
        let joined = self
            .fleet
            .boxes
            .get(box_key)
            .filter(|j| j.owner_key == owner_key)
            .ok_or_else(|| refuse(404, "no-such-box", "no such box of yours"))?;
        let accounts = accounts.ok_or_else(|| refuse(503, "names-log-unavailable", "the names log is not available; try again"))?;
        let (account, device) = (key(&proof.account)?, key(&proof.device)?);
        let signed = Signature::from_slice(&hex::decode(&proof.signature).map_err(|_| refuse(400, "bad-proof", "proof encoding"))?)
            .ok()
            .is_some_and(|sig| {
                VerifyingKey::from_bytes(&device)
                    .and_then(|k| k.verify_strict(&proof_bytes(fleet, box_key, owner_key, &proof.account, nonce), &sig))
                    .is_ok()
            });
        let speaks = crate::authority::asks(accounts, &account, &device, open).is_ok();
        let allowed = accounts.access(&account, purpose, now);
        let tag_matches = tag.tag(box_key, &account) == joined.owner_tag;
        // the request's own signature by the per-box key was checked before
        // the engine took it; the proved gate decides (ControlCore.owner_gate)
        if !commonty_control_core::owner_admits(true, true, signed, speaks, allowed, tag_matches) {
            return Err(if !signed {
                refuse(403, "bad-proof", "the proof is not signed by that device for this request")
            } else if !speaks {
                crate::authority::not_removed(accounts, &device, open)?;
                refuse(403, "not-speaker", "the device no longer speaks for the account")
            } else if !allowed {
                refuse(403, "not-allowed", "the account may not do that now")
            } else {
                refuse(403, "not-owner", "the account does not own that box")
            });
        }
        Ok(())
    }
}
