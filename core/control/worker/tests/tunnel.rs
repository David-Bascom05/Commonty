//! The controller's calls for the sites' tunnel (tunnel.rs), asked of a
//! stand-in that answers as Cloudflare's API does: its shapes and refusals are
//! those of its own library (npm `cloudflare` 7.5.0). Nothing here reaches it.
use commonty_control_worker::doors::{Did, Doors, Sites, Step, Tunnel};
use commonty_control_worker::names::{Say, MOST};
use commonty_control_worker::tunnel::{refused, Api, Tunnels};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;

#[derive(Default)]
struct Stand {
    tunnels: BTreeMap<String, Value>,
    configured: BTreeMap<String, Value>,
    /// boxes connected, by tunnel, with how many connections each has
    on: BTreeMap<String, Vec<u64>>,
    records: BTreeMap<String, Value>,
    /// what is refused: the start of "METHOD path", with a code and words
    refuse: Vec<(&'static str, u64, &'static str)>,
    asked: Vec<String>,
    last: u64,
}
struct Cloudflare(RefCell<Stand>);

const ACCOUNT: &str = "699d98642c564d2e855e9661899b7252";
const ZONE: &str = "023e105f4ecef8ad9ca31a8372d0c353";

fn no(code: u64, message: &str) -> Value {
    json!({ "success": false, "errors": [{ "code": code, "message": message }], "messages": [], "result": null })
}
fn yes(result: Value) -> Value {
    json!({ "success": true, "errors": [], "messages": [], "result": result })
}

impl Stand {
    fn new_id(&mut self) -> String {
        self.last += 1;
        format!("{:08x}-a4ef-4643-bbbc-4a0ed4fc8415", self.last)
    }
    fn answer(&mut self, method: &str, path: &str, body: Option<Value>) -> Value {
        if let Some((_, code, why)) = self.refuse.iter().find(|r| format!("{method} {path}").contains(r.0)) {
            return no(*code, why);
        }
        let (at, query) = path.split_once('?').unwrap_or((path, ""));
        let asked = |k: &str| query.split('&').find_map(|p| p.split_once('=').filter(|p| p.0 == k)).map(|p| p.1.to_string());
        let parts: Vec<&str> = at.split('/').collect();
        match (method, &parts[..]) {
            ("GET", ["accounts", ACCOUNT, "cfd_tunnel"]) => {
                yes(self.tunnels.values().filter(|t| asked("name").is_none_or(|n| t["name"] == n)).cloned().collect())
            }
            ("POST", ["accounts", ACCOUNT, "cfd_tunnel"]) => {
                let (body, id) = (body.unwrap(), self.new_id());
                assert_eq!(body["config_src"], "cloudflare");
                if self.tunnels.values().any(|t| t["name"] == body["name"]) {
                    return no(1013, "You already have a tunnel with this name");
                }
                let t = json!({ "id": id, "name": body["name"], "account_tag": ACCOUNT, "deleted_at": null, "connections": [], "status": "inactive" });
                self.tunnels.insert(id, t.clone());
                yes(t)
            }
            ("PUT", ["accounts", ACCOUNT, "cfd_tunnel", id, "configurations"]) if self.tunnels.contains_key(*id) => {
                let body = body.unwrap();
                let rules = body["config"]["ingress"].as_array().unwrap();
                // the last rule takes every name, or the tunnel does not start
                assert!(rules.last().unwrap().get("hostname").is_none());
                self.configured.insert(id.to_string(), body.clone());
                yes(json!({ "tunnel_id": id, "version": 1, "config": body["config"] }))
            }
            ("GET", ["accounts", ACCOUNT, "cfd_tunnel", id, "connections"]) if self.tunnels.contains_key(*id) => {
                let boxes = self.on.get(*id).cloned().unwrap_or_default();
                yes(boxes.iter().map(|n| json!({ "id": "1bedc50d", "version": "2026.12.0", "conns": (0..*n).map(|c| json!({ "colo_name": format!("dfw0{c}") })).collect::<Vec<_>>() })).collect())
            }
            ("DELETE", ["accounts", ACCOUNT, "cfd_tunnel", id, "connections"]) if self.tunnels.contains_key(*id) => {
                self.on.remove(*id);
                yes(Value::Null)
            }
            ("DELETE", ["accounts", ACCOUNT, "cfd_tunnel", id]) if self.tunnels.contains_key(*id) => {
                if self.on.get(*id).is_some_and(|b| !b.is_empty()) {
                    return no(1022, "This tunnel has active connections");
                }
                yes(self.tunnels.remove(*id).unwrap())
            }
            ("GET", ["zones", ZONE, "dns_records"]) => {
                yes(self.records.values().filter(|r| asked("name.exact").is_none_or(|n| r["name"] == n)).cloned().collect())
            }
            ("POST", ["zones", ZONE, "dns_records"]) => {
                let (mut r, id) = (body.unwrap(), self.new_id());
                if self.records.values().any(|o| o["name"] == r["name"]) {
                    return no(81053, "An A, AAAA, or CNAME record with that host already exists.");
                }
                r["id"] = json!(id);
                self.records.insert(id, r.clone());
                yes(r)
            }
            ("DELETE", ["zones", ZONE, "dns_records", id]) if self.records.contains_key(*id) => {
                self.records.remove(*id);
                yes(json!({ "id": id }))
            }
            ("PUT", ["zones", ZONE, "dns_records", id]) if self.records.contains_key(*id) => {
                let mut r = body.unwrap();
                r["id"] = json!(id);
                self.records.insert(id.to_string(), r.clone());
                yes(r)
            }
            _ => no(7003, "Could not route to that, perhaps your object identifier is invalid?"),
        }
    }
}
impl Api for Cloudflare {
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let mut s = self.0.borrow_mut();
        s.asked.push(format!("{method} {path}"));
        let answer = s.answer(method, path, body);
        if answer["success"] == true { Ok(answer) } else { Err(refused(path, &answer)) }
    }
}

