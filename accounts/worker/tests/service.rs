use commonty_accounts_core::log::{Action, Entry, Key, Refused};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::service::{check_log, route, Failure, Route, Service};
use commonty_accounts_worker::wire::{request, signed_bytes, Kind, Record};
use ed25519_dalek::{Signer, SigningKey};
use proptest::prelude::*;

fn signing(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i + 1; 32])
}

fn public(i: u8) -> Key {
    signing(i).verifying_key().to_bytes()
}

const OWNER: u8 = 0;

fn body(owner: &Key, by: u8, seq: u64, action: Action) -> (Kind, Vec<u8>) {
    let e = Entry {
        signer: public(by),
        seq,
        action,
        at: 0,
    };
    let sig = signing(by).sign(&signed_bytes(owner, &e)).to_bytes();
    (
        Kind::of(&e.action),
        serde_json::to_vec(&request(&e, &sig)).unwrap(),
    )
}

fn name(s: &str) -> Name {
    Name::new(s.as_bytes()).unwrap()
}

fn submit(s: &mut Service, by: u8, seq: u64, action: Action) -> Result<Record, Failure> {
    let (k, b) = body(&public(OWNER), by, seq, action);
    s.submit(k, &b, 0)
}

#[test]
fn signed_requests_build_a_checkable_log() {
    let owner = public(OWNER);
    let mut s = Service::new(owner);
    submit(&mut s, OWNER, 1, Action::Claim(name("david"))).unwrap();
    submit(&mut s, OWNER, 2, Action::Invite(public(1))).unwrap();
    submit(&mut s, 1, 1, Action::Claim(name("ann"))).unwrap();
    assert_eq!(
        submit(&mut s, 2, 1, Action::Claim(name("bob"))),
        Err(Failure::Refused(Refused::NotInvited))
    );
    // a member asks; only an admin's invite counts
    submit(&mut s, 1, 2, Action::RequestInvite(public(2))).unwrap();
    assert_eq!(
        submit(&mut s, 1, 3, Action::Invite(public(2))),
        Err(Failure::Refused(Refused::NotAdmin))
    );
    submit(&mut s, OWNER, 3, Action::ProposeAdmin(public(1))).unwrap();
    assert_eq!(
        submit(&mut s, 1, 4, Action::ApproveAdmin(public(1))),
        Err(Failure::Refused(Refused::NotOwner))
    );
    submit(&mut s, OWNER, 4, Action::ApproveAdmin(public(1))).unwrap();
    submit(&mut s, 1, 5, Action::Invite(public(2))).unwrap();
    submit(&mut s, 2, 1, Action::Claim(name("bob"))).unwrap();
    submit(&mut s, 1, 6, Action::Rename(name("anna"))).unwrap();
    assert_eq!(
        submit(&mut s, 2, 2, Action::Rename(name("ann"))),
        Err(Failure::Refused(Refused::NameHeld))
    );
    // an admin declines a request; the Worker's time stamp is in the chain
    submit(&mut s, 1, 7, Action::RequestInvite(public(5))).unwrap();
    submit(&mut s, OWNER, 5, Action::DeclineRequest(public(5))).unwrap();
    assert_eq!(s.len(), 11);

    let page = s.page(0, 100);
    let json = serde_json::to_string(&page).unwrap();
    let records: Vec<Record> = page.entries.to_vec();
    let names = check_log(owner, &records).unwrap();
    assert_eq!(names.accounts.len(), 3);
    assert!(json.contains("\"head\""));

    // the object restarts from storage and carries on where it was
    let mut again = Service::restore(owner, records.clone()).unwrap();
    assert_eq!(again.head(), s.head());
    submit(&mut again, 2, 2, Action::Rename(name("bobby"))).unwrap();

    // a Worker that rewrites, drops or reorders records is caught by clients
    let mut tampered = records.clone();
    tampered[2].signed.name = Some("anne".into());
    assert!(check_log(owner, &tampered).is_err());
    let mut retimed = records.clone();
    retimed[3].at += 1;
    assert!(check_log(owner, &retimed).is_err());
    let mut dropped = records.clone();
    dropped.remove(1);
    assert!(check_log(owner, &dropped).is_err());
    let mut swapped = records.clone();
    swapped.swap(3, 4);
    assert!(check_log(owner, &swapped).is_err());
    // another fleet's owner key: nothing verifies
    assert!(check_log(public(9), &records).is_err());
}

#[test]
fn replays_and_forgeries_are_refused() {
    let owner = public(OWNER);
    let mut s = Service::new(owner);
    let (k, claim) = body(&owner, OWNER, 1, Action::Claim(name("david")));
    s.submit(k, &claim, 0).unwrap();
    // the same signed request again
    assert_eq!(
        s.submit(k, &claim, 0),
        Err(Failure::Refused(Refused::Replayed))
    );
    // signed by someone else than it says
    let e = Entry {
        signer: owner,
        seq: 2,
        action: Action::Invite(public(3)),
        at: 0,
    };
    let sig = signing(3).sign(&signed_bytes(&owner, &e)).to_bytes();
    let forged = serde_json::to_vec(&request(&e, &sig)).unwrap();
    assert_eq!(
        s.submit(Kind::Invite, &forged, 0),
        Err(Failure::BadSignature)
    );
    // signed for another fleet
    let (k, other) = body(&public(9), OWNER, 2, Action::Invite(public(3)));
    assert_eq!(s.submit(k, &other, 0), Err(Failure::BadSignature));
    // sent to the wrong endpoint
    let (_, invite) = body(&owner, OWNER, 2, Action::Invite(public(3)));
    assert!(matches!(
        s.submit(Kind::ProposeAdmin, &invite, 0),
        Err(Failure::Malformed(_))
    ));
    // an unchecked name never gets in
    let bad = br#"{"action":"claim","signer":"00","seq":1,"name":"Admin/../x","signature":"00"}"#;
    assert!(matches!(
        s.submit(Kind::Claim, bad, 0),
        Err(Failure::Malformed(_))
    ));
    assert_eq!(s.len(), 1);
}

