//! A link from the app to a stranger's browser, for the tests of every app that
//! makes them: a users service, two boxes, the door's own program and two
//! devices of one person.
use super::*;
use crate::links::Action;
use crate::signin::stand_in;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_links::link::Link;
use commonty_links::seal::{sealed_len, List, Sealed, WHOLE};
use commonty_links_boxes::serving;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub fn ask(d: &Device, action: Value) -> Value {
    d.links(&serde_json::from_value::<Action>(action).unwrap()).unwrap()
}

pub fn put(d: &Device, name: &str, bytes: &[u8]) {
    d.with_client_mut(|c| c.put(name, bytes).map(|_| ()).map_err(|e| e.to_string())).unwrap();
}

pub fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let began = Instant::now();
    let end = began + Duration::from_secs(75);
    loop {
        if let Some(t) = f() {
            eprintln!("{what}: after {:?}", began.elapsed());
            return t;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub fn link(d: &Device, id: &str) -> Option<Value> {
    ask(d, json!({ "do": "list" }))["links"].as_array().unwrap().iter().find(|l| l["id"] == id).cloned()
}

pub fn ready(d: &Device, id: &str) -> Value {
    until("ready", || {
        let l = link(d, id).unwrap();
        if l["state"] != "ready" { d.links_now(); }
        (l["state"] == "ready").then_some(l)
    })
}

/// A stranger's browser: what there is, by name (a smaller part of it by
/// `name#part`), or the door's refusal
pub fn opened(site: &str, address: &str, password: Option<&str>) -> Result<(List, BTreeMap<String, Vec<u8>>), u16> {
    opened_as(site, address, password, &|| {})
}

/// `meanwhile`: what the app's own clock does
pub fn opened_as(site: &str, address: &str, password: Option<&str>, meanwhile: &dyn Fn()) -> Result<(List, BTreeMap<String, Vec<u8>>), u16> {
    let agent = ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
    let opening = hex::encode(Link::new().unwrap().id());
    let keys = Link::read(address).unwrap().keys(password);
    let end = Instant::now() + Duration::from_secs(75);
    let get = |pack: &str, from: u64, to: u64| loop {
        assert!(Instant::now() < end, "the door says: later");
        let mut r = agent.get(format!("{site}/v1/packs/{}/{pack}?from={from}&to={to}", hex::encode(keys.id)));
        if let Some(p) = keys.proof {
            r = r.header("link-proof", hex::encode(p));
        }
        let mut r = r.header("link-opening", &opening).header("cf-connecting-ip", "192.0.2.7").call().unwrap();
        match r.status().as_u16() {
            200 => return Ok((r.headers()["link-length"].to_str().unwrap().parse::<u64>().unwrap(), r.body_mut().with_config().limit(1 << 26).read_to_vec().unwrap())),
            429 | 503 => {
                std::thread::sleep(Duration::from_millis(200));
                meanwhile();
            }
            other => return Err(other),
        }
    };
    let (len, _) = get("list", 0, 4096)?;
    let list = List::open(&get("list", 0, len)?.1, &keys).unwrap();
    let mut files = BTreeMap::new();
    for i in &list.items {
        for (what, part) in &i.parts {
            let name = if what == WHOLE { i.name.clone() } else { format!("{}#{what}", i.name) };
            files.insert(name, part_of(&get, part)?);
        }
    }
    Ok((list, files))
}

/// Adds a file as the page does.
pub fn add_to(w: &LinkWorld, address: &str, name: &str, data: &[u8]) -> u16 {
    let keys = Link::read(address).unwrap().keys(None);
    let (list, _) = opened(w.site, address, None).unwrap();
    let Some(adds) = list.adds else { return 0 };
    let sealed = commonty_links::added::seal_added(&adds, &keys.id, name, &mut &data[..]).unwrap();
    add_sealed(w, &keys.id, &sealed)
}

pub fn add_sealed(w: &LinkWorld, id: &[u8; 32], sealed: &[u8]) -> u16 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    let agent = ureq::Agent::config_builder().http_status_as_error(false).build().new_agent();
    let to = format!("{}/v1/added/{}/{:064x}?at=0&of={}", w.site, hex::encode(id), N.fetch_add(1, Ordering::SeqCst), sealed.len());
    until("the box answers", || {
        let status = agent.put(&to).header("cf-connecting-ip", "192.0.2.7").send(sealed).unwrap().status().as_u16();
        (status != 429).then_some(status)
    })
}

/// The phone has the links and, once it asked and was answered, their keys.
pub fn known_to_both(w: &LinkWorld, id: &str) {
    sync(&w.ann);
    sync(&w.phone);
    until("the phone has the keys", || {
        let got = w.phone.test_link_pack(id, 0);
        let _ = w.ann.test_link_pack(id, 0);
        got.ok()
    });
}

type Get<'a> = &'a dyn Fn(&str, u64, u64) -> Result<(u64, Vec<u8>), u16>;

fn part_of(get: Get, part: &Sealed) -> Result<Vec<u8>, u16> {
    let (mut at, end, mut sealed) = (part.at, part.at + sealed_len(part.size), Vec::new());
    while at < end {
        let to = (at + (4 << 20)).min(end);
        sealed.extend(get(&part.pack.to_string(), at, to)?.1);
        at = to;
    }
    Ok(part.open_all(&sealed).unwrap().to_vec())
}

// one at a time: the links site is one for the whole process
static ONE: Mutex<()> = Mutex::new(());

pub struct LinkWorld {
    pub ann: Device,
    pub phone: Device,
    /// Another member of the fleet, with one device, where one was asked for.
    pub other: Option<Device>,
    pub users: Users,
    pub site: &'static str,
    pub listen: std::net::SocketAddr,
    pub door: tokio::task::JoinHandle<Result<(), String>>,
    pub config: Box<dyn Fn() -> serving::Config>,
    pub url: String,
    pub rt: tokio::runtime::Runtime,
    pub tmp: tempfile::TempDir,
    pub _svc: Box<dyn std::any::Any>,
    pub _one: MutexGuard<'static, ()>,
}

/// What the app's sender does too: sent, and the other devices told.
pub fn sync(d: &Device) {
    d.with_client_mut(|c| c.sync().and_then(|_| c.send_catalog(c.writes().now().count)).map(|_| ()).map_err(|e| e.to_string())).unwrap();
}

/// A person with two devices, two boxes and the door's own program.
pub fn world() -> LinkWorld {
    world_with(None)
}

/// The same, and another member of that name.
pub fn world_with(other: Option<&str>) -> LinkWorld {
    let one = ONE.lock().unwrap_or_else(|p| p.into_inner());
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    users.set_names_key(Some(names_key));
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let way = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &way, None).unwrap();
    let device = |name: &str, boxes: &[BoxRec]| {
        let dir = tmp.path().join(name);
        Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Http::new(&url)), owner: Some(owner_key), admins: vec![admin_public.clone()], boxes: boxes.to_vec(),
            mail_url: None, mail_keys: vec![], names_key: Some(names_key), users_url: None, storage_url: None, storage_key: None,
            transport_relays: Vec::new(), domain: "commonty.org".into(),
        }, None, None)
    };
    let signed_up = |name: &str| {
        let d = device(name, &[]);
        let secret = new_secret().unwrap();
        users.invite(&david, &way, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        let recovery = d.test_sign_up(pin()).unwrap().recovery.unwrap();
        (d, recovery)
    };
    let (ann, recovery) = signed_up("ann");
    let other = other.map(|name| signed_up(name).0);
    let owners: Vec<_> = [&ann].into_iter().chain(&other).map(|d| d.test_storage_root()).collect();
    let boxes: Vec<BoxRec> = (1..=2u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box_of(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, &owners, gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    for d in [&ann].into_iter().chain(&other) {
        d.with_client_mut(|c| {
            for b in &boxes { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }

    // (known to the door as it starts: one that comes later is within a minute)
    sync(&ann);
    let phone = device("phone", &boxes);
    phone.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    phone.with_client_mut(|c| { phone.net.connect(c); Ok(()) }).unwrap();

    // the door's own program
    let page = tmp.path().join("page");
    std::fs::create_dir_all(&page).unwrap();
    std::fs::write(page.join("index.html"), "<script src=\"/_/site/page.js\"></script>").unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let site: &'static str = Box::leak(format!("http://{}", listener.local_addr().unwrap()).into_boxed_str());
    stand_in("linksUrl", site);
    let listen = listener.local_addr().unwrap();
    let (paths, state, cache): (Vec<_>, _, _) = (boxes.iter().map(|b| b.path.clone()).collect(), tmp.path().join("state"), tmp.path().join("cache"));
    let config = move || serving::Config {
        listen, users_url: String::new(), fleet: hex::encode(owner_key), names_key: hex::encode(names_key),
        admins: vec![admin_public.clone()], boxes: paths.clone(), state: state.clone(),
        cache: cache.clone(), cache_bytes: 64 << 20, added_bytes: 64 << 20, spare_bytes: 0, page: page.clone(), tunnelled: true,
    };
    let door = rt.spawn(serving::run(config(), Box::new(Http::new(&url)), listener));
    LinkWorld { ann, phone, other, users, site, listen, door, config: Box::new(config), url, rt, tmp, _svc: Box::new(svc), _one: one }
}
