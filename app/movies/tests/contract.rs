//! What the app's Movies promises its TVs and the device: AirPlay's TLV8
//! and sealing round trip and refuse what was changed, a Cast receiver's
//! messages read safely and an unproven one is refused, and Movies
//! registers with the device once
use commonty_app_movies::movies_airplay::{open, seal, tlv, untlv};
use commonty_app_movies::movies_cast_auth::{challenge, check, fields, CAST_ROOTS};

#[test]
fn tlv8_round_trips_long_values_and_refuses_cut_ones() {
    let long = vec![9u8; 600];
    let b = tlv(&[(1, b"one"), (6, &long), (2, b"")]);
    let items = untlv(&b).unwrap();
    assert_eq!(items, vec![(1, b"one".to_vec()), (6, long), (2, Vec::new())]);
    assert!(untlv(&b[..b.len() - 1]).is_none());
    assert!(untlv(&[1, 5, 0]).is_none());
}

#[test]
fn a_sealed_message_opens_only_with_its_key_and_nonce() {
    let (k, n) = ([3u8; 32], [1u8; 8]);
    let s = seal(&k, &n, b"play");
    assert_eq!(open(&k, &n, &s).as_deref(), Some(&b"play"[..]));
    assert!(open(&[4; 32], &n, &s).is_none());
    assert!(open(&k, &[2; 8], &s).is_none());
    let mut bent = s.clone();
    bent[0] ^= 1;
    assert!(open(&k, &n, &bent).is_none());
}

#[test]
fn cast_messages_read_as_fields_and_bad_bytes_are_refused() {
    let c = challenge(&[7; 16]);
    assert!(fields(&c).is_some_and(|f| !f.is_empty()));
    for bad in [&[0x0a, 0x05, 1][..], &[0xff; 11][..], &[0x0b][..]] {
        assert!(fields(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn a_receiver_that_proves_nothing_is_refused() {
    assert!(!CAST_ROOTS.is_empty());
    assert!(check(b"", &[0; 16], b"", CAST_ROOTS, 1_800_000_000).is_err());
    assert!(check(&challenge(&[0; 16]), &[0; 16], b"not a cert", CAST_ROOTS, 1_800_000_000).is_err());
}

#[test]
fn movies_registers_once_with_the_device() {
    commonty_app_movies::register();
    commonty_app_movies::register();
    let n = commonty_app_device::hooks::services().into_iter().filter(|(n, _)| *n == "movies").count();
    assert_eq!(n, 1);
}
