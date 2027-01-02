//! A video cut without being made again: every picture and sound is the very
//! bytes it was, at the same time beside the other, and nothing of what was
//! cut off is in the file.
use commonty_photos_core::trim::{Cut, Film};

mod film;
use film::{bx, bytes, video};

fn index(f: &[u8]) -> Result<Film, String> { Film::read(&mut |at, n| f.get(at as usize..at as usize + n).map(<[u8]>::to_vec).ok_or_else(|| "past its end".into()), f.len() as u64) }
fn put(f: &[u8], c: &Cut) -> Vec<u8> {
    let out: Vec<u8> = c.head.iter().copied().chain(c.parts.iter().flat_map(|&(at, n)| f[at as usize..(at + n) as usize].to_vec())).collect();
    assert_eq!(out.len() as u64, c.len);
    out
}
// what a player gets: every sample's track, number and when it is shown, in
// thousandths of a second, as far as it is shown at all
fn played(f: &[u8]) -> Vec<(u8, usize, i64)> {
    index(f).unwrap().shown(&mut |at, n| Ok(f[at as usize..at as usize + n].to_vec())).unwrap().into_iter().map(|(b, at)| {
        let s = String::from_utf8(b).unwrap();
        let n = s[3..7].parse().unwrap();
        assert_eq!(s.as_bytes(), bytes(s.as_bytes()[1] - b'0', n), "whole, and its own");
        (s.as_bytes()[1] - b'0', n, at)
    }).collect()
}

#[test]
fn a_cut_video_has_what_is_between_as_it_was_and_when_it_was() {
    let f = video(false, &[]).file;
    let m = index(&f).unwrap();
    assert_eq!(m.starts(), [0, 400, 800, 1200, 1600]);
    assert_eq!(m.duration_ms(), 2000);
    let all = played(&f);
    // (the picture shown at 1300 is decoded before the two ahead of it, so it
    // goes along; the one at 1000 too)
    for (from, to, begins, ends) in [(0, 2000, 0, 2000), (400, 1200, 400, 1200), (700, 1300, 400, 1333), (1600, 9000, 1600, 2000), (0, 1, 0, 33), (850, 1010, 800, 1033)] {
        let c = m.cut(from, to).unwrap();
        assert_eq!((c.from_ms, c.to_ms), (begins, ends), "{from}..{to}");
        let out = put(&f, &c);
        let got = played(&out);
        // the same ones, each as far from the first as it was
        let want: Vec<(u8, usize, i64)> = all.iter().filter(|(t, _, at)| if *t == 1 { (begins as i64 - 1..ends as i64 - 1).contains(at) } else { at + 21 > begins as i64 && *at < ends as i64 }).map(|(t, n, at)| (*t, *n, at - begins as i64)).collect();
        assert_eq!(got.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(), want.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(), "{from}..{to}");
        for (g, w) in got.iter().zip(&want) { assert!((g.2 - w.2).abs() <= 1, "{from}..{to}: {g:?} {w:?}"); }
        let again = index(&out).unwrap();
        assert!(again.duration_ms().abs_diff(ends - begins) <= 2, "{} {}", again.duration_ms(), ends - begins);
        assert_eq!(commonty_photos_core::mp4::duration_ms(&out).unwrap().abs_diff(ends - begins) / 3, 0);
        assert!(commonty_photos_core::mp4::streamable(&out) && out.windows(13).any(|w| w == b"taken at home"));
        // and cut once more
        if let Some(at) = again.starts().get(1) { assert!(!played(&put(&out, &again.cut(*at, 9000).unwrap())).is_empty()); }
    }
    assert!(m.cut(900, 800).is_err() && m.cut(900, 850).is_err() && m.cut(5, 0).is_err());
}

#[test]
fn nothing_of_what_was_cut_off_is_in_the_file() {
    let f = video(false, &[]).file;
    let out = put(&f, &index(&f).unwrap().cut(800, 1200).unwrap());
    let text = String::from_utf8_lossy(&out).into_owned();
    for n in (0..24).chain(36..60) { assert!(!text.contains(&format!("<1:{n:04}>")), "picture {n}"); }
    for n in (0..37).chain(59..94) { assert!(!text.contains(&format!("<2:{n:04}>")), "sound {n}"); }
}

// pictures that come after a keyframe and are shown before it need what is not
// there any more: they stay behind, and the rest keeps its time
#[test]
fn what_is_shown_before_its_first_picture_stays_behind() {
    let f = video(true, &[]).file;
    let m = index(&f).unwrap();
    assert_eq!(m.starts(), [0, 467, 867, 1267, 1667]);
    let c = m.cut(900, 1200).unwrap();
    assert_eq!((c.from_ms, c.to_ms), (867, 1200));
    let got = played(&put(&f, &c));
    let pictures: Vec<usize> = got.iter().filter(|g| g.0 == 1).map(|g| g.1).collect();
    assert_eq!(pictures, std::iter::once(24).chain(27..36).collect::<Vec<_>>());
    let all = played(&f);
    for (t, n, at) in got { let was = all.iter().find(|w| (w.0, w.1) == (t, n)).unwrap().2; assert!((was - 867 - at).abs() <= 1, "{t} {n}: {at}"); }
}

#[test]
fn what_it_cannot_cut_is_refused_in_words() {
    for (what, f) in [
        ("in pieces", video(false, &bx(b"mvex", &[])).file),
        ("locked", { let mut f = video(false, &[]).file; let at = f.windows(4).position(|w| w == b"avc1").unwrap(); f[at..at + 4].copy_from_slice(b"encv"); f }),
        ("half speed", { let mut f = video(false, &[]).file; let at = f.windows(4).position(|w| w == b"elst").unwrap(); f[at + 20..at + 24].copy_from_slice(&0x8000u32.to_be_bytes()); f }),
        ("no video", b"not a video at all, only some words".to_vec()),
        ("nothing", Vec::new()),
    ] { assert_eq!(index(&f).err().as_deref(), Some("this kind of video can't be trimmed"), "{what}"); }
}

// a damaged or hostile file: refused or cut, never a panic, and never a byte
// named that the file does not have
#[test]
fn a_damaged_video_is_no_panic() {
    let f = video(false, &[]).file;
    let end = f.windows(4).position(|w| w == b"mdat").unwrap();
    let cut = |f: &[u8]| if let Ok(m) = index(f) {
        for (a, b) in [(0, 500), (800, 1300), (0, u64::MAX), (u64::MAX, u64::MAX)] {
            if let Ok(c) = m.cut(a, b) { assert!(c.parts.iter().all(|(at, n)| at + n <= f.len() as u64)); }
        }
    };
    for at in 0..end {
        for v in [0u8, 1, 0x7f, 0x80, 0xff] { let mut g = f.clone(); g[at] = v; cut(&g); }
        if at % 4 == 0 { for v in [0u32, 1, u32::MAX, 0x7fff_ffff, 0x8000_0000] { let mut g = f.clone(); g[at..at + 4].copy_from_slice(&v.to_be_bytes()); cut(&g); } }
        cut(&f[..at]);
    }
}
