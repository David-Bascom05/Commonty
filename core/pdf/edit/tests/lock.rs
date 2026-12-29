//! PDFs locked with a password and freed of one, as qpdf and poppler open them too
mod support;
use commonty_pdf::{Cancel, Document, Error, Limits};
use commonty_pdf_edit::{lock, mark, make, unlock, Change, Made, Making, Mark, Refused, Shape, MOST_PASSWORD, SEAL_RANDOM};
use std::process::Command;
use support::{objects, open, shown, stream, table};

const RANDOM: [u8; SEAL_RANDOM] = { let mut r = [0; SEAL_RANDOM]; let mut i = 0; while i < SEAL_RANDOM { r[i] = (i * 73 + 11) as u8; i += 1; } r };

fn locked(d: &Document, password: &str) -> Vec<u8> {
    lock(d, password, &RANDOM, &Cancel::new()).unwrap().data().to_vec()
}
fn with(f: &[u8], password: &str) -> Result<Document, Error> {
    Document::open_with(f.to_vec(), password, Limits::default(), &Cancel::new())
}
/// A file with strings and streams of its own: a field and a note
fn told(f: Vec<u8>) -> Document {
    let field = Made { page: 0, bounds: [20.0, 20.0, 140.0, 40.0], name: "Zebra name".into(), required: false, kind: Making::Text { lines: false } };
    let d = make(&open(f), &[field], &[], &Cancel::new()).unwrap();
    let note = Mark { shape: Shape::Note([50.0, 60.0]), color: [255, 200, 0], text: "Zebra note".into() };
    open(mark(&d, &[(1, Change::On(note))], &Cancel::new()).unwrap().data().to_vec())
}
fn has(f: &[u8], what: &str) -> bool {
    f.windows(what.len()).any(|w| w == what.as_bytes())
}

#[test]
fn a_locked_pdf_opens_with_its_password_alone_and_is_the_same() {
    for f in [table(&objects(3)), stream(&objects(3))] {
        let d = told(f);
        for password in ["open sesame", "ñandú 🔑", &"x".repeat(MOST_PASSWORD)] {
            let new = locked(&d, password);
            assert!(has(d.data(), "Zebra") && !has(&new, "Zebra"), "nothing said in it is readable");
            for wrong in ["", "open Sesame", "x"] {
                assert_eq!(with(&new, wrong).err(), Some(Error::Encrypted), "{wrong}");
            }
            let there = with(&new, password).unwrap();
            assert_eq!(shown(&there), shown(&d));
            let free = unlock(&there, &Cancel::new()).unwrap();
            let free = open(free.data().to_vec());
            assert_eq!(shown(&free), shown(&d));
            assert!(!has(free.data(), "/Encrypt"));
            // what could not be done to it before can now
            let on = Change::On(Mark { shape: Shape::Note([50.0, 60.0]), color: [255, 200, 0], text: "x".into() });
            assert_eq!(mark(&there, &[(0, on.clone())], &Cancel::new()).err(), Some(Refused::Encrypted));
            assert!(mark(&free, &[(0, on)], &Cancel::new()).is_ok());
            // and another password
            assert!(with(&locked(&there, "second"), "second").is_ok());
        }
    }
}

#[test]
fn no_password_or_one_too_long_locks_nothing() {
    let d = open(table(&objects(1)));
    for bad in ["", &"x".repeat(MOST_PASSWORD + 1)] {
        assert_eq!(lock(&d, bad, &RANDOM, &Cancel::new()).err(), Some(Refused::TooMuch));
    }
    assert_eq!(unlock(&d, &Cancel::new()).err(), Some(Refused::Unchanged));
}

#[test]
fn the_same_words_are_not_locked_alike_twice() {
    let d = open(table(&objects(3)));
    let (a, b) = (locked(&d, "a"), lock(&d, "a", &[7; SEAL_RANDOM], &Cancel::new()).unwrap());
    assert_ne!(a, b.data());
    let seal = commonty_pdf::crypt::Sealer::new("a", &RANDOM).unwrap();
    assert_ne!(seal.data(b"the same"), seal.data(b"the same"));
    assert_eq!(format!("{seal:?}"), "Sealer { .. }");
}

#[test]
fn other_programs_open_what_was_locked_here() {
    let run = |args: &[&str]| match Command::new(args[0]).args(&args[1..]).output() {
        Ok(o) => Some((o.status.code().unwrap_or(-1), String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned())),
        Err(_) => { assert!(std::env::var_os("COMMONTY_PDF_TOOLS").is_none(), "{} is not installed", args[0]); None }
    };
    let dir = std::env::temp_dir();
    for (i, f) in [table(&objects(3)), stream(&objects(3))].into_iter().enumerate() {
        let d = told(f);
        let name = |what: &str| dir.join(format!("lock-{}-{i}-{what}.pdf", std::process::id())).to_str().unwrap().to_string();
        let (new, free) = (name("new"), name("free"));
        std::fs::write(&new, locked(&d, "open sesame")).unwrap();
        if let Some((code, says)) = run(&["qpdf", "--password=open sesame", "--check", &new]) {
            assert_eq!(code, 0, "{says}");
            assert!(says.contains("R = 6") && says.contains("AESv3") && says.contains("modify anything: allowed"), "{says}");
            assert_eq!(run(&["qpdf", "--password=other", "--check", &new]).unwrap().0, 2);
            assert_eq!(run(&["qpdf", "--password=open sesame", "--decrypt", &new, &free]).unwrap().0, 0);
            assert_eq!(shown(&open(std::fs::read(&free).unwrap())), shown(&d));
            std::fs::remove_file(&free).unwrap();
        }
        if let Some((_, says)) = run(&["pdftotext", "-upw", "open sesame", &new, "-"]) {
            assert!(says.contains("Page 2"), "{says}");
            assert!(run(&["pdftotext", &new, "-"]).unwrap().1.contains("Incorrect password"));
        }
        std::fs::remove_file(&new).unwrap();
    }
}
