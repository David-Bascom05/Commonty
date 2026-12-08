//! "Is runner B owned by author X": the controller's signed answer for the
//! rule "checks must run on a machine the pull request's author doesn't
//! own" (ci.md, Checks; git.md, Branch protection). Computed when asked from
//! the keyed tag kept beside each box (fleet.rs, Tagger), so nothing new is
//! stored and the answer says that one fact about that one author. Readers
//! verify it against the fleet's pinned controller key
//! (commonty_ci_workflow::checks::Ownership, the same bytes).
use serde::{Deserialize, Serialize};

/// Questions one requester may ask an hour: enough for any pull request's
/// checks, too few to map the fleet's ownership by asking about everyone
pub const PER_HOUR: u32 = 120;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Statement {
    pub fleet: String,
    pub runner: String,
    /// the author's account (hex)
    pub author: String,
    pub owned: bool,
    pub at: u64,
    pub signature: String,
}

impl Statement {
    pub fn bytes(&self) -> Vec<u8> {
        let mut b = b"commonty-control/runner-owner/v1\0".to_vec();
        for f in [&self.fleet, &self.runner, &self.author] {
            b.extend_from_slice(&(f.len() as u64).to_be_bytes());
            b.extend_from_slice(f.as_bytes());
        }
        b.push(u8::from(self.owned));
        b.extend_from_slice(&self.at.to_be_bytes());
        b
    }
}

/// What is asked
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub runner: String,
    pub author: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    // the readers verify these bytes (core/ci/workflow checks.rs holds the same vector)
    #[test]
    fn the_statement_bytes_are_fixed() {
        let o = Statement { fleet: "f".into(), runner: "r".into(), author: "a".into(), owned: true, at: 7, signature: String::new() };
        assert_eq!(hex::encode(o.bytes()), "636f6d6d6f6e74792d636f6e74726f6c2f72756e6e65722d6f776e65722f763100000000000000000166000000000000000172000000000000000161010000000000000007");
    }
}
