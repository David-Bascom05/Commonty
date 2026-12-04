// The small sealed summary beside each message: what the inbox list shows
// before the body is opened. The hold fills it from Email Routing's view of
// the message; a member's app from its own.

use serde::{Deserialize, Serialize};

// What the inbox shows on Reply for mail from outside (docs/design/email.md, Reading)
pub const NO_REPLY: &str = "Commonty does not currently support replying to this address";

// Cloudflare's sender checks as it reported them ("pass", "fail", "none", ...);
// labels only, every decision is the app's
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Checks {
    #[serde(default)]
    pub spf: String,
    #[serde(default)]
    pub dkim: String,
    #[serde(default)]
    pub dmarc: String,
}

// mail from a member: who sent it, signed by one of their devices (member.rs)
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub account: String,
    pub device: String,
    pub sig: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    // the From header as sent
    #[serde(default)]
    pub from: String,
    // the envelope sender
    #[serde(default)]
    pub sender: String,
    // the address it came to: a username or an alias
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub subject: String,
    // the Date header as sent
    #[serde(default)]
    pub date: String,
    // seconds, the receiver's clock
    #[serde(default)]
    pub received: u64,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub checks: Checks,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<Member>,
}

impl Summary {
    pub fn decode(b: &[u8]) -> Option<Summary> {
        serde_json::from_slice(b).ok()
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    // Reply works only for mail from members; elsewhere it is greyed out with NO_REPLY
    pub fn can_reply(&self) -> bool {
        self.member.is_some()
    }
}
