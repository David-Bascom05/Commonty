//! Pages cropped, as other programs read them too
mod support;
use commonty_pdf::{Cancel, Document};
use commonty_pdf_edit::{crop, save, Arrangement, Bounds, Refused};
use support::{objects, open, shown, stream, table};

fn cut(d: &Document, pages: &[(usize, Option<Bounds>)]) -> Result<Document, Refused> {
    let new = crop(d, pages, &Cancel::new())?;
    assert!(new.data().starts_with(d.data()), "the original bytes are first, unchanged");
    Ok(open(new.data().to_vec()))
}
fn sizes(d: &Document) -> Vec<(f64, f64)> {
    d.pages(&Cancel::new()).unwrap().iter().map(|p| { let (w, h) = p.size(); ((w * 100.0).round() / 100.0, (h * 100.0).round() / 100.0) }).collect()
}

#[test]
fn a_page_shows_the_part_chosen_however_it_is_turned_and_all_of_it_again() {
    for f in [table(&objects(3)), stream(&objects(3))] {
        for turn in 0..4 {
            let mut d = open(f.clone());
            if turn > 0 {
                let mut a = Arrangement::of(3);
                a.rotate(1, turn);
                d = save(&d, &a, &Cancel::new()).unwrap();
            }
            let was = d.render_page(&d.pages(&Cancel::new()).unwrap()[1], 1.0, &Cancel::new()).unwrap();
            let new = cut(&d, &[(1, Some([20.0, 30.0, 120.0, 90.0]))]).unwrap();
            assert_eq!((sizes(&new)[1], sizes(&new)[0], sizes(&new)[2]), ((100.0, 60.0), sizes(&d)[0], sizes(&d)[2]), "turn {turn}");
            // it is that part: the dots are the same
            let now = new.render_page(&new.pages(&Cancel::new()).unwrap()[1], 1.0, &Cancel::new()).unwrap();
            for y in 0..60 {
                assert_eq!(now.data[y * now.width * 4..][..400], was.data[((y + 30) * was.width + 20) * 4..][..400], "turn {turn}, row {y}");
            }
            // cropped again, from what shows
            let again = cut(&new, &[(1, Some([10.0, 10.0, 60.0, 50.0]))]).unwrap();
            assert_eq!(sizes(&again)[1], (50.0, 40.0));
            let whole = cut(&again, &[(1, None)]).unwrap();
            assert_eq!((sizes(&whole), shown(&whole)), (sizes(&d), shown(&d)));
        }
    }
}

#[test]
fn a_box_that_is_no_page_is_refused_and_one_too_large_is_cut_at_the_edge() {
    let d = open(stream(&objects(2)));
    let (w, h) = sizes(&d)[0];
    for (pages, why) in [
        (vec![(0, Some([10.0, 10.0, 20.0, 90.0]))], Refused::OffPage),
        (vec![(0, Some([90.0, 10.0, 10.0, 90.0]))], Refused::OffPage),
        (vec![(0, Some([f64::NAN, 10.0, 90.0, 90.0]))], Refused::TooMuch),
        (vec![(9, None)], Refused::OtherFile),
        (vec![(0, Some([10.0, 10.0, 90.0, 90.0])), (0, None)], Refused::OtherFile),
        (vec![], Refused::Unchanged),
        (vec![(0, Some([-5.0, -5.0, 1e9, 1e9])), (1, None)], Refused::Unchanged),
    ] {
        assert_eq!(cut(&d, &pages).err(), Some(why), "{pages:?}");
    }
    assert_eq!(sizes(&cut(&d, &[(0, Some([-50.0, 40.0, 1e6, 1e6]))]).unwrap())[0], (w, h - 40.0));
}

#[test]
fn poppler_shows_a_cropped_page_as_large() {
    let new = cut(&open(stream(&objects(2))), &[(0, Some([20.0, 30.0, 120.0, 90.0]))]).unwrap();
    let file = std::env::temp_dir().join(format!("crop-{}.pdf", std::process::id()));
    std::fs::write(&file, new.data()).unwrap();
    let out = std::process::Command::new("pdfinfo").args(["-box", "-f", "1", "-l", "1"]).arg(&file).output();
    std::fs::remove_file(&file).unwrap();
    let Ok(out) = out else {
        assert!(std::env::var_os("COMMONTY_PDF_TOOLS").is_none(), "pdfinfo is not installed");
        return;
    };
    let out = String::from_utf8(out.stdout).unwrap();
    let size: Vec<f64> = out.lines().find(|l| l.contains("size:")).unwrap().split_whitespace().filter_map(|w| w.parse().ok()).skip(1).collect();
    assert_eq!(size, [100.0, 60.0], "{out}");
}
