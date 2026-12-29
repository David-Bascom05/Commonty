//! A PDF with a password that is changed keeps its lock: whatever is done to it, in every kind of lock there is
mod support;
use commonty_pdf::{Cancel, Document, Error, Limits};
use commonty_pdf_edit::*;
use std::process::Command;
use support::{objects, open, shown, stream, table};

const RANDOM: [u8; SEAL_RANDOM] = { let mut r = [0; SEAL_RANDOM]; let mut i = 0; while i < SEAL_RANDOM { r[i] = (i * 91 + 7) as u8; i += 1; } r };
const PASSWORD: &str = "open sesame";

fn with(f: &[u8], password: &str) -> Result<Document, Error> {
    Document::open_with(f.to_vec(), password, Limits::default(), &Cancel::new())
}
fn run(args: &[&str]) -> Option<(i32, String)> {
    match Command::new(args[0]).args(&args[1..]).output() {
        Ok(o) => Some((o.status.code().unwrap_or(-1), String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned())),
        Err(_) => { assert!(std::env::var_os("COMMONTY_PDF_TOOLS").is_none(), "{} is not installed", args[0]); None }
    }
}
fn has(f: &[u8], what: &str) -> bool {
    f.windows(what.len()).any(|w| w == what.as_bytes())
}

/// A form, a note, a contents list, a title and an attached file: strings and streams of every kind
fn base(f: Vec<u8>) -> Document {
    let c = Cancel::new();
    let field = Made { page: 0, bounds: [20.0, 20.0, 140.0, 40.0], name: "Zebra field".into(), required: false, kind: Making::Text { lines: false }, letters: None };
    let d = make(&open(f), &[field], &[], &[], &c).unwrap();
    let d = mark(&d, &[(1, Change::On(note("Zebra note")))], &c).unwrap();
    let d = contents(&d, &[Entry { title: "Zebra line".into(), depth: 0, to: To::Page(1, 0.0) }], &c).unwrap();
    let d = attach(&d, "zebra.txt", b"Zebra attached", &c).unwrap();
    open(tell(&d, &["Zebra title".into(), "Zebra author".into(), String::new(), String::new()], &c).unwrap().data().to_vec())
}
fn note(text: &str) -> Mark {
    Mark { shape: Shape::Note([50.0, 60.0]), color: [255, 200, 0], text: text.into() }
}

/// The same file under each kind of lock: ours, and those qpdf makes
fn locked(d: &Document, tag: &str) -> Vec<(&'static str, Vec<u8>)> {
    let mut out = vec![("ours", lock(d, PASSWORD, &RANDOM, &Cancel::new()).unwrap().data().to_vec())];
    let dir = std::env::temp_dir();
    let name = |what: &str| dir.join(format!("held-{}-{tag}-{what}.pdf", std::process::id())).to_str().unwrap().to_string();
    let (from, to) = (name("from"), name("to"));
    std::fs::write(&from, d.data()).unwrap();
    for (kind, args) in [
        ("rc4 40", &["40", "--"][..]),
        ("rc4 128", &["128", "--use-aes=n", "--"]),
        ("aes 128", &["128", "--use-aes=y", "--"]),
        ("aes 128, metadata open", &["128", "--cleartext-metadata", "--"]),
        ("aes 256", &["256", "--"]),
        ("aes 256, for reading only", &["256", "--modify=none", "--"]),
    ] {
        // the owner's password is another
        let all = [&["qpdf", "--allow-weak-crypto", "--encrypt", PASSWORD, "owner"][..], args, &[&from, &to]].concat();
        let Some((code, says)) = run(&all) else { break };
        assert_eq!(code, 0, "{kind}: {says}");
        out.push((kind, std::fs::read(&to).unwrap()));
        std::fs::remove_file(&to).unwrap();
    }
    std::fs::remove_file(&from).unwrap();
    out
}