struct World {
    cloud: Cloudflare,
    sites: Sites,
    doors: Doors,
}
impl World {
    fn new() -> World {
        World::under(Sites { domain: "sites.example".into(), zone: ZONE.into(), ..Default::default() })
    }
    fn under(sites: Sites) -> World {
        World { cloud: Cloudflare(RefCell::default()), sites, doors: Doors::default() }
    }
    fn run(&mut self, step: &Step) -> Result<Did, String> {
        block_on(self.tunnels().run(step))
    }
    fn tunnels(&self) -> Tunnels<'_, Cloudflare> {
        Tunnels { api: &self.cloud, account: ACCOUNT, sites: &self.sites, ours: self.doors.ours() }
    }
    /// All that is due of sites' names, as the controller's alarm does it
    fn names(&mut self, now: u64) {
        let live = self.doors.live_id().to_string();
        while let Some(step) = self.doors.names.due(&live, now) {
            let came = block_on(self.tunnels().name(&step, &live));
            self.doors.names.did(&step, &live, came, now);
        }
    }
    fn say(&mut self, sites: Value) -> Result<(), String> {
        self.doors.names.say(&serde_json::from_value::<Say>(json!({ "sites": sites })).unwrap(), "david")
    }
    /// A step done and written down, as the controller does it
    fn step(&mut self, step: Step, now: u64) -> Option<Step> {
        let did = self.run(&step).unwrap();
        self.doors.did(&step, did, 1, now)
    }
    fn record(&self, name: &str) -> Option<Value> {
        self.cloud.0.borrow().records.values().find(|r| r["name"] == name).cloned()
    }
    fn put(&self, kind: &str, name: &str, content: &str) {
        let r = json!({ "type": kind, "name": name, "content": content, "proxied": false });
        self.cloud.0.borrow_mut().answer("POST", &format!("zones/{ZONE}/dns_records"), Some(r));
    }
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[test]
fn a_tunnel_is_made_the_name_goes_over_and_the_next_takes_its_place() {
    let mut w = World::new();
    w.put("A", "git.commonty.org", "192.0.2.1");
    assert_eq!(w.step(Step::Make(1), 100), None);
    let first = w.doors.tunnels[&1].id.clone();
    assert_eq!(w.cloud.0.borrow().configured[&first]["config"]["ingress"], json!([{ "service": "http://127.0.0.1:7498" }]));
    // nobody is on it: no name leads to it
    assert_eq!(w.step(Step::Count(1, first.clone()), 130), None);
    assert!(w.record("*.sites.example").is_none());
    // one box with four connections is one, and one with none is not there
    w.cloud.0.borrow_mut().on.insert(first.clone(), vec![4, 0]);
    assert_eq!(w.run(&Step::Count(1, first.clone())), Ok(Did::Counted(1)));
    let point = w.step(Step::Count(1, first.clone()), 160).unwrap();
    assert_eq!(point, Step::Point(1, first.clone()));
    w.step(point, 160);
    let r = w.record("*.sites.example").unwrap();
    assert_eq!((&r["type"], &r["content"], &r["proxied"]), (&json!("CNAME"), &json!(format!("{first}.cfargotunnel.com")), &json!(true)));

    // the next: the same record is changed, and the first goes though a box
    // is still connected to it
    w.step(Step::Make(2), 200);
    let second = w.doors.tunnels[&2].id.clone();
    w.step(Step::Point(2, second.clone()), 230);
    assert_eq!(w.record("*.sites.example").unwrap()["content"], format!("{second}.cfargotunnel.com"));
    w.step(Step::Drop(1, first.clone()), 300);
    let s = w.cloud.0.borrow();
    assert_eq!((s.tunnels.len(), s.records.len()), (1, 2));
    assert!(!s.tunnels.contains_key(&first));
}

