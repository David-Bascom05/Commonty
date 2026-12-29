//! A damaged PDF, mended: every damaged file is made here, from one of ours
mod support;
use commonty_pdf::{Cancel, Document, Limits};
use commonty_pdf_edit::{is_damaged, lock, mended, save, Arrangement, Lost, Refused, SEAL_RANDOM};
use support::{objects, open, other, shown, stream, swap, table};

fn mend(d: &Document) -> (Document, Lost) {
    let c = Cancel::new();
    let was = d.data().to_vec();
    let (new, lost) = mended(d, &c).unwrap();
    assert_eq!(d.data(), was);
    // whole for us, and for another program
    assert!(!is_damaged(&new, &c).unwrap());
    if !new.has_lock() {
        other(new.data(), "qpdf", &["--check", "FILE"]);
    }
    // it is changed as any other PDF
    let n = new.pages(&c).unwrap().len();
    let mut a = Arrangement::of(n);
    a.rotate(0, 1);
    save(&new, &a, &c).unwrap();
    (new, lost)
}
fn says(d: &Document) -> Vec<String> {
    shown(d).into_iter().map(|(s, _)| s).collect()
}
fn names(all: &[usize]) -> Vec<String> {
    all.iter().map(|n| format!("Page {n}")).collect()
}
fn cut(f: &[u8], at: &str) -> Vec<u8> {
    let at = f.windows(at.len()).position(|w| w == at.as_bytes()).expect(at);
    f[..at].to_vec()
}

#[test]
fn a_whole_file_is_not_mended() {
    for f in [table(&objects(4)), stream(&objects(4))] {
        let d = open(f);
        assert!(!is_damaged(&d, &Cancel::new()).unwrap());
        assert_eq!(mended(&d, &Cancel::new()).err(), Some(Refused::Unchanged));
    }
}

#[test]
fn what_only_leads_to_the_pages_is_made_anew_and_nothing_is_lost() {
    let (t, s) = (table(&objects(7)), stream(&objects(7)));
    let page = t.windows(13).position(|w| w == b"0000000015 00").unwrap();
    for (what, f) in [
        ("no startxref", swap(&t, "startxref", "startxxxx")),
        ("cut in its end", t[..t.len() - 60].to_vec()),
        ("a wrong offset", [&t[..page], b"0000000016 00", &t[page + 13..]].concat()),
        ("a mail before it", [b"From: a mail\n".to_vec(), t.clone()].concat()),
        ("no table at all", cut(&t, "xref\n0 ")),
        ("line ends made longer", String::from_utf8_lossy(&t).replace("\nendobj\n", "\r\nendobj\r\n").into_bytes()),
        ("a stream's end", swap(&s, "startxref", "startxxxx")),
    ] {
        let d = open(f);
        let (new, lost) = mend(&d);
        // without the end nothing says which object has the title
        let titled = what != "no table at all";
        assert_eq!((shown(&new), lost), (shown(&open(t.clone())), Lost { perhaps_details: !titled, ..Lost::default() }), "{what}");
        assert_eq!(new.title().as_deref(), titled.then_some("Pages (ours)"), "{what}");
    }
}

