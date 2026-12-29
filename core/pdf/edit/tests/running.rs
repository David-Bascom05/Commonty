//! Numbers and a watermark over a file's pages, as other programs read them too
mod support;
use commonty_pdf::{Cancel, Document};
use commonty_pdf_edit::{pictures, Photo, run, running, save, Arrangement, Refused, Running, Runs};
use support::{objects, open, stream, table};

fn numbers(text: &str, top: bool, side: u8, from: usize, first: u32) -> Running {
    Running::Numbers { text: text.into(), top, side, size: 10.0, from, first }
}
fn watermark(text: &str) -> Running {
    Running::Watermark { text: text.into() }
}
fn put(d: &Document, what: &Running) -> Result<Document, Refused> {
    let which = match what { Running::Numbers { .. } => Runs::Numbers, Running::Words { .. } => Runs::Words, _ => Runs::Watermark };
    run(d, which, Some(what), &Cancel::new()).map(|n| open(n.data().to_vec()))
}
fn off(d: &Document, which: Runs) -> Document {
    open(run(d, which, None, &Cancel::new()).unwrap().data().to_vec())
}
fn has(d: &Document, which: Runs) -> bool {
    running(d, &d.pages(&Cancel::new()).unwrap(), which)
}
// what each page says, a line each, with where it is on the page as it is shown
fn lines(d: &Document) -> Vec<Vec<(String, [f64; 4])>> {
    let c = Cancel::new();
    d.pages(&c).unwrap().iter().map(|p| d.page_text(p, &c).unwrap().lines().iter().map(|l| (l.text.clone(), l.view_box(p))).collect()).collect()
}
fn says(d: &Document) -> Vec<Vec<String>> {
    lines(d).into_iter().map(|p| p.into_iter().map(|l| l.0).collect()).collect()
}
fn dots(d: &Document) -> Vec<Vec<u8>> {
    let c = Cancel::new();
    d.pages(&c).unwrap().iter().map(|p| d.render_page(p, 1.0, &c).unwrap().data).collect()
}
fn told(bytes: &[u8], program: &str, args: &[&str]) -> String {
    let f = std::env::temp_dir().join(format!("commonty-running-{}-{:?}.pdf", std::process::id(), std::thread::current().id()));
    std::fs::write(&f, bytes).unwrap();
    let out = std::process::Command::new(program).args(args.iter().map(|a| if *a == "FILE" { f.to_str().unwrap() } else { a })).output().unwrap();
    std::fs::remove_file(&f).unwrap();
    assert!(out.status.success(), "{program}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn every_page_says_its_number_upright_where_it_was_asked_for() {
    for f in [table(&objects(6)), stream(&objects(6))] {
        let d = open(f);
        let new = put(&d, &numbers("Page {n} of {of}", false, 1, 0, 1)).unwrap();
        assert!(has(&new, Runs::Numbers) && !has(&new, Runs::Watermark) && !has(&d, Runs::Numbers));
        for (i, (page, got)) in new.pages(&Cancel::new()).unwrap().iter().zip(lines(&new)).enumerate() {
            let (w, h) = page.size();
            let (_, b) = got.iter().find(|l| l.0 == format!("Page {} of 6", i + 1)).unwrap();
            assert!(((b[0] + b[2]) / 2.0 - w / 2.0).abs() < 1.0 && b[3] > h - 32.0 && b[3] < h && b[2] - b[0] > b[3] - b[1], "page {i}: {b:?} on {w} by {h}");
        }
        // another program reads them, on pages that are turned too
        let read = told(new.data(), "pdftotext", &["-layout", "FILE", "-"]);
        assert!((1..=6).all(|n| read.contains(&format!("Page {n} of 6"))), "{read}");
        told(new.data(), "qpdf", &["--check", "FILE"]);
    }
}

#[test]
fn numbers_begin_where_the_person_says_in_the_corners_and_with_six_digits() {
    let d = open(table(&objects(4)));
    let new = put(&d, &numbers("LH {n:6}", true, 2, 1, 98)).unwrap();
    assert_eq!(says(&new).iter().map(|p| p.iter().filter(|l| l.starts_with("LH")).cloned().collect::<String>()).collect::<Vec<_>>(), ["", "LH 000098", "LH 000099", "LH 000100"]);
    let (page, got) = (&new.pages(&Cancel::new()).unwrap()[1], &lines(&new)[1]);
    let b = got.iter().find(|l| l.0.starts_with("LH")).unwrap().1;
    assert!((page.size().0 - b[2] - 28.0).abs() < 1.0 && b[1] > 20.0 && b[3] < 45.0, "{b:?}");
}

#[test]
fn putting_them_on_again_replaces_them_and_taking_them_off_leaves_the_page_as_it_was() {
    let d = open(stream(&objects(3)));
    let mut now = put(&d, &numbers("{n}", false, 1, 0, 1)).unwrap();
    let mut size = 0;
    for i in 0..12 {
        now = put(&now, &watermark(["Draft", "Copy"][i % 2])).unwrap();
        now = put(&now, &numbers("No {n}", false, 0, 0, 1)).unwrap();
        // no page is wrapped once more each time
        let c = Cancel::new();
        let content = now.page_content(&now.pages(&c).unwrap()[0], &c).unwrap();
        if i == 2 { size = content.len(); } else if i > 2 && i % 2 == 0 { assert!(content.len() <= size + 40, "{} {size}", content.len()); }
    }
    for (i, p) in says(&now).iter().enumerate() {
        assert_eq!(p.iter().filter(|l| l.starts_with("No ")).count(), 1);
        assert!(p.contains(&format!("No {}", i + 1)) && p.concat().contains("Copy") && !p.concat().contains("Draft"), "{p:?}");
    }
    let clean = off(&off(&now, Runs::Watermark), Runs::Numbers);
    assert!(!has(&clean, Runs::Numbers) && !has(&clean, Runs::Watermark));
    assert_eq!((dots(&clean), says(&clean)), (dots(&d), says(&d)));
    // the words that went are not in the file any more
    let all = told(clean.data(), "qpdf", &["--qdf", "--object-streams=disable", "FILE", "-"]);
    assert!(!all.contains("(Draft)") && !all.contains("(Copy)") && !all.contains("(No 1)"));
    assert_eq!(run(&clean, Runs::Numbers, None, &Cancel::new()).err(), Some(Refused::Unchanged));
}

#[test]
fn a_page_that_leaves_its_state_open_or_scaled_does_not_move_them() {
    for content in ["q 0.5 0 0 0.5 30 30 cm q 1 0 0 rg BT /F1 24 Tf 40 300 Td (Page 1) Tj ET", "0.1 0 0 0.1 0 0 cm 1 0 0 rg BT /F1 24 Tf 400 2000 Td (Page 1) Tj ET", ""] {
        let mut o = objects(1);
        let last = o.len() - 1;
        o[last].1 = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
        let new = put(&open(table(&o)), &numbers("- {n} -", false, 1, 0, 7)).unwrap();
        let b = lines(&new)[0].iter().find(|l| l.0 == "- 7 -").unwrap_or_else(|| panic!("{content}: {:?}", lines(&new))).1;
        assert!(((b[0] + b[2]) / 2.0 - 150.0).abs() < 1.0 && b[3] > 368.0 && b[3] - b[1] > 8.0, "{content}: {b:?}");
        assert!(told(new.data(), "pdftotext", &["-layout", "FILE", "-"]).replace(' ', "").contains("-7-"));
    }
    let mut o = objects(1);
    let last = o.len() - 1;
    o[last].1 = "<< /Length 5 >>\nstream\nQ q Q\nendstream".into();
    assert!(matches!(put(&open(table(&o)), &numbers("{n}", false, 1, 0, 1)), Err(Refused::CannotOn(0, _))));
}

// 40 by 20 dots, blue on the left and red on the right, by another program
fn logo(turned: bool) -> std::sync::Arc<Photo> {
    let f = std::env::temp_dir().join(format!("commonty-logo-{}-{turned}.png", std::process::id()));
    let mut c = std::process::Command::new("convert");
    c.args(["-size", "20x20", "xc:blue", "xc:red", "+append"]);
    assert!(c.arg(&f).status().unwrap().success());
    let file = std::fs::read(&f).unwrap();
    std::fs::remove_file(&f).unwrap();
    std::sync::Arc::new(Photo::read(&file, &Cancel::new()).unwrap())
}

#[test]
fn a_picture_goes_pale_in_the_middle_of_every_page_and_comes_off_again() {
    let c = Cancel::new();
    let d = open(table(&objects(5)));
    let new = put(&d, &Running::Picture { photo: logo(false) }).unwrap();
    assert!(has(&new, Runs::Watermark) && !has(&new, Runs::Numbers));
    assert_eq!(says(&new), says(&d));
    for (i, page) in new.pages(&c).unwrap().iter().enumerate() {
        // it is no picture of the page's own, to be dragged about
        assert_eq!(pictures(&new, page, &c).unwrap(), pictures(&d, &d.pages(&c).unwrap()[i], &c).unwrap());
    }
    // as poppler draws it: blue left of the middle and red right of it, both pale, however the page is turned
    let ppm = |d: &Document, n: usize| {
        let f = std::env::temp_dir().join(format!("commonty-logo-{}-{n}.pdf", std::process::id()));
        std::fs::write(&f, d.data()).unwrap();
        let n = (n + 1).to_string();
        let out = std::process::Command::new("pdftoppm").args(["-r", "72", "-cropbox", "-f", &n, "-l", &n]).arg(&f).output().unwrap().stdout;
        std::fs::remove_file(&f).unwrap();
        let head = out.iter().enumerate().filter(|(_, b)| **b == b'\n').nth(2).unwrap().0 + 1;
        let w: usize = String::from_utf8_lossy(&out[..head]).split_whitespace().nth(1).unwrap().parse().unwrap();
        (w, out[head..].to_vec())
    };
    for n in 0..5 {
        let (w, p) = ppm(&new, n);
        let dot = |x: f64| { let i = ((p.len() / 3 / w / 2) * w + (w as f64 * x) as usize) * 3; [p[i], p[i + 1], p[i + 2]] };
        let (blue, red, out) = (dot(0.35), dot(0.65), dot(0.1));
        assert!(blue[2] > 240 && (180..230).contains(&blue[0]) && red[0] > 240 && (180..230).contains(&red[2]), "page {n}: {blue:?} {red:?}");
        assert_eq!(out, [255; 3], "page {n}");
    }
    told(new.data(), "qpdf", &["--check", "FILE"]);
    // one picture for all pages; words in its place take it out of the file, and it out of them
    let images = |d: &Document| told(d.data(), "pdfimages", &["-list", "FILE"]).lines().skip(2).filter_map(|l| l.split_whitespace().nth(10).map(str::to_string)).collect::<std::collections::BTreeSet<_>>().len();
    assert_eq!(images(&new), images(&d) + 1);
    let words = put(&new, &watermark("Draft")).unwrap();
    assert_eq!(images(&words), images(&d));
    let again = put(&words, &Running::Picture { photo: logo(true) }).unwrap();
    assert_eq!(says(&again), says(&d));
    let bare = off(&again, Runs::Watermark);
    assert_eq!((dots(&bare), images(&bare), has(&bare, Runs::Watermark)), (dots(&d), images(&d), false));
}

#[test]
fn a_watermark_goes_pale_across_every_page_and_the_words_under_it_stay() {
    let d = open(table(&objects(5)));
    let new = put(&d, &watermark("Confidential")).unwrap();
    assert_eq!(new.data().get(..d.data().len()), Some(d.data()), "an update after the file's own bytes");
    for (i, (was, now)) in dots(&d).iter().zip(dots(&new)).enumerate() {
        let page = &new.pages(&Cancel::new()).unwrap()[i];
        let (w, h) = (page.size().0.ceil() as usize, page.size().1.ceil() as usize);
        assert_eq!(now.len(), w * h * 4);
        let (mut other, mut dark, mut left, mut right) = (0, 0, w, 0);
        for (at, (a, b)) in was.as_chunks::<4>().0.iter().zip(now.as_chunks::<4>().0).enumerate() {
            if a != b {
                other += 1;
                (left, right) = (left.min(at % w), right.max(at % w));
                dark += usize::from(a[0] > 250 && b[0] < 200);
            }
        }
        assert!(other > 1000 && dark == 0 && left < w * 3 / 10 && right > w * 7 / 10, "page {i}: {other} {dark} {left}..{right} of {w}");
        }
    for (i, p) in says(&new).iter().enumerate() {
        assert!(p.contains(&format!("Page {}", i + 1)) && p.contains(&"Confidential".to_string()), "{p:?}");
    }
    told(new.data(), "qpdf", &["--check", "FILE"]);
}

#[test]
fn they_stay_through_other_changes_and_can_still_be_taken_off() {
    let d = put(&open(stream(&objects(3))), &numbers("{n}/{of}", false, 1, 0, 1)).unwrap();
    let mut a = Arrangement::of(3);
    a.delete(1);
    a.reorder(0, 1);
    let less = open(save(&d, &a, &Cancel::new()).unwrap().data().to_vec());
    assert!(has(&less, Runs::Numbers));
    // counted anew
    let again = put(&less, &numbers("{n}/{of}", false, 1, 0, 1)).unwrap();
    assert_eq!(says(&again).iter().map(|p| p.iter().find(|l| l.contains('/')).unwrap().clone()).collect::<Vec<_>>(), ["1/2", "2/2"]);
    // a page whose text was changed is one stream: they are still found in it
    let line = commonty_pdf_edit::typed(&again, &again.pages(&Cancel::new()).unwrap()[0], &Cancel::new()).unwrap().iter().position(|l| l.text.starts_with("Page")).unwrap();
    let words = commonty_pdf_edit::retype(&again, &[(0, line, "Other".into())], &Cancel::new()).unwrap();
    let bare = off(&words, Runs::Numbers);
    assert!(says(&bare).iter().flatten().all(|l| !l.contains('/')) && says(&bare)[0].contains(&"Other".to_string()), "{:?}", says(&bare));
}

#[test]
fn what_cannot_be_is_refused() {
    let d = open(table(&objects(2)));
    let long = "x".repeat(300);
    for (what, why) in [
        (numbers("", false, 1, 0, 1), Refused::TooMuch),
        (numbers(&long, false, 1, 0, 1), Refused::TooMuch),
        (numbers("{n}", false, 3, 0, 1), Refused::TooMuch),
        (numbers("{n}", false, 1, 2, 1), Refused::TooMuch),
        (numbers("\u{4e00} {n}", false, 1, 0, 1), Refused::Letter('\u{4e00}')),
        (numbers("a\nb", false, 1, 0, 1), Refused::Letter('\n')),
        (watermark("  "), Refused::TooMuch),
        (Running::Numbers { text: "{n}".into(), top: false, side: 1, size: f64::NAN, from: 0, first: 1 }, Refused::TooMuch),
    ] {
        assert_eq!(put(&d, &what).err(), Some(why), "{what:?}");
    }
    assert_eq!(run(&d, Runs::Watermark, Some(&numbers("{n}", false, 1, 0, 1)), &Cancel::new()).err(), Some(Refused::OtherFile));
    assert!(has(&put(&d, &numbers("{n}", false, 1, 0, u32::MAX)).unwrap(), Runs::Numbers));
}

#[test]
fn words_stand_beside_the_numbers_and_each_comes_off_alone() {
    let d = open(table(&objects(4)));
    let words = |text: &str, from| Running::Words { text: text.into(), top: true, side: 0, size: 10.0, from };
    let new = put(&put(&d, &numbers("{n}", false, 1, 0, 1)).unwrap(), &words("Rental contract ä", 1)).unwrap();
    let on = |d: &Document, w: &str| lines(d).iter().map(|p| p.iter().find(|l| l.0 == w).map(|l| l.1)).collect::<Vec<_>>();
    let at = on(&new, "Rental contract ä");
    assert!(at[0].is_none() && at[1..].iter().all(|b| b.is_some_and(|b| b[0] < 40.0 && b[1] < 45.0)), "{at:?}");
    assert_eq!(told(new.data(), "pdftotext", &["FILE", "-"]).matches("Rental contract ä").count(), 3);
    told(new.data(), "qpdf", &["--check", "FILE"]);
    // changed, they are there once; off, the numbers stay, and with those off too the pages are as they were
    let other = put(&new, &words("Draft", 0)).unwrap();
    assert!(on(&other, "Draft").iter().all(Option::is_some) && on(&other, "Rental contract ä").iter().all(Option::is_none));
    let bare = off(&other, Runs::Words);
    assert!(!has(&bare, Runs::Words) && has(&bare, Runs::Numbers) && on(&bare, "2")[1].is_some());
    assert_eq!(dots(&off(&bare, Runs::Numbers)), dots(&d));
    for bad in [words("  ", 0), words("A", 4), words("\u{4e2d}", 0)] {
        assert!(put(&d, &bad).is_err());
    }
}