#[test]
fn a_record_somebody_else_made_is_never_touched() {
    let old = [
        vec![("A", "192.0.2.7")],
        vec![("CNAME", "old.example.net")],
        // a tunnel, but not one of the controller's
        vec![("CNAME", "11111111-a4ef-4643-bbbc-4a0ed4fc8415.cfargotunnel.com")],
        vec![("TXT", "words")],
    ];
    for records in old {
        let mut w = World::new();
        records.iter().for_each(|(k, c)| w.put(k, "*.sites.example", c));
        let before = w.cloud.0.borrow().records.clone();
        // it stops before a box could get a key, and says why
        let why = w.run(&Step::Make(1)).unwrap_err();
        assert!(why.contains("*.sites.example") && why.contains(records[0].0) && why.contains("did not make"), "{why}");
        assert!(w.cloud.0.borrow().tunnels.is_empty());
        // and when one appears only after the tunnel was made
        w.doors.tunnels.insert(1, Tunnel { id: "t".into(), ..Default::default() });
        assert!(w.run(&Step::Point(1, "t".into())).is_err());
        assert_eq!(w.cloud.0.borrow().records, before);
        assert!(w.cloud.0.borrow().asked.iter().all(|a| a.starts_with("GET")), "{:?}", w.cloud.0.borrow().asked);
        // cleared up: it goes on by itself
        w.cloud.0.borrow_mut().records.clear();
        assert!(w.run(&Step::Make(1)).is_ok());
    }
}

