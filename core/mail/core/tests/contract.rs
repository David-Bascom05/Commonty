//! What commonty-mail-core promises: usernames and aliases never share an
//! address, mail goes to one account or bounces, an address once held is
//! never handed on, sealed pieces open only in order with one last piece,
//! and the hold keeps a message until enough boxes or a device have it.

use commonty_mail_core::address::{kind, lower, AddressKind};
use commonty_mail_core::directory::*;
use commonty_mail_core::hold::may_drop;
use commonty_mail_core::stream::*;

fn acct(n: u8) -> Key {
    [n; 32]
}

fn named(names: &[(&str, u8)]) -> Directory {
    let mut d = new_directory();
    let table = names
        .iter()
        .map(|(n, a)| Name {
            name: n.as_bytes().to_vec(),
            account: acct(*a),
        })
        .collect();
    assert!(take_names(&mut d, table).is_ok());
    d
}

#[test]
fn a_username_has_no_dot_and_an_alias_has_one() {
    assert!(kind(b"david") == AddressKind::Username);
    assert!(kind(b"shop.x7f2") == AddressKind::Alias);
    assert!(kind(b"david.") == AddressKind::Neither);
    assert!(kind(b"a@b.c") == AddressKind::Neither);
    assert!(kind(b"") == AddressKind::Neither);
}

#[test]
fn addresses_are_lowercased_before_delivery() {
    let d = named(&[("david", 1)]);
    assert_eq!(lower(b"DaViD"), b"david");
    assert_eq!(deliver(&d, b"DAVID"), Some(acct(1)));
}

#[test]
fn mail_to_an_unknown_or_malformed_address_bounces() {
    let d = named(&[("david", 1)]);
    assert_eq!(deliver(&d, b"nobody"), None);
    assert_eq!(deliver(&d, b"x..y"), None);
    assert_eq!(deliver(&d, &[0xff, 0x00, 0x2e]), None);
}

#[test]
fn a_switched_off_alias_bounces_but_stays_held() {
    let mut d = named(&[("david", 1)]);
    assert!(make_alias(&mut d, &acct(1), b"shop.x7f2", 0).is_ok());
    assert_eq!(deliver(&d, b"shop.x7f2"), Some(acct(1)));
    assert!(switch_alias(&mut d, &acct(1), b"shop.x7f2", false).is_ok());
    assert_eq!(deliver(&d, b"shop.x7f2"), None);
    assert!(make_alias(&mut d, &acct(2), b"shop.x7f2", 0) == Err(Refusal::Taken));
    assert!(switch_alias(&mut d, &acct(2), b"shop.x7f2", true) == Err(Refusal::NotYours));
}

#[test]
fn aliases_are_capped_a_day_and_for_good() {
    let mut d = new_directory();
    let me = acct(1);
    let mut made = 0u64;
    let mut day = 0u64;
    while made < MAX_ALIASES {
        for _ in 0..ALIASES_A_DAY {
            let n = format!("a.{made}");
            assert!(make_alias(&mut d, &me, n.as_bytes(), day).is_ok());
            made += 1;
        }
        // the 100 ever is checked first, so the day's limit shows before it
        if made < MAX_ALIASES {
            assert!(make_alias(&mut d, &me, b"over.today", day) == Err(Refusal::TooManyToday));
        }
        day += 1;
    }
    assert!(make_alias(&mut d, &me, b"over.ever", day) == Err(Refusal::TooMany));
    assert!(well_kept(&d));
}

#[test]
fn a_username_is_never_freed_or_moved() {
    let mut d = named(&[("david", 1)]);
    let dropped = vec![];
    assert!(take_names(&mut d, dropped) == Err(Refusal::NameMoved));
    let moved = vec![Name {
        name: b"david".to_vec(),
        account: acct(2),
    }];
    assert!(take_names(&mut d, moved) == Err(Refusal::NameMoved));
    let renamed = vec![
        Name {
            name: b"david".to_vec(),
            account: acct(1),
        },
        Name {
            name: b"dave".to_vec(),
            account: acct(1),
        },
    ];
    assert!(take_names(&mut d, renamed).is_ok());
    assert_eq!(deliver(&d, b"david"), Some(acct(1)));
    assert_eq!(deliver(&d, b"dave"), Some(acct(1)));
}

#[test]
fn a_names_table_with_bad_or_repeated_names_is_refused() {
    let bad = vec![Name {
        name: b"shop.x7f2".to_vec(),
        account: acct(1),
    }];
    assert!(check_names(&[], &bad) == Err(Refusal::NotAUsername));
    let twice = vec![
        Name {
            name: b"david".to_vec(),
            account: acct(1),
        },
        Name {
            name: b"david".to_vec(),
            account: acct(2),
        },
    ];
    assert!(check_names(&[], &twice) == Err(Refusal::NameTwice));
}

#[test]
fn the_nonce_format_is_index_then_last_flag() {
    assert_eq!(nonce(0, false), [0; 12]);
    assert_eq!(nonce(1, true), [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1]);
    assert_eq!(nonce(0x0102, false)[9..], [1, 2, 0]);
}

#[test]
fn a_stream_ends_at_its_last_piece_and_takes_nothing_after() {
    let s = take(&start(), false).ok().unwrap();
    let s = take(&s, true).ok().unwrap();
    assert!(s.done);
    assert_eq!(s.next, 2);
    assert!(take(&s, false) == Err(Broken::AfterLast));
}

#[test]
fn a_stream_refuses_more_pieces_than_the_largest_message() {
    let mut s = start();
    for _ in 0..MOST_PIECES {
        s = take(&s, false).ok().unwrap();
    }
    assert!(take(&s, true) == Err(Broken::TooMany));
    assert!(fits(MOST) && !fits(MOST + 1));
    assert_eq!(pieces_for(0), 1);
    assert_eq!(pieces_for(PIECE), 1);
    assert_eq!(pieces_for(PIECE + 1), 2);
}

#[test]
fn the_hold_drops_a_message_for_the_members_device_alone() {
    // however many boxes say they keep it: they could all be lying
    for (boxes, fetchers) in [(0, 1), (1, 1), (1, 3), (2, 3), (3, 3)] {
        assert!(!may_drop(boxes, fetchers, false), "{boxes} of {fetchers} boxes");
        assert!(may_drop(boxes, fetchers, true));
    }
}
