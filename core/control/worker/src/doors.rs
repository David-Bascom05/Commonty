//! The sites' way in (docs/design/sites.md, The way in): one Cloudflare
//! tunnel that every door is connected to, and one wildcard name on it. The
//! tunnel's key is the same for all its doors, so a box that is taken out of
//! the fleet still has it. Then the next tunnel is made, the doors connect to
//! it beside the first, the name goes over, and the first is deleted: the box
//! is off and no visitor waits. Off unless the deployment names `sites`.
use crate::engine::Engine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Boxes that may be connected to one tunnel at a time (Cloudflare's limit)
pub const DOORS: usize = 25;
/// A box's signed release says so when its front door knows the sites' domain
/// and it can take the tunnel's key (os/services/control)
pub const DOOR: &str = "sites:door";
/// What such a box, and no other, is told when it should ask again
pub const HINT: &str = "sites-v1";
/// Where the tunnel goes on a box: its front door for sites alone
/// (commonty_storage_net::front, `listen_sites`)
pub const PORT: u16 = 7498;
/// A box not heard of for a day gives its place to another, if one waits.
/// Silence alone never sends a door away: after a restart the controller
/// knows only to the hour when it heard of a box, and would send them all.
const HEARD: u64 = 86_400;
/// Between two looks at whether the doors are on the next tunnel
const LOOK: u64 = 30;
/// The name goes over after this long whoever is connected: a box taken out
/// must not stay because others are slow
const AT_MOST: u64 = 600;
/// Requests under way when the name went over are finished by then
const FINISH: u64 = 60;

/// Where sites are, as the deployment names it: the domain and its own zone
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sites {
    pub domain: String,
    pub zone: String,
    /// members' own domains (domains.rs). None: there are none
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<crate::domains::Limits>,
    /// Sites stand under Commonty's own domain until they have one of their
    /// own, and only the fleet's owner has any. Everyone else's stay refused,
    /// and only the pinned boxes and those in `doors` are given the key: with
    /// it a box can answer for any name under the domain that has no record
    #[serde(default, alias = "ownerOnly", skip_serializing_if = "std::ops::Not::not")]
    pub owner_only: bool,
    /// the storage keys of the owner's boxes that hold sites: the app's and
    /// the front doors' to read, nothing here goes by them
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub boxes: BTreeSet<String>,
    /// the owner's own boxes that are not pinned, by key; for `owner_only`
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub doors: BTreeSet<String>,
}
impl Sites {
    /// Where members' own domains lead. No site has this name: a site's has
    /// "--" in it
    pub fn target(&self) -> String {
        format!("domains.{}", self.domain)
    }
    /// The same names, for the same people: one tunnel may serve both
    fn same(&self, other: &Sites) -> bool {
        (&self.domain, self.owner_only) == (&other.domain, other.owner_only)
    }
    /// Every site's name in DNS
    pub fn name(&self) -> String {
        format!("*.{}", self.domain)
    }
    /// The domain is one, and shares no name with the one Commonty's own
    /// pages and boxes are under: a site's page could set cookies for those.
    /// Only with `owner_only` may it be that very domain
    pub fn check(&self, own: Option<&str>) -> Result<(), String> {
        let plain = |d: &str| {
            d.len() <= 192 && d.contains('.')
                && d.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        };
        if !plain(&self.domain) {
            return Err("the sites' domain is not a domain".into());
        }
        let under = |a: &str, b: &str| a == b || a.ends_with(&format!(".{b}"));
        if own.is_some_and(|o| (under(o, &self.domain) || under(&self.domain, o)) && !(self.owner_only && o == self.domain)) {
            return Err("the sites' domain must not be Commonty's own".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tunnel {
    /// Cloudflare's id of it
    pub id: String,
    pub made: u64,
    /// every box that was ever given its key
    pub given: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doors {
    /// by number, which only goes up: at most the one before, the live one
    /// and the next
    pub tunnels: BTreeMap<u64, Tunnel>,
    pub last: u64,
    /// the one the wildcard name leads to, 0 for none yet
    pub live: u64,
    pub since: u64,
    /// when the next one's connections were last counted
    #[serde(default)]
    pub looked: u64,
    /// each site's own name, where there is no wildcard (names.rs)
    #[serde(default, skip_serializing_if = "crate::names::Names::is_empty")]
    pub names: crate::names::Names,
    /// what the tunnels are for
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<Sites>,
    /// what they were for, until all of it is gone (`settle`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Sites>,
}

/// One thing to do at Cloudflare. It is worked out, done, and only then
/// written down, so one that failed is simply due again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// a new tunnel of this number with its one rule
    Make(u64),
    /// how many boxes are connected to it
    Count(u64, String),
    /// the wildcard name leads to it
    Point(u64, String),
    /// it and its connections are deleted
    Drop(u64, String),
}
/// What came of it
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    Made(String),
    Counted(usize),
    Done,
}

impl Doors {
    pub fn is_empty(&self) -> bool {
        *self == Doors::default()
    }

    /// Told at every turn where sites are now. Another domain, or sites for
    /// others than before, never goes on with the tunnel there is: the old
    /// names are taken away, then the tunnels, and only then is the first of
    /// the new ones made. So no box that becomes a door by the change ever has
    /// a key the old names lead to. Nobody is given any key meanwhile.
    pub fn settle(&mut self, sites: &Sites, now: u64) {
        let clear = self.tunnels.is_empty() && self.names.tunnels().next().is_none();
        if self.under.as_ref().is_some_and(|u| !u.same(sites)) && !clear && self.before.is_none() {
            self.before = self.under.take();
            self.since = now;
        }
        if clear && self.before.take().is_some() {
            self.live = 0;
        }
        self.under = Some(Sites { domain: sites.domain.clone(), zone: sites.zone.clone(), owner_only: sites.owner_only, ..Sites::default() });
    }

    /// Cloudflare's id of the tunnel that members' own domains may be led to:
    /// none while everything moves (`settle`), or they would be led to one that
    /// is about to go
    pub fn staying(&self) -> Option<&str> {
        self.tunnels.get(&self.live).filter(|_| self.before.is_none()).map(|t| t.id.as_str())
    }

    /// The next thing to do, if any. `wanted` are the doors now, `trusted`
    /// says whether a box may go on having a key it was given.
    pub fn due(&self, wanted: &BTreeSet<String>, trusted: impl Fn(&str) -> bool, now: u64) -> Option<Step> {
        if self.before.is_some() {
            // a name that cannot be taken away does not keep an old key good
            let over = self.names.tunnels().next().is_none() || now >= self.since.saturating_add(AT_MOST);
            return self.tunnels.iter().next().filter(|_| over).map(|(n, t)| Step::Drop(*n, t.id.clone()));
        }
        let newest = self.tunnels.last_key_value();
        if let Some((n, t)) = self.tunnels.iter().find(|(n, _)| **n != self.live && Some(*n) != newest.map(|x| x.0)) {
            // names that go over one by one do so first, but none holds up a
            // box being taken out
            let over = !self.names.at(&t.id) || now >= self.since.saturating_add(AT_MOST);
            return (over && now >= self.since.saturating_add(FINISH)).then(|| Step::Drop(*n, t.id.clone()));
        }
        let Some((n, t)) = newest else {
            return (!wanted.is_empty()).then(|| Step::Make(self.last + 1));
        };
        // a change under way is finished before the next begins, so boxes
        // that come and go cannot hold one up
        if *n != self.live {
            return (now >= self.looked.max(t.made).saturating_add(LOOK)).then(|| Step::Count(*n, t.id.clone()));
        }
        t.given.iter().any(|k| !trusted(k)).then(|| Step::Make(self.last + 1))
    }

    /// Writes down what came of a step; for a count, whether the name may go
    /// over now. A step that no longer fits (another was written meanwhile)
    /// changes nothing.
    pub fn did(&mut self, step: &Step, did: Did, wanted: usize, now: u64) -> Option<Step> {
        match (step, did) {
            (Step::Make(n), Did::Made(id)) if *n == self.last + 1 => {
                self.last = *n;
                self.looked = now;
                self.tunnels.insert(*n, Tunnel { id, made: now, given: BTreeSet::new() });
            }
            (Step::Count(n, id), Did::Counted(on)) => {
                let t = self.tunnels.get(n).filter(|t| t.id == *id)?;
                self.looked = now;
                // most of the doors, or it took too long
                if (on > 0 && on * 2 >= wanted) || now >= t.made.saturating_add(AT_MOST) {
                    return Some(Step::Point(*n, id.clone()));
                }
            }
            (Step::Point(n, id), Did::Done) if self.tunnels.get(n).is_some_and(|t| t.id == *id) => {
                self.live = *n;
                self.since = now;
            }
            (Step::Drop(n, id), Did::Done) if (*n != self.live || self.before.is_some()) && self.tunnels.get(n).is_some_and(|t| t.id == *id) => {
                self.tunnels.remove(n);
            }
            _ => {}
        }
        None
    }

    /// Cloudflare's id of the tunnel names lead to, empty before there is one
    pub fn live_id(&self) -> &str {
        self.tunnels.get(&self.live).map_or("", |t| &t.id)
    }

    /// Every tunnel the controller made that a record of its own may lead to
    pub fn ours(&self) -> BTreeSet<String> {
        self.tunnels.values().map(|t| &t.id).chain(self.names.tunnels()).cloned().collect()
    }

    /// The tunnels a door is to be connected to: the live one and, during a
    /// change, the next. Each is noted as given, which must be saved before
    /// the box gets a key.
    pub fn give(&mut self, key: &str) -> Vec<(u64, String)> {
        if self.before.is_some() {
            return Vec::new();
        }
        let (live, newest) = (self.live, self.tunnels.last_key_value().map(|t| *t.0));
        self.tunnels.iter_mut()
            .filter(|(n, _)| **n == live || Some(**n) == newest)
            .map(|(n, t)| {
                t.given.insert(key.to_string());
                (*n, t.id.clone())
            })
            .collect()
    }

    /// Whether something here goes on within minutes, so the alarm must too
    pub fn busy(&self) -> bool {
        self.before.is_some() || self.tunnels.len() > 1 || self.tunnels.last_key_value().is_some_and(|t| *t.0 != self.live)
    }
}

/// Whether a box may be given the sites' key at all. None may while the
/// domain is refused: `owner_only` lost from the file must not hand every
/// member's box the key of the names under Commonty's own
fn may(engine: &Engine, key: &str) -> bool {
    engine.sites_under.as_ref().is_none_or(|s| {
        s.check(engine.box_domain.as_deref()).is_ok() && (!s.owner_only || engine.pinned.contains(key) || s.doors.contains(key))
    })
}

/// The boxes that are doors now, at most as many as a tunnel takes. Each
/// owner's first box goes before anyone's second, so nobody fills them all;
/// then those heard of, then those that are doors already.
pub fn wanted(engine: &Engine, now: u64) -> BTreeSet<String> {
    let have = engine.doors.tunnels.last_key_value().map(|t| &t.1.given);
    let mut boxes: Vec<((bool, bool), &str, &str)> = engine.state.nodes.values()
        .filter(|n| n.capabilities.iter().any(|c| c == DOOR) && engine.fleet_takes(&n.key) && may(engine, &n.key))
        .map(|n| (
            (n.seen.saturating_add(HEARD) < now, !have.is_some_and(|h| h.contains(&n.key))),
            n.key.as_str(),
            engine.fleet.boxes.get(&n.key).map_or("", |j| j.owner_key.as_str()),
        ))
        .collect();
    boxes.sort();
    let mut of: BTreeMap<&str, usize> = BTreeMap::new();
    let mut ranked: Vec<(usize, (bool, bool), &str)> = boxes.into_iter().map(|(last, key, owner)| {
        let n = of.entry(owner).or_default();
        *n += 1;
        (*n, last, key)
    }).collect();
    ranked.sort();
    ranked.into_iter().take(DOORS).map(|(_, _, k)| k.to_string()).collect()
}

/// A box may go on having a key it was given: it takes part, or its owner
/// paused it. One that is only silent, or gave its place to another, is
/// still in the fleet; one that was retired, removed or banned is not, nor
/// one that is not the owner's once only the owner has sites.
pub fn trusted(engine: &Engine, key: &str) -> bool {
    may(engine, key) && (engine.fleet_takes(key)
        || match engine.fleet.boxes.get(key) {
            Some(j) => matches!(j.lifecycle, crate::fleet::Lifecycle::Active | crate::fleet::Lifecycle::Paused),
            None => engine.pinned.contains(key) && !engine.was_excluded(0, key),
        })
}

/// What a door asks: the tunnels it has the key of
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub have: BTreeSet<u64>,
}
/// What it is told: every tunnel it is to be connected to, with the key of
/// those it has none of. It leaves any other.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub tunnels: BTreeMap<u64, Option<String>>,
}
