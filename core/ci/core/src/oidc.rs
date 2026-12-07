//! When the OIDC issuer mints a token (docs/design/ci.md, Secrets), as one
//! rule over facts the controller gathers, proved on this code
//! (proofs/code/ci-lean): only for a grant the names log backs, begun by its
//! owner's device and not ended, for its own account and job, unexpired,
//! for an audience its workflow names (or the default), under its count,
//! and, for a job the controller placed, while the controller knows the
//! job and it has not finished. Facts the controller cannot find are false.

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct Facts {
    /// signed by a device speaking for the account owning the repository
    pub grant_verified: bool,
    /// the owner's device began it (a record exists)
    pub begun: bool,
    /// the record names the grant's own account and job
    pub record_matches: bool,
    pub unexpired: bool,
    /// the owner's device ended it, or the controller saw its job end
    pub ended: bool,
    /// the grant says its job goes through the controller
    pub placed: bool,
    pub scheduler_knows: bool,
    pub scheduler_ended: bool,
    pub audience_declared: bool,
    pub under_limit: bool,
}

pub fn may_mint(f: Facts) -> bool {
    let live_if_placed = !f.placed || (f.scheduler_knows && !f.scheduler_ended);
    f.grant_verified
        && f.begun
        && f.record_matches
        && f.unexpired
        && !f.ended
        && live_if_placed
        && f.audience_declared
        && f.under_limit
}
