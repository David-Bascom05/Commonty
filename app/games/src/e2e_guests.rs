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
    // a member finds the games there are; a guest's window has no search
    crate::register();
    use commonty_app_device::find::{find, held_to, Asked};
    held_to(&ann, "games", "craft", &[]);
    assert!(find(&gus, Asked { app: "games".into(), words: "craft".into(), by: "t".into(), turn: 1, ..Asked::default() }).unwrap().hits.is_empty());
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
    assert!(after["guests"].as_array().unwrap().is_empty());
    let held = ann.privnet.held().unwrap();
    let g = commonty_network::book::Records::guests(held.as_ref());
    assert!(!commonty_accounts_guests::reach(&g, &gus_key, &commonty_accounts_guests::game_thing(&ann_key, "craft")));
}
