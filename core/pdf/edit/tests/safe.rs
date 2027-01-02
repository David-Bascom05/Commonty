//! The threats of docs/design/pdf-edit.md: a save cut short, and files that must not be added to
mod support;
use commonty_pdf::{Cancel, Document, Limits};
use commonty_pdf_edit::{save, Arrangement, Refused};
use commonty_storage::client::Client;
use std::io::{self, Read};
use support::{objects, open, shown, stream, swap, table};

fn deleted(d: &Document) -> Result<Document, Refused> {
    let c = Cancel::new();
    let mut a = Arrangement::of(d.pages(&c)?.len());
    a.delete(0);
    save(d, &a, &c)
}

fn moved(d: &Document) -> Result<Document, Refused> {
    let c = Cancel::new();
    let mut a = Arrangement::of(d.pages(&c)?.len());
    a.reorder(0, 1);
    save(d, &a, &c)
}

#[test]
fn a_save_cut_at_any_byte_leaves_the_original_whole() {
    for f in [table(&objects(4)), stream(&objects(4))] {
        let old = open(f.clone());
        let new = moved(&old).unwrap();
        let (before, after) = (shown(&old), shown(&new));
        for cut in f.len()..new.data().len() {
            let part = &new.data()[..cut];
            assert_eq!(&part[..f.len()], &f[..]);
            // it opens too, as it was or as it was to be, and as nothing between
            let got = shown(&open(part.to_vec()));
            assert!(got == before || got == after, "cut at {cut}: {got:?}");
        }
    }
}

// gives what it has, then fails, as a disk or a copy does
struct Cut<'a>(&'a [u8]);
impl Read for Cut<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self.0.read(b)? {
            0 => Err(io::Error::other("cut")),
            n => Ok(n),
        }
    }
}

#[test]
fn storage_keeps_the_last_good_version_until_the_new_one_is_whole() {
    let dir = tempfile::TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    let old = table(&objects(4));
    let v1 = c.put("lease.pdf", &old).unwrap();
    let new = deleted(&open(old.clone())).unwrap();
    for (new, some) in [(moved(&open(old.clone())).unwrap(), old.len()), (deleted(&open(old.clone())).unwrap(), 400)] {
        for cut in [0, 1, some, some + 40, new.data().len() - 1] {
            assert!(c.put_reader_on("lease.pdf", Cut(&new.data()[..cut]), Some(v1)).is_err());
            assert_eq!(c.get("lease.pdf").unwrap(), old);
        }
    }
    let v2 = c.put_reader_on("lease.pdf", new.data(), Some(v1)).unwrap();
    assert_eq!(c.get("lease.pdf").unwrap(), new.data());
    // and the one before is still a version of it
    assert_ne!(v1, v2);
    assert!(c.versions_of("lease.pdf").iter().any(|v| v.id == v1));
}

// both ways of saving refuse, and for the same reason
fn why(f: Vec<u8>) -> Refused {
    let d = open(f);
    let why = deleted(&d).err().expect("refused");
    assert_eq!(moved(&d).err().as_ref(), Some(&why));
    why
}

#[test]
fn a_damaged_file_is_not_added_to() {
    let f = table(&objects(4));
    let damaged = |f: Vec<u8>| assert!(matches!(why(f), Refused::Damaged(_)));
    // no cross-reference to be found, a file cut short, an offset that leads nowhere: each was scanned
    damaged(swap(&f, "startxref", "startxxxx"));
    damaged(f[..f.len() - 60].to_vec());
    damaged(swap(&f, "0000000015 00000 n", "0000000016 00000 n"));
    // something before the header
    damaged([b"From: a mail\n".to_vec(), f.clone()].concat());
    // a page to be written anew whose dictionary is not closed, in the file or in an object stream
    for f in [f, stream(&objects(4))] {
        let d = open(swap(&f, "/Note (a\\rb) >>", "/Note (a\\rb)   "));
        let mut a = Arrangement::of(4);
        a.rotate(0, 1);
        assert!(matches!(save(&d, &a, &Cancel::new()).err(), Some(Refused::Damaged(_))));
    }
}

#[test]
fn a_page_tree_with_a_hole_is_not_written_anew_without_it() {
    let f = table(&objects(4));
    for (from, to) in [
        // a kid that is not there, the same twice, one that is no page, one of another generation, one that is no reference
        ("/Kids [7 0 R 9 0 R", "/Kids [7 0 R 0 0 R"),
        ("/Kids [7 0 R 9 0 R", "/Kids [7 0 R 7 0 R"),
        ("/Kids [7 0 R 9 0 R", "/Kids [7 0 R 8 0 R"),
        ("/Kids [7 0 R 9 0 R", "/Kids [7 0 R 9 1 R"),
        ("/Kids [7 0 R 9 0 R", "/Kids [7 0 R null "),
        // a node with no kids
        ("/Kids [13 0 R]", "/Kidz [13 0 R]"),
    ] {
        assert_eq!(why(swap(&f, from, to)), Refused::Damaged("its page tree has a hole"), "{to}");
    }
}

