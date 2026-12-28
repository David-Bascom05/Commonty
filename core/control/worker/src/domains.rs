//! Members' own domains for their sites (docs/design/sites.md, A member's own
//! domain). A domain is served for a member only while a record of theirs
//! stands in its DNS, which is looked at here again and again. Cloudflare gets
//! the certificates and renews them, for the names it is told of here; a name
//! that is not told of any more has no visitors. Nothing goes from one member
//! to another before the first one's names are off, and then only to one whose
//! record was just seen. Off unless the deployment says how many there may be.
use commonty_site_names::{proof, proof_at, within, Domain, Signed, Word};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const MINUTE: u64 = 60;
const HOUR: u64 = 3600;
const DAY: u64 = 86_400;
/// A holder's record gone this long, by DNS that answered each time, and the
/// domain is served no more. Less would take a site off for a slip while
/// moving DNS elsewhere
pub const GONE: u64 = DAY;
/// A name that does not work gives its place at Cloudflare back after this:
/// a waiting one counts too
pub const WAIT: u64 = 3 * DAY;
/// A domain whose record is not there is forgotten after this
pub const KEEP: u64 = 30 * DAY;
/// Between two tries of what Cloudflare refused, and between two askings to
/// check a name again
const AGAIN: u64 = HOUR;
const MOST_WHY: usize = 200;

/// fleet.json's `customDomains`: Cloudflare includes 100 names, and each one
/// more costs money
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Limits {
    pub fleet: usize,
    pub per_member: usize,
}

/// One member's wish for a domain. Anyone may wish; it holds nothing before
/// its record is seen, so nobody keeps an owner from their own domain
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    /// the member's name in storage, in hex
    pub storage: String,
    /// `name--member`
    pub site: String,
    /// the name with `www.` is the site's, the bare one leads to it
    pub www: bool,
    pub at: u64,
    /// when the member last asked to have it looked at
    pub asked: u64,
    /// its record was there at the last look DNS answered
    #[serde(default)]
    pub proven: bool,
    /// when it was last there
    #[serde(default)]
    pub seen: u64,
    /// since when it is not, once it was
    #[serde(default)]
    pub missing: u64,
}

/// One name at Cloudflare
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Host {
    /// Cloudflare's id of it, while it is there
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// its DNS leads here
    #[serde(default)]
    pub points: bool,
    /// visitors reach it, with a certificate
    #[serde(default)]
    pub works: bool,
    /// since when a certificate is on its way
    #[serde(default)]
    pub coming: u64,
    /// since when it does not work
    #[serde(default)]
    pub down: u64,
    /// no try before then
    #[serde(default)]
    pub later: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// what boxes were last told: the word's number, site and where it leads
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<(u64, String, Option<String>)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Name {
    /// by account
    pub claims: BTreeMap<String, Claim>,
    /// the account it is served for
    #[serde(default)]
    pub holder: Option<String>,
    /// by name: the site's and the other one
    #[serde(default)]
    pub hosts: BTreeMap<String, Host>,
    /// it has a zone of its own, so it has a `www.` beside it
    #[serde(default)]
    pub apex: bool,
    #[serde(default)]
    pub looked: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Domains {
    /// by the domain without `www.`
    pub names: BTreeMap<String, Name>,
    /// the highest number a word was given, which never goes down
    pub last: u64,
    /// Cloudflare knows where these names go
    #[serde(default)]
    pub open: bool,
    /// names Cloudflare has that nobody holds any more, by its id: which name,
    /// and no try before when
    #[serde(default)]
    pub loose: BTreeMap<String, (String, u64)>,
}

/// One thing to do. As with the tunnels (doors.rs) it is worked out, done,
/// and only then written down
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Cloudflare is told where all these names go
    Open,
    /// what DNS and Cloudflare say of a domain and its names
    Look { base: String, hosts: BTreeMap<String, Option<String>> },
    /// Cloudflare takes a name, and gets its certificate
    Add { base: String, holder: String, host: String },
    /// it checks a name again that leads here and has no certificate
    Check { base: String, host: String, id: String },
    /// it has the name no more, nor its certificate
    Drop { id: String },
}

/// What a look found. None is no answer, which changes nothing
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// what stands at the domain's `_commonty.`
    pub proofs: Option<BTreeSet<String>>,
    pub apex: Option<bool>,
    pub hosts: BTreeMap<String, (Option<bool>, Option<At>)>,
}

