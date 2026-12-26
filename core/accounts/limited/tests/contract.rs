//! What commonty-accounts-limited promises: a key does only what it names, only
//! while it lasts, never what its maker may not; a cancelled or replaced key
//! does nothing; nothing widens a key; a checker without a fresh head of the
//! list acts on none of it; a space switches its members' keys off; a program's
//! own rules on a computer still hold; a proof works once, at one checker;
//! secrets are recognisable.

use commonty_accounts_core::access::{act, new_access, Access, Grant as Grant2, Kind, Op, Rung, Service, Where, Who};
use commonty_accounts_core::org::Role;
use commonty_accounts_limited::asks::{Queue, ASK_LASTS};
use commonty_accounts_limited::level::Level;
use commonty_accounts_limited::list::{Auth, Change, Entry, Head, KeyList, Refused as Refused2, Seen, Stale, FRESH};
use commonty_accounts_limited::proof::{public, sign, Signed, Taken, WINDOW};
use commonty_accounts_limited::rules::*;
use commonty_accounts_limited::services::{self, Actions, Bucket, Place, Repository};
use commonty_accounts_limited::space::{self, SpaceKeys};
use commonty_accounts_limited::token;
use proptest::prelude::*;
use std::collections::BTreeMap;
use std::net::IpAddr;

const DOCS: [u8; 32] = [1; 32];
const OTHER: [u8; 32] = [2; 32];
const OWNER: [u8; 32] = [10; 32];
const ANN: [u8; 32] = [11; 32];

fn grant(actions: &[&str]) -> Grant {
    let mut actions: Vec<String> = actions.iter().map(|a| a.to_string()).collect();
    actions.sort();
    Grant {
        name: "backup".into(),
        reach: vec![
            Reach { service: "bucket".into(), thing: DOCS, parts: vec!["laptop/*".into(), "note".into()], level: None },
            Reach { service: "repo".into(), thing: DOCS, parts: vec!["agent/*".into(), "docs".into()], level: None },
        ],
        actions,
        level: Level::All,
        no_asking: false,
        made: 1000,
        ends: 1000 + DEFAULT_LIFE,
        from: vec![],
        max_bytes: 100,
    }
}

fn now<'a>() -> Now<'a> {
    Now { time: 2000, addr: None, maker: Maker::Own, stored: 0 }
}

fn ask(g: &Grant, action: &str, thing: &[u8; 32], part: &str, now: &Now) -> Result<Verdict, Refused> {
    let (service, action) = services::action(action).expect("declared");
    decide(g, &Request { service, action, thing, part, adds: 0, frees: 0 }, now)
}

fn every_action() -> Vec<&'static str> {
    services::ALL.iter().flat_map(|s| s.actions.iter().map(|a| a.id)).collect()
}

#[test]
fn a_key_does_only_the_actions_it_names_on_what_it_reaches() {
    let g = grant(&["bucket.read"]);
    assert_eq!(ask(&g, "bucket.read", &DOCS, "laptop/a", &now()), Ok(Verdict::Allow));
    assert_eq!(ask(&g, "bucket.read", &DOCS, "note", &now()), Ok(Verdict::Allow));
    assert_eq!(ask(&g, "bucket.delete", &DOCS, "laptop/a", &now()), Err(Refused::Action));
    assert_eq!(ask(&g, "bucket.read", &OTHER, "laptop/a", &now()), Err(Refused::Reach));
    for outside in ["phone/a", "laptop", "note2", ""] {
        assert_eq!(ask(&g, "bucket.read", &DOCS, outside, &now()), Err(Refused::Reach), "{outside}");
    }
}

#[test]
fn a_listing_never_shows_past_what_the_key_reaches() {
    let g = grant(&["bucket.list"]);
    let list = |start| ask(&g, "bucket.list", &DOCS, start, &now());
    assert_eq!(list("laptop/"), Ok(Verdict::Allow));
    assert_eq!(list("laptop/2026/"), Ok(Verdict::Allow));
    for wider in ["", "lap", "note"] {
        assert_eq!(list(wider), Err(Refused::Reach), "{wider}");
    }
}

