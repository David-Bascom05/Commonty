//! A member's own domains for a site (docs/design/sites.md, A member's own
//! domain): the controller asked for them, and its words on them given to the
//! member's boxes. A controller that does not answer changes nothing and holds
//! nothing up.

use commonty_app_device::control::Control;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_git::{siteapp, sites};
use commonty_site_names::{Domain, Signed};
use commonty_sites_box::given::OnBox;
use commonty_storage_net::remote::parse_spec;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// What a page or a program asks of a site's domains: a look, or a change.
/// One added again is looked at anew.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wish {
    pub add: Option<String>,
    pub remove: Option<String>,
}

/// The controller, or a test's own.
pub trait Controller {
    fn ask(&self, op: &str, payload: Value) -> Result<Value, String>;
}

pub(crate) struct Live<'a>(pub(crate) &'a Device);

impl Controller for Live<'_> {
    fn ask(&self, op: &str, payload: Value) -> Result<Value, String> {
        let key = self.0.read_copy()?.device_key();
        let answer = Control::from_fleet()?.call(&|m| key.sign(m), &hex::encode(key.public()), op, payload.to_string())?;
        serde_json::from_str(&answer).map_err(|e| e.to_string())
    }
}

/// All of the member's domains; None where sites have none yet.
fn all(controller: &dyn Controller) -> Result<Option<Value>, String> {
    match controller.ask("site-domains", Value::Null) {
        Err(e) if e.starts_with("no-domains:") => Ok(None),
        other => other.map(Some).map_err(words_of),
    }
}

// a refusal without its code
pub(crate) fn words_of(e: String) -> String {
    match e.split_once(": ") {
        Some((code, words)) if code.contains('-') && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') => words.into(),
        _ => e,
    }
}

fn of(all: &Value) -> impl Iterator<Item = &Value> {
    all["domains"].as_array().into_iter().flatten()
}

fn same(d: &Value, domain: &Domain) -> bool {
    d["domain"].as_str().and_then(|n| Domain::read(n).ok()).is_some_and(|n| n.base == domain.base)
}

/// Does what is wished for the site at `label`; all domains as they are after
/// it. `labels`: every site of the member's.
pub fn ask(controller: &dyn Controller, label: &str, mine_only: bool, labels: &BTreeSet<String>, wish: &Wish) -> Result<Option<Value>, String> {
    let Some(now) = all(controller)? else {
        return if *wish == Wish::default() { Ok(None) } else { Err("sites have no domains of their own yet".into()) };
    };
    let (op, typed) = match (&wish.add, &wish.remove) {
        (None, None) => return Ok(Some(now)),
        (Some(d), None) => ("site-domain-add", d),
        (None, Some(d)) => ("site-domain-remove", d),
        _ => return Err("add a domain or remove one, not both".into()),
    };
    let domain = Domain::read(typed)?;
    // a program let into one repository changes no other one's site
    let site = of(&now).find(|d| same(d, &domain)).and_then(|d| d["site"].as_str());
    match site {
        Some(other) if other != label && labels.contains(other) => return Err(format!("{} is the domain of your site {other}: remove it there first", domain.main())),
        None if wish.remove.is_some() => return Err("this site has no such domain".into()),
        _ if mine_only && wish.add.is_some() => return Err("a site on My hardware only has no public address, so no domain leads to it".into()),
        _ => {}
    }
    controller.ask(op, json!({ "domain": domain.main(), "site": label })).map(Some).map_err(words_of)
}

/// What the Site tab and the command line show: this site's, without the
/// words, which are for boxes.
pub fn shown(all: Option<&Value>, label: &str) -> Value {
    let Some(all) = all else { return json!({ "open": false, "domains": [] }) };
    let mut its: Vec<Value> = of(all).filter(|d| d["site"] == label).cloned().collect();
    for host in its.iter_mut().flat_map(|d| d["hosts"].as_array_mut().into_iter().flatten()) {
        host.as_object_mut().map(|h| h.remove("word"));
    }
    json!({ "open": true, "domains": its, "room": of(all).count() < all["most"].as_u64().unwrap_or(0) as usize })
}

type Words = BTreeMap<String, Vec<Signed>>;

/// The controller's words, by the site each names.
fn words(all: &Value) -> Words {
    let mut out = Words::new();
    for d in of(all) {
        let Some(site) = d["site"].as_str() else { continue };
        let its = d["hosts"].as_array().into_iter().flatten().filter_map(|h| serde_json::from_value(h["word"].clone()).ok());
        out.entry(site.into()).or_default().extend(its);
    }
    out.retain(|_, w| !w.is_empty());
    out
}

/// What the boxes were last given in this sitting.
#[derive(Default)]
struct Given(Option<Words>);

