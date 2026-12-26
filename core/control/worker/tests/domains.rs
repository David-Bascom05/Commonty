//! Members' own domains (domains.rs) with a DNS, a Cloudflare and its
//! certificate authority made up here: a domain is served only for whoever
//! has the record in it, its certificate is got and renewed with nobody
//! doing anything, and it never passes to another member by accident.
use commonty_control_worker::domains::{at, records, At, Did, Domains, Limits, Seen, Step, A, CNAME, TXT, WAIT};
use commonty_site_names::{proof, proof_at, Domain, Word};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const HOUR: u64 = 3600;
const DAY: u64 = 86_400;
const TARGET: &str = "domains.sites.example";
const LIFE: u64 = 90 * DAY;

/// A name at Cloudflare: its certificate's end, 0 for none yet, and since
/// when it leads elsewhere
struct Custom {
    id: String,
    until: u64,
    away: u64,
    checked: bool,
}

struct World {
    domains: Domains,
    limits: Limits,
    now: u64,
    txt: BTreeMap<String, BTreeSet<String>>,
    cname: BTreeMap<String, String>,
    zones: BTreeSet<String>,
    dns_down: bool,
    api_down: bool,
    /// Cloudflare takes nothing off
    stuck: bool,
    /// the authority issues nothing
    authority_down: bool,
    names: BTreeMap<String, Custom>,
    made: u64,
    /// by name, whom it was ever served for, in turn
    served: BTreeMap<String, Vec<String>>,
}

impl World {
    fn new() -> World {
        World {
            domains: Domains::default(), limits: Limits { fleet: 100, per_member: 3 }, now: 1_000_000, txt: BTreeMap::new(), cname: BTreeMap::new(),
            zones: BTreeSet::new(), dns_down: false, api_down: false, stuck: false, authority_down: false, names: BTreeMap::new(), made: 0, served: BTreeMap::new(),
        }
    }
    fn add(&mut self, account: &str, site: &str, domain: &str) -> Result<(), String> {
        let d = Domain::read(domain).unwrap();
        self.domains.add((account, &format!("{account}-storage")), site, &d, &["sites.example", "commonty.org"], &self.limits, self.now)
    }
    /// what a member puts in their DNS
    fn prove(&mut self, account: &str, base: &str) {
        self.txt.entry(proof_at(base)).or_default().insert(proof(account, base));
    }
    fn unprove(&mut self, account: &str, base: &str) {
        self.txt.entry(proof_at(base)).or_default().remove(&proof(account, base));
    }
    fn lead(&mut self, host: &str) {
        self.cname.insert(host.into(), TARGET.into());
    }
    fn leads(&self, host: &str) -> bool {
        self.cname.get(host).is_some_and(|t| t == TARGET)
    }

    /// Cloudflare by itself: certificates issued and renewed a month ahead
    /// for names that lead there, and one that does not deleted after a week
    fn cloudflare(&mut self) {
        let (now, down) = (self.now, self.authority_down);
        let leads: BTreeSet<String> = self.names.keys().filter(|h| self.leads(h)).cloned().collect();
        self.names.retain(|host, c| {
            if leads.contains(host) {
                c.away = 0;
                if !down && c.until < now + 30 * DAY {
                    (c.until, c.checked) = (now + LIFE, false);
                }
                return true;
            }
            c.away = if c.away == 0 { now } else { c.away };
            c.until == 0 || now < c.away + 7 * DAY
        });
    }
    fn shown(&self, id: &str) -> Value {
        let Some((host, c)) = self.names.iter().find(|(_, c)| c.id == id) else { return json!({ "status": "deleted" }) };
        let ssl = if c.until > self.now + 30 * DAY { "active" } else if c.until > self.now { "pending_issuance" } else if c.until > 0 { "expired" } else { "pending_validation" };
        json!({ "id": id, "hostname": host, "status": if c.until == 0 { "pending" } else if c.away > 0 { "moved" } else { "active" }, "ssl": { "status": ssl } })
    }

