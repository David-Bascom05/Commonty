//! Guests from end to end, headless (docs/design/games.md, Guests): the
//! users service's logic on this machine over HTTP, a member's app device
//! and a guest's. The member makes a link to her game server; the guest
//! signs up with it (a username, a display name, this device, no recovery
//! key) and holds the server, takes a second link to another, and leaves
//! it; a used link is refused in words; the member takes the guest off.
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_keystore::FileStore;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::Arc;
use zeroize::Zeroizing;

const PIN: &str = "654321";

fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(PIN.into()))
}

fn ask(d: &Device, v: Value) -> Result<Value, String> {
    d.guests(&v)
}

fn names(v: &Value, list: &str, field: &str) -> Vec<String> {
    v[list].as_array().unwrap().iter().map(|x| x[field].as_str().unwrap_or_default().to_string()).collect()
}

#[test]
fn a_guest_signs_up_by_link_joins_two_servers_leaves_one_and_is_taken_off() {
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = commonty_app_device::testing::ssh_key(tmp.path());
    let names_signer = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names_signer);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names_signer);
    let (addr, _svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let u = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    commonty_app_device::testing::first_invite(&u, &admin, Speaker::public(&first));
    u.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = u.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let device = |name: &str| {
        let dir = tmp.path().join(name);
        Device::with_parts(
            &dir,
            Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            Config {
                transport: Arc::new(Http::new(&url)),
                owner: Some(owner_key),
                admins: vec![admin_public.clone()],
                boxes: vec![],
                mail_url: None,
                mail_keys: vec![],
                names_key: Some(names_key),
                users_url: None,
                storage_url: None,
                storage_key: None,
                transport_relays: Vec::new(),
                domain: "commonty.org".into(),
            },
            None,
            None,
        )
    };
    let ann = device("ann");
    let secret = new_secret().unwrap();
    u.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    ann.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: "ann".into() }).unwrap();
    ann.test_sign_up(pin()).unwrap();
    let ann_key = ann.account_key().unwrap();

    // ann's link to her server craft: one line, the fleet's domain, a code
    // after the '#' that no browser sends
    let made = ask(&ann, json!({ "do": "invite", "name": "craft" })).unwrap();
    let link = made["link"].as_str().unwrap().to_string();
    assert!(link.starts_with("https://commonty.org/guest#"), "{link}");
    assert!(!link.contains(' ') && link.len() < 80, "{link}");

    // gus opens it: the username, then a display name and this device
    let gus = device("gus");
    gus.sign_in(&SignIn::Hold { invite: link.clone(), name: "gus".into() }).unwrap();
    let done = gus.sign_in(&SignIn::Guest { display: "Gus".into(), pin: pin() }).unwrap();
    assert!(done.done && done.recovery.is_none(), "no recovery key for a guest");
    let st = gus.status();
    assert!(st.guest && st.unlocked);
    assert_eq!(st.apps, ["games"]);
    let mine = ask(&gus, json!({ "do": "servers" })).unwrap();
    assert_eq!(names(&mine, "servers", "address"), ["craft.ann.internal"]);
    assert_eq!(names(&mine, "servers", "owner"), ["ann"]);
    // a normal username: in the members' namespace, found by name
    assert!(gus.fresh_state().unwrap().account_named("gus").is_some());

    // the link worked once: another device is told so, in words
    let late = device("late");
    let e = late.sign_in(&SignIn::Hold { invite: link.clone(), name: "late".into() }).unwrap_err();
    assert_eq!(e, commonty_app_device::guest_words::LINK_GONE);
    // and so is gus, opening it again
    assert_eq!(ask(&gus, json!({ "do": "open", "link": link })).unwrap_err(), commonty_app_device::guest_words::LINK_GONE);

    // ann sees gus among craft's guests, with his display name
    let l = ask(&ann, json!({ "do": "list", "name": "craft" })).unwrap();
    assert_eq!(names(&l, "guests", "name"), ["Gus"]);
    assert_eq!(names(&l, "guests", "username"), ["gus"]);

    // a second link, to arena: gus is a guest already, so only the server is added
    let arena = ask(&ann, json!({ "do": "invite", "name": "arena" })).unwrap()["link"].as_str().unwrap().to_string();
    let both = ask(&gus, json!({ "do": "open", "link": arena })).unwrap();
    let mut addrs = names(&both, "servers", "address");
    addrs.sort();
    assert_eq!(addrs, ["arena.ann.internal", "craft.ann.internal"]);
    // a member opening a guest link is pointed elsewhere
    let third = ask(&ann, json!({ "do": "invite", "name": "arena" })).unwrap()["link"].as_str().unwrap().to_string();
    assert!(ask(&ann, json!({ "do": "open", "link": third })).is_err());
    // a guest invites nobody
    assert!(ask(&gus, json!({ "do": "invite", "name": "mine" })).is_err());

    // gus leaves arena
    let left = ask(&gus, json!({ "do": "leave", "thing": commonty_accounts_guests::game_thing(&ann_key, "arena") })).unwrap();
    assert_eq!(names(&left, "servers", "address"), ["craft.ann.internal"]);

    // ann takes gus off craft: from that step the ledger no longer holds him
    let gus_key = gus.account_key().unwrap();
    let after = ask(&ann, json!({ "do": "revoke", "name": "craft", "guest": hex::encode(gus_key) })).unwrap();
    // no box has heard: the page says so, also at the next start, and he is no guest here
    let leaving = |v: &Value| v["guests"].as_array().unwrap().iter().map(|g| (g["name"].clone(), g["username"].clone(), g["leaving"].clone())).collect::<Vec<_>>();
    let still = vec![(json!("Gus"), json!("gus"), json!(true))];
    assert_eq!(leaving(&after), still);
    drop(ann);
    let ann = device("ann");
    ann.unlock(Some(PIN)).unwrap();
    assert_eq!(leaving(&ask(&ann, json!({ "do": "told", "name": "craft" })).unwrap()), still);
    assert!(leaving(&ask(&ann, json!({ "do": "told", "name": "arena" })).unwrap()).is_empty());
    let held = ann.privnet.held().unwrap();
    let g = commonty_network::book::Records::guests(held.as_ref());
    assert!(!commonty_accounts_guests::reach(&g, &gus_key, &commonty_accounts_guests::game_thing(&ann_key, "craft")));
    // invited again before the box heard: a guest as any other
    let again = ask(&ann, json!({ "do": "invite", "name": "craft" })).unwrap()["link"].as_str().unwrap().to_string();
    ask(&gus, json!({ "do": "open", "link": again })).unwrap();
    let l = ask(&ann, json!({ "do": "list", "name": "craft" })).unwrap();
    assert_eq!(leaving(&l), vec![(json!("Gus"), json!("gus"), Value::Null)]);
}