#[test]
fn routes() {
    assert_eq!(route("POST", "/v1/claim", None), Route::Submit(Kind::Claim));
    assert_eq!(
        route("POST", "/v1/request-invite", None),
        Route::Submit(Kind::RequestInvite)
    );
    assert_eq!(route("GET", "/v1/claim", None), Route::Method);
    assert_eq!(
        route("GET", "/v1/log", Some("from=3&limit=9999")),
        Route::Log {
            from: 3,
            limit: 500
        }
    );
    assert_eq!(route("GET", "/v2/log", None), Route::NotFound);
}

// the request the free plan's 10 ms has to cover: one signature check, one
// core check against a log of thousands of accounts, one hash
#[test]
fn a_request_is_cheap() {
    let owner = public(OWNER);
    let mut s = Service::new(owner);
    let keys: Vec<SigningKey> = (0..300u32)
        .map(|i| {
            let mut b = [7u8; 32];
            b[..4].copy_from_slice(&i.to_be_bytes());
            SigningKey::from_bytes(&b)
        })
        .collect();
    let mut oseq = 0;
    for (i, k) in keys.iter().enumerate() {
        oseq += 1;
        submit(
            &mut s,
            OWNER,
            oseq,
            Action::Invite(k.verifying_key().to_bytes()),
        )
        .unwrap();
        let e = Entry {
            signer: k.verifying_key().to_bytes(),
            seq: 1,
            action: Action::Claim(name(&format!("user-{i}"))),
            at: 0,
        };
        let sig = k.sign(&signed_bytes(&owner, &e)).to_bytes();
        s.submit(
            Kind::Claim,
            &serde_json::to_vec(&request(&e, &sig)).unwrap(),
            0,
        )
        .unwrap();
    }
    let k = &keys[0];
    let e = Entry {
        signer: k.verifying_key().to_bytes(),
        seq: 2,
        action: Action::Rename(name("user-new")),
        at: 0,
    };
    let sig = k.sign(&signed_bytes(&owner, &e)).to_bytes();
    let b = serde_json::to_vec(&request(&e, &sig)).unwrap();
    let t = std::time::Instant::now();
    for _ in 0..20 {
        s.prepare(Kind::Rename, &b, 0).unwrap();
    }
    let each = t.elapsed() / 20;
    // native, debug-ish build: generous next to wasm's cost, still well under 10 ms
    assert!(each.as_millis() < 5, "{each:?}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    // whatever order the Worker takes signed requests in, and whatever it
    // drops or repeats, the log it can show holds each name once and every
    // change is signed by its account's key
    #[test]
    fn any_delivery_order(order in prop::collection::vec(0usize..8, 1..30)) {
        let owner = public(OWNER);
        let made = [
            body(&owner, OWNER, 1, Action::Claim(name("david"))),
            body(&owner, OWNER, 2, Action::Invite(public(1))),
            body(&owner, OWNER, 3, Action::Invite(public(2))),
            body(&owner, 1, 1, Action::Claim(name("ann"))),
            body(&owner, 2, 1, Action::Claim(name("ann"))),
            body(&owner, 2, 2, Action::Claim(name("bob"))),
            body(&owner, 1, 2, Action::Rename(name("bob"))),
            body(&owner, 2, 3, Action::Rename(name("ann"))),
        ];
        let mut s = Service::new(owner);
        for i in order {
            let _ = s.submit(made[i].0, &made[i].1, 0);
        }
        let records = s.page(0, 500).entries.to_vec();
        let names = check_log(owner, &records).unwrap();
        let mut held: Vec<Vec<u8>> = vec![];
        for a in &names.accounts {
            for n in std::iter::once(&a.name).chain(a.old.iter()) {
                prop_assert!(!held.contains(&n.bytes().to_vec()));
                held.push(n.bytes().to_vec());
            }
        }
        prop_assert!(names.accounts.len() <= 3);
    }
}

#[test]
fn heartbeats() {
    let owner = public(OWNER);
    let mut s = Service::new(owner);
    let (k, b) = body(&owner, OWNER, 1, Action::Claim(name("david")));
    s.submit(k, &b, 1000).unwrap();
    let (k, b) = body(&owner, OWNER, 2, Action::Heartbeat);
    assert_eq!(
        s.submit(k, &b, 2000),
        Err(Failure::Refused(Refused::TooSoon))
    );
    s.submit(k, &b, 1000 + 86400).unwrap();
    assert_eq!(s.names().accounts[0].seen, 1000 + 86400);
    let records = s.page(0, 10).entries.to_vec();
    assert!(check_log(owner, &records).is_ok());
}