#[test]
fn a_repository_is_changed_only_on_the_branches_named() {
    let g = grant(&["repo.fetch", "repo.push", "repo.open-pull"]);
    let on = |action, branch| ask(&g, action, &DOCS, branch, &now());
    assert_eq!(on("repo.push", "agent/fix"), Ok(Verdict::Allow));
    assert_eq!(on("repo.push", "docs"), Ok(Verdict::Allow));
    assert_eq!(on("repo.push", "docs2"), Err(Refused::Reach));
    assert_eq!(on("repo.push", "main"), Err(Refused::Reach));
    assert_eq!(on("repo.push", ""), Err(Refused::Reach));
    assert_eq!(on("repo.force-push", "agent/fix"), Err(Refused::Action));
    assert_eq!(on("repo.open-pull", "agent/fix"), Ok(Verdict::Allow));
    assert_eq!(on("repo.fetch", ""), Ok(Verdict::Allow));
}

#[test]
fn an_ended_key_does_nothing() {
    let g = grant(&["bucket.read"]);
    let at = |time| ask(&g, "bucket.read", &DOCS, "note", &Now { time, ..now() });
    assert_eq!(at(g.ends - 1), Ok(Verdict::Allow));
    assert_eq!(at(g.ends), Err(Refused::Ended));
    assert_eq!(at(u64::MAX), Err(Refused::Ended));
    assert_eq!(at(g.made - SKEW), Ok(Verdict::Allow));
    assert_eq!(at(g.made - SKEW - 1), Err(Refused::Ended));
}

fn record() -> Access {
    let mut a = new_access(OWNER, Kind::Work, 0);
    act(&mut a, &OWNER, &Op::Add(ANN, Role::Guest), 0, &[]).unwrap();
    a
}

#[test]
fn a_key_is_never_more_than_its_maker_is_now() {
    let g = grant(&["bucket.read", "bucket.delete"]);
    let mut a = record();
    let with = |a: &Access, action| ask(&g, action, &DOCS, "note", &Now { maker: Maker::Record(a, &ANN), ..now() });
    // a guest reads, and may not delete however the key was made
    assert_eq!(with(&a, "bucket.read"), Ok(Verdict::Allow));
    assert_eq!(with(&a, "bucket.delete"), Err(Refused::Maker));
    let grant_write = Op::Grant(Grant2 { who: Who::Person(ANN), rung: Rung::Write, at: Where::Thing(Service::Files, DOCS) });
    act(&mut a, &OWNER, &grant_write, 0, &[]).unwrap();
    assert_eq!(with(&a, "bucket.delete"), Ok(Verdict::Allow));
    // removed: the key's next request is refused, with nothing done to the key
    act(&mut a, &OWNER, &Op::Remove(ANN), 0, &[]).unwrap();
    assert_eq!(with(&a, "bucket.read"), Err(Refused::Maker));
    assert_eq!(with(&a, "bucket.delete"), Err(Refused::Maker));
}

#[test]
fn a_closed_record_or_a_maker_gone_ends_every_key() {
    let g = grant(&["bucket.read"]);
    let mut a = record();
    a.closed = true;
    let by_owner = Now { maker: Maker::Record(&a, &OWNER), ..now() };
    assert_eq!(ask(&g, "bucket.read", &DOCS, "note", &by_owner), Err(Refused::Maker));
    assert_eq!(ask(&g, "bucket.read", &DOCS, "note", &Now { maker: Maker::Gone, ..now() }), Err(Refused::Maker));
}

#[test]
fn a_key_stores_no_more_than_its_limit() {
    let g = grant(&["bucket.add"]);
    let (service, action) = services::action("bucket.add").unwrap();
    let put = |stored, adds, frees| {
        let req = Request { service, action, thing: &DOCS, part: "note", adds, frees };
        decide(&g, &req, &Now { stored, ..now() })
    };
    assert_eq!(put(0, 100, 0), Ok(Verdict::Allow));
    assert_eq!(put(0, 101, 0), Err(Refused::Full));
    assert_eq!(put(60, 50, 0), Err(Refused::Full));
    assert_eq!(put(60, 50, 20), Ok(Verdict::Allow), "replacing its own object frees it");
    assert_eq!(put(u64::MAX, u64::MAX, 0), Err(Refused::Full));
}

