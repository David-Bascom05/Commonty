//! Git takes limited keys: the one door passes the kit every service passes.

use commonty_accounts_limited::check::{Ask, Checker};
use commonty_accounts_limited::rules::Now;
use commonty_accounts_limited::services::Repository;
use commonty_accounts_limited::testing::{conformance, Trial};
use commonty_git_keys::door;

#[test]
fn a_key_gets_only_what_it_was_given() {
    conformance::<Repository>(|t: &Trial<Repository>| {
        let checker = Checker { place: t.place, list: t.list, seen: t.seen, space: None };
        let ask = Ask { key: t.key, action: t.action, thing: t.thing, part: t.part, adds: 1, frees: 0 };
        door(&checker, &ask, &Now { time: t.time, addr: None, maker: t.maker, stored: 0 }).is_some()
    });
}
