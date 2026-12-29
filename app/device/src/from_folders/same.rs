//! Whether a file changed on the computer is still the document that was
//! taken, or another one saved under its name (a scanner calls each one
//! scan.pdf). In doubt it is another: two files side by side lose nothing,
//! and one taken for a version of the other is out of sight.
use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom};

const PART: usize = 1 << 16;
// larger ones are not read as lines
const TEXT: u64 = 8 << 20;
// so many bytes in which a few repeat are blank: a page's white, a memo's silence
const RUN: u64 = 32;
// a point of colour or sound is 1, 2, 3, 4, 6 or 8 bytes, and each of these
// divides one of the two
const STEPS: [usize; 2] = [6, 8];

/// What programs write anew as a whole at each save, and people work on for
/// long: nothing of the bytes before is left in them
const WORKED_ON: &[&str] = &[
    "doc", "docm", "docx", "ppt", "pptm", "pptx", "xls", "xlsb", "xlsm", "xlsx", "odg", "odp", "ods", "odt", "key", "numbers", "pages", "one",
    "afdesign", "afphoto", "afpub", "ai", "blend", "drawio", "dwg", "indd", "kra", "psd", "xcf", "kdbx", "sqlite", "db",
];

/// Whether its bytes say nothing: the same file on the disk (`stayed`), of a
/// kind that is written anew at each save
pub(super) fn worked_on(name: &str, stayed: bool) -> bool {
    stayed && name.rsplit_once('.').is_some_and(|(_, e)| WORKED_ON.contains(&e.to_lowercase().as_str()))
}

/// `was` the bytes taken, `is` those there now; `stayed`: it is the same file
/// on the disk, not one made anew under the name
pub(super) fn same(stayed: bool, was: &mut (impl Read + Seek), is: &mut (impl Read + Seek)) -> io::Result<bool> {
    let (had, has) = (was.seek(SeekFrom::End(0))?, is.seek(SeekFrom::End(0))?);
    if had == 0 {
        return Ok(true);
    }
    // three quarters of what was there stand as they did, from its start and
    // from its end: added to, or changed in one place. Blank areas do not count
    let least = had.min(has);
    let front = alike(was, is, least, |at| (at, at))?;
    if front == had && had == has {
        return Ok(true);
    }
    let back = alike(was, is, least - front, |at| (had - at, has - at))?;
    let other = telling(was, front, had - back, (front + back) / 3)?;
    if 3 * other <= front + back {
        let stands = telling(was, 0, front, u64::MAX)? + telling(was, had - back, had, u64::MAX)?;
        // one that is all but blank says nothing
        if stands >= 3 * other && stands > had / 1000 {
            return Ok(true);
        }
    }
    // changed in many places: half of its lines are there
    if !stayed || had > TEXT || has > TEXT {
        return Ok(false);
    }
    let (Some(was), Some(is)) = (text(was)?, text(is)?) else { return Ok(false) };
    let mut there: HashMap<&str, usize> = HashMap::new();
    is.lines().filter(|l| !l.trim().is_empty()).for_each(|l| *there.entry(l).or_default() += 1);
    let (mut all, mut left) = (0u64, 0);
    for l in was.lines().filter(|l| !l.trim().is_empty()) {
        let says = l.len() as u64 - blank(l.as_bytes(), &mut Default::default());
        all += says;
        if let Some(n) = there.get_mut(l).filter(|n| **n > 0) {
            *n -= 1;
            left += says;
        }
    }
    Ok(all > 0 && 2 * left >= all)
}

// how many of the bytes there are not blank; no more is read once they are over `most`
fn telling(f: &mut (impl Read + Seek), from: u64, to: u64, most: u64) -> io::Result<u64> {
    let (mut buf, mut at, mut n, mut seen) = (vec![0; PART], from, 0, Seen::default());
    f.seek(SeekFrom::Start(from))?;
    while at < to && n <= most {
        let part = &mut buf[..(to - at).min(PART as u64) as usize];
        f.read_exact(part)?;
        at += part.len() as u64;
        // a run may be found out to have begun in the part before
        n = (n + part.len() as u64).saturating_sub(blank(part, &mut seen));
    }
    Ok(n)
}

// what `blank` knows of the bytes before: the last of them, how many there were,
// how long each step repeats, and up to where they are counted as blank
#[derive(Default)]
struct Seen {
    last: [u8; 8],
    at: u64,
    runs: [u64; 2],
    told: u64,
}

// how many bytes of long runs there are, those just before `part` too
fn blank(part: &[u8], s: &mut Seen) -> u64 {
    let mut n = 0;
    for b in part {
        for (step, run) in STEPS.iter().zip(&mut s.runs) {
            let as_before = s.at >= *step as u64 && s.last[(s.at as usize - step) % 8] == *b;
            *run = if as_before { *run + 1 } else { 0 };
            let long = *run + *step as u64;
            if as_before && long >= RUN {
                n += s.at + 1 - s.told.max(s.at + 1 - long);
                s.told = s.at + 1;
            }
        }
        s.last[s.at as usize % 8] = *b;
        s.at += 1;
    }
    n
}

fn text(f: &mut (impl Read + Seek)) -> io::Result<Option<String>> {
    let mut bytes = Vec::new();
    f.seek(SeekFrom::Start(0))?;
    f.read_to_end(&mut bytes)?;
    Ok(String::from_utf8(bytes).ok().filter(|t| !t.contains('\0')))
}