#[test]
fn pages_whose_part_of_the_tree_is_gone_stand_where_it_stood() {
    let all = objects(7);
    let without = |gone: &[usize]| {
        let o: Vec<_> = all.iter().map(|(n, b)| (*n, if gone.contains(n) { "null".to_string() } else { b.clone() })).collect();
        [open(table(&o)), open(stream(&o))]
    };
    // 5, 6 and 7 are the nodes, of three pages each
    for d in without(&[6]) {
        assert_eq!(d.pages(&Cancel::new()).unwrap().iter().map(|p| p.id.num).collect::<Vec<_>>(), [8, 10, 12, 14, 16, 18, 20]);
        let (new, lost) = mend(&d);
        // their font was the node's: without it they are only partly there
        assert_eq!(says(&new), [names(&[1, 2, 3]), vec![String::new(); 3], names(&[7])].concat());
        assert_eq!(lost, Lost { placed: 3, partly: vec![3, 4, 5], ..Lost::default() });
    }
    // the root of the tree, the catalog, and both
    for (gone, more) in [(&[2][..], true), (&[1], false), (&[1, 2], true)] {
        for d in without(gone) {
            let (new, lost) = mend(&d);
            assert_eq!(says(&new), names(&[1, 2, 3, 4, 5, 6, 7]), "{gone:?}");
            assert_eq!((lost.pages, &lost.partly[..], lost.perhaps_more), (0, &[][..], more), "{gone:?}");
            assert_eq!(lost.perhaps_these, gone.contains(&1));
        }
    }
    // a page itself: 8, 10, 12 and on are the pages
    for d in without(&[10]) {
        let (new, lost) = mend(&d);
        assert_eq!((says(&new), lost), (names(&[1, 3, 4, 5, 6, 7]), Lost { pages: 1, ..Lost::default() }));
    }
    // and what one of them says
    for d in without(&[11]) {
        // null is no damage by itself
        assert_eq!(mended(&d, &Cancel::new()).err(), Some(Refused::Unchanged));
        let (new, lost) = mend(&open(swap(d.data(), "startxref", "startxxxx")));
        assert_eq!((says(&new)[1].as_str(), lost), ("", Lost { partly: vec![1], ..Lost::default() }));
    }
}

#[test]
fn a_page_taken_out_before_does_not_come_back() {
    // an update took page 2 out of its node, and its bytes are still in the file. Then a node of others is lost
    let c = Cancel::new();
    let d = open(table(&objects(7)));
    let mut a = Arrangement::of(7);
    a.delete(1);
    let whole = save(&d, &a, &c).unwrap();
    let mut o = objects(7);
    o[4].1 = o[4].1.replace("8 0 R 10 0 R 12 0 R", "8 0 R 12 0 R");
    o[5].1 = "null".into();
    let d = open(table(&o));
    assert_eq!(mend(&d).0.pages(&c).unwrap().len(), 6);
    assert_eq!(says(&whole), names(&[1, 3, 4, 5, 6, 7]));
}

#[test]
fn a_stream_that_breaks_off_keeps_what_there_is_of_it() {
    use std::io::Write;
    let c = Cancel::new();
    let text: String = (0..400).map(|i| format!("BT /F1 8 Tf 40 {} Td (Line {i} {}) Tj ET\n", 390 - i, i * 7919 % 1000)).collect();
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    z.write_all(text.as_bytes()).unwrap();
    let packed = z.finish().unwrap();
    let mut f = table(&objects(2)[..6]);
    f.truncate(f.windows(5).position(|w| w == b"xref\n").unwrap());
    f.extend(format!("7 0 obj\n<< /Filter /FlateDecode /Length {} >>\nstream\n", packed.len()).bytes());
    f.extend(&packed[..packed.len() / 2]);
    let d = open(f);
    let (new, lost) = mend(&d);
    assert_eq!(lost.partly, [0]);
    assert!(lost.pages == 1 && !lost.perhaps_more, "{lost:?}");
    let was = d.page_text(&d.pages(&c).unwrap()[0], &c).unwrap().lines().len();
    let p = new.pages(&c).unwrap();
    // up to its last whole step, however much of the rest could be unpacked
    let data = new.stream_data(&new.resolve(&p[0].dict[&commonty_pdf::Name::new("Contents")]), &c).unwrap();
    assert!(data.ends_with(b"ET") || data.ends_with(b"Tj") || data.ends_with(b"Td") || data.ends_with(b"Tf") || data.ends_with(b"BT"));
    assert!(was > 50 && new.page_text(&p[0], &c).unwrap().lines().len() == was, "{was}");
}

