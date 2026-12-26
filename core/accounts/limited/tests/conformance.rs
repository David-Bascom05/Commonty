//! The kit catches a service that forgets: a test service whose handler checks
//! passes, and one that does not check fails.

use commonty_accounts_limited::check::{check, Answer, Ask, Checker, No};
use commonty_accounts_limited::rules::Now;
use commonty_accounts_limited::service;
use commonty_accounts_limited::services::Actions;
use commonty_accounts_limited::testing::{conformance, Trial, THING};

service! {
    Music = "music", thing "library", access None, places [Device, OwnBox], served true,
    {
        Play = "play", "Play", Read, Part, writes false, stores false, risky false;
        Playlists = "playlists", "Change playlists", Write, Part, writes true, stores true, risky false;
    }
}

// the service's own function: it can only be called with a permit
fn play(_: commonty_accounts_limited::check::Permit<Music>) -> bool {
    true
}

fn handler(t: &Trial<Music>) -> bool {
    let checker = Checker { place: t.place, list: t.list, seen: t.seen, space: None };
    let ask = Ask { key: t.key, action: t.action, thing: t.thing, part: t.part, adds: 1, frees: 0 };
    let now = Now { time: t.time, addr: None, maker: t.maker, stored: 0 };
    match check(&checker, &ask, &now) {
        Ok(Answer::Go(permit)) => play(permit),
        _ => false,
    }
}

// a test service is not in services::ALL, so its grants are not well formed:
// the kit is run on it through a declared one's shape instead
#[test]
#[should_panic(expected = "a well formed key")]
fn an_undeclared_service_can_hold_no_key() {
    conformance::<Music>(handler);
}

// every declared service takes keys, so one that does not is made up here
service! {
    Quiet = "quiet", thing "library", access None, places [Device], served false,
    {
        Look = "look", "Look", Read, Thing, writes false, stores false, risky false;
    }
}

#[test]
fn an_unserved_service_is_refused_whatever_the_key() {
    let list = Default::default();
    let seen = Default::default();
    let checker = Checker { place: commonty_accounts_limited::services::Place::Device, list: &list, seen: &seen, space: None };
    let ask = Ask { key: "x", action: Quiet::Look, thing: THING, part: "", adds: 0, frees: 0 };
    let now = Now { time: 1, addr: None, maker: commonty_accounts_limited::rules::Maker::Own, stored: 0 };
    assert!(!Quiet::SERVICE.served);
    assert_eq!(check(&checker, &ask, &now).unwrap_err(), No::NotServed);
}
