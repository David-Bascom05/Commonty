//! What the app's Mail promises the device's storage: its index and its
//! filter keep their places, so a device upgraded finds the mail it had,
//! and they are among the files the device keeps for screens to draw from
use commonty_app_device::reads;
use commonty_app_mail::mail::{FILTER, INDEX, WORDS};

#[test]
fn the_index_and_the_filter_keep_their_places() {
    assert_eq!(INDEX, "mail/index.json");
    assert_eq!(FILTER, "mail/filter.json");
    assert_eq!(WORDS, "mail/words.json");
}

#[test]
fn the_device_keeps_the_index_and_the_filter() {
    assert_eq!(reads::MAIL_INDEX, INDEX);
    assert_eq!(reads::MAIL_FILTER, FILTER);
    assert_eq!(reads::MAIL_WORDS, WORDS);
    assert!(reads::KEPT.contains(&INDEX) && reads::KEPT.contains(&FILTER) && reads::KEPT.contains(&WORDS));
}

#[test]
fn most_matches_the_sealed_format() {
    assert_eq!(commonty_app_core::message::MOST as u64, commonty_mail_core::stream::MOST);
}
