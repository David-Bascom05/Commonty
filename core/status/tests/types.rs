//! The promises of the typed state (docs/design/uptime.md, The type)

use commonty_status::*;

#[test]
fn the_workers_and_the_pages_types_are_these() {
    // two copies of one file: the Workers are deployed alone, and the app's
    // pages (which the status page and the mockup use too) are built into it
    for to in ["../../workers/status/types.js", "../../app/web/status/types.js"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(to);
        if std::env::var_os("WRITE_STATUS_TYPES").is_some() {
            std::fs::write(&path, js()).unwrap();
        }
        let kept = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(kept == js(), "{to} is stale: WRITE_STATUS_TYPES=1 cargo test -p commonty-status");
    }
}

fn every<K: Kinds>() {
    let mut all: Vec<ErrorOf<K>> = K::OWN.iter().map(|o| Error::Own(*o)).collect();
    all.push(Error::Unknown);
    for op in K::OPS {
        all.extend([Error::Failing(*op), Error::SomeFailing(*op), Error::Slow(*op)]);
        assert!(!K::noun(*op).0.is_empty(), "{op:?} has no words");
    }
    for error in all {
        let (_, ops) = error.meaning::<K>();
        assert!(!ops.is_empty(), "{:?} {error:?} affects nothing", K::SERVICE);
    }
}

#[test]
fn every_error_has_a_meaning_and_words() {
    for s in Service::ALL {
        assert!(!s.name().is_empty());
        with_service!(*s, K => every::<K>());
    }
}

#[test]
fn a_beat_cannot_say_working_while_down() {
    let mut book = Book::<files::Svc>::default();
    let t = book.beat(&[Error::Own(files::Own::StorageFull)], 1000).typed::<files::Svc>();
    assert_eq!((t.state, t.affected, t.since), (State::Down, vec![files::Op::Upload], Some(1000)));
    let t = book.beat(&[Error::Unknown], 1100).typed::<files::Svc>();
    assert_eq!(t.state, State::Slow);
    let t = book.beat(&[], 1200).typed::<files::Svc>();
    assert_eq!((t.state, t.since), (State::Working, None));
}

#[test]
fn what_no_enum_names_is_refused() {
    let good = r#"{"service":"files","at":1,"seq":1,"errors":[{"error":{"kind":"own","of":"storage-full"},"since":1}]}"#;
    assert!(accept(Service::Files, good).is_ok());
    for bad in [
        good.replace("storage-full", "on-fire"),
        good.replace("files", "toaster"),
        good.replace("own", "note"),
        good.replace(r#""seq":1"#, r#""seq":1,"state":"working""#),
        good.replace(r#""since":1"#, r#""since":1,"text":"box7 is full""#),
    ] {
        assert!(accept(Service::Files, &bad).is_err(), "{bad}");
    }
    assert!(accept(Service::Mail, good).is_err(), "another service's beat");
}

#[test]
fn requests_say_failing_only_when_enough_of_them_do() {
    use files::{Op, Svc};
    let mut b = Book::<Svc>::default();
    for i in 0..19 {
        b.note(Op::Upload, true, false, 600 + i);
    }
    assert!(b.beat(&[], 620).errors.is_empty(), "too few to judge");
    b.note(Op::Upload, true, false, 620);
    assert_eq!(b.beat(&[], 621).errors[0].error, Error::Failing(Op::Upload));
    for _ in 0..200 {
        b.note(Op::Upload, false, false, 630);
    }
    assert!(b.beat(&[], 640).errors.is_empty(), "20 in 220 is under a tenth");
    for i in 0..100 {
        b.note(Op::Download, i < 10, i >= 70, 640);
    }
    assert_eq!(b.beat(&[], 640).errors[0].error, Error::SomeFailing(Op::Download));
    assert!(b.beat(&[], 640 + 6 * 60).errors.is_empty(), "the window passed");
}

#[test]
fn an_error_keeps_its_since_and_beats_only_rise() {
    let mut b = Book::<mail::Svc>::default();
    let stuck = [Error::Own(mail::Own::DatabaseUnreachable)];
    let first = b.beat(&stuck, 100);
    let second = b.beat(&stuck, 100);
    assert!(second.seq > first.seq);
    assert_eq!(b.beat(&stuck, 400).errors[0].since, 100);
}

#[test]
fn a_beat_stands_for_the_interval_and_the_grace() {
    assert!(standing(1000, 1000 + BEAT_SECS + GRACE_SECS));
    assert!(!standing(1000, 1001 + BEAT_SECS + GRACE_SECS));
}

#[test]
fn what_is_shared_is_in_the_one_row_and_apps_have_their_own() {
    let own: Vec<Service> = Service::ALL.iter().copied().filter(|s| s.group() == Group::Own).collect();
    use Service::*;
    assert_eq!(own, [Files, Photos, Movies, Mail, Git, Computers]);
}
