//! Where each hosted thing runs, as the controller tells the private networks
//! (docs/design/compute.md, Networking). The controller keeps, for each thing
//! (owner, name), the box it placed it on and a count that only goes up
//! (`seq`); each change of place, and each removal, takes the next count. A
//! removal is kept as a tombstone, said for `TOMBSTONE` seconds, then
//! forgotten (boxes and devices keep the count as a high-water mark, so an
//! older placement said again stays refused).
//!
//! Nothing here is stored per ask: a box asks (`net-placements`, on the
//! controller's hint `net-v2` and every half day) and is answered its own
//! things' placements and every tombstone, signed afresh to last
//! `LIFE`; the box's keeper checks each (commonty-network's `book::verify`,
//! `kept::Keeper`) and passes them to the other boxes and to devices. The
//! box names the node key it routes by (the storage box's, read from
//! `/run/commonty-network/node`): a box that names another's key only
//! misroutes the things placed on itself, which it runs and could stop
//! anyway.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// what the controller signs: commonty-network's `book::PLACEMENT`
const DOMAIN: &[u8] = b"commonty network placement v1\0";
/// how long a placement it signs lasts: under the two days a box takes, and
/// said again every half day
pub const LIFE: u64 = 36 * 3600;
/// how long a tombstone is said: a placement it replaces runs out by then
pub const TOMBSTONE: u64 = 2 * 24 * 3600;
/// the agent asks at least this often
pub const ASK_EVERY: u64 = 12 * 3600;
/// things one controller places on the networks, at most
pub const MOST: usize = 50_000;
/// placements in one answer, at most: a box's own things first
pub const MOST_ANSWER: usize = 500;
const KINDS: &[&str] = &["computer", "site", "database", "game-server"];

/// One thing's place, as kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    pub kind: String,
    #[serde(default)]
    pub thing: String,
    /// the box's key at the controller (its agent's); empty once gone
    pub box_key: String,
    pub seq: u64,
    /// a tombstone: said until then
    #[serde(default)]
    pub gone_until: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Places {
    /// by "owner/name"
    pub things: BTreeMap<String, Placed>,
    /// the last count given out
    #[serde(default)]
    pub seq: u64,
    /// boxes whose things changed since the last save: told `net-v2`
    #[serde(skip)]
    pub changed: BTreeSet<String>,
}

/// The placement as commonty-network's `book::Placement` reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub owner: String,
    pub name: String,
    pub kind: String,
    pub carrier: String,
    pub thing: String,
    pub until: u64,
    pub seq: u64,
    pub gone: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    pub placement: String,
    pub signature: String,
}