#[test]
fn a_key_limited_by_address_refuses_where_no_address_is_seen() {
    let mut g = grant(&["bucket.read"]);
    g.from = vec![Net { ip: "192.0.2.0".parse().unwrap(), bits: 25 }, Net { ip: "2001:db8::".parse().unwrap(), bits: 32 }];
    let from = |addr: Option<&str>| {
        let addr: Option<IpAddr> = addr.map(|a| a.parse().unwrap());
        ask(&g, "bucket.read", &DOCS, "note", &Now { addr, ..now() })
    };
    for inside in ["192.0.2.127", "::ffff:192.0.2.1", "2001:db8:1::1"] {
        assert_eq!(from(Some(inside)), Ok(Verdict::Allow), "{inside}");
    }
    for outside in [Some("192.0.2.128"), Some("2001:db9::1"), None] {
        assert_eq!(from(outside), Err(Refused::Address));
    }
}

#[test]
fn a_keys_level_is_the_programs_level() {
    let mut g = grant(&["bucket.read", "bucket.add", "bucket.delete"]);
    let mut at = |level, no_asking| {
        (g.level, g.no_asking) = (level, no_asking);
        ["bucket.read", "bucket.add", "bucket.delete"].map(|a| ask(&g, a, &DOCS, "note", &now()))
    };
    use Refused::Level as No;
    use Verdict::{Allow, Ask};
    assert_eq!(at(Level::All, false), [Ok(Allow), Ok(Allow), Ok(Allow)]);
    assert_eq!(at(Level::Default, false), [Ok(Allow), Ok(Allow), Ok(Ask)]);
    assert_eq!(at(Level::Read, false), [Ok(Allow), Err(No), Err(No)]);
    assert_eq!(at(Level::Ask, false), [Ok(Ask), Ok(Ask), Ok(Ask)]);
    assert_eq!(at(Level::Default, true), [Ok(Allow), Ok(Allow), Err(No)]);
    assert_eq!(at(Level::Ask, true), [Err(No), Err(No), Err(No)]);
}

// a bucket of its own level beside a repository of another
fn mixed(bucket: Level, repo: Level) -> Grant {
    let part = |service: &str, thing, actions: &[&str], level| Part {
        reach: vec![Reach { service: service.into(), thing, parts: vec!["*".into()], level: None }],
        actions: actions.iter().map(|a| a.to_string()).collect(),
        level,
        max_bytes: 100,
    };
    Grant::of("both", vec![
        part("bucket", DOCS, &["bucket.read", "bucket.delete"], bucket),
        part("repo", OTHER, &["repo.fetch", "repo.force-push"], repo),
    ], DEFAULT_LIFE, 1000)
}

#[test]
fn each_thing_is_held_to_its_own_level() {
    use Verdict::{Allow, Ask};
    let delete = |g: &Grant| ask(g, "bucket.delete", &DOCS, "x", &now());
    let force = |g: &Grant| ask(g, "repo.force-push", &OTHER, "x", &now());
    let g = mixed(Level::Default, Level::All);
    assert_eq!(g.check(), Ok(()));
    assert_eq!((delete(&g), force(&g)), (Ok(Ask), Ok(Allow)));
    let g = mixed(Level::All, Level::Default);
    assert_eq!((delete(&g), force(&g)), (Ok(Allow), Ok(Ask)));
    let g = mixed(Level::All, Level::Read);
    assert_eq!((delete(&g), force(&g)), (Ok(Allow), Err(Refused::Level)));
    // the key's own is the most careful of them: what reads that alone asks more, never less
    assert_eq!(mixed(Level::Default, Level::All).level, Level::Default);
    // and neither is reached by the other's actions
    let g = mixed(Level::All, Level::All);
    assert_eq!(ask(&g, "bucket.read", &OTHER, "x", &now()), Err(Refused::Reach));
    assert_eq!(ask(&g, "repo.fetch", &DOCS, "", &now()), Err(Refused::Reach));
}