// how many bytes are the same, one part after another, up to `most`. `place`:
// where in each a part is, counted from the start, or its end from the end
fn alike(a: &mut (impl Read + Seek), b: &mut (impl Read + Seek), most: u64, place: impl Fn(u64) -> (u64, u64)) -> io::Result<u64> {
    let back = place(0) != (0, 0) || place(1) != (1, 1);
    let (mut x, mut y, mut n) = (vec![0; PART], vec![0; PART], 0);
    while n < most {
        let len = (most - n).min(PART as u64);
        let (p, q) = place(if back { n + len } else { n });
        a.seek(SeekFrom::Start(p))?;
        b.seek(SeekFrom::Start(q))?;
        let (x, y) = (&mut x[..len as usize], &mut y[..len as usize]);
        a.read_exact(x)?;
        b.read_exact(y)?;
        if x == y {
            n += len;
            continue;
        }
        let pairs = x.iter().zip(y.iter());
        let same = if back { pairs.rev().take_while(|(x, y)| x == y).count() } else { pairs.take_while(|(x, y)| x == y).count() };
        return Ok(n + same as u64);
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn is(name: &str, stayed: bool, was: &[u8], now: &[u8]) -> bool {
        worked_on(name, stayed) || same(stayed, &mut Cursor::new(was), &mut Cursor::new(now)).unwrap()
    }
    // bytes with nothing in common, as two scans have
    fn scan(seed: u32, len: usize) -> Vec<u8> {
        let mut x = seed;
        (0..len).map(|_| { x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (x >> 24) as u8 }).collect()
    }

    #[test]
    fn a_change_is_told_from_another_document() {
        let long: String = (0..9000).map(|i| format!("line {i} of a long letter\n")).collect();
        let mid = long.replacen("line 4500 ", "another line ", 1);
        for stayed in [false, true] {
            assert!(is("a.txt", stayed, b"bill", b"bill, paid"));
            assert!(is("a.txt", stayed, long.as_bytes(), mid.as_bytes()) && is("a.txt", stayed, mid.as_bytes(), long.as_bytes()));
            assert!(is("a.txt", stayed, long.as_bytes(), format!("Dear Ann\n{long}").as_bytes()));
            assert!(!is("a.txt", stayed, b"the lease", b"") && is("a.txt", stayed, b"", b"the lease"));
            // two scans, with the same head and the same end
            let scans = [1, 2].map(|n| [&b"%PDF-1.7\n"[..], &scan(n, 200_000), b"%%EOF\n"].concat());
            assert!(!is("scan.pdf", stayed, &scans[0], &scans[1]) && !is("scan.jpg", stayed, &scans[0], &scans[1]));
            // a note put on it, as a PDF is saved
            assert!(is("scan.pdf", stayed, &scans[0], &[&scans[0][..], b"a note %%EOF\n"].concat()));
            // two months of one list
            let list = |m: u32| (1..29).fold(String::from("date,to,amount\n"), |l, d| l + &format!("2026-{m:02}-{d:02},shop {},{}\n", d * m, d * 7 * m));
            assert!(!is("export.csv", stayed, list(3).as_bytes(), list(4).as_bytes()));
        }
        // in many places, in the same file
        let many = long.replace("7 of a", "7 of the");
        assert!(is("a.txt", true, long.as_bytes(), many.as_bytes()));
        // saved anew as a whole by the program it is worked on in
        assert!(is("Report.DOCX", true, &scan(1, 9000), &scan(2, 9000)) && !is("Report.docx", false, &scan(1, 9000), &scan(2, 9000)));
    }

    // the white of a page, the silence of a memo: the same in any two
    #[test]
    fn blank_areas_say_nothing() {
        // 200 dots to a row of a page, three bytes each; and sound of 16 bits
        let page = |seed: u32, rows: usize, paper: [u8; 3]| {
            let row = |i: usize| if i < rows { scan(seed + i as u32, 600) } else { paper.repeat(200) };
            [b"BM a header of a picture\0\0".to_vec(), (0..300).flat_map(|i| row((i + 250) % 300)).collect()].concat()
        };
        let memo = |seed: u32| [b"RIFF WAVE fmt data".to_vec(), scan(seed, 20_000), vec![0; 200_000]].concat();
        for stayed in [false, true] {
            for paper in [[255; 3], [250, 240, 200]] {
                assert!(!is("scan.bmp", stayed, &page(1, 40, paper), &page(500, 40, paper)), "{paper:?}");
                // a page with next to nothing on it, then a letter
                let empty = [&page(1, 0, paper)[..], b"."].concat();
                assert!(!is("scan.bmp", stayed, &empty, &page(500, 40, paper)));
                // drawn on, it is the one it was
                let mut drawn = page(1, 40, paper);
                drawn[30_000..30_090].fill(7);
                assert!(is("scan.bmp", stayed, &page(1, 40, paper), &drawn));
            }
            assert!(!is("memo.wav", stayed, &memo(1), &memo(2)));
            assert!(is("memo.wav", stayed, &memo(1), &[memo(1), scan(3, 9000)].concat()));
            // a form's lines are the same in each
            let form = |who: &str| format!("{}\n", "_".repeat(70)).repeat(20) + who;
            assert!(!is("form.txt", stayed, form("Ann Smith, 12 May\nthe lease").as_bytes(), form("Bo Jones, 3 June\na bill").as_bytes()));
        }
    }
}