/// What a box asks with: the node key it routes the networks by.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub carrier: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub placements: Vec<Signed>,
}

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// a name on the networks: `mybox`, `db.blog` (commonty-network's
// `valid_name`), short enough that a game server's thing is a thing (128)
fn name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 58
        && n.split('.').all(|l| {
            !l.is_empty() && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// A game server's thing: its owner and name (commonty-accounts-guests'
/// `game_thing`), so it is the owner's own server whatever is said of it.
pub fn game_thing(owner: &str, name: &str) -> String {
    format!("game:{owner}:{name}")
}

pub fn sign(signer: &ed25519_dalek::SigningKey, p: &Placement) -> Signed {
    use ed25519_dalek::Signer;
    let placement = serde_json::to_string(p).expect("a placement serialises");
    let mut m = DOMAIN.to_vec();
    m.extend_from_slice(placement.as_bytes());
    Signed { placement, signature: hex::encode(signer.sign(&m).to_bytes()) }
}

impl Places {
    fn next(&mut self, now: u64) -> u64 {
        // never below a thousand a second of the clock: a state that went
        // back (a lost update) never gives a count out twice
        self.seq = self.seq.saturating_add(1).max(now.saturating_mul(1000));
        self.seq
    }

    /// Places `owner`'s `name` on the box `box_key`; a change of box or of
    /// what it is takes the next count. Returns the count it stands at.
    pub fn place(&mut self, owner: &str, name: &str, kind: &str, box_key: &str, now: u64) -> Result<u64, String> {
        if !hex64(owner) || !hex64(box_key) || !name_ok(name) || !KINDS.contains(&kind) {
            return Err("a placement names an owner, a name, a kind and a box".into());
        }
        let thing = if kind == "game-server" { game_thing(owner, name) } else { String::new() };
        let k = format!("{owner}/{name}");
        if let Some(p) = self.things.get(&k) {
            if p.gone_until == 0 && p.box_key == box_key && p.kind == kind {
                return Ok(p.seq);
            }
            if p.gone_until == 0 {
                self.changed.insert(p.box_key.clone());
            }
        } else if self.things.len() >= MOST {
            return Err("too many things placed".into());
        }
        let seq = self.next(now);
        self.things.insert(k, Placed { kind: kind.into(), thing, box_key: box_key.into(), seq, gone_until: 0 });
        self.changed.insert(box_key.into());
        Ok(seq)
    }

    /// The thing runs nowhere now (shut down, deleted): a tombstone.
    pub fn remove(&mut self, owner: &str, name: &str, now: u64) {
        let k = format!("{owner}/{name}");
        let Some(p) = self.things.get(&k).filter(|p| p.gone_until == 0).cloned() else { return };
        let seq = self.next(now);
        self.changed.insert(p.box_key.clone());
        self.things.insert(k, Placed { box_key: String::new(), seq, gone_until: now + TOMBSTONE, ..p });
    }

    /// Tombstones past saying go; things on a box out of placement are
    /// gone from it.
    pub fn forget(&mut self, active: &BTreeSet<String>, now: u64) {
        self.things.retain(|_, p| p.gone_until == 0 || p.gone_until > now);
        let off: Vec<String> = self.things.iter().filter(|(_, p)| p.gone_until == 0 && !active.contains(&p.box_key)).map(|(k, _)| k.clone()).collect();
        for k in off {
            if let Some((o, n)) = k.split_once('/') {
                let (o, n) = (o.to_string(), n.to_string());
                self.remove(&o, &n, now);
            }
        }
    }

    /// What the box `box_key`, routing by `carrier`, is told: its own things
    /// and every tombstone, signed to last LIFE.
    pub fn answer(&self, box_key: &str, carrier: &str, now: u64, signer: &ed25519_dalek::SigningKey) -> Result<Answer, String> {
        if !hex64(carrier) {
            return Err("a carrier is a node key".into());
        }
        let mut placements = vec![];
        // its own things first, then the tombstones
        let mut things: Vec<(&String, &Placed)> = self.things.iter().collect();
        things.sort_by_key(|(_, p)| p.gone_until != 0);
        for (k, p) in things {
            if placements.len() >= MOST_ANSWER {
                break;
            }
            let Some((owner, name)) = k.split_once('/') else { continue };
            let gone = p.gone_until != 0;
            if !gone && p.box_key != box_key {
                continue;
            }
            let until = if gone { p.gone_until.min(now + TOMBSTONE) } else { now + LIFE };
            if until <= now {
                continue;
            }
            let carrier = if gone { String::new() } else { carrier.to_string() };
            let pl = Placement { owner: owner.into(), name: name.into(), kind: p.kind.clone(), carrier, thing: p.thing.clone(), until, seq: p.seq, gone };
            placements.push(sign(signer, &pl));
        }
        Ok(Answer { placements })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(n: u8) -> String {
        hex::encode([n; 32])
    }

    #[test]
    fn a_move_and_a_removal_take_the_next_count() {
        let mut p = Places::default();
        let s1 = p.place(&k(1), "db.blog", "database", &k(9), 10).unwrap();
        assert_eq!(p.place(&k(1), "db.blog", "database", &k(9), 11).unwrap(), s1, "said again, the same count");
        let s2 = p.place(&k(1), "db.blog", "database", &k(8), 12).unwrap();
        assert!(s2 > s1);
        p.remove(&k(1), "db.blog", 13);
        let t = p.things[&format!("{}/db.blog", k(1))].clone();
        assert!(t.seq > s2 && t.gone_until == 13 + TOMBSTONE);
        assert!(p.place(&k(1), "Bad Name", "computer", &k(9), 14).is_err());
        assert!(p.place(&k(1), "x", "printer", &k(9), 14).is_err());
        // a lost update: the count still goes up with the clock
        let mut old = Places::default();
        assert!(old.place(&k(1), "db.blog", "database", &k(9), 20).unwrap() > t.seq);
    }

    #[test]
    fn a_box_is_told_its_own_things_and_every_tombstone() {
        let signer = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let mut p = Places::default();
        p.place(&k(1), "web", "site", &k(9), 10).unwrap();
        p.place(&k(1), "craft", "game-server", &k(8), 10).unwrap();
        p.place(&k(2), "old", "computer", &k(8), 10).unwrap();
        p.remove(&k(2), "old", 11);
        let a = p.answer(&k(9), &k(50), 20, &signer).unwrap();
        let got: Vec<Placement> = a.placements.iter().map(|s| serde_json::from_str(&s.placement).unwrap()).collect();
        assert_eq!(got.len(), 2);
        assert!(got.iter().any(|x| x.name == "web" && x.carrier == k(50) && x.until == 20 + LIFE && !x.gone));
        assert!(got.iter().any(|x| x.name == "old" && x.gone));
        let b = p.answer(&k(8), &k(51), 20, &signer).unwrap();
        let craft: Placement = b.placements.iter().map(|s| serde_json::from_str::<Placement>(&s.placement).unwrap()).find(|x| x.name == "craft").unwrap();
        assert_eq!(craft.thing, format!("game:{}:craft", k(1)));
        // a tombstone said past its time is forgotten
        p.forget(&[k(9), k(8)].into_iter().collect(), 12 + TOMBSTONE);
        assert_eq!(p.things.len(), 2);
        // a box out of placement: its things are gone from it
        p.forget(&[k(9)].into_iter().collect(), 13 + TOMBSTONE);
        assert!(p.things[&format!("{}/craft", k(1))].gone_until > 0);
        assert!(p.answer(&k(8), "not a key", 20, &signer).is_err());
    }
}