#[test]
fn of_several_that_match_the_most_careful_is_gone_by() {
    let mut g = mixed(Level::All, Level::All);
    g.level = Level::Ask;
    let at = |levels: &[Option<Level>], g: &Grant| {
        let mut g = g.clone();
        g.reach = levels.iter().map(|l| Reach { level: *l, ..g.reach[0].clone() }).collect();
        ask(&g, "bucket.delete", &DOCS, "x", &now())
    };
    use Level::{All, Default, Read};
    assert_eq!(at(&[Some(All)], &g), Ok(Verdict::Allow));
    for both in [[Some(All), Some(Default)], [Some(Default), Some(All)], [Some(All), None]] {
        assert_eq!(at(&both, &g), Ok(Verdict::Ask), "{both:?}");
    }
    assert_eq!(at(&[Some(All), Some(Read)], &g), Err(Refused::Level));
    assert_eq!(at(&[None, Some(Read)], &g), Err(Refused::Level), "asked about at one, refused at the other");
    // a thing it does not match has no say
    g.reach[1].level = Some(Read);
    g.reach[0].level = Some(All);
    assert_eq!(ask(&g, "bucket.delete", &DOCS, "x", &now()), Ok(Verdict::Allow));
}

// A list as the app wrote it before a thing could have a level: read, and
// written again byte for byte, so its head and what the keys may do stand.
// A list with a level is one that app cannot read, which refuses every key.
#[test]
fn a_list_from_before_levels_of_things_is_the_same_list() {
    let old = r#"{"number":1,"keys":{"CMTYAAAAAAAAAAAAAAAA":{"grant":{"name":"nightly","reach":[{"service":"bucket","thing":[1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1],"parts":["*"]}],"actions":["bucket.delete","bucket.read"],"level":"default","no_asking":false,"made":1000,"ends":2592000,"from":[],"max_bytes":100},"auth":{"secret":{"sealed":{}}}}}}"#;
    let list: KeyList = serde_json::from_str(old).unwrap();
    assert_eq!(serde_json::to_string(&list).unwrap(), old);
    let g = &list.keys["CMTYAAAAAAAAAAAAAAAA"].grant;
    assert_eq!(ask(g, "bucket.delete", &DOCS, "x", &now()), Ok(Verdict::Ask));
    assert_eq!(ask(g, "bucket.read", &DOCS, "x", &now()), Ok(Verdict::Allow));

    // a key whose parts agree is written as that app writes one
    assert!(!serde_json::to_string(&mixed(Level::All, Level::All).reach).unwrap().contains("level"));
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct Before {
        service: String,
        thing: [u8; 32],
        parts: Vec<String>,
    }
    let new = serde_json::to_string(&mixed(Level::Default, Level::All).reach).unwrap();
    assert!(serde_json::from_str::<Vec<Before>>(&new).is_err());
}

#[test]
fn a_thing_taken_out_leaves_a_key_the_rest_and_nothing_more() {
    let mut list = KeyList::default();
    let id = token::new_id().unwrap();
    let whole = mixed(Level::Default, Level::All);
    list.apply(&Change::Make { id: id.clone(), entry: Entry { grant: whole.clone(), auth: secret("01") } }, 1000).unwrap();
    let out = |service: &str, thing| Change::Unreach { id: id.clone(), service: service.into(), thing };
    // the same id in another service is another thing
    assert_eq!(list.apply(&out("repo", DOCS), 1000), Err(Refused2::Unknown));
    list.apply(&out("bucket", DOCS), 1000).unwrap();
    let left = &list.keys[&id].grant;
    assert_eq!(ask(left, "repo.force-push", &OTHER, "x", &now()), Ok(Verdict::Allow));
    assert_eq!(ask(left, "bucket.read", &DOCS, "x", &now()), Err(Refused::Action));
    assert_eq!(left.actions, ["repo.fetch", "repo.force-push"]);
    assert_eq!((left.ends, left.level, left.check()), (whole.ends, whole.level, Ok(())));
    assert_eq!(list.apply(&out("bucket", DOCS), 1000), Err(Refused2::Unknown), "once");
    list.apply(&out("repo", OTHER), 1000).unwrap();
    assert!(list.keys.is_empty(), "a key left with nothing goes");
    assert_eq!(list.number, 3);
}

