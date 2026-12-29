//! Links put on, changed and taken off, as they are read back and as other programs read them
mod support;
use commonty_pdf::{Cancel, Document, Goal, Link};
use commonty_pdf_edit::{link, save, Arrangement, Bounds, Linked, Refused};
use support::{apart, objects, open, shown, stream, table};

const BOX: Bounds = [20.0, 30.0, 120.0, 50.0];
fn web(s: &str) -> Goal {
    Goal::Address(s.into())
}
fn change(d: &Document, all: &[(usize, Linked)]) -> Result<Document, Refused> {
    Ok(open(link(d, all, &Cancel::new())?.data().to_vec()))
}
fn links(d: &Document, n: usize) -> Vec<Link> {
    let c = Cancel::new();
    let pages = d.pages(&c).unwrap();
    d.links(&pages[n], &pages, &d.places(&pages, &c).unwrap())
}
fn goals(d: &Document, n: usize) -> Vec<Goal> {
    links(d, n).into_iter().map(|l| l.goal).collect()
}
fn near(a: Bounds, b: Bounds) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02)
}

/// Three pages, the first two with `annots`, and what else the file has from object 12 on
fn with(annots: &str, more: &[&str]) -> Document {
    let mut o = objects(3);
    for i in [5, 7] {
        o[i].1 = o[i].1.replace("/Note", &format!("/Annots [{annots}] /Note"));
    }
    o.extend(more.iter().enumerate().map(|(i, m)| (12 + i, m.to_string())));
    open(table(&o))
}

#[test]
fn a_link_is_where_it_was_put_however_the_page_is_turned() {
    for f in [table(&objects(3)), stream(&objects(3))] {
        for turn in 0..4 {
            let mut d = open(f.clone());
            if turn > 0 {
                let mut a = Arrangement::of(3);
                a.rotate(1, turn);
                d = save(&d, &a, &Cancel::new()).unwrap();
            }
            let new = change(&d, &[(1, Linked::On(BOX, web("https://example.org/a?b=(c)\\d"))), (1, Linked::On([5.0, 60.0, 50.0, 90.0], Goal::Page(1, Some(70.0)))), (0, Linked::On(BOX, Goal::Page(2, None)))]).unwrap();
            assert!(new.data().starts_with(d.data()), "the original bytes are first, unchanged");
            let got = links(&new, 1);
            assert!(near(got[0].bounds, BOX) && near(got[1].bounds, [5.0, 60.0, 50.0, 90.0]), "turn {turn}: {got:?}");
            assert_eq!(got[0].goal, web("https://example.org/a?b=(c)\\d"));
            assert!(matches!(got[1].goal, Goal::Page(1, Some(y)) if (y - 70.0).abs() < 0.02), "turn {turn}: {got:?}");
            assert_eq!((goals(&new, 0), goals(&new, 2)), (vec![Goal::Page(2, None)], vec![]));
            assert_eq!(shown(&new), shown(&d));
            apart(new.data());
        }
    }
}

#[test]
fn a_link_is_moved_or_goes_elsewhere_and_the_rest_of_it_stays() {
    let d = with("12 0 R", &["<< /Type /Annot /Subtype /Link /Rect [10 80 60 90] /C [1 0 0] /QuadPoints [10 80 60 80 10 90 60 90] /A << /S /URI /URI (https://old.example/secret) >> >>"]);
    // it stands on two pages: only this one's is changed
    let moved = change(&d, &[(0, Linked::To(0, Some(BOX), None))]).unwrap();
    assert!(near(links(&moved, 0)[0].bounds, BOX));
    assert_eq!((goals(&moved, 0), links(&moved, 1)), (goals(&d, 0), links(&d, 1)));
    let to = change(&moved, &[(0, Linked::To(0, None, Some(Goal::Page(2, Some(10.0)))))]).unwrap();
    assert!(near(links(&to, 0)[0].bounds, BOX) && matches!(goals(&to, 0)[..], [Goal::Page(2, Some(_))]));
    assert_eq!(links(&to, 1), links(&d, 1));
    if let Some(all) = apart(to.data()) {
        assert!(all.contains("/C [") && all.matches("/Subtype /Link").count() == 2, "its colour stays");
    }
}