type Tool = (&'static str, fn(&Document) -> Result<Document, Refused>);

const TOOLS: [Tool; 20] = [
    ("mark", |d| mark(d, &[(0, Change::On(note("Zebra two")))], &Cancel::new())),
    ("mark off", |d| {
        let page = &d.pages(&Cancel::new()).unwrap()[1];
        let id = marks(d, page)[0].at;
        mark(d, &[(1, Change::Off(id))], &Cancel::new())
    }),
    ("make", |d| make(d, &[Made { page: 2, bounds: [20.0, 20.0, 40.0, 40.0], name: "Zebra box".into(), required: true, kind: Making::Text { lines: true }, letters: None }], &[], &[], &Cancel::new())),
    ("letters", |d| { let f = commonty_pdf_edit::fields(d, &d.pages(&Cancel::new())?[0]); make(d, &[], &[], &[(f.iter().find(|f| !matches!(f.kind, commonty_pdf_edit::Kind::Tick { .. })).ok_or(commonty_pdf_edit::Refused::OtherFile)?.of, commonty_pdf_edit::Letters { face: commonty_pdf_edit::lines::Face::SerifBold, size: 9.0, color: [200, 0, 0] })], &Cancel::new()) }),
    ("fill", |d| {
        let of = fields(d, &d.pages(&Cancel::new()).unwrap()[0])[0].of;
        fill(d, &[(of, "Zebra answer".into())], &Cancel::new())
    }),
    ("turn", |d| save(d, &Arrangement::placed(4, (0..4).rev().map(|page| Placed { page, quarters: 1 }).collect()).unwrap(), &Cancel::new())),
    ("delete", |d| save(d, &Arrangement::placed(4, vec![Placed { page: 1, quarters: 0 }, Placed { page: 3, quarters: 2 }]).unwrap(), &Cancel::new())),
    ("join another", |d| join(d, &[(&open(table(&objects(2))), vec![1])], &Cancel::new())),
    ("join its own", |d| join(d, &[(d, vec![1])], &Cancel::new())),
    ("crop", |d| crop(d, &[(0, Some([10.0, 10.0, 200.0, 350.0]))], &Cancel::new())),
    ("redact", |d| redact(d, &[(0, vec![[0.0, 280.0, 300.0, 340.0]])], &Cancel::new()).map(|r| r.doc)),
    ("tell", |d| tell(d, &["Zebra other".into(), String::new(), String::new(), String::new()], &Cancel::new())),
    ("bared", |d| bared(d, &Cancel::new())),
    ("sheets", |d| sheets(d, Sheets::Of(2), &Cancel::new())),
    ("flat", |d| {
        let of = fields(d, &d.pages(&Cancel::new()).unwrap()[0])[0].of;
        flat(&fill(d, &[(of, "Zebra answer".into())], &Cancel::new())?, &Cancel::new())
    }),
    ("contents", |d| contents(d, &[Entry { title: "Zebra new".into(), depth: 0, to: To::Page(0, 0.0) }], &Cancel::new())),
    ("attach", |d| attach(d, "more.txt", b"Zebra more", &Cancel::new())),
    ("detach", |d| detach(d, 0, &Cancel::new())),
    ("numbers", |d| commonty_pdf_edit::run(d, Runs::Words, Some(&Running::Words { text: "Zebra top".into(), top: true, side: 0, size: 10.0, from: 0 }), &Cancel::new())),
    ("retype", |d| retype(d, &[(0, 0, "Page 9".into())], &Cancel::new())),
];

/// All that can be seen of it, but how it is locked
fn said(d: &Document) -> String {
    let c = Cancel::new();
    let pages = d.pages(&c).unwrap();
    let each: Vec<String> = pages.iter().map(|p| format!("{:?} {:?} {:?}", p.crop_box, marks(d, p).iter().map(|m| format!("{:?}", m.mark)).collect::<Vec<_>>(), fields(d, p).iter().map(|f| (f.name.clone(), format!("{:?}", f.value))).collect::<Vec<_>>())).collect();
    let held: Vec<(String, Vec<u8>)> = attached(d, &c).unwrap().iter().enumerate().map(|(i, a)| (a.name.clone(), attachment(d, i, &c).unwrap())).collect();
    let lines: Vec<String> = d.outline(&pages, &d.places(&pages, &c).unwrap(), &c).unwrap().iter().map(|o| o.title.clone()).collect();
    format!("{:?} {each:?} {:?} {held:?} {lines:?}", shown(d), details(d, &c).unwrap())
}

#[test]
fn whatever_is_done_to_a_locked_pdf_it_stays_locked_and_is_what_the_open_one_becomes() {
    let dir = std::env::temp_dir();
    for (i, f) in [table(&objects(4)), stream(&objects(4))].into_iter().enumerate() {
        let d = base(f);
        for (kind, file) in locked(&d, &i.to_string()) {
            let was = with(&file, PASSWORD).unwrap();
            for (what, tool) in TOOLS {
                let tag = format!("{what}, {kind}, {i}");
                let new = tool(&was).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
                let bytes = new.data().to_vec();
                assert!(!has(&bytes, "Zebra") && !has(&bytes, "(Page "), "{tag}: something in it is open");
                for wrong in ["", "Open sesame"] {
                    assert_eq!(with(&bytes, wrong).err(), Some(Error::Encrypted), "{tag}");
                }
                let there = with(&bytes, PASSWORD).unwrap_or_else(|e| panic!("{tag}: {e:?}"));
                assert_eq!(said(&there), said(&tool(&d).unwrap()), "{tag}");
                if kind != "ours" {
                    assert!(with(&bytes, "owner").is_ok(), "{tag}: its owner's password opens it still");
                }
                // and it can be changed again
                assert!(mark(&there, &[(0, Change::On(note("again")))], &Cancel::new()).is_ok(), "{tag}");
                let name = dir.join(format!("held-{}-{i}.pdf", std::process::id()));
                std::fs::write(&name, &bytes).unwrap();
                if let Some((code, says)) = run(&["qpdf", &format!("--password={PASSWORD}"), "--check", name.to_str().unwrap()]) {
                    assert_eq!(code, 0, "{tag}: {says}");
                }
                if let Some((code, says)) = run(&["pdftotext", "-upw", PASSWORD, name.to_str().unwrap(), "-"]) {
                    assert!(code == 0 && !says.contains("rror") && (says.contains("Page") || says.contains("Zebra")), "{tag}: {says}");
                }
                std::fs::remove_file(&name).unwrap();
            }
        }
    }
}

#[test]
fn an_update_leaves_every_byte_of_the_locked_file() {
    let d = base(table(&objects(4)));
    for (kind, file) in locked(&d, "bytes") {
        let new = mark(&with(&file, PASSWORD).unwrap(), &[(0, Change::On(note("x")))], &Cancel::new()).unwrap();
        assert!(new.data().starts_with(&file) && new.data().len() < file.len() + 4000, "{kind}");
    }
}

#[test]
fn a_locked_pdf_s_pages_do_not_go_into_another() {
    let d = base(table(&objects(4)));
    let shut = with(&locked(&d, "join")[0].1, PASSWORD).unwrap();
    assert_eq!(join(&d, &[(&shut, vec![0])], &Cancel::new()).err(), Some(Refused::Encrypted));
}

#[test]
fn a_smaller_copy_is_locked_as_the_original_is() {
    // much that packs well
    let mut o = objects(4);
    let long = format!("BT /F1 24 Tf 40 300 Td (Page 1) Tj ET\n{}", "% Zebra Zebra Zebra Zebra\n".repeat(4000));
    let at = o.iter().position(|(_, s)| s.contains("(Page 1)")).unwrap();
    o[at].1 = format!("<< /Length {} >>\nstream\n{long}\nendstream", long.len());
    let d = open(table(&o));
    for (kind, file) in locked(&d, "light") {
        // qpdf has packed it already
        let Ok(new) = lighter(&with(&file, PASSWORD).unwrap(), Detail::Good, &Cancel::new()) else { assert_ne!(kind, "ours"); continue };
        assert!(new.data().len() < file.len() && !has(new.data(), "Zebra"), "{kind}");
        assert_eq!(with(new.data(), "").err(), Some(Error::Encrypted));
        assert_eq!(shown(&with(new.data(), PASSWORD).unwrap()), shown(&d));
    }
}