/// A box behind the storage Worker's relay, on this machine: it answers what
/// a guest's device sends to `/relay/send/<its key>`, while `up`
struct ABox {
    url: String,
    keeper: Arc<commonty_network::kept::Keeper>,
    up: Arc<std::sync::atomic::AtomicBool>,
    asked: Arc<std::sync::atomic::AtomicUsize>,
    _dir: tempfile::TempDir,
}

fn a_box(key: &SigningKey, signers: commonty_network::kept::Signers) -> ABox {
    use commonty_storage_net::{disks::DiskServers, feed::BoxGate, my_servers::MyServers, reach::Book, relay_gate::BoxGuests, server::PieceServer};
    use std::io::{Read, Write};
    use std::sync::atomic::Ordering::SeqCst;
    let keeper = Arc::new(commonty_network::kept::Keeper::new(signers, None));
    let dir = tempfile::tempdir().unwrap();
    let disk = Arc::new(commonty_storage::boxes::DirStore::create(dir.path()).unwrap());
    let pieces = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 20));
    let feed = commonty_feed::Hub::new(commonty_transport::NodeKey(Speaker::public(key)), Arc::new(BoxGate { servers: vec![pieces] }), None, None);
    feed.set_carry(keeper.clone());
    let server = DiskServers::new(key.clone(), vec![], vec![]);
    server.set_my_servers(Arc::new(MyServers { guests: BoxGuests { keeper: keeper.clone(), feed }, book: Box::new(Book::default) }));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (up, asked) = (Arc::new(std::sync::atomic::AtomicBool::new(true)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    let (on, count, mine) = (up.clone(), asked.clone(), format!("post /relay/send/{} ", hex::encode(Speaker::public(key))));
    std::thread::spawn(move || {
        for c in listener.incoming() {
            let Ok(mut c) = c else { return };
            let _ = c.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let (mut got, mut b) = (Vec::new(), [0u8; 65536]);
            let (head, body) = loop {
                let n = c.read(&mut b).unwrap_or(0);
                got.extend_from_slice(&b[..n]);
                let end = got.windows(4).position(|x| x == b"\r\n\r\n");
                let head = String::from_utf8_lossy(&got[..end.unwrap_or(0)]).to_lowercase();
                let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                match end {
                    Some(e) if got.len() >= e + 4 + len => break (head, got[e + 4..].to_vec()),
                    _ if n == 0 => break (String::new(), vec![]),
                    _ => {}
                }
            };
            let (code, a) = if on.load(SeqCst) && head.starts_with(&mine) {
                count.fetch_add(1, SeqCst);
                ("200 OK", commonty_storage_net::disks::Handle::handle(&server, &body))
            } else {
                ("503 Service Unavailable", vec![])
            };
            let _ = c.write_all(format!("HTTP/1.1 {code}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", a.len()).as_bytes());
            let _ = c.write_all(&a);
        }
    });
    ABox { url, keeper, up, asked, _dir: dir }
}

fn until(what: &str, f: impl Fn() -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !f() {
        assert!(std::time::Instant::now() < end, "not in 30 s: {what}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

// The guest's app hears from a box which servers it is on, and is on their
// network: after the invite, at its next start with no box answering, and
// no longer once the owner has taken the guest off
#[test]
fn a_guests_app_is_on_its_servers_network_and_off_it_again() {
    use commonty_network::kept::{self, Rec, Signers};
    use std::sync::atomic::Ordering::SeqCst;
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = commonty_app_device::testing::ssh_key(tmp.path());
    let (names_signer, control, box_key) = (SigningKey::from_bytes(&[77; 32]), SigningKey::from_bytes(&[90; 32]), SigningKey::from_bytes(&[50; 32]));
    let names_key = Speaker::public(&names_signer);
    commonty_app_device::signin::stand_in("controlKey", Box::leak(hex::encode(Speaker::public(&control)).into_boxed_str()));
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names_signer);
    let (addr, _svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let u = Users::http(&url, owner_key, vec![admin_public.clone()]);
    u.set_names_key(Some(names_key));
    let first = invite_key(&new_secret().unwrap());
    commonty_app_device::testing::first_invite(&u, &admin, Speaker::public(&first));
    u.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = u.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let b = a_box(&box_key, Signers { owner: owner_key, admins: vec![admin_public.clone()], names: names_key, controller: Speaker::public(&control) });
    let me = Speaker::public(&box_key);
    let device = |name: &str| {
        let dir = tmp.path().join(name);
        Device::with_parts(
            &dir,
            Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            Config {
                transport: Arc::new(Http::new(&url)),
                owner: Some(owner_key),
                admins: vec![admin_public.clone()],
                boxes: vec![commonty_storage::catalog::BoxRec {
                    place: commonty_storage_net::config::place_id(&me),
                    path: commonty_storage_net::remote::spec(&me, &[commonty_storage_net::remote::Route::Relay(b.url.clone())]),
                    region: String::new(),
                    home: String::new(),
                    name: "box".into(),
                }],
                mail_url: None,
                mail_keys: vec![],
                names_key: Some(names_key),
                users_url: None,
                storage_url: Some(b.url.clone()),
                storage_key: Some([60; 32]),
                transport_relays: Vec::new(),
                domain: "commonty.org".into(),
            },
            None,
            None,
        )
    };
    let ann = device("ann");
    let secret = new_secret().unwrap();
    u.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    ann.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: "ann".into() }).unwrap();
    ann.test_sign_up(pin()).unwrap();
    let ann_key = ann.account_key().unwrap();
    let thing = commonty_accounts_guests::game_thing(&ann_key, "craft");
    let link = ask(&ann, json!({ "do": "invite", "name": "craft" })).unwrap()["link"].as_str().unwrap().to_string();
    let gus = device("gus");
    gus.sign_in(&SignIn::Hold { invite: link, name: "gus".into() }).unwrap();
    gus.sign_in(&SignIn::Guest { display: "Gus".into(), pin: pin() }).unwrap();
    let gus_key = gus.account_key().unwrap();

    // the box holds the log, ann's chain and where craft runs; gus's grant
    // comes with his own ask
    u.state().unwrap();
    let mut held = kept::log_records(&u.records(), u.signed_head());
    held.push(kept::chain_record(ann.read_copy().unwrap().account()));
    let p = commonty_network::book::Placement {
        owner: hex::encode(ann_key),
        name: "craft".into(),
        kind: "game-server".into(),
        carrier: hex::encode(me),
        thing: thing.clone(),
        until: commonty_app_device::device::now() + 3600,
        seq: 1,
        gone: false,
    };
    held.push(Rec::Placement(commonty_network::book::sign(&control, &p)).encode());
    b.keeper.take(&held, commonty_app_device::device::now());

    let on = |d: &Device| d.guest_list().first().is_some_and(|(_, m)| m.is_some());
    let networks = |d: &Device| d.privnet_keeper().unwrap().networks(commonty_app_device::device::now());
    gus.guest_ask_again(true);
    until("the box says where craft is", || on(&gus));
    let mine = ask(&gus, json!({ "do": "servers" })).unwrap();
    assert_eq!(names(&mine, "servers", "address"), ["craft.ann.internal"]);
    let nets = networks(&gus);
    assert_eq!(nets.len(), 1);
    let nodes: Vec<String> = nets[0].nodes.iter().map(|n| n.key()).collect();
    assert_eq!(nodes[0], "craft.ann");
    assert_eq!((nodes.len(), nets[0].nodes[0].carrier.0), (2, me));

    // the next start, with no box answering: there at once, kept from before
    b.up.store(false, SeqCst);
    drop(gus);
    let gus = device("gus");
    gus.unlock(Some(PIN)).unwrap();
    gus.guest_turn();
    assert!(on(&gus));
    assert_eq!(networks(&gus), nets);

    // ann takes gus off: his device holds no newer record, and the box says so
    ask(&ann, json!({ "do": "revoke", "name": "craft", "guest": hex::encode(gus_key) })).unwrap();
    let newer: Vec<Vec<u8>> = ann.privnet.held().unwrap().server_records(&gus_key).into_iter().map(|(.., r)| r).collect();
    assert_eq!(newer.len(), 1);
    b.keeper.take(&newer, commonty_app_device::device::now());
    let before = b.asked.load(SeqCst);
    b.up.store(true, SeqCst);
    // asks begun while the box was silent end first
    until("craft is off gus's list", || {
        gus.guest_ask_again(true);
        gus.guest_list().is_empty()
    });
    assert!(b.asked.load(SeqCst) > before);
    assert!(names(&ask(&gus, json!({ "do": "servers" })).unwrap(), "servers", "address").is_empty());
    assert!(networks(&gus).is_empty(), "off its network");
}
