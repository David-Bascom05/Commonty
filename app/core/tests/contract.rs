//! What the app's logic promises the window around it: one unlock a sitting
//! and a lock always wins, updates only move forward to the listed signed
//! version, damaged files read as defaults, and names from mail are safe to
//! save under.
use commonty_app_core::apps;
use commonty_app_core::lock::{Lock, Why};
use commonty_app_core::message::safe_file_name;
use commonty_app_core::release::Version;
use commonty_app_core::settings::Settings;
use commonty_app_core::spam::Filter;
use commonty_app_core::update::{decide, signed_version, Decision};
use serde_json::json;

#[test]
fn the_app_locks_after_the_idle_minutes_and_when_the_clock_goes_back() {
    let mut l = Lock::new(5);
    assert!(!l.is_unlocked(), "it starts locked");
    assert!(l.finish_unlock(l.begin_unlock(), 1000));
    assert_eq!(l.tick(1000 + 299), None);
    assert_eq!(l.tick(1000 + 300), Some(Why::Idle));
    assert!(!l.is_unlocked());
    assert_eq!(l.activity(2000), None, "nothing a locked app does unlocks it");
    assert!(!l.is_unlocked());

    assert!(l.finish_unlock(l.begin_unlock(), 3000));
    assert_eq!(l.tick(2999), Some(Why::ClockBack));
}

#[test]
fn a_lock_during_an_unlock_wins() {
    let mut l = Lock::new(30);
    let ticket = l.begin_unlock();
    assert_eq!(l.lock(Why::WindowClosed), None, "already locked");
    assert!(!l.finish_unlock(ticket, 10));
    assert!(!l.is_unlocked());
    let epoch = l.epoch();
    assert!(l.finish_unlock(l.begin_unlock(), 10));
    assert_eq!(l.lock(Why::Asked), Some(Why::Asked));
    assert!(l.epoch() > epoch);
}

#[test]
fn versions_have_one_spelling() {
    assert_eq!(Version::parse("0.12"), Some(Version { major: 0, minor: 12, patch: 0 }));
    for bad in ["0.012", "+0.1", "0.1.0", "0.1.02", "0", "a.b", ""] {
        assert_eq!(Version::parse(bad), None, "{bad}");
    }
    let v = Version::from_semver("1.4.0").unwrap();
    assert_eq!(v.semver(), "1.4.0");
    assert_eq!(v.to_string(), "1.4");
    let patch = Version::from_semver("1.4.1").unwrap();
    assert_eq!((patch.to_string(), patch.semver()), ("1.4.1".into(), "1.4.1".into()));
    assert!(patch > v && Version::parse("1.4.1") == Some(patch));
    assert_eq!(Version::from_semver("1.4.1-rc1"), None);
}

#[test]
fn an_update_installs_only_the_listed_newer_version() {
    let listed = Version { major: 0, minor: 5, patch: 0 };
    assert_eq!(decide("0.4.0", listed, "0.5.0"), Decision::Install);
    assert_eq!(decide("0.4.0", listed, "0.6.0"), Decision::NotListed);
    assert_eq!(decide("0.5.0", listed, "0.5.0"), Decision::NotNewer);
    assert_eq!(decide("0.6.0", Version { major: 0, minor: 3, patch: 0 }, "0.3.0"), Decision::NotNewer);
    // a patch is newer than its whole release, and older than the next one
    let patch = Version { major: 0, minor: 5, patch: 3 };
    assert_eq!(decide("0.5.0", patch, "0.5.3"), Decision::Install);
    assert_eq!(decide("0.5.3", patch, "0.5.3"), Decision::NotNewer);
    assert_eq!(decide("0.6.0", patch, "0.5.3"), Decision::NotNewer);
    assert_eq!(decide("0.5.0", patch, "0.5.4"), Decision::NotListed);
    assert_eq!(decide("0.4.0", listed, "0.5.0-rc1"), Decision::Malformed);
    assert_eq!(signed_version("timestamp:1\tfile:a\tversion:0.5.0"), Some("0.5.0"));
}

#[test]
fn damaged_settings_are_the_defaults_and_set_checks_each_value() {
    assert_eq!(Settings::parse(b"{not json"), Settings::default());
    let mut s = Settings::default();
    s.set("idleMinutes", &json!(10)).unwrap();
    assert_eq!(s.idle_minutes, 10);
    assert!(s.set("idleMinutes", &json!(0)).is_err());
    assert!(s.set("idleMinutes", &json!("ten")).is_err());
    assert!(s.set("developer", &json!(true)).is_err(), "only with the PIN");
    assert!(!s.developer);
    let back = Settings::parse(&serde_json::to_vec(&s).unwrap());
    assert_eq!(back, s);
}

#[test]
fn app_choices_merge_to_the_later_and_a_tie_keeps_the_app_on() {
    let mut a = apps::Choices::new();
    let mut b = apps::Choices::new();
    a.insert("mail".into(), apps::Choice { on: false, at: 10 });
    b.insert("mail".into(), apps::Choice { on: true, at: 10 });
    a.insert("git".into(), apps::Choice { on: true, at: 5 });
    b.insert("git".into(), apps::Choice { on: false, at: 6 });
    let m = apps::merge(&a, &b);
    assert!(apps::on(&m, "mail"));
    assert!(!apps::on(&m, "git"));
    assert!(apps::on(&m, "photos"), "on until turned off");
    assert_eq!(apps::merge(&b, &a), m);

    let read = apps::parse(&apps::bytes(&m), 100);
    assert_eq!(read, m);
    assert!(apps::parse(b"garbage", 100).is_empty());
    let ahead = apps::parse(br#"{"mail":{"on":false,"at":999999},"nope":{"on":true,"at":1}}"#, 100);
    assert_eq!(ahead["mail"].at, 100 + apps::SKEW);
    assert!(!ahead.contains_key("nope"));
}

#[test]
fn the_spam_filter_waits_for_training_and_round_trips() {
    let mut f = Filter::default();
    assert_eq!(f.score("cheap pills now"), None);
    for _ in 0..3 {
        f.train("cheap pills buy now winner", true);
        f.train("meeting notes for tuesday lunch", false);
    }
    assert!(f.is_spam("cheap pills winner"));
    assert!(!f.is_spam("tuesday meeting notes"));
    let back = Filter::decode(&f.encode());
    assert_eq!(back.score("cheap pills"), f.score("cheap pills"));
    assert_eq!(Filter::decode(b"\xff").score("x"), None);
}

#[test]
fn a_mail_attachments_name_saves_in_place_only() {
    for (raw, want_no) in [("../../etc/passwd", '/'), ("C:\\Windows\\evil.exe", '\\'), ("a\u{202e}gpj.exe", '\u{202e}')] {
        let n = safe_file_name(raw);
        assert!(!n.contains(want_no) && !n.is_empty(), "{raw:?} -> {n:?}");
    }
    assert!(!safe_file_name("report.exe.").ends_with('.'));
    assert!(!safe_file_name(".hidden").starts_with('.'));
}

#[test]
fn what_is_not_a_spam_filter_is_never_read_as_an_untrained_one() {
    assert_eq!(commonty_app_core::spam::Filter::read(b"half a fi"), None);
}