#[test]
fn a_queued_question_is_answered_once_and_silence_is_no() {
    let mut q = Queue::default();
    let id = q.post("key", "delete note", 100).unwrap();
    assert_eq!(q.waiting(101).count(), 1);
    assert_eq!(q.take("key", id, 101), None, "still waiting");
    assert_eq!(q.take("other", id, 101), Some(false), "only the asker takes it");
    assert!(q.answer(id, true, 102));
    assert!(!q.answer(id, false, 103), "once");
    assert_eq!(q.take("key", id, 104), Some(true));
    assert_eq!(q.take("key", id, 105), Some(false), "a yes is used once");

    let id = q.post("key", "delete note", 200).unwrap();
    assert!(!q.answer(id, true, 200 + ASK_LASTS), "too late");
    assert_eq!(q.take("key", id, 200 + ASK_LASTS), Some(false));

    let id = q.post("key", "delete note", 300).unwrap();
    q.stop("key");
    assert_eq!(q.take("key", id, 301), Some(false), "a cancelled key's questions go");
}

#[test]
fn nothing_of_the_account_can_be_named_by_a_key() {
    for s in services::ALL {
        for word in ["account", "device", "passkey", "password", "recovery", "member", "invite", "box", "pin", "key"] {
            assert!(!s.id.contains(word), "{}", s.id);
            assert!(!s.actions.iter().any(|a| a.id.contains(word)), "{word}");
        }
    }
}

#[test]
fn a_grant_is_refused_unless_well_formed() {
    let good = grant(&["bucket.read", "bucket.add"]);
    assert_eq!(good.check(), Ok(()));
    let bad = |edit: fn(&mut Grant)| {
        let mut g = good.clone();
        edit(&mut g);
        g.check().unwrap_err()
    };
    assert_eq!(bad(|g| g.name = " ".into()), Malformed::Name);
    assert_eq!(bad(|g| g.name = "a\nb".into()), Malformed::Name);
    assert_eq!(bad(|g| g.reach.clear()), Malformed::Reach);
    assert_eq!(bad(|g| g.reach[0].service = "mail".into()), Malformed::Reach);
    assert_eq!(bad(|g| g.reach[0].parts = vec!["a*b".into()]), Malformed::Reach);
    assert_eq!(bad(|g| g.reach[0].parts = vec!["".into()]), Malformed::Reach);
    assert_eq!(bad(|g| g.actions.clear()), Malformed::Actions);
    assert_eq!(bad(|g| g.actions = vec!["account.open".into()]), Malformed::Actions);
    assert_eq!(bad(|g| g.actions = vec!["bucket.read".into(), "bucket.read".into()]), Malformed::Actions);
    assert_eq!(bad(|g| g.reach.retain(|r| r.service == "repo")), Malformed::Actions);
    assert_eq!(bad(|g| (g.level, g.reach[0].level) = (Level::Default, Some(Level::Read))), Malformed::Level);
    assert_eq!(bad(|g| g.ends = g.made), Malformed::Life);
    assert_eq!(bad(|g| g.ends = g.made + MAX_LIFE + 1), Malformed::Life);
    assert_eq!(bad(|g| g.from = vec![Net { ip: "192.0.2.0".parse().unwrap(), bits: 33 }]), Malformed::From);
    let text = serde_json::to_string(&good).unwrap();
    assert!(serde_json::from_str::<Grant>(&text.replacen('{', "{\"admin\":true,", 1)).is_err());
}

#[test]
fn every_action_has_its_own_id_and_is_found_by_it() {
    let ids = every_action();
    for (i, id) in ids.iter().enumerate() {
        assert!(!ids[..i].contains(id), "{id}");
    }
    for a in Bucket::EACH {
        assert_eq!(services::action(a.def().id).unwrap().1, a.def());
    }
    for a in Repository::EACH {
        assert_eq!(services::action(a.def().id).unwrap().1, a.def());
    }
    // only the member's computer or their own box may hold a plain secret
    assert!(Place::Device.may_hold_secret() && Place::OwnBox.may_hold_secret());
    assert!(!Place::AnyBox.may_hold_secret() && !Place::Worker.may_hold_secret());
    assert!(!Place::Worker.sees_addresses() && !Place::Device.sees_addresses());
}