#[test]
fn what_cloudflare_refuses_changes_nothing_here_and_is_said() {
    let cases = [
        ("GET zones/", 10000, "Authentication error"),
        ("POST accounts/", 10000, "Authentication error"),
        ("PUT accounts/", 1000, "internal error"),
    ];
    for (what, code, words) in cases {
        let mut w = World::new();
        w.cloud.0.borrow_mut().refuse.push((what, code, words));
        let why = w.run(&Step::Make(1)).unwrap_err();
        assert!(why.contains(&code.to_string()) && why.contains(words), "{why}");
        // tried again once it answers: a tunnel left half made is no hindrance
        w.cloud.0.borrow_mut().refuse.clear();
        w.step(Step::Make(1), 100);
        assert_eq!(w.cloud.0.borrow().tunnels.len(), 1);
        assert_eq!(w.cloud.0.borrow().configured.len(), if what.starts_with("PUT") { 1 } else { w.doors.tunnels.len() });
    }
    // the name not changed: the tunnel before stays the live one
    let mut w = World::new();
    w.step(Step::Make(1), 100);
    let id = w.doors.tunnels[&1].id.clone();
    w.cloud.0.borrow_mut().refuse.push(("POST zones/", 9109, "Unauthorized to access requested resource"));
    assert!(w.run(&Step::Point(1, id.clone())).unwrap_err().contains("9109"));
    assert_eq!(w.doors.live, 0);
    // connections that were not cut: it is not deleted, and tried again
    w.cloud.0.borrow_mut().on.insert(id.clone(), vec![4]);
    w.cloud.0.borrow_mut().refuse.push(("connections", 1000, "internal error"));
    assert!(w.run(&Step::Drop(1, id.clone())).unwrap_err().contains("1022"));
    w.cloud.0.borrow_mut().refuse.clear();
    assert_eq!(w.run(&Step::Drop(1, id)), Ok(Did::Done));
}

#[test]
fn a_refusal_names_no_key_and_is_not_endless() {
    let long = json!({ "errors": [{ "code": 1, "message": "x".repeat(5000) }] });
    let said = refused("accounts/a/cfd_tunnel?name=n", &long);
    assert!(said.len() < 400 && !said.contains("name=n"));
    assert!(refused("p", &Value::Null).contains("without a reason"));
}

/// A world under Commonty's own domain with the old system's wildcard there,
/// one box on the live tunnel.
fn shared() -> World {
    let mut w = World::under(Sites { domain: "commonty.org".into(), zone: ZONE.into(), owner_only: true, ..Default::default() });
    w.put("A", "*.commonty.org", "192.0.2.7");
    w.put("A", "git.commonty.org", "192.0.2.1");
    w.step(Step::Make(1), 100);
    let id = w.doors.live_id().to_string();
    assert_eq!(id, "");
    let id = w.doors.tunnels[&1].id.clone();
    w.step(Step::Point(1, id), 130);
    w
}

#[test]
fn under_commontys_own_domain_each_site_has_a_record_and_the_old_wildcard_stays() {
    let mut w = shared();
    let live = w.doors.live_id().to_string();
    w.say(json!({ "blog--david": ["blog--david", "pr-3--blog--david"], "shop--david": ["shop--david"] })).unwrap();
    w.names(200);
    for name in ["blog--david", "pr-3--blog--david", "shop--david"] {
        let r = w.record(&format!("{name}.commonty.org")).expect(name);
        assert_eq!((&r["content"], &r["proxied"]), (&json!(format!("{live}.cfargotunnel.com")), &json!(true)));
    }
    assert_eq!(w.doors.names.told(&live)["shop--david"], json!({ "works": true, "why": "" }));
    // nothing more is asked while nothing changes
    let asked = w.cloud.0.borrow().asked.len();
    w.say(json!({ "shop--david": ["shop--david"] })).unwrap();
    w.names(300);
    assert_eq!((w.cloud.0.borrow().asked.len(), w.doors.names.next(&live, 300)), (asked, None));

    // the pull request is closed and a site taken down: their records go
    w.say(json!({ "blog--david": ["blog--david"], "shop--david": [] })).unwrap();
    w.names(400);
    let names: Vec<String> = w.cloud.0.borrow().records.values().map(|r| r["name"].as_str().unwrap().into()).collect();
    assert_eq!(names, ["*.commonty.org", "git.commonty.org", "blog--david.commonty.org"]);
    assert_eq!(w.record("*.commonty.org").unwrap()["content"], "192.0.2.7");

    // a box is taken out: the first tunnel waits for the names to go over
    w.step(Step::Make(2), 1000);
    let second = w.doors.tunnels[&2].id.clone();
    w.step(Step::Point(2, second.clone()), 1030);
    let none = Default::default();
    assert_eq!(w.doors.due(&none, |_| true, 1200), None, "a name still leads to the first");
    w.names(1200);
    assert_eq!(w.record("blog--david.commonty.org").unwrap()["content"], format!("{second}.cfargotunnel.com"));
    assert_eq!(w.doors.due(&none, |_| true, 1200), Some(Step::Drop(1, live.clone())));
    // but one that cannot be changed holds nothing up for ever, and is still
    // known as the controller's own after the tunnel is gone
    w.doors.names.0.get_mut("blog--david").unwrap().at = Some(live.clone());
    assert_eq!(w.doors.due(&none, |_| true, 1200), None);
    assert_eq!(w.doors.due(&none, |_| true, 1030 + 600), Some(Step::Drop(1, live.clone())));
    w.doors.tunnels.remove(&1);
    assert!(w.doors.ours().contains(&live));
}

