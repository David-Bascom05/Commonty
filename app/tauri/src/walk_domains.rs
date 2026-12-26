// The walk's controller for members' own domains: the controller's own
// machine (domains.rs) over a DNS and a Cloudflare made up here, which has a
// certificate for a name as soon as its DNS leads there
use commonty_app_git::domains::{ask, shown, Controller, Wish};
use commonty_control_worker::domains::{At, Certificate, Did, Domains, Limits, Seen, Step};
use commonty_site_names::{proof, Domain};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Mutex;

struct World {
    domains: Domains,
    // the member's record is there; the names lead here
    proof: bool,
    leads: bool,
    now: u64,
}

static WORLD: Mutex<Option<World>> = Mutex::new(None);

fn world<T>(f: impl FnOnce(&mut World) -> T) -> T {
    let mut w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    f(w.get_or_insert_with(|| World { domains: Domains::default(), proof: false, leads: false, now: commonty_app_device::device::now() }))
}

/// "none", "proof" or "all" of the records are there from now on
pub(crate) fn dns(what: &str) {
    world(|w| (w.proof, w.leads) = (what != "none", what == "all"));
}

const LIMITS: Limits = Limits { fleet: 100, per_member: 5 };

impl World {
    fn did(&self, step: &Step) -> Did {
        match step {
            Step::Look { base, hosts } => Did::Saw(Seen {
                proofs: Some(self.proof.then(|| proof("david", base)).into_iter().collect()),
                apex: Some(true),
                hosts: hosts.iter().map(|(h, id)| {
                    let kept = At::Kept { active: self.leads, certificate: if self.leads { Certificate::Ready } else { Certificate::Coming }, why: String::new() };
                    (h.clone(), (Some(self.leads), id.as_ref().map(|_| kept)))
                }).collect(),
            }),
            Step::Add { host, .. } => Did::Added(format!("id-{host}")),
            _ => Did::Done,
        }
    }
}

struct Made;

impl Controller for Made {
    fn ask(&self, op: &str, p: Value) -> Result<Value, String> {
        world(|w| {
            // each asking is a while after the last
            w.now += 60;
            let domain = || Domain::read(p["domain"].as_str().unwrap_or(""));
            match op {
                "site-domain-add" => w.domains.add(("david", "aa"), p["site"].as_str().unwrap_or(""), &domain()?, &["sites.example"], &LIMITS, w.now)?,
                "site-domain-remove" => w.domains.remove("david", &domain()?, w.now)?,
                _ => {}
            }
            for _ in 0..12 {
                let Some(step) = w.domains.due(&LIMITS, w.now) else { break };
                let did = w.did(&step);
                w.domains.did(&step, did, w.now);
                w.now += 30;
            }
            Ok(w.domains.of("david", "domains.sites.example", &LIMITS, &|word| word.sign(&ed25519_dalek::SigningKey::from_bytes(&[3; 32]))))
        })
    }
}

pub(crate) fn domains(site: &Value, wish: &Wish) -> Result<Value, String> {
    let label = site["label"].as_str().ok_or("this repository has no site")?;
    let all = ask(&Made, label, site["mineOnly"] == json!(true), &BTreeSet::from([label.to_string()]), wish)?;
    Ok(shown(all.as_ref(), label))
}