fn secret(of: &str) -> Auth {
    Auth::Secret { sealed: BTreeMap::from([("aa".into(), of.into())]) }
}

fn entry() -> Entry {
    Entry { grant: grant(&["bucket.read"]), auth: secret("01") }
}

#[test]
fn a_cancelled_key_is_gone_and_replacing_keeps_its_powers_and_life() {
    let mut list = KeyList::default();
    let (a, b) = (token::new_id().unwrap(), token::new_id().unwrap());
    list.apply(&Change::Make { id: a.clone(), entry: entry() }, 1000).unwrap();
    assert_eq!(list.apply(&Change::Make { id: a.clone(), entry: entry() }, 1000), Err(Refused2::Taken));
    list.apply(&Change::Replace { old: a.clone(), id: b.clone(), auth: secret("02") }, 5000).unwrap();
    assert!(!list.keys.contains_key(&a));
    let e = &list.keys[&b];
    assert_eq!((e.grant.made, e.grant.ends, &e.auth), (5000, 5000 + DEFAULT_LIFE, &secret("02")));
    assert_eq!((&e.grant.reach, &e.grant.actions, e.grant.max_bytes), (&entry().grant.reach, &entry().grant.actions, 100));
    list.apply(&Change::Cancel { id: b.clone() }, 5000).unwrap();
    assert!(list.keys.is_empty());
    assert_eq!(list.apply(&Change::Cancel { id: b }, 5000), Err(Refused2::Unknown));
    assert_eq!(list.number, 3, "a refused change changes nothing");
}


#[test]
fn a_checker_acts_only_on_the_list_a_fresh_head_names() {
    let mut list = KeyList::default();
    let id = token::new_id().unwrap();
    list.apply(&Change::Make { id: id.clone(), entry: entry() }, 1000).unwrap();
    let mut seen = Seen::default();
    assert_eq!(seen.current(&list, 100), Err(Stale::Old), "never asked");
    seen.answer(list.head(), 100).unwrap();
    assert_eq!(seen.current(&list, 100 + FRESH - 1), Ok(()));
    assert_eq!(seen.current(&list, 100 + FRESH), Err(Stale::Old));
    assert_eq!(seen.current(&list, 99), Err(Stale::Old), "a clock set back");

    let old = list.clone();
    list.apply(&Change::Cancel { id }, 1001).unwrap();
    seen.answer(list.head(), 101).unwrap();
    assert_eq!(seen.current(&old, 101), Err(Stale::Changed), "the cancelled key's list");
    assert_eq!(seen.answer(old.head(), 102), Err(Stale::Back));
    let forked = Head { number: list.number, digest: [9; 32] };
    assert_eq!(seen.answer(forked, 102), Err(Stale::Back));
    assert_eq!(seen.current(&list, 102), Ok(()));
}

#[test]
fn a_space_sees_its_members_keys_and_switches_them_off() {
    let a = record();
    let g = {
        let mut g = grant(&["bucket.read"]);
        g.reach.truncate(1);
        g
    };
    let id = token::new_id().unwrap();
    let mut keys = SpaceKeys::default();
    assert_eq!(keys.register(&a, &ANN, &id, &g), Err(space::Refused::NotAllowed), "off until a manager says");
    assert_eq!(keys.set_allowed(&a, &ANN, true), Err(space::Refused::Permission));
    keys.set_allowed(&a, &OWNER, true).unwrap();
    let mut more = g.clone();
    more.actions = vec!["bucket.delete".into()];
    assert_eq!(keys.register(&a, &ANN, &id, &more), Err(space::Refused::Permission), "a guest cannot delete");
    keys.register(&a, &ANN, &id, &g).unwrap();
    assert!(keys.lets(&id, &ANN));
    assert!(!keys.lets(&id, &OWNER), "it is Ann's");
    assert_eq!(keys.switch_off(&a, &ANN, &id), Err(space::Refused::Permission));
    keys.switch_off(&a, &OWNER, &id).unwrap();
    assert!(!keys.lets(&id, &ANN));
    assert_eq!(keys.register(&a, &ANN, &id, &g), Err(space::Refused::Taken), "not back under the same id");
}