#[test]
fn the_address_of_a_link_taken_off_is_nowhere_in_the_file() {
    let act = "<< /S /URI /URI (https://old.example/secret) >>";
    for annots in ["12 0 R", "<< /Type /Annot /Subtype /Link /Rect [10 80 60 90] /A 13 0 R >>"] {
        let d = with(annots, &["<< /Type /Annot /Subtype /Link /Rect [10 80 60 90] /A 13 0 R >>", act]);
        let one = change(&d, &[(0, Linked::Off(0))]).unwrap();
        assert_eq!((links(&one, 0), links(&one, 1)), (vec![], links(&d, 1)), "{annots}");
        for last in [Linked::Off(0), Linked::To(0, None, Some(web("mailto:sam@example.org")))] {
            let new = change(&one, &[(1, last)]).unwrap();
            assert!(!new.data().windows(6).any(|w| w == b"secret"));
            assert!(apart(new.data()).is_none_or(|all| !all.contains("secret")));
        }
    }
}

#[test]
fn other_annotations_and_links_that_ask_for_more_are_left_alone() {
    let more = ["<< /Type /Annot /Subtype /Link /Rect [1 1 9 9] /A << /S /Launch /F (calc.exe) >> >>", "<< /Type /Annot /Subtype /Text /Rect [50 50 60 60] /Contents (kept) >>", "<< /Type /Annot /Subtype /Link /Rect [10 80 60 90] /Dest [0 /Fit] >>"];
    let d = with("12 0 R 13 0 R 14 0 R", &more);
    // counted as the viewer lists them: the first is not among them
    let new = change(&d, &[(0, Linked::Off(0))]).unwrap();
    assert_eq!(links(&new, 0), []);
    if let Some(all) = apart(new.data()) {
        assert!(all.contains("calc.exe") && all.contains("(kept)"));
    }
    assert_eq!(change(&d, &[(0, Linked::Off(1))]).err(), Some(Refused::OtherFile));
}

#[test]
fn what_would_not_be_followed_is_not_written() {
    let d = open(stream(&objects(2)));
    for (what, why) in [
        (Linked::On(BOX, web("javascript:alert(1)")), Refused::OtherFile),
        (Linked::On(BOX, web("file:///etc/passwd")), Refused::OtherFile),
        (Linked::On(BOX, web("https://exam ple.org")), Refused::OtherFile),
        (Linked::On(BOX, web("mailto:sam@example.org?attach=x")), Refused::OtherFile),
        (Linked::On(BOX, Goal::Page(2, None)), Refused::OtherFile),
        (Linked::On(BOX, Goal::Page(1, Some(f64::NAN))), Refused::TooMuch),
        (Linked::On([f64::INFINITY, 0.0, 9.0, 9.0], Goal::Page(1, None)), Refused::TooMuch),
        (Linked::On([10.0, 10.0, 11.0, 90.0], Goal::Page(1, None)), Refused::OffPage),
        (Linked::On([-90.0, 10.0, -10.0, 90.0], Goal::Page(1, None)), Refused::OffPage),
        (Linked::Off(0), Refused::OtherFile),
        (Linked::To(0, None, None), Refused::OtherFile),
    ] {
        assert_eq!(change(&d, &[(0, what.clone())]).err(), Some(why), "{what:?}");
    }
    assert_eq!(change(&d, &[]).err(), Some(Refused::Unchanged));
    assert_eq!(change(&d, &[(9, Linked::On(BOX, Goal::Page(1, None)))]).err(), Some(Refused::OtherFile));
    let one = change(&d, &[(0, Linked::On(BOX, Goal::Page(1, None)))]).unwrap();
    assert_eq!(change(&one, &[(0, Linked::Off(0)), (0, Linked::Off(0))]).err(), Some(Refused::OtherFile));
}