#[test]
fn a_contents_list_a_form_and_files_that_are_lost_are_told() {
    let mut o = objects(2);
    o[0].1 = "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R /AcroForm << /Fields [12 0 R] >> /Names << /EmbeddedFiles << /Names [(a) 13 0 R] >> >> >>".into();
    let whole = [(10, "<< /First 11 0 R /Last 11 0 R /Count 1 >>"), (11, "<< /Title (One) /Parent 10 0 R /Dest [6 0 R /Fit] >>"), (12, "<< /FT /Tx /T (Name) /V (Zoe) >>"), (13, "<< /Type /Filespec /F (a) >>")];
    let made = |gone: usize| {
        let mut o = o.clone();
        while o.len() < 9 { o.push((o.len() + 1, "null".into())); }
        o.extend(whole.iter().map(|(n, b)| (*n, if *n == gone { "null" } else { b }.to_string())));
        swap(&table(&o), "startxref", "startxxxx")
    };
    for (gone, want) in [(0, Lost::default()), (11, Lost { contents: true, ..Lost::default() }), (12, Lost { form: true, ..Lost::default() }), (13, Lost { files: true, ..Lost::default() })] {
        assert_eq!(mend(&open(made(gone))).1, want, "{gone}");
    }
}

#[test]
fn a_locked_file_stays_locked_with_its_password() {
    let c = Cancel::new();
    for f in [table(&objects(4)), stream(&objects(4))] {
        let shut = lock(&open(f), "sesame", &[9; SEAL_RANDOM], &c).unwrap().data().to_vec();
        let shut = swap(&shut, "startxref", "startxxxx");
        assert!(matches!(Document::open(shut.clone(), Limits::default(), &c), Err(commonty_pdf::Error::Encrypted)));
        let d = Document::open_with(shut, "sesame", Limits::default(), &c).unwrap();
        let (new, lost) = mend(&d);
        assert_eq!((says(&new), lost), (names(&[1, 2, 3, 4]), Lost::default()));
        let new = new.data().to_vec();
        assert!(matches!(Document::open(new.clone(), Limits::default(), &c), Err(commonty_pdf::Error::Encrypted)));
        assert_eq!(says(&Document::open_with(new, "sesame", Limits::default(), &c).unwrap()), names(&[1, 2, 3, 4]));
    }
}

#[test]
fn a_file_with_no_page_left_is_refused() {
    let o: Vec<_> = objects(2).into_iter().map(|(n, b)| (n, if b.contains("/Page /") || b.contains("/Type /Page ") { "null".into() } else { b })).collect();
    assert!(matches!(mended(&open(table(&o)), &Cancel::new()).err(), Some(Refused::Cannot(_))));
}

#[test]
fn files_damaged_at_random_are_mended_right_or_refused() {
    let c = Cancel::new();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut done, mut refused) = (0, 0);
    for round in 0..600 {
        let mut f = if round % 2 == 0 { table(&objects(5)) } else { stream(&objects(5)) };
        match round % 3 {
            0 => f.truncate(f.len() / 4 + next(f.len() * 3 / 4)),
            1 => for _ in 0..1 + next(8) { let at = next(f.len()); f[at] = next(256) as u8; },
            _ => { let at = next(f.len() - 40); f.drain(at..at + 1 + next(39)); }
        }
        let Ok(d) = Document::open(f, Limits::default(), &c) else { continue };
        match mended(&d, &c) {
            Ok((new, lost)) => {
                done += 1;
                assert!(!is_damaged(&new, &c).unwrap());
                // a page of the copy says what it says in the damaged one
                let now = shown(&new);
                assert_eq!(now, shown(&d), "{round}");
                assert!(lost.partly.iter().all(|p| *p < now.len()));
                // and what is lost is told: each of the five is there and says its words, or is among what is told
                let whole = (1..=5).filter(|n| now.iter().any(|(s, _)| *s == format!("Page {n}"))).count();
                let told = lost.pages + lost.partly.len() + if lost.perhaps_more { 5 } else { 0 };
                if round % 3 == 0 {
                    assert!(whole + told >= 5, "{round}: {now:?} {lost:?}");
                }
                // where bytes are other ones, qpdf also finds fault with what a page then draws
                if round % 15 == 0 {
                    other(new.data(), "qpdf", &["--check", "FILE"]);
                }
            }
            Err(Refused::Unchanged | Refused::Cannot(_)) => refused += 1,
            Err(e) => panic!("{round}: {e:?}"),
        }
    }
    assert!(done > 250, "{done} mended, {refused} not");
}