/// A name as Cloudflare has it
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    /// not there: deleted, by it or by hand
    None,
    Kept { active: bool, certificate: Certificate, why: String },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Certificate {
    Ready,
    /// being got, or got anew beside one that is still good
    Coming,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    Saw(Seen),
    Added(String),
    Done,
    Failed(String),
}

/// A name as Cloudflare's API describes it
pub fn at(v: &Value) -> At {
    let status = v["status"].as_str().unwrap_or("");
    if matches!(status, "deleted" | "pending_deletion") {
        return At::None;
    }
    let certificate = match v["ssl"]["status"].as_str().unwrap_or("") {
        "active" | "staging_active" | "backup_issued" => Certificate::Ready,
        "expired" | "deleted" | "inactive" | "deactivating" | "pending_deletion" | "pending_cleanup" | "deletion_timed_out" | "" => Certificate::None,
        _ => Certificate::Coming,
    };
    let said = v["verification_errors"][0].as_str().or_else(|| v["ssl"]["validation_errors"][0]["message"].as_str());
    At::Kept { active: matches!(status, "active" | "active_redeploying"), certificate, why: short(said.unwrap_or("")) }
}

fn short(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(MOST_WHY).collect()
}

/// The records of one kind at exactly `name`, of an answer in DNS's JSON
/// form. None when DNS did not answer. One found by way of an alias is not
/// counted: who has the alias's name is not who has this one
pub fn records(v: &Value, name: &str, kind: u64) -> Option<BTreeSet<String>> {
    // there, or no such name
    if !matches!(v["Status"].as_u64(), Some(0 | 3)) {
        return None;
    }
    let plain = |s: &str| s.trim_end_matches('.').to_ascii_lowercase();
    let own = v["Answer"].as_array().into_iter().flatten().filter(|r| r["type"] == kind && r["name"].as_str().is_some_and(|n| plain(n) == plain(name)));
    Some(own.filter_map(|r| r["data"].as_str()).map(|d| if kind == TXT { text(d) } else { plain(d) }).collect())
}
pub const A: u64 = 1;
pub const NS: u64 = 2;
pub const CNAME: u64 = 5;
pub const TXT: u64 = 16;

/// A text record is quoted, and a long one in several parts
fn text(d: &str) -> String {
    if d.starts_with('"') { d.split('"').skip(1).step_by(2).collect() } else { d.into() }
}

impl Name {
    /// The site's name and the other one, if it has one
    fn wanted(&self, base: &str) -> Vec<String> {
        let Some(claim) = self.holder.as_ref().and_then(|h| self.claims.get(h)) else { return vec![] };
        let d = Domain { base: base.into(), www: claim.www };
        if claim.www || self.apex { vec![d.main(), d.other()] } else { vec![d.main()] }
    }

    fn asked(&self) -> u64 {
        self.claims.values().map(|c| c.asked).max().unwrap_or(0)
    }

    /// How long after one look the next is due
    fn every(&self, now: u64) -> u64 {
        let since = now.saturating_sub(self.asked());
        let holds = self.holder.as_ref().and_then(|h| self.claims.get(h)).filter(|c| c.missing == 0);
        let main = holds.is_some_and(|c| self.hosts.iter().any(|(n, h)| h.works && n.starts_with("www.") == c.www));
        // the other name may never get a record
        let settled = main && (since >= WAIT || self.hosts.values().all(|h| h.works));
        match since {
            _ if settled => 6 * HOUR,
            s if s < 15 * MINUTE => 30,
            s if s < WAIT => 10 * MINUTE,
            // a record gone, or a name that stopped working
            _ if self.holder.is_some() => HOUR,
            _ => 6 * HOUR,
        }
    }

    /// A name goes: from Cloudflare by the next step, and here at once
    fn let_go(&mut self, host: &str, loose: &mut BTreeMap<String, (String, u64)>) {
        if let Some(id) = self.hosts.remove(host).and_then(|h| h.id) {
            loose.insert(id, (host.into(), 0));
        }
    }

