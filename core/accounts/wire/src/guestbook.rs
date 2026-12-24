// The guests ledger (docs/design/games.md, Guests; compute.md, Networking):
// the Worker orders guests' steps (commonty-accounts-guests' rules: a
// member's invite link to a game server they manage, a guest taking it, a
// revoke, a leave) and signs the ledger whole with the names key after each
// change, a version that only goes up. Guests' names and grants never go out
// unasked: only a member's device reads it, with a signed request
// (`POST /v1/guests/read`); the device that took a step, and members'
// devices every READ_EVERY seconds, offer it to their box on the live change
// feed, which passes it on; every box and device checks the names
// key's signature and keeps only a newer version (commonty-network's
// `kept::Keeper`), and still lets a grant count only where the inviter may
// invite to that server by the records it holds itself.
//
// Kept under `~guests` (version, guests, the signed record) and rows of
// their own for each open invite (`~guests/i/<token>`) and each grant
// (`~guests/g/<guest>/<thing>`), read with one listing when first asked
// for; invites and grants have no cap (games.md, Guests). A step is
// signed by a device of the account taking it, over fixed bytes
// (`step_bytes`), never the JSON.

use serde::{Deserialize, Serialize};
/// the rows, listed with their values in one read
pub const ROWS: &str = "~guests/";
pub const STEP_DOMAIN: &[u8] = b"commonty guests step v1\0";
pub const READ_DOMAIN: &[u8] = b"commonty guests read v1\0";
/// how often a member's device reads the ledger to offer it (the budget's row)
pub const READ_EVERY: u64 = 21600;

type Key = [u8; 32];

/// One step as a device sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Act {
    Invite { thing: String, token: String },
    Accept { token: String, name: String, proof: String },
    Revoke { guest: String, thing: String },
    CancelInvite { token: String },
    Leave { thing: Option<String> },
}

/// What the device signs: the fleet, the account, the device, the time and
/// the step, one field a line.
pub fn step_bytes(fleet: &Key, account: &Key, by: &Key, act: &Act, time: u64) -> Vec<u8> {
    let mut m = STEP_DOMAIN.to_vec();
    m.extend_from_slice(fleet);
    m.extend_from_slice(account);
    m.extend_from_slice(by);
    m.extend_from_slice(&time.to_be_bytes());
    let text = match act {
        Act::Invite { thing, token } => format!("invite\n{thing}\n{token}"),
        Act::Accept { token, name, proof } => format!("accept\n{token}\n{name}\n{proof}"),
        Act::Revoke { guest, thing } => format!("revoke\n{guest}\n{thing}"),
        Act::CancelInvite { token } => format!("cancel-invite\n{token}"),
        Act::Leave { thing } => format!("leave\n{}", thing.as_deref().unwrap_or("*")),
    };
    m.extend_from_slice(text.as_bytes());
    m
}

/// What a member's device signs to read the ledger.
pub fn read_bytes(fleet: &Key, account: &Key, by: &Key, time: u64) -> Vec<u8> {
    let mut m = READ_DOMAIN.to_vec();
    m.extend_from_slice(fleet);
    m.extend_from_slice(account);
    m.extend_from_slice(by);
    m.extend_from_slice(&time.to_be_bytes());
    m
}