#[test]
fn a_proof_works_once_at_one_checker_for_one_request() {
    let seed = [5; 32];
    let (here, there, nonce, request) = ([1; 32], [2; 32], [3; 16], [4; 32]);
    let signed = Signed { checker: &here, key: "CMTYAAAAAAAAAAAAAAAA", time: 1000, nonce: &nonce, request: &request };
    let sig = sign(&seed, &signed);
    let ok = |signed: &Signed, now| Taken::default().verify(&public(&seed), signed, &sig, now);
    assert!(ok(&signed, 1000));
    assert!(!ok(&Signed { checker: &there, ..signed }, 1000));
    assert!(!ok(&Signed { key: "CMTYBBBBBBBBBBBBBBBB", ..signed }, 1000));
    assert!(!ok(&Signed { request: &[0; 32], ..signed }, 1000));
    assert!(!ok(&signed, 1000 + WINDOW + 1));
    assert!(!Taken::default().verify(&public(&[6; 32]), &signed, &sig, 1000));
    let mut taken = Taken::default();
    assert!(taken.verify(&public(&seed), &signed, &sig, 1000));
    assert!(!taken.verify(&public(&seed), &signed, &sig, 1000 + WINDOW), "a replay");
}

#[test]
fn secrets_and_ids_are_recognisable_and_a_damaged_one_is_not_one() {
    let secret = token::new_secret().unwrap();
    assert!(secret.starts_with(token::SECRET_PREFIX) && token::secret_ok(&secret));
    assert!(token::id_ok(&token::new_id().unwrap()));
    assert!(!token::secret_ok(&secret[..secret.len() - 1]));
    let mut damaged = secret.clone().into_bytes();
    let at = token::SECRET_PREFIX.len();
    damaged[at] = if damaged[at] == b'a' { b'b' } else { b'a' };
    assert!(!token::secret_ok(std::str::from_utf8(&damaged).unwrap()));
    assert_ne!(secret, token::new_secret().unwrap());
}

proptest! {
    // whatever the changes, every key listed has no more than the powers some
    // change made it with: none is widened, and none outlives its life
    #[test]
    fn no_change_widens_a_key(ops in proptest::collection::vec((0..4u8, 0..6usize, 0..6usize, 0..9000u64), 0..60)) {
        let ids: Vec<String> = ["A", "B", "C", "D", "E", "F"].iter().map(|c| format!("CMTY{}", c.repeat(16))).collect();
        let mut list = KeyList::default();
        let original = mixed(Level::Default, Level::All);
        let mut time = 1000;
        for (op, a, b, later) in ops {
            time += later;
            let change = match op {
                0 => Change::Make { id: ids[a].clone(), entry: Entry { grant: Grant { made: time, ends: time + DEFAULT_LIFE, ..original.clone() }, auth: secret("01") } },
                1 => Change::Cancel { id: ids[a].clone() },
                2 => Change::Replace { old: ids[a].clone(), id: ids[b].clone(), auth: secret("02") },
                _ => {
                    let r = &original.reach[b % 2];
                    Change::Unreach { id: ids[a].clone(), service: r.service.clone(), thing: r.thing }
                }
            };
            let before = list.clone();
            if list.apply(&change, time).is_err() {
                prop_assert_eq!(&list, &before);
            }
            for e in list.keys.values() {
                prop_assert!(e.grant.reach.iter().all(|r| original.reach.contains(r)));
                prop_assert!(e.grant.actions.iter().all(|a| original.actions.contains(a)));
                prop_assert_eq!(e.grant.check(), Ok(()));
                prop_assert_eq!(e.grant.level, original.level);
                prop_assert_eq!(e.grant.max_bytes, original.max_bytes);
                prop_assert_eq!(e.grant.ends - e.grant.made, DEFAULT_LIFE);
            }
        }
    }
}