    fn settle(&mut self, base: &str, looked: bool, last: &mut u64, loose: &mut BTreeMap<String, (String, u64)>, now: u64) {
        // the holder left, or their record is gone: at once when another's
        // stands there instead
        if let Some(h) = &self.holder {
            let another = self.claims.iter().any(|(a, c)| a != h && c.proven);
            let stays = self.claims.get(h).is_some_and(|c| c.missing == 0 || (!another && now < c.missing.saturating_add(GONE)));
            if !stays {
                self.holder = None;
                // whose record stands there now, if anyone's
                self.looked = 0;
                for host in self.hosts.keys().cloned().collect::<Vec<_>>() {
                    self.let_go(&host, loose);
                }
            }
        } else if looked {
            // only by a record just seen, the first who asked before others
            let first = self.claims.iter().filter(|(_, c)| c.proven).min_by_key(|(a, c)| (c.at, *a));
            self.holder = first.map(|(a, _)| a.clone());
        }
        let wanted = self.wanted(base);
        for host in self.hosts.keys().filter(|h| !wanted.contains(h)).cloned().collect::<Vec<_>>() {
            self.let_go(&host, loose);
        }
        for host in &wanted {
            self.hosts.entry(host.clone()).or_insert_with(|| Host { down: now, ..Host::default() });
        }
        // what boxes are told: the other name leads to the site's while that
        // one works, and shows the site itself while not
        let Some(site) = self.holder.as_ref().and_then(|h| self.claims.get(h)).map(|c| c.site.clone()) else { return };
        let main = wanted.first().filter(|m| self.hosts.get(*m).is_some_and(|h| h.works)).cloned();
        for (name, host) in self.hosts.iter_mut().filter(|(_, h)| h.works) {
            let to = main.clone().filter(|m| m != name);
            if host.said.as_ref().is_none_or(|(_, s, t)| (s, t) != (&site, &to)) {
                *last += 1;
                host.said = Some((*last, site.clone(), to));
            }
        }
    }
}

impl Domains {
    pub fn is_empty(&self) -> bool {
        *self == Domains::default()
    }

    /// Names at Cloudflare now, or on their way off it
    fn taken(&self) -> usize {
        self.loose.len() + self.names.values().flat_map(|n| n.hosts.values()).filter(|h| h.id.is_some()).count()
    }

    fn settle(&mut self, base: &str, looked: bool, now: u64) {
        let (last, loose) = (&mut self.last, &mut self.loose);
        if let Some(n) = self.names.get_mut(base) {
            n.settle(base, looked, last, loose, now);
            if n.claims.is_empty() {
                self.names.remove(base);
            }
        }
    }

    /// `account` wants `domain` to show `site`; said again, it is looked at
    /// at once, and the site or the first name of the two changes. With the
    /// account, the key its storage goes by
    pub fn add(&mut self, (account, storage): (&str, &str), site: &str, domain: &Domain, ours: &[&str], limits: &Limits, now: u64) -> Result<(), String> {
        if ours.iter().any(|o| within(&domain.base, o) || within(o, &domain.base)) {
            return Err("that domain is Commonty's own".into());
        }
        let mine = self.names.iter().filter(|(b, n)| **b != domain.base && n.claims.contains_key(account)).count();
        if mine >= limits.per_member {
            return Err(format!("you have {mine} domains, the most a member can have: remove one first"));
        }
        let name = self.names.entry(domain.base.clone()).or_default();
        let new = || Claim { storage: storage.into(), site: site.into(), www: domain.www, at: now, asked: now, proven: false, seen: 0, missing: 0 };
        let claim = name.claims.entry(account.into()).or_insert_with(new);
        (claim.storage, claim.site, claim.www, claim.asked) = (storage.into(), site.into(), domain.www, now);
        name.looked = 0;
        for host in name.hosts.values_mut() {
            host.later = 0;
        }
        self.settle(&domain.base, false, now);
        Ok(())
    }

    /// The domain is `account`'s no more, and is served for them no more
    pub fn remove(&mut self, account: &str, domain: &Domain, now: u64) -> Result<(), String> {
        let name = self.names.get_mut(&domain.base).filter(|n| n.claims.contains_key(account)).ok_or("you have no such domain")?;
        name.claims.remove(account);
        // whoever else waits for it is looked at at once
        name.looked = 0;
        self.settle(&domain.base, false, now);
        Ok(())
    }

