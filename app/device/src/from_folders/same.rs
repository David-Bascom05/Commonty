//! Whether a file changed on the computer is still the document that was
//! taken, or another one saved under its name (a scanner calls each one
//! scan.pdf). In doubt it is another: two files side by side lose nothing,
//! and one taken for a version of the other is out of sight.
use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom};

const PART: usize = 1 << 16;
// larger ones are not read as lines
const TEXT: u64 = 8 << 20;

/// What programs write anew as a whole at each save, and people work on for
/// long: nothing of the bytes before is left in them
const WORKED_ON: &[&str] = &[
    "doc", "docm", "docx", "ppt", "pptm", "pptx", "xls", "xlsb", "xlsm", "xlsx", "odg", "odp", "ods", "odt", "key", "numbers", "pages", "one",
    "afdesign", "afphoto", "afpub", "ai", "blend", "drawio", "dwg", "indd", "kra", "psd", "xcf", "kdbx", "sqlite", "db",
];

/// `was` the bytes taken, `is` those there now; `stayed`: it is the same file
/// on the disk, not one made anew under the name
pub(super) fn same(name: &str, stayed: bool, was: &mut (impl Read + Seek), is: &mut (impl Read + Seek)) -> io::Result<bool> {
    let end = name.rsplit_once('.').map(|(_, e)| e.to_lowercase());
    if stayed && end.is_some_and(|e| WORKED_ON.contains(&e.as_str())) {
        return Ok(true);
    }
    let (had, has) = (was.seek(SeekFrom::End(0))?, is.seek(SeekFrom::End(0))?);
    if had == 0 {
        return Ok(true);
    }
    // three quarters of what was there stand as they did, from its start and
    // from its end: added to, or changed in one place
    let enough = had - had / 4;
    let least = had.min(has);
    let front = alike(was, is, least, |at| (at, at))?;
    if front >= enough || front + alike(was, is, least - front, |at| (had - at, has - at))? >= enough {
        return Ok(true);
    }
    // changed in many places: half of its lines are there
    if !stayed || had > TEXT || has > TEXT {
        return Ok(false);
    }
    let (Some(was), Some(is)) = (text(was)?, text(is)?) else { return Ok(false) };
    let mut there: HashMap<&str, usize> = HashMap::new();
    is.lines().filter(|l| !l.trim().is_empty()).for_each(|l| *there.entry(l).or_default() += 1);
    let (mut all, mut left) = (0, 0);
    for l in was.lines().filter(|l| !l.trim().is_empty()) {
        all += l.len();
        if let Some(n) = there.get_mut(l).filter(|n| **n > 0) {
            *n -= 1;
            left += l.len();
        }
    }
    Ok(all > 0 && 2 * left >= all)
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
        same(name, stayed, &mut Cursor::new(was), &mut Cursor::new(now)).unwrap()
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
}
