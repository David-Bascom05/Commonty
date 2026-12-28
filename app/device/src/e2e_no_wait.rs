//! An app's record changed while no box answers
use crate::testing::{again, let_go, until_whole, with_slow_box, PIN};
use commonty_storage::merged;
use std::time::{Duration, Instant};

// lines, one of each
fn join(_: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let lines = |x: &[u8]| std::str::from_utf8(x).ok().map(|t| t.lines().map(str::to_string).collect::<Vec<_>>());
    let mut all = lines(a)?;
    all.extend(lines(b)?);
    all.sort();
    all.dedup();
    Some(all.join("\n").into_bytes())
}

// With what it was on this device or on the boxes alone, a change is made at
// once and is there after a restart; only of a record the app keeps
#[test]
fn a_record_is_changed_with_no_box_answering() {
    let names = ["1", "2", "3"].map(|n| format!("photos/e/{}", n.repeat(64)));
    let [first, second, new] = [0, 1, 2].map(|i| names[i].as_str());
    for here in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = with_slow_box(tmp.path());
        let by = d.by("photos");
        let seen = by.put_stamped(first, b"a").unwrap();
        by.put_stamped(second, b"a").unwrap();
        until_whole(&d);
        if !here {
            assert!(let_go(tmp.path()) > 0, "nothing was here to let go");
        }
        slow.hold();
        let (tell, told) = std::sync::mpsc::channel();
        let (at, names) = (d.clone(), names.clone());
        std::thread::spawn(move || {
            let (by, [first, second, new]) = (at.by("photos"), [0, 1, 2].map(|i| names[i].as_str()));
            let (stamp, now) = by.change(first, join, Some(&seen), b"a", b"a\nb").unwrap();
            by.update_here(second, join, &mut |_| Ok(Some(b"a\nb".to_vec()))).unwrap();
            by.put_stamped(new, b"n").unwrap();
            let _ = tell.send((stamp, now));
        });
        let began = Instant::now();
        let Ok((stamp, now)) = told.recv_timeout(Duration::from_secs(10)) else {
            // the change would wait for it
            eprintln!("still waiting, the record here {here}");
            std::process::abort();
        };
        assert!(began.elapsed() < Duration::from_millis(500), "{:?}, the record here {here}", began.elapsed());
        assert_eq!(now, b"a\nb");
        let listed = d.with_client(|c| Ok(c.list_under(first))).unwrap();
        assert_eq!(listed.iter().map(|l| merged::stamp(l.version)).collect::<Vec<_>>(), [stamp], "one version, on the one it was made from");
        for f in ["change", "update_here", "put_stamped"] {
            let other = "movies/state";
            let said = match f {
                "change" => by.change(other, join, None, b"a", b"b").map(drop),
                "update_here" => by.update_here(other, join, &mut |_| Ok(Some(b"b".to_vec()))).map(drop),
                _ => by.put_stamped(other, b"b").map(drop),
            };
            assert!(said.is_err(), "{f}: another app's record");
        }
        drop(d);
        // the app started again, the box still silent
        let d = again(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        for (name, is) in [(first, &b"a\nb"[..]), (second, b"a\nb"), (new, b"n")] {
            assert_eq!(d.with_client(|c| c.get(name).map_err(|e| e.to_string())).unwrap(), is, "{name}, the record here {here}");
        }
        slow.release();
    }
}