impl OfSitting for Given {
    const APP: &'static str = "git";
}

/// Every box of the member's told which domains show which site. One away is
/// told by the next device that looks.
fn give(device: &Device, labels: &BTreeSet<String>, words: Words) -> Result<(), String> {
    let c = device.read_copy()?;
    let boxes: Vec<OnBox> = c.cat.boxes.iter().filter(|b| parse_spec(&b.path).is_some()).filter_map(|b| Some(OnBox(c.store(b.place)?.clone()))).collect();
    let mut all = true;
    for (label, b) in labels.iter().flat_map(|l| boxes.iter().map(move |b| (l, b))) {
        if let Err(e) = b.name(label, words.get(label).map_or(&[], Vec::as_slice)) {
            eprintln!("{label}: a box not told its domains: {e}");
            all = false;
        }
    }
    if let Some(s) = device.this_sitting() {
        s.memory(|g: &mut Given| g.0 = all.then_some(words));
    }
    Ok(())
}

/// The domains of a repository's site, after `wish`; the boxes are told
/// behind the answer.
pub fn asked(device: &Device, repo: &str, wish: &Wish) -> Result<Value, String> {
    let mut c = device.read_copy()?.read_copy();
    let at = sites::now(&mut c, repo)?.ok_or("this repository has no site")?;
    let (labels, _) = siteapp::addresses(&mut c)?;
    let sitting = device.this_sitting().ok_or("locked")?;
    let answer = ask(&Live(device), &at.site.label, at.site.mine_only, &labels, wish)?;
    if let Some(words) = answer.as_ref().map(words) {
        if sitting.memory(|g: &mut Given| g.0.as_ref() != Some(&words)).unwrap_or(false) {
            device.behind("git", move |s| {
                if let Err(e) = give(s.device(), &labels, words) {
                    eprintln!("sites' domains: {e}");
                }
            });
        }
    }
    if sitting.now() { Ok(shown(answer.as_ref(), &at.site.label)) } else { Err("locked".into()) }
}

/// Takes from the controller what belongs to sites that were taken down. Only
/// the record that says so counts: a site this device cannot read keeps its
/// domain.
fn let_go(controller: &dyn Controller, mut now: Value, labels: &BTreeSet<String>, gone: &BTreeSet<String>) -> Result<Value, String> {
    let old: Vec<String> = of(&now).filter(|d| d["site"].as_str().is_some_and(|s| gone.contains(s) && !labels.contains(s))).filter_map(|d| d["domain"].as_str().map(String::from)).collect();
    for domain in old {
        now = controller.ask("site-domain-remove", json!({ "domain": domain })).map_err(words_of)?;
    }
    Ok(now)
}