    /// Lets go of what is of nobody who is a member now, and of domains whose
    /// record never came or is long gone
    pub fn tidy(&mut self, member: impl Fn(&str) -> bool, now: u64) {
        for base in self.names.keys().cloned().collect::<Vec<_>>() {
            let Some(n) = self.names.get_mut(&base) else { continue };
            let had = n.claims.len();
            n.claims.retain(|a, c| member(a) && (c.proven || now < c.asked.max(c.seen).saturating_add(KEEP)));
            if n.claims.len() != had {
                self.settle(&base, false, now);
            }
        }
    }

    /// The next thing to do, if any
    pub fn due(&self, limits: &Limits, now: u64) -> Option<Step> {
        if let Some((id, _)) = self.loose.iter().find(|(_, (_, later))| *later <= now) {
            return Some(Step::Drop { id: id.clone() });
        }
        let room = self.taken() < limits.fleet;
        // Cloudflare still has it for whoever held it before
        let going = |host: &str| self.loose.values().any(|(h, _)| h == host);
        for (base, n) in &self.names {
            for (host, h) in n.hosts.iter().filter(|(_, h)| h.later <= now) {
                match (&h.id, &n.holder) {
                    // one that leads here, or may soon: the member was just at it
                    (None, Some(holder)) if room && !going(host) && (h.points || now < n.asked().saturating_add(WAIT)) => {
                        let add = Step::Add { base: base.clone(), holder: holder.clone(), host: host.clone() };
                        return Some(if self.open { add } else { Step::Open });
                    }
                    // Cloudflare tries by itself, but not for ever
                    (Some(id), _) if h.points && ((!h.works && now >= h.down.saturating_add(AGAIN)) || (h.coming > 0 && now >= h.coming.saturating_add(DAY))) => {
                        return Some(Step::Check { base: base.clone(), host: host.clone(), id: id.clone() });
                    }
                    _ => {}
                }
            }
        }
        let next = self.names.iter().map(|(b, n)| (n.looked.saturating_add(n.every(now)), b, n)).filter(|(at, ..)| *at <= now).min_by_key(|(at, ..)| *at);
        next.map(|(_, base, n)| Step::Look { base: base.clone(), hosts: n.hosts.iter().map(|(h, at)| (h.clone(), at.id.clone())).collect() })
    }

    /// Seconds until something is due, None when there is nothing to wait for
    pub fn next(&self, now: u64) -> Option<u64> {
        let looks = self.names.values().map(|n| n.looked.saturating_add(n.every(now)));
        looks.chain(self.loose.values().map(|l| l.1)).map(|at| at.saturating_sub(now)).min()
    }

    /// Writes down what came of a step. What changed meanwhile stands
    pub fn did(&mut self, step: &Step, did: Did, now: u64) {
        match (step, did) {
            (Step::Open, Did::Done) => self.open = true,
            // nothing can be added before: the names wait as if refused
            (Step::Open, Did::Failed(why)) => {
                for h in self.names.values_mut().flat_map(|n| n.hosts.values_mut()).filter(|h| h.id.is_none()) {
                    (h.later, h.why) = (now + AGAIN, short(&why));
                }
            }
            (Step::Look { base, hosts }, Did::Saw(seen)) => self.saw(base, hosts, seen, now),
            (Step::Add { base, holder, host }, Did::Added(id)) => {
                let name = self.names.get_mut(base).filter(|n| n.holder.as_ref() == Some(holder));
                match name.and_then(|n| {
                    n.looked = 0;
                    n.hosts.get_mut(host)
                }) {
                    Some(h) if h.id.as_ref().is_none_or(|old| *old == id) => {
                        (h.id, h.down, h.later) = (Some(id), now, 0);
                        h.why.clear();
                    }
                    // removed while Cloudflare answered
                    _ => {
                        self.loose.insert(id, (host.clone(), 0));
                    }
                }
            }
            (Step::Add { base, host, .. }, Did::Failed(why)) | (Step::Check { base, host, .. }, Did::Failed(why)) => {
                if let Some(h) = self.names.get_mut(base).and_then(|n| n.hosts.get_mut(host)) {
                    (h.later, h.why) = (now + AGAIN, short(&why));
                }
            }
            (Step::Check { base, host, .. }, _) => {
                if let Some(h) = self.names.get_mut(base).and_then(|n| n.hosts.get_mut(host)) {
                    h.later = now + AGAIN;
                }
            }
            (Step::Drop { id }, Did::Done) => {
                self.loose.remove(id);
            }
            (Step::Drop { id }, Did::Failed(_)) => {
                if let Some((_, later)) = self.loose.get_mut(id) {
                    *later = now + 10 * MINUTE;
                }
            }
            _ => {}
        }
    }