    fn work(&mut self, step: &Step) -> Did {
        if self.api_down && !matches!(step, Step::Look { .. }) {
            return Did::Failed("no answer".into());
        }
        match step {
            Step::Open => Did::Done,
            Step::Look { base, hosts } => {
                let dns = !self.dns_down;
                Did::Saw(Seen {
                    proofs: dns.then(|| self.txt.get(&proof_at(base)).cloned().unwrap_or_default()),
                    apex: dns.then(|| self.zones.contains(base)),
                    hosts: hosts.iter().map(|(h, id)| (h.clone(), (dns.then(|| self.leads(h)), id.as_ref().filter(|_| !self.api_down).map(|id| at(&self.shown(id)))))).collect(),
                })
            }
            Step::Add { host, .. } => {
                assert!(!self.names.contains_key(host), "{host} is still somebody's at Cloudflare");
                self.made += 1;
                let id = format!("n{}", self.made);
                self.names.insert(host.clone(), Custom { id: id.clone(), until: 0, away: 0, checked: false });
                Did::Added(id)
            }
            Step::Check { host, .. } => {
                self.names.get_mut(host).unwrap().checked = true;
                Did::Done
            }
            Step::Drop { .. } if self.stuck => Did::Failed("not now".into()),
            Step::Drop { id } => {
                self.names.retain(|_, c| c.id != *id);
                Did::Done
            }
        }
    }

    /// Alarms for this long, as often as they are due
    fn pass(&mut self, seconds: u64) {
        let end = self.now + seconds;
        while self.now < end {
            self.cloudflare();
            for _ in 0..8 {
                self.domains.tidy(|a| a != "gone", self.now);
                let Some(step) = self.domains.due(&self.limits, self.now) else { break };
                let did = self.work(&step);
                self.domains.did(&step, did, self.now);
                assert!(self.names.len() <= self.limits.fleet, "more names than are paid for");
            }
            for (host, account) in self.visitors() {
                let to = self.served.entry(host).or_default();
                if to.last() != Some(&account) {
                    to.push(account);
                }
            }
            self.now += self.domains.next(self.now).unwrap_or(HOUR).clamp(30, HOUR);
        }
    }

    /// Whom each name's visitors get now: Cloudflare lets them through, and a
    /// box goes by the highest word on it, old ones kept too
    fn visitors(&self) -> BTreeMap<String, String> {
        let words: Vec<Word> = ["ada", "eve", "gone"].iter().flat_map(|a| self.words(a)).collect();
        let open = self.names.iter().filter(|(h, c)| self.leads(h) && c.until > self.now);
        open.filter_map(|(h, _)| {
            let best = words.iter().filter(|w| w.name == *h).max_by_key(|w| w.number)?;
            Some((h.clone(), best.owner.trim_end_matches("-storage").to_string()))
        }).collect()
    }
    fn view(&self, account: &str) -> Value {
        let key = SigningKey::from_bytes(&[3; 32]);
        self.domains.of(account, TARGET, &self.limits, &|w| w.sign(&key))
    }
    fn words(&self, account: &str) -> Vec<Word> {
        let key = SigningKey::from_bytes(&[3; 32]).verifying_key().to_bytes();
        let v = self.view(account);
        let hosts = v["domains"].as_array().unwrap().iter().flat_map(|d| d["hosts"].as_array().unwrap().clone());
        hosts.filter(|h| !h["word"].is_null()).map(|h| serde_json::from_value::<commonty_site_names::Signed>(h["word"].clone()).unwrap().open(&key).unwrap()).collect()
    }
    /// what a name's visitors are led to, by the word on it
    fn to(&self, account: &str, name: &str) -> Option<Option<String>> {
        self.words(account).into_iter().find(|w| w.name == name).map(|w| w.to)
    }
}

