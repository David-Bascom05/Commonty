//! What the app's Mail promises the device's storage: its index and its
//! filter keep their places, so a device upgraded finds the mail it had
use commonty_app_mail::mail::{FILTER, INDEX};

#[test]
fn the_index_and_the_filter_keep_their_places() {
    assert_eq!(INDEX, "mail/index.json");
    assert_eq!(FILTER, "mail/filter.json");
}