    fn saw(&mut self, base: &str, asked: &BTreeMap<String, Option<String>>, seen: Seen, now: u64) {
        let Some(n) = self.names.get_mut(base) else { return };
        n.looked = now;
        n.apex = seen.apex.unwrap_or(n.apex);
        let answered = seen.proofs.is_some();
        for (account, c) in &mut n.claims {
            let Some(there) = &seen.proofs else { continue };
            c.proven = there.contains(&proof(account, base));
            if c.proven {
                (c.seen, c.missing) = (now, 0);
            } else if c.seen > 0 && c.missing == 0 {
                c.missing = now;
            }
        }
        for (host, (points, at)) in seen.hosts {
            let Some(h) = n.hosts.get_mut(&host) else { continue };
            h.points = points.unwrap_or(h.points);
            let was = h.works;
            // of another id it is about the name as someone had it before
            match at.filter(|_| asked.get(&host) == Some(&h.id)) {
                Some(At::None) => (h.id, h.works, h.coming) = (None, false, 0),
                Some(At::Kept { active, certificate, why }) if h.id.is_some() => {
                    // one got anew never stops the one that is still good
                    h.works = active && (certificate == Certificate::Ready || (h.works && certificate == Certificate::Coming));
                    h.coming = if certificate != Certificate::Coming { 0 } else if h.coming > 0 { h.coming } else { now };
                    h.why = if h.works { String::new() } else { why };
                }
                _ => {}
            }
            if was && !h.works {
                h.down = now;
            }
            // it leads elsewhere, or nobody made its record
            if !h.works && !h.points && h.id.is_some() && now >= h.down.max(n.claims.values().map(|c| c.asked).max().unwrap_or(0)).saturating_add(WAIT) {
                self.loose.extend(h.id.take().map(|id| (id, (host, 0))));
            }
        }
        self.settle(base, answered, now);
    }

    /// An account's domains, for its devices: what to put in DNS, what of it
    /// is seen, and the words for the boxes. `target` is where names lead
    pub fn of(&self, account: &str, target: &str, limits: &Limits, sign: &dyn Fn(&Word) -> Signed) -> Value {
        let mine = self.names.iter().filter_map(|(b, n)| Some((b, n, n.claims.get(account)?)));
        let domains: Vec<Value> = mine.map(|(base, n, c)| {
            let holds = n.holder.as_deref() == Some(account);
            let d = Domain { base: base.clone(), www: c.www };
            let names = if c.www || n.apex { vec![d.main(), d.other()] } else { vec![d.main()] };
            let hosts: Vec<Value> = names.iter().map(|name| {
                let h = n.hosts.get(name).filter(|_| holds).cloned().unwrap_or_default();
                let word = h.said.filter(|_| h.works).map(|(number, site, to)| sign(&Word { name: name.clone(), owner: c.storage.clone(), site, number, to }));
                json!({
                    "name": name,
                    // a zone's own name takes no CNAME
                    "record": if *name == *base && (n.apex || c.www) { "ALIAS" } else { "CNAME" },
                    "value": target, "seen": h.points || h.works, "works": h.works, "why": h.why, "word": word,
                })
            }).collect();
            json!({
                "domain": d.main(), "site": c.site, "looked": n.looked,
                "proof": { "name": proof_at(base), "value": proof(account, base), "seen": c.proven, "missing": c.missing },
                "hosts": hosts, "holds": holds,
                // served for another member, whose record still stands
                "taken": n.holder.is_some() && !holds,
                "full": holds && n.hosts.values().all(|h| h.id.is_none()) && self.taken() >= limits.fleet,
            })
        }).collect();
        json!({ "domains": domains, "most": limits.per_member })
    }
}