#[test]
fn numbers_too_high_and_revisions_in_a_loop_are_refused() {
    let f = table(&objects(4));
    let trailer = f.windows(7).position(|w| w == b"trailer").unwrap();
    let with = |extra: &str| [&f[..trailer], format!("trailer\n<< /Root 1 0 R {extra} >>\nstartxref\n{}\n%%EOF\n", trailer_xref(&f)).as_bytes()].concat();
    assert_eq!(why(with("/Size 4294967295")), Refused::Damaged("its object numbers are too high"));
    assert_eq!(why(with(&format!("/Size 15 /Prev {}", trailer_xref(&f)))), Refused::Damaged("its revisions lead back to themselves"));
}

fn trailer_xref(f: &[u8]) -> usize {
    f.windows(6).position(|w| w == b"\nxref\n").unwrap() + 1
}

#[test]
fn a_file_locked_without_a_password_is_changed_and_stays_so() {
    // the standard handler with an empty password and RC4: only what the reader asks for
    let f = table(&objects(2));
    let d = match Document::open(encrypted(&f), Limits::default(), &Cancel::new()) {
        Ok(d) => d,
        Err(e) => panic!("the test's own file: {e}"),
    };
    let new = deleted(&d).unwrap();
    assert!(new.has_lock() && Document::open(new.data().to_vec(), Limits::default(), &Cancel::new()).unwrap().has_lock());
}

fn encrypted(f: &[u8]) -> Vec<u8> {
    use commonty_pdf::crypt::{md5, rc4};
    const PAD: &[u8; 32] = b"\x28\xBF\x4E\x5E\x4E\x75\x8A\x41\x64\x00\x4E\x56\xFF\xFA\x01\x08\x2E\x2E\x00\xB6\xD0\x68\x3E\x80\x2F\x0C\xA9\xFE\x64\x53\x69\x7A";
    let (o, p, id) = ([0x55u8; 32], -4i32, [0xaau8; 16]);
    let key = md5(&[&PAD[..], &o, &p.to_le_bytes(), &id].concat());
    let u = rc4(&key[..5], PAD);
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02X}")).collect::<String>();
    let trailer = f.windows(7).position(|w| w == b"trailer").unwrap();
    let enc = format!("<< /Filter /Standard /V 1 /R 2 /Length 40 /P {p} /O <{}> /U <{}> >>", hex(&o), hex(&u));
    [&f[..trailer], format!("trailer\n<< /Size 11 /Root 1 0 R /ID [<{0}> <{0}>] /Encrypt {enc} >>\nstartxref\n{1}\n%%EOF\n", hex(&id), trailer_xref(f)).as_bytes()].concat()
}

#[test]
fn past_the_size_limit_nothing_is_made() {
    let f = table(&objects(4));
    let limits = Limits { file_bytes: f.len() + 10, ..Limits::default() };
    let d = Document::open(f, limits, &Cancel::new()).unwrap();
    assert_eq!(moved(&d).err(), Some(Refused::Pdf(commonty_pdf::Error::Limit("file size"))));
}

#[test]
fn a_file_changed_anywhere_is_saved_whole_or_refused() {
    let mut x = 0x9e37u64;
    let mut next = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n as u64) as usize
    };
    let mut saved = [0, 0];
    for round in 0..2000 {
        let mut f = if round % 2 == 0 { table(&objects(4)) } else { stream(&objects(4)) };
        for _ in 0..1 + next(3) {
            let at = next(f.len());
            f[at] = b"0 <>[]/()R9\xff"[next(12)];
        }
        let Ok(d) = Document::open(f.clone(), Limits::default(), &Cancel::new()) else { continue };
        if let Ok(new) = moved(&d) {
            assert!(new.data().starts_with(&f));
            assert_eq!(shown(&new)[2..], shown(&d)[2..]);
            saved[0] += 1;
        }
        if let Ok(new) = deleted(&d) {
            assert_eq!(shown(&new)[..], shown(&d)[1..]);
            saved[1] += 1;
        }
    }
    assert!(saved.iter().all(|n| *n > 200), "the test saves some: {saved:?}");
}