#[test]
fn a_site_takes_no_name_that_has_a_record_and_leaves_it_when_it_goes() {
    let mut w = shared();
    w.put("CNAME", "blog--david.commonty.org", "elsewhere.example.net");
    w.say(json!({ "blog--david": ["blog--david"], "shop--david": ["shop--david"] })).unwrap();
    w.names(200);
    let live = w.doors.live_id().to_string();
    // the other is up all the same, and this one says why it is not
    assert!(w.record("shop--david.commonty.org").is_some());
    let told = w.doors.names.told(&live);
    assert_eq!(told["blog--david"]["works"], false);
    assert!(told["blog--david"]["why"].as_str().unwrap().contains("did not make (CNAME)"), "{told}");
    assert!(w.doors.names.next(&live, 200).unwrap() >= 60, "not asked again and again");
    w.say(json!({ "blog--david": [] })).unwrap();
    w.names(200);
    assert_eq!(w.record("blog--david.commonty.org").unwrap()["content"], "elsewhere.example.net");
    assert!(!w.doors.names.0.contains_key("blog--david"));

    // Cloudflare out of order: tried again later, and right in the end
    w.cloud.0.borrow_mut().refuse.push(("DELETE zones/", 1000, "internal error"));
    w.say(json!({ "shop--david": [] })).unwrap();
    w.names(300);
    assert!(w.record("shop--david.commonty.org").is_some());
    // up again before it was gone: its record is taken up, not made twice
    w.say(json!({ "shop--david": ["shop--david"] })).unwrap();
    w.cloud.0.borrow_mut().refuse.clear();
    w.names(300);
    assert_eq!(w.doors.names.told(&live)["shop--david"]["works"], true);
}

#[test]
fn only_a_sites_own_names_can_be_asked_for() {
    let mut w = shared();
    for bad in [
        json!({ "git": ["git"] }),
        json!({ "blog--ravi": ["blog--ravi"] }),
        json!({ "login--david": ["login--david"] }),
        json!({ "blog--david": ["git"] }),
        json!({ "blog--david": ["shop--david"] }),
        json!({ "blog--david": ["pr-1--shop--david"] }),
        json!({ "pr-1--blog--david": ["pr-1--blog--david"] }),
        json!({ "blog--david": ["*"] }),
        json!({ "ok--david": ["ok--david"], "blog--david": ["blog--david.example"] }),
    ] {
        assert!(w.say(bad.clone()).is_err(), "{bad}");
        assert!(w.doors.names.is_empty());
    }
    let many: Vec<String> = (0..MOST as u32 + 1).map(|n| format!("pr-{n}--blog--david")).collect();
    assert!(w.say(json!({ "blog--david": many })).unwrap_err().contains("at most"));
}
