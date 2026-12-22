//! What the app's Photos promises the window and the device: video bytes
//! answered to the window's own page alone, Range headers read safely,
//! fitted sizes checked, and its caches told to the device's budget
use commonty_app_device::hooks;
use commonty_app_photos::photos::{app_origin, fit_size, range};

#[test]
fn only_the_windows_own_page_reads_video_bytes() {
    for ok in ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"] {
        assert!(app_origin(ok), "{ok}");
    }
    for no in ["https://example.org", "http://localhost", "tauri://localhost.evil", ""] {
        assert!(!app_origin(no), "{no}");
    }
}

#[test]
fn a_range_header_reads_as_its_first_range_and_never_panics() {
    assert_eq!(range(None), (0, u64::MAX));
    assert_eq!(range(Some("bytes=0-99")), (0, 100));
    assert_eq!(range(Some("bytes=100-")), (100, u64::MAX));
    assert_eq!(range(Some("bytes=5-9, 20-30")), (5, 5));
    for odd in ["bytes=-5", "items=0-1", "bytes=x-y", "", "bytes=9-1", "bytes=18446744073709551615-18446744073709551615"] {
        let _ = range(Some(odd));
    }
    assert_eq!(range(Some("bytes=-5")), (0, u64::MAX));
}

#[test]
fn a_fitted_size_is_w_by_h_within_bounds() {
    assert_eq!(fit_size("800x600"), Some((800, 600)));
    for bad in ["0x600", "800x", "x600", "08x6", "800*600", "-1x2", "99999999x1"] {
        assert_eq!(fit_size(bad), None, "{bad}");
    }
}

#[test]
fn photos_and_its_map_register_once_with_the_device() {
    commonty_app_photos::register();
    commonty_app_photos::register();
    let names: Vec<&str> = hooks::services().into_iter().map(|(n, _)| n).collect();
    assert_eq!(names.iter().filter(|n| **n == "photos").count(), 1);
    assert_eq!(names.iter().filter(|n| **n == "map").count(), 1);
}