/// Ada's shop at example.com, with both names, working
fn ada() -> World {
    let mut w = World::new();
    w.zones.insert("example.com".into());
    w.add("ada", "shop--ada", "www.example.com").unwrap();
    w.prove("ada", "example.com");
    w.lead("www.example.com");
    w.lead("example.com");
    w.pass(5 * 60);
    w
}

fn all(of: &[(&str, &str)]) -> BTreeMap<String, String> {
    of.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn nothing_is_asked_of_cloudflare_before_the_record_is_seen() {
    let mut w = World::new();
    w.add("eve", "shop--eve", "www.example.com").unwrap();
    // it leads here, but nobody showed whose it is
    w.lead("www.example.com");
    w.pass(5 * DAY);
    assert_eq!((w.made, w.visitors()), (0, all(&[])));
    let v = w.view("eve");
    assert_eq!(v["domains"][0]["proof"]["seen"], false);
    assert_eq!(v["domains"][0]["proof"]["name"], "_commonty.example.com");
    assert_eq!(v["domains"][0]["hosts"][0]["value"], TARGET);
    // and the one whose it is is not held up by her
    w.zones.insert("example.com".into());
    w.add("ada", "shop--ada", "example.com").unwrap();
    w.prove("ada", "example.com");
    w.lead("example.com");
    w.pass(5 * 60);
    assert_eq!(w.visitors(), all(&[("example.com", "ada"), ("www.example.com", "ada")]));
    assert_eq!(w.view("eve")["domains"][0]["taken"], true);
    // a wish that never comes true is forgotten
    w.pass(31 * DAY);
    assert_eq!(w.view("eve")["domains"], json!([]));
}

#[test]
fn both_names_work_within_minutes_and_the_other_leads_to_the_one_typed() {
    let mut w = ada();
    assert_eq!(w.visitors(), all(&[("example.com", "ada"), ("www.example.com", "ada")]));
    assert_eq!(w.to("ada", "www.example.com"), Some(None));
    assert_eq!(w.to("ada", "example.com"), Some(Some("www.example.com".into())));
    // nothing more is done while nothing changes
    let made = w.made;
    w.pass(10 * DAY);
    assert_eq!(w.made, made);
    // the other way round, by typing the other
    w.add("ada", "shop--ada", "example.com").unwrap();
    w.pass(60);
    assert_eq!(w.to("ada", "example.com"), Some(None));
    assert_eq!(w.to("ada", "www.example.com"), Some(Some("example.com".into())));
    assert_eq!(w.made, made, "the certificates stay");
}

#[test]
fn a_bare_name_whose_dns_cannot_lead_here_leaves_www_showing_the_site() {
    let mut w = World::new();
    w.zones.insert("example.com".into());
    w.add("ada", "shop--ada", "example.com").unwrap();
    w.prove("ada", "example.com");
    w.lead("www.example.com");
    w.pass(HOUR);
    assert_eq!(w.to("ada", "www.example.com"), Some(None));
    assert_eq!(w.to("ada", "example.com"), None);
    let hosts = &w.view("ada")["domains"][0]["hosts"];
    assert_eq!((&hosts[0]["name"], &hosts[0]["record"], &hosts[0]["seen"]), (&json!("example.com"), &json!("ALIAS"), &json!(false)));
    // the place it took is free again after three days, and taken when it leads here
    w.pass(4 * DAY);
    assert_eq!(w.names.len(), 1);
    w.lead("example.com");
    w.pass(DAY);
    assert_eq!(w.to("ada", "example.com"), Some(None));
    assert_eq!(w.to("ada", "www.example.com"), Some(Some("example.com".into())));
}

#[test]
fn a_name_in_a_domain_has_no_www() {
    let mut w = World::new();
    w.add("ada", "shop--ada", "blog.example.com").unwrap();
    w.prove("ada", "blog.example.com");
    w.lead("blog.example.com");
    w.pass(5 * 60);
    assert_eq!(w.visitors(), all(&[("blog.example.com", "ada")]));
    assert_eq!(w.view("ada")["domains"][0]["hosts"].as_array().unwrap().len(), 1);
}

#[test]
fn certificates_are_renewed_for_years_with_nobody_doing_anything() {
    let mut w = ada();
    for _ in 0..24 {
        w.pass(30 * DAY);
        assert_eq!(w.visitors().len(), 2, "after {} days", (w.now - 1_000_000) / DAY);
    }
    assert_eq!(w.made, 2, "the same names all along");
}

#[test]
fn a_certificate_that_does_not_come_is_asked_for_again_and_the_old_one_serves_on() {
    let mut w = ada();
    w.authority_down = true;
    // into the last month, when a new one should have come
    w.pass(62 * DAY);
    assert_eq!(w.visitors().len(), 2);
    assert!(w.view("ada")["domains"][0]["hosts"][0]["works"] == true && w.names.values().all(|c| c.checked));
    // none came at all: the page says it does not work
    w.pass(35 * DAY);
    assert_eq!(w.visitors(), all(&[]));
    assert_eq!(w.view("ada")["domains"][0]["hosts"][0]["works"], false);
    w.authority_down = false;
    w.pass(HOUR * 2);
    assert_eq!(w.visitors().len(), 2);
}

#[test]
fn a_domain_whose_record_is_gone_for_a_day_is_served_no_more() {
    let mut w = ada();
    w.unprove("ada", "example.com");
    w.pass(20 * HOUR);
    assert_eq!(w.visitors().len(), 2, "a slip while moving DNS takes nothing down");
    assert!(w.view("ada")["domains"][0]["proof"]["missing"].as_u64().unwrap() > 0);
    w.pass(12 * HOUR);
    assert_eq!((w.visitors(), w.names.len()), (all(&[]), 0), "though it still leads here");
    assert!(w.words("ada").is_empty());
    // put back, it is served again
    w.prove("ada", "example.com");
    w.pass(7 * HOUR);
    assert_eq!(w.visitors().len(), 2);
}

#[test]
fn a_dns_that_does_not_answer_takes_nothing_down() {
    let mut w = ada();
    w.dns_down = true;
    w.pass(20 * DAY);
    assert_eq!(w.visitors().len(), 2);
    // nor does a Cloudflare that does not
    (w.dns_down, w.api_down) = (false, true);
    w.pass(5 * DAY);
    assert_eq!(w.visitors().len(), 2);
}

#[test]
fn a_domain_left_pointing_here_goes_to_nobody_who_does_not_have_it() {
    let mut w = ada();
    w.domains.remove("ada", &Domain::read("example.com").unwrap(), w.now).unwrap();
    assert!(w.words("ada").is_empty(), "at once, for her devices to take off the boxes");
    w.pass(60);
    assert_eq!(w.names.len(), 0);
    // still pointing here, with her record still in it
    w.add("eve", "shop--eve", "www.example.com").unwrap();
    w.pass(10 * DAY);
    assert_eq!((w.visitors(), w.names.len()), (all(&[]), 0));
    assert_eq!(w.view("eve")["domains"][0]["proof"]["seen"], false);
    // she takes it back without touching her DNS
    w.add("ada", "shop--ada", "www.example.com").unwrap();
    w.pass(5 * 60);
    assert_eq!(w.visitors().values().collect::<BTreeSet<_>>(), BTreeSet::from([&"ada".to_string()]));
}

#[test]
fn a_domain_that_was_sold_changes_hands_once_and_never_back() {
    let mut w = ada();
    w.add("eve", "shop--eve", "example.com").unwrap();
    // both records there: whoever has it keeps it
    w.prove("eve", "example.com");
    w.pass(2 * DAY);
    assert_eq!(w.served["example.com"], ["ada"]);
    assert_eq!(w.view("eve")["domains"][0]["taken"], true);
    w.unprove("ada", "example.com");
    w.pass(DAY);
    assert_eq!(w.served["example.com"], ["ada", "eve"], "at once, not after a day");
    assert_eq!(w.visitors(), all(&[("example.com", "eve"), ("www.example.com", "eve")]));
    assert!(w.words("ada").is_empty());
    // the old words Ada's devices may still show are lower than Eve's
    assert!(w.words("eve").iter().all(|x| x.number > 2));
    w.pass(40 * DAY);
    assert_eq!(w.served["example.com"], ["ada", "eve"]);
    assert_eq!(w.view("ada")["domains"], json!([]));
}

#[test]
fn who_is_a_member_no_more_has_no_domain() {
    let mut w = World::new();
    w.add("gone", "shop--gone", "example.com").unwrap();
    w.prove("gone", "example.com");
    w.lead("example.com");
    w.pass(HOUR);
    assert!(w.domains.is_empty() && w.names.is_empty());
}

#[test]
fn the_free_hundred_is_never_passed_and_no_member_takes_it() {
    let mut w = World::new();
    w.limits = Limits { fleet: 2, per_member: 3 };
    for n in ["one.example.com", "two.example.com", "three.example.com"] {
        w.add("ada", "shop--ada", n).unwrap();
        w.prove("ada", n);
        w.lead(n);
        w.pass(5 * 60);
    }
    assert!(w.add("ada", "shop--ada", "four.example.com").unwrap_err().contains("the most"));
    w.add("ada", "blog--ada", "one.example.com").unwrap();
    assert_eq!(w.visitors().len(), 2);
    let v = w.view("ada");
    let full: Vec<_> = v["domains"].as_array().unwrap().iter().filter(|d| d["full"] == true).map(|d| d["domain"].as_str().unwrap()).collect();
    assert_eq!(full, ["three.example.com"]);
    // one taken away makes room
    w.domains.remove("ada", &Domain::read("one.example.com").unwrap(), w.now).unwrap();
    w.pass(5 * 60);
    assert_eq!(w.visitors(), all(&[("two.example.com", "ada"), ("three.example.com", "ada")]));
}

#[test]
fn a_domain_moved_to_another_site_is_said_anew() {
    let mut w = ada();
    let before = w.words("ada").iter().map(|x| x.number).max().unwrap();
    w.add("ada", "blog--ada", "www.example.com").unwrap();
    assert!(w.words("ada").iter().all(|x| x.site == "blog--ada" && x.number > before));
}

#[test]
fn commontys_own_names_are_nobodys() {
    let mut w = World::new();
    for n in ["sites.example", "shop--ada.sites.example", "commonty.org", "git.commonty.org"] {
        assert!(w.add("eve", "shop--eve", n).is_err(), "{n}");
    }
    assert!(w.add("eve", "shop--eve", "notcommonty.org").is_ok());
}

#[test]
fn what_comes_back_after_a_removal_is_taken_down_too() {
    // the member removes the domain while Cloudflare is adding its name
    let mut w = World::new();
    w.add("ada", "shop--ada", "blog.example.com").unwrap();
    w.prove("ada", "blog.example.com");
    let step = loop {
        let step = w.domains.due(&w.limits, w.now).unwrap();
        if matches!(step, Step::Add { .. }) {
            break step;
        }
        let did = w.work(&step);
        w.domains.did(&step, did, w.now);
    };
    let did = w.work(&step);
    w.domains.remove("ada", &Domain::read("blog.example.com").unwrap(), w.now).unwrap();
    w.domains.did(&step, did, w.now);
    w.pass(60);
    assert!(w.names.is_empty() && w.domains.loose.is_empty());
}

#[test]
fn a_name_nobody_made_a_record_for_gives_its_place_back() {
    let mut w = World::new();
    w.add("ada", "shop--ada", "blog.example.com").unwrap();
    w.prove("ada", "blog.example.com");
    w.pass(60);
    assert_eq!(w.names.len(), 1);
    w.pass(WAIT + HOUR);
    assert_eq!(w.names.len(), 0);
    w.lead("blog.example.com");
    w.add("ada", "shop--ada", "blog.example.com").unwrap();
    w.pass(5 * 60);
    assert_eq!(w.visitors().len(), 1);
}

#[test]
fn only_a_record_at_the_name_itself_proves_anything() {
    let name = "_commonty.example.com";
    let found = |v: Value| records(&v, name, TXT);
    let one = json!({ "Status": 0, "Answer": [{ "name": "_Commonty.example.com.", "type": 16, "data": "\"commonty=\" \"ab\"" }, { "name": name, "type": 16, "data": "other" }] });
    assert_eq!(found(one), Some(BTreeSet::from(["commonty=ab".to_string(), "other".into()])));
    // a wildcard alias to somewhere else: whoever has that is not the owner
    let alias = json!({ "Status": 0, "Answer": [{ "name": name, "type": 5, "data": "parked.example." }, { "name": "parked.example", "type": 16, "data": "\"commonty=ab\"" }] });
    assert_eq!(found(alias), Some(BTreeSet::new()));
    assert_eq!(found(json!({ "Status": 3 })), Some(BTreeSet::new()));
    for silent in [json!({ "Status": 2 }), json!({}), Value::Null] {
        assert_eq!(found(silent), None);
    }
    let cname = json!({ "Status": 0, "Answer": [{ "name": "www.example.com", "type": 5, "data": "Domains.Sites.Example." }] });
    assert_eq!(records(&cname, "www.example.com", CNAME), Some(BTreeSet::from([TARGET.to_string()])));
    assert_eq!(records(&cname, "www.example.com", A), Some(BTreeSet::new()));
}

#[test]
fn a_name_is_read_as_cloudflare_gives_it() {
    use commonty_control_worker::domains::Certificate::{Coming, None as No, Ready};
    let read = |status: &str, ssl: &str| match at(&json!({ "status": status, "ssl": { "status": ssl } })) {
        At::None => None,
        At::Kept { active, certificate, .. } => Some((active, certificate)),
    };
    assert_eq!(read("active", "active"), Some((true, Ready)));
    assert_eq!(read("active", "pending_validation"), Some((true, Coming)));
    assert_eq!(read("active", "expired"), Some((true, No)));
    assert_eq!(read("moved", "active"), Some((false, Ready)));
    assert_eq!(read("deleted", "active"), None);
    let why = at(&json!({ "status": "pending", "verification_errors": ["it does not lead here\n"], "ssl": {} }));
    assert_eq!(why, At::Kept { active: false, certificate: No, why: "it does not lead here".into() });
}

#[test]
fn a_name_cloudflare_still_has_for_one_member_is_not_added_for_another() {
    let mut w = ada();
    w.add("eve", "shop--eve", "example.com").unwrap();
    w.unprove("ada", "example.com");
    w.prove("eve", "example.com");
    w.stuck = true;
    // World::work refuses a name added beside one that is there
    w.pass(2 * HOUR);
    assert!(w.words("ada").is_empty() && w.words("eve").is_empty());
    w.stuck = false;
    w.pass(HOUR);
    assert_eq!(w.visitors(), all(&[("example.com", "eve"), ("www.example.com", "eve")]));
}

#[test]
fn a_late_answer_about_the_name_as_another_had_it_says_nothing() {
    let mut w = ada();
    let hosts = w.domains.names["example.com"].hosts.iter().map(|(h, at)| (h.clone(), at.id.clone())).collect();
    let step = Step::Look { base: "example.com".into(), hosts };
    let late = w.work(&step);
    w.unprove("ada", "example.com");
    w.prove("eve", "example.com");
    w.add("eve", "shop--eve", "example.com").unwrap();
    w.authority_down = true;
    w.pass(5 * 60);
    assert!(w.domains.names["example.com"].holder.as_deref() == Some("eve") && w.words("eve").is_empty());
    let Did::Saw(seen) = late else { panic!("a look") };
    // DNS as it is now, Cloudflare's part as it was
    w.domains.did(&step, Did::Saw(Seen { proofs: None, ..seen }), w.now);
    assert!(w.words("eve").is_empty(), "her names have no certificate yet");
}
