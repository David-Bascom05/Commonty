//! What a file says of itself, and a copy without what it carries unseen, as another program reads them
mod support;
use commonty_pdf::{Cancel, Document};
use commonty_pdf_edit::{bared, details, tell, Refused, MOST_SAID};
use support::{objects, open, stream, table};

fn told(bytes: &[u8]) -> String {
    let f = std::env::temp_dir().join(format!("commonty-details-{}-{:?}.pdf", std::process::id(), std::thread::current().id()));
    std::fs::write(&f, bytes).unwrap();
    let run = |args: &[&str]| std::process::Command::new("qpdf").args(args).arg(&f).args(if args[0] == "--qdf" { vec!["-"] } else { vec![] }).output().unwrap();
    assert!(run(&["--check"]).status.success());
    let out = run(&["--qdf", "--object-streams=disable"]);
    std::fs::remove_file(&f).unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}
fn say(t: &str, a: &str, s: &str, k: &str) -> [String; 4] {
    [t, a, s, k].map(String::from)
}
fn put(d: &Document, to: &[String; 4]) -> Result<Document, Refused> {
    tell(d, to, &Cancel::new()).map(|n| open(n.data().to_vec()))
}
fn read(d: &Document) -> commonty_pdf_edit::Details {
    details(d, &Cancel::new()).unwrap()
}

// a file with everything unseen in it: each says SECRET and a number of its own
fn laden() -> Vec<(usize, String)> {
    let mut o = objects(3);
    let n = o.iter().map(|(n, _)| *n).max().unwrap() + 1;
    let page = o.iter().position(|(_, s)| s.contains("/Type /Page ")).unwrap();
    let id = |i: usize| format!("{} 0 R", n + i);
    let stream = |d: &str, s: &str| format!("<< {d} /Length {} >>\nstream\n{s}\nendstream", s.len());
    o[0].1 = format!("<< /Type /Catalog /Pages 2 0 R /Metadata {} /OpenAction {} /Names << /EmbeddedFiles << /Names [(a.txt) {}] >> /JavaScript << /Names [(x) {}] >> >> /AF [{}] /AA << /WC {} >> /PieceInfo << /Own << /Private (SECRET12) >> >> >>",
        id(0), id(1), id(2), id(1), id(2), id(1));
    let was = o[page].1.trim_end().trim_end_matches(">>").to_string();
    o[page].1 = format!("{was} /Annots [{} {}] /AA << /O << /S /JavaScript /JS (SECRET8) >> >> /LastModified (SECRET9) /PieceInfo << /X (SECRET10) >> >>", id(4), id(5));
    let more = [
        stream("/Type /Metadata /Subtype /XML", "<x>SECRET1</x>"),
        "<< /S /JavaScript /JS (SECRET2) >>".into(),
        format!("<< /Type /Filespec /F (SECRET3.txt) /EF << /F {} >> >>", id(3)),
        stream("/Type /EmbeddedFile", "SECRET4"),
        format!("<< /Type /Annot /Subtype /FileAttachment /Rect [10 10 30 30] /Contents (SECRET5) /FS {} >>", id(2)),
        "<< /Type /Annot /Subtype /Link /Rect [50 50 90 90] /Contents (Stays) /A << /S /Launch /F (SECRET6) >> >>".into(),
    ];
    o.extend(more.into_iter().enumerate().map(|(i, s)| (n + i, s)));
    o
}

#[test]
fn a_title_is_put_in_changed_and_taken_out() {
    for f in [table(&objects(3)), stream(&objects(3))] {
        let one = put(&open(f), &say("Lease", "Ann  Lee", "", "rent, höuse")).unwrap();
        assert_eq!((read(&one).said, one.title()), (say("Lease", "Ann Lee", "", "rent, höuse"), Some("Lease".into())));
        assert!(told(one.data()).contains("/Author (Ann Lee)"));
        let two = put(&one, &say("Contract", "", "Rent", "")).unwrap();
        assert_eq!(read(&two).said, say("Contract", "", "Rent", ""));
        // what it said before is not in the file any more
        let all = told(two.data());
        assert!(!all.contains("Lease") && !all.contains("Ann"), "{all}");
        assert_eq!(put(&two, &say("Contract", "", "Rent", "")).err(), Some(Refused::Unchanged));
        assert_eq!(put(&two, &say(&"x".repeat(MOST_SAID + 1), "", "", "")).err(), Some(Refused::TooMuch));
    }
}

#[test]
fn the_other_account_of_itself_does_not_go_on_saying_the_old_title() {
    for f in [table(&laden()), stream(&laden())] {
        let d = put(&open(f), &say("New", "", "", "")).unwrap();
        assert!(!told(d.data()).contains("SECRET1<"));
    }
}

#[test]
fn a_copy_without_what_is_unseen_has_none_of_it() {
    for f in [table(&laden()), stream(&laden())] {
        let d = put(&open(f), &say("SECRET11", "", "", "")).unwrap();
        let had = read(&d);
        assert!(had.files == 1 && had.scripts >= 3, "{had:?}");
        let new = open(bared(&d, &Cancel::new()).unwrap().data().to_vec());
        assert_eq!(read(&new), Default::default());
        let all = told(new.data());
        assert!(!all.contains("SECRET"), "{all}");
        // the pages, and a note that is no secret, stay
        assert!(all.contains("(Stays)"));
        assert_eq!(support::shown(&new), support::shown(&d));
    }
}
