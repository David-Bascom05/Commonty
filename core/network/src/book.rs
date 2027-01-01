// Where the facts come from (docs/design/compute.md, Networking). Each is a
// signed record checked by the part of the system that already checks it:
// who is a member or a guest now (the users log), an account's devices (the
// newest link of its chain), an organisation's access record, a game
// server's invite list and the guests ledger (`Records`). Where each hosted
// thing runs is the controller's word, a placement it signs and says again
// before it runs out (`Placement`); a placement for an owner the users log no
// longer has gives nothing.

use crate::records::{Facts, Hosted, HostedKind, Key, Org, Person, Server};
use commonty_accounts_guests::Guests;
use commonty_transport::NodeKey;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

const PLACEMENT: &[u8] = b"commonty network placement v1\0";
/// The longest a placement is taken for: the controller says it again daily.
pub const MOST_PLACEMENT: u64 = 2 * 24 * 60 * 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    /// the member's account or the organisation's key, hex
    pub owner: String,
    pub name: String,
    /// computer, site, database or game-server
    pub kind: String,
    /// the box's node key, hex
    pub carrier: String,
    #[serde(default)]
    pub thing: String,
    pub until: u64,
    /// the controller's count for this thing (owner, name), only ever going
    /// up: the higher replaces the lower, whatever their `until`
    #[serde(default)]
    pub seq: u64,
    /// a tombstone: the thing runs nowhere now (moved off, shut down)
    #[serde(default)]
    pub gone: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    /// the placement's JSON, as signed
    pub placement: String,
    pub signature: String,
}

pub fn sign(controller: &SigningKey, p: &Placement) -> Signed {
    let placement = serde_json::to_string(p).expect("a placement serialises");
    let mut m = PLACEMENT.to_vec();
    m.extend_from_slice(placement.as_bytes());
    Signed { placement, signature: hex::encode(controller.sign(&m).to_bytes()) }
}

fn key(s: &str) -> Option<Key> {
    let mut k = [0u8; 32];
    hex::decode_to_slice(s, &mut k).ok()?;
    Some(k)
}

/// The placement, if the controller signed it (strictly, by a key of full
/// order) and it has not run out; a tombstone too.
pub fn verify(controller: &VerifyingKey, s: &Signed, now: u64) -> Option<Placement> {
    // a small-order key would let a signature nobody made verify
    if s.placement.len() > 1024 || controller.is_weak() {
        return None;
    }
    let mut sig = [0u8; 64];
    hex::decode_to_slice(&s.signature, &mut sig).ok()?;
    let mut m = PLACEMENT.to_vec();
    m.extend_from_slice(s.placement.as_bytes());
    controller.verify_strict(&m, &Signature::from_bytes(&sig)).ok()?;
    let p: Placement = serde_json::from_str(&s.placement).ok()?;
    if p.until <= now || p.until > now + MOST_PLACEMENT {
        return None;
    }
    Some(p)
}

/// The hosted thing a placement names, if the controller signed it, it has
/// not run out, and it is not a tombstone.
pub fn check(controller: &VerifyingKey, s: &Signed, now: u64) -> Option<Hosted> {
    let p = verify(controller, s, now)?;
    if p.gone {
        return None;
    }
    let kind = match p.kind.as_str() {
        "computer" => HostedKind::Computer,
        "site" => HostedKind::Site,
        "database" => HostedKind::Database,
        "game-server" => HostedKind::GameServer,
        _ => return None,
    };
    let owner = key(&p.owner)?;
    // a game server's thing names its owner (`game_thing`): what the
    // guests ledger and its invite list grant is the owner's own server
    if kind == HostedKind::GameServer && p.thing != commonty_accounts_guests::game_thing(&owner, &p.name) {
        return None;
    }
    Some(Hosted { owner, name: p.name, kind, carrier: NodeKey(key(&p.carrier)?), thing: p.thing })
}

/// What the rest of the system has checked already.
pub trait Records {
    /// the users log's live accounts: (account, username, guest)
    fn people(&self) -> Vec<(Key, String, bool)>;
    /// the devices the newest valid chain held for the account lists
    fn devices(&self, account: &Key) -> Vec<(String, NodeKey)>;
    fn orgs(&self) -> Vec<Org>;
    fn servers(&self) -> Vec<Server>;
    fn guests(&self) -> Guests;
}

pub fn facts(r: &dyn Records, controller: &VerifyingKey, placements: &[Signed], now: u64) -> Facts {
    let people: Vec<Person> = r
        .people()
        .into_iter()
        .map(|(account, name, guest)| Person { devices: r.devices(&account), account, name, guest })
        .collect();
    Facts {
        hosted: placements.iter().filter_map(|s| check(controller, s, now)).collect(),
        orgs: r.orgs(),
        servers: r.servers(),
        guests: r.guests(),
        homes: vec![],
        net_keys: Default::default(),
        people,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placements_are_the_controllers_and_run_out() {
        let c = SigningKey::from_bytes(&[1; 32]);
        let p = Placement {
            owner: hex::encode([2; 32]),
            name: "mybox".into(),
            kind: "computer".into(),
            carrier: hex::encode([3; 32]),
            thing: String::new(),
            until: 1000,
            seq: 1,
            gone: false,
        };
        let s = sign(&c, &p);
        let h = check(&c.verifying_key(), &s, 999).unwrap();
        assert_eq!(h.carrier, NodeKey([3; 32]));
        assert!(check(&c.verifying_key(), &s, 1000).is_none());
        assert!(check(&SigningKey::from_bytes(&[9; 32]).verifying_key(), &s, 999).is_none());
        let mut t = s.clone();
        t.placement = t.placement.replace("mybox", "yourbox");
        assert!(check(&c.verifying_key(), &t, 999).is_none());
    }
}
