// The small sealed summary beside each message: what the inbox list shows
// before the body is opened. Sealed inside it, beside the summary's own
// bytes, is who vouches for them:
//
//   "CTYSUM1\0" | json (u64 length, bytes) | proof
//   proof = 0                                   nobody: shown as unverified
//         | 1, hold key (32), signature (64)    the mail Worker's hold
//         | 2, account (32), device (32), signature (64)   a member's device
//
// Both signatures cover the exact json bytes, the message id and the
// recipient's mail key (open.rs), so a summary cannot be moved to another
// message or another member's inbox. Only the hold's signature makes the
// sender checks and the From header count; a member's makes the sender the
// member's own username, never what the summary says (open.rs).

use crate::sealed::{Error, Id, Key};
use serde::{Deserialize, Serialize};

// What the inbox shows on Reply for mail from outside (docs/design/email.md, Reading)
pub const NO_REPLY: &str = "Commonty does not currently support replying to this address";

const MAGIC: &[u8; 8] = b"CTYSUM1\0";
const HOLD: &[u8] = b"commonty mail hold v1\0";
const MOST_JSON: u64 = 32 * 1024;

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

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    // the From header as sent, display name and all
    #[serde(default)]
    pub from: String,
    // the one plain address in it, as the hold read it (workers/mail/arc.js,
    // fromOf): what the sender checks are about, and what the inbox shows
    // beside any display name
    #[serde(default)]
    pub from_address: String,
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
    // on the copy of member mail a sender keeps (sealed to their own mail
    // key, signed by their device): whom it went to. Believed only on a
    // copy from the member's own account (the app checks)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sent_to: String,
}

impl Summary {
    pub fn decode(b: &[u8]) -> Option<Summary> {
        serde_json::from_slice(b).or_else(|_| serde_json::from_slice(&without_halves(b))).ok()
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
}

// A field cut inside a character past the 16-bit ones (an emoji) ends in the
// escape of its first half, which is no text: the halves without their other
// one left out, all else as it is. What was signed are the bytes as they came
fn without_halves(b: &[u8]) -> Vec<u8> {
    let half = |at: usize| {
        let digits = b.get(at..at + 6).filter(|e| e.starts_with(b"\\u"))?;
        let unit = u16::from_str_radix(std::str::from_utf8(&digits[2..]).ok()?, 16).ok()?;
        (0xd800..0xe000).contains(&unit).then_some(unit)
    };
    let (mut out, mut at) = (Vec::with_capacity(b.len()), 0);
    while at < b.len() {
        let n = match (half(at), half(at + 6)) {
            (Some(0xd800..0xdc00), Some(0xdc00..)) => 12,
            (Some(_), _) => {
                at += 6;
                continue;
            }
            // (an escaped backslash is no start of an escape)
            _ if b[at] == b'\\' => 2,
            _ => 1,
        };
        out.extend_from_slice(&b[at..(at + n).min(b.len())]);
        at += n;
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    None,
    Hold {
        key: Key,
        sig: [u8; 64],
    },
    Member {
        account: Key,
        device: Key,
        sig: [u8; 64],
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    pub json: Vec<u8>,
    pub proof: Proof,
}

// what the hold signs (workers/mail/worker.js, holdSigned)
pub fn hold_signed(id: &Id, recipient: &Key, json: &[u8]) -> Vec<u8> {
    let mut m = HOLD.to_vec();
    m.extend_from_slice(id);
    m.extend_from_slice(recipient);
    m.extend_from_slice(&(json.len() as u64).to_le_bytes());
    m.extend_from_slice(json);
    m
}

fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8], Error> {
    if n > b.len() {
        return Err(Error::Malformed("summary truncated"));
    }
    let (a, rest) = b.split_at(n);
    *b = rest;
    Ok(a)
}

fn arr<const N: usize>(b: &mut &[u8]) -> Result<[u8; N], Error> {
    let mut out = [0u8; N];
    out.copy_from_slice(take(b, N)?);
    Ok(out)
}

impl Envelope {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&(self.json.len() as u64).to_le_bytes());
        out.extend_from_slice(&self.json);
        match &self.proof {
            Proof::None => out.push(0),
            Proof::Hold { key, sig } => {
                out.push(1);
                out.extend_from_slice(key);
                out.extend_from_slice(sig);
            }
            Proof::Member {
                account,
                device,
                sig,
            } => {
                out.push(2);
                out.extend_from_slice(account);
                out.extend_from_slice(device);
                out.extend_from_slice(sig);
            }
        }
        out
    }

    pub fn decode(mut b: &[u8]) -> Result<Envelope, Error> {
        if take(&mut b, 8)? != MAGIC {
            return Err(Error::Malformed("not a summary"));
        }
        let n = u64::from_le_bytes(arr(&mut b)?);
        if n > MOST_JSON {
            return Err(Error::Malformed("summary too long"));
        }
        let json = take(&mut b, n as usize)?.to_vec();
        let proof = match take(&mut b, 1)?[0] {
            0 => Proof::None,
            1 => Proof::Hold {
                key: arr(&mut b)?,
                sig: arr(&mut b)?,
            },
            2 => Proof::Member {
                account: arr(&mut b)?,
                device: arr(&mut b)?,
                sig: arr(&mut b)?,
            },
            _ => return Err(Error::Malformed("summary proof")),
        };
        if !b.is_empty() {
            return Err(Error::Malformed("summary trailing bytes"));
        }
        Ok(Envelope { json, proof })
    }
}

// A summary as the hold seals it (the Worker does the same in JavaScript;
// this one is for tests and fixtures)
pub fn hold_envelope(
    id: &Id,
    recipient: &Key,
    json: Vec<u8>,
    hold: &dyn commonty_storage::keys::KeySigner,
) -> Envelope {
    let sig = hold.sign(&hold_signed(id, recipient, &json));
    Envelope {
        json,
        proof: Proof::Hold {
            key: hold.public(),
            sig,
        },
    }
}

// Sealed as the hold seals: the summary signed by `hold`
pub fn seal_from_hold(
    recipient: &Key,
    gen: u64,
    summary: &Summary,
    raw: &[u8],
    hold: &dyn commonty_storage::keys::KeySigner,
) -> Result<crate::sealed::Sealed, Error> {
    let id = crate::sealed::random_id()?;
    let env = hold_envelope(&id, recipient, summary.encode(), hold);
    let (enc, keys) = crate::sealed::keys_to(recipient, &id)?;
    let mut s = crate::sealed::Sealer::with_keys(id, gen, enc, keys, &env.encode())?;
    s.write(raw)?;
    s.finish()
}
