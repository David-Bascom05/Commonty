//! Files attached to a PDF, as another program finds them
mod support;
use commonty_pdf::{Cancel, Document};
use commonty_pdf_edit::{attach, attached, attachment, detach, Refused, MOST_ATTACHED};
use support::{objects, open, stream, table};

fn qpdf(bytes: &[u8], args: &[&str]) -> Vec<u8> {
    let f = std::env::temp_dir().join(format!("commonty-attached-{}-{:?}.pdf", std::process::id(), std::thread::current().id()));
    std::fs::write(&f, bytes).unwrap();
    let out = std::process::Command::new("qpdf").arg(&f).args(args).output().unwrap();
    std::fs::remove_file(&f).unwrap();
    assert!(out.status.success(), "{args:?} {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}
fn put(d: &Document, name: &str, b: &[u8]) -> Document {
    open(attach(d, name, b, &Cancel::new()).unwrap().data().to_vec())
}
fn names(d: &Document) -> Vec<String> {
    attached(d, &Cancel::new()).unwrap().into_iter().map(|a| a.name).collect()
}

// two files in a list of two parts, the second also pinned to a page, and a third only there
fn laden() -> Vec<(usize, String)> {
    let mut o = objects(3);
    let n = o.iter().map(|(n, _)| *n).max().unwrap() + 1;
    let page = o.iter().position(|(_, s)| s.contains("/Type /Page ")).unwrap();
    let id = |i: usize| format!("{} 0 R", n + i);
    let file = |s: &str| format!("<< /Type /EmbeddedFile /Params << /Size {} >> /Length {} >>\nstream\n{s}\nendstream", s.len(), s.len());
    let spec = |name: &str, i: usize| format!("<< /Type /Filespec /F ({name}) /Desc (About {name}) /EF << /F {} >> >>", id(i));
    let pin = |i: usize| format!("<< /Type /Annot /Subtype /FileAttachment /Rect [10 10 30 30] /Contents (Pinned) /FS {} >>", id(i));
    o[0].1 = format!("<< /Type /Catalog /Pages 2 0 R /AF [{} {}] /Names << /EmbeddedFiles << /Kids [{} {}] >> >> >>", id(3), id(4), id(6), id(7));
    let was = o[page].1.trim_end().trim_end_matches(">>").to_string();
    o[page].1 = format!("{was} /Annots [{} {} {}] >>", id(8), id(9), id(10));
    let more = [
        file("SECRET one"), file("SECRET two"), file("SECRET three"), spec("one.txt", 0), spec("..\\\\two.exe", 1), spec("three.txt", 2),
        format!("<< /Limits [(a) (a)] /Names [(a) {}] >>", id(3)), format!("<< /Limits [(b) (b)] /Names [(b) {}] >>", id(4)),
        pin(4), pin(5), format!("<< /Type /Annot /Subtype /Popup /Rect [40 40 90 90] /Parent {} >>", id(9)),
    ];
    o.extend(more.into_iter().enumerate().map(|(i, s)| (n + i, s)));
    o
}

#[test]
fn a_file_put_in_is_found_by_another_program_and_taken_out_it_is_gone() {
    let c = Cancel::new();
    for f in [table(&objects(3)), stream(&objects(3))] {
        let d = open(f);
        assert!(names(&d).is_empty());
        let many = b"many words ".repeat(1000);
        let two = put(&put(&d, "höuse plan.txt", b"SECRET plan"), "b.txt", &many);
        assert_eq!(names(&two), ["b.txt", "höuse plan.txt"]);
        assert_eq!(attached(&two, &c).unwrap()[0].size, Some(11_000));
        assert_eq!((attachment(&two, 0, &c).unwrap(), attachment(&two, 1, &c).unwrap()), (many.clone(), b"SECRET plan".to_vec()));
        let list = String::from_utf8(qpdf(two.data(), &["--list-attachments"])).unwrap();
        assert!(list.contains("höuse plan.txt") && list.contains("b.txt"), "{list}");
        assert_eq!(qpdf(two.data(), &["--show-attachment=b.txt"]), many);
        // twice under one name: two files
        let three = put(&two, "b.txt", b"other");
        assert_eq!(names(&three), ["b.txt", "b.txt", "höuse plan.txt"]);
        qpdf(three.data(), &["--check"]);
        let one = open(detach(&two, 1, &c).unwrap().data().to_vec());
        assert_eq!(names(&one), ["b.txt"]);
        assert!(!String::from_utf8_lossy(&qpdf(one.data(), &["--qdf", "--object-streams=disable", "-"])).contains("SECRET"));
        assert!(names(&open(detach(&one, 0, &c).unwrap().data().to_vec())).is_empty());
        assert_eq!(detach(&one, 1, &c).err(), Some(Refused::OtherFile));
        assert_eq!(attach(&d, "x", &vec![0; MOST_ATTACHED + 1], &c).err(), Some(Refused::TooMuch));
        assert!(attach(&d, "", b"x", &c).is_err() && attach(&d, "a\nb", b"x", &c).is_err());
    }
}

#[test]
fn files_of_another_program_are_listed_once_and_go_from_everywhere() {
    let c = Cancel::new();
    for f in [table(&laden()), stream(&laden())] {
        let d = open(f);
        let all = attached(&d, &c).unwrap();
        assert_eq!(names(&d), ["one.txt", "..\\two.exe", "three.txt"]);
        assert_eq!(all.iter().map(|a| (a.page, a.about.as_str(), a.size)).collect::<Vec<_>>(), [(None, "About one.txt", Some(10)), (None, "About ..\\two.exe", Some(10)), (Some(0), "About three.txt", Some(12))]);
        for (n, word) in [(0, "SECRET one"), (1, "SECRET two"), (2, "SECRET three")] {
            assert_eq!(attachment(&d, n, &c).unwrap(), word.as_bytes());
            let new = open(detach(&d, n, &c).unwrap().data().to_vec());
            let text = String::from_utf8_lossy(&qpdf(new.data(), &["--qdf", "--object-streams=disable", "-"])).into_owned();
            let left: Vec<bool> = ["SECRET one", "SECRET two", "SECRET three"].iter().map(|w| text.contains(w)).collect();
            assert_eq!(left, [n != 0, n != 1, n != 2], "{word}");
            assert_eq!(text.contains("/Popup"), n != 2);
        }
    }
}

#[test]
fn what_is_no_file_is_not_listed_and_a_loop_ends() {
    let c = Cancel::new();
    let mut o = laden();
    let last = o.len();
    // a list that leads to itself, a file that is none, and one that says it is packed and is not
    o[0].1 = o[0].1.replace("/Kids [", &format!("/Kids [{} 0 R ", last + 1));
    o.push((last + 1, format!("<< /Kids [{} 0 R] /Names [(z) << /EF << /F 1 0 R >> >> (y) 3 (x) << /F (gone) >>] >>", last + 1)));
    for (_, s) in &mut o {
        *s = s.replace("/Type /EmbeddedFile /Params << /Size 12 >>", "/Type /EmbeddedFile /Filter /FlateDecode /Params << /Size -5 >>");
    }
    let d = open(table(&o));
    assert_eq!(names(&d).len(), 3);
    assert_eq!(attached(&d, &c).unwrap()[2].size, None);
    assert!(attachment(&d, 2, &c).is_err());
}