/// Once in a while, and after a site was taken down: the boxes brought up to
/// what the controller says, for what changed on another device and for boxes
/// that were away.
pub fn keep_up(device: &Device) -> Result<(), String> {
    if device.sites_domain().is_none() {
        return Ok(());
    }
    let (labels, gone) = siteapp::addresses(&mut device.read_copy()?.read_copy())?;
    if labels.is_empty() && gone.is_empty() {
        return Ok(());
    }
    let controller = Live(device);
    let Some(now) = all(&controller)? else { return Ok(()) };
    let now = let_go(&controller, now, &labels, &gone)?;
    give(device, &labels, words(&now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_control_worker::domains::{Domains, Limits};
    use commonty_site_names::Word;
    use std::cell::{Cell, RefCell};

    // the controller's own domains, with what was asked of it
    #[derive(Default)]
    struct Made {
        domains: RefCell<Domains>,
        asked: RefCell<Vec<String>>,
        away: Cell<bool>,
    }

    impl Controller for Made {
        fn ask(&self, op: &str, p: Value) -> Result<Value, String> {
            self.asked.borrow_mut().push(op.into());
            if self.away.get() {
                return Err("the control service did not answer".into());
            }
            let limits = Limits { fleet: 100, per_member: 2 };
            let mut d = self.domains.borrow_mut();
            let domain = || Domain::read(p["domain"].as_str().unwrap()).unwrap();
            let done = match op {
                "site-domain-add" => d.add(("ada", "aa"), p["site"].as_str().unwrap(), &domain(), &["sites.example"], &limits, 1_000),
                "site-domain-remove" => d.remove("ada", &domain(), 1_000),
                _ => Ok(()),
            };
            done.map_err(|e| format!("no-domain: {e}"))?;
            let key = ed25519_dalek::SigningKey::from_bytes(&[3; 32]);
            Ok(d.of("ada", "domains.sites.example", &limits, &|w: &Word| w.sign(&key)))
        }
    }

    fn set(all: &[&str]) -> BTreeSet<String> {
        all.iter().map(|s| s.to_string()).collect()
    }
    fn add(d: &str) -> Wish {
        Wish { add: Some(d.into()), remove: None }
    }
    fn remove(d: &str) -> Wish {
        Wish { add: None, remove: Some(d.into()) }
    }

    #[test]
    fn a_site_shows_and_changes_its_own_domains_only() {
        let c = Made::default();
        let labels = set(&["shop--ada", "blog--ada"]);
        let on = |label: &str, w: &Wish| ask(&c, label, false, &labels, w);
        let v = on("shop--ada", &add("Example.com")).unwrap();
        let v = shown(v.as_ref(), "shop--ada");
        assert_eq!((&v["domains"][0]["domain"], &v["room"]), (&json!("example.com"), &json!(true)));
        assert_eq!(v["domains"][0]["proof"]["name"], "_commonty.example.com");
        assert!(v["domains"][0]["hosts"][0].get("word").is_none());
        let other = shown(on("blog--ada", &Wish::default()).unwrap().as_ref(), "blog--ada");
        assert_eq!(other["domains"], json!([]));

        // neither taken over nor removed from another repository
        assert!(on("blog--ada", &add("www.example.com")).unwrap_err().contains("shop--ada"));
        assert!(on("blog--ada", &remove("example.com")).unwrap_err().contains("shop--ada"));
        assert_eq!(on("blog--ada", &remove("example.org")).unwrap_err(), "this site has no such domain");
        // but one whose site is nowhere any more can be
        assert!(ask(&c, "blog--ada", false, &set(&["blog--ada"]), &add("example.com")).is_ok());

        assert_eq!(on("blog--ada", &add("a.sites.example")).unwrap_err(), "that domain is Commonty's own", "the reason without its code");
        assert!(on("blog--ada", &add("not a name")).is_err());
        assert!(ask(&c, "blog--ada", true, &labels, &add("example.org")).unwrap_err().contains("My hardware only"));
        let v = on("blog--ada", &add("example.org")).unwrap();
        assert_eq!(shown(v.as_ref(), "blog--ada")["room"], false);
        assert_eq!(shown(on("blog--ada", &remove("example.org")).unwrap().as_ref(), "blog--ada")["domains"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_domain_goes_with_its_site_and_only_by_the_record_that_says_so() {
        let c = Made::default();
        for (site, d) in [("shop--ada", "example.com"), ("blog--ada", "example.org")] {
            c.ask("site-domain-add", json!({ "domain": d, "site": site })).unwrap();
        }
        let now = || all(&c).unwrap().unwrap();
        let left = |v: &Value| of(v).map(|d| d["domain"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        // sites that did not read, and one taken down and made again
        assert_eq!(left(&let_go(&c, now(), &set(&[]), &set(&[])).unwrap()).len(), 2);
        assert_eq!(left(&let_go(&c, now(), &set(&["shop--ada"]), &set(&["shop--ada"])).unwrap()).len(), 2);
        assert_eq!(left(&let_go(&c, now(), &set(&["blog--ada"]), &set(&["shop--ada"])).unwrap()), ["example.org"]);
    }

    #[test]
    fn no_answer_is_said_and_no_domains_yet_is_not_an_error() {
        struct Closed;
        impl Controller for Closed {
            fn ask(&self, _: &str, _: Value) -> Result<Value, String> {
                Err("no-domains: sites have no domains of their own yet".into())
            }
        }
        let labels = set(&["shop--ada"]);
        assert_eq!(ask(&Closed, "shop--ada", false, &labels, &Wish::default()), Ok(None));
        assert_eq!(shown(None, "shop--ada")["open"], false);
        assert!(ask(&Closed, "shop--ada", false, &labels, &add("example.com")).is_err());
        let c = Made::default();
        c.away.set(true);
        assert_eq!(ask(&c, "shop--ada", false, &labels, &add("example.com")).unwrap_err(), "the control service did not answer");
        assert_eq!(*c.asked.borrow(), ["site-domains"], "nothing changed on a guess");
    }

    #[test]
    fn words_go_to_the_site_they_name() {
        let word = |n: u64| Word { name: "example.com".into(), owner: "aa".into(), site: "shop--ada".into(), number: n, to: None }.sign(&ed25519_dalek::SigningKey::from_bytes(&[3; 32]));
        let v = json!({ "domains": [
            { "site": "shop--ada", "hosts": [{ "word": word(1) }, { "word": null }] },
            { "site": "blog--ada", "hosts": [{ "word": null }] } ] });
        assert_eq!(words(&v), Words::from([("shop--ada".into(), vec![word(1)])]));
    }
}
