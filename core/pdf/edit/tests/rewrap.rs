//! A paragraph changed as one: its lines broken anew, everything else where it was
mod support;
use commonty_pdf::{Cancel, Document, Page};
use commonty_pdf_edit::{retype, typed, Refused};
use support::{objects, open, stream};

const FONTS: &str = "/F1 3 0 R /F2 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>";
const RENT: [&str; 4] = ["The rent is 850 euros a month and is", "paid on the first day of each month, by", "bank or in cash. The tenant pays for", "water and heating."];

fn drawn(content: &str, turn: i32) -> Document {
    let mut o = objects(1);
    for (_, b) in &mut o {
        if b.contains("stream\n") {
            *b = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
        }
        *b = b.replace("/F1 3 0 R", FONTS).replace("/Note (a\\rb)", &format!("/Rotate {turn}"));
    }
    open(stream(&o))
}
fn rent(more: &str, turn: i32) -> Document {
    let lines: String = RENT.iter().map(|l| format!("({l}) Tj T* ")).collect();
    drawn(&format!("BT /F1 12 Tf 15 TL 40 340 Td {lines}ET {more}"), turn)
}
fn first(d: &Document) -> Page {
    d.pages(&Cancel::new()).unwrap().remove(0)
}
fn pieces(d: &Document) -> Vec<(String, usize)> {
    typed(d, &first(d), &Cancel::new()).unwrap().into_iter().map(|l| (l.text, l.lines)).collect()
}
fn change(d: &Document, piece: usize, to: &str) -> Result<Document, Refused> {
    Ok(open(retype(d, &[(0, piece, to.into())], &Cancel::new())?.data().to_vec()))
}
// what stands at each height, with where it begins and ends
fn rows(d: &Document) -> Vec<(i64, String, f64, f64)> {
    let mut all: Vec<(i64, String, f64, f64)> = vec![];
    for g in d.page_text(&first(d), &Cancel::new()).unwrap().glyphs {
        let y = g.y.round() as i64;
        match all.iter_mut().find(|r| r.0 == y) {
            Some(r) => {
                if g.x0 - r.3 > 2.0 && !r.1.ends_with(' ') && !g.text.starts_with(' ') { r.1.push(' ') }
                r.1.push_str(&g.text);
                r.3 = g.x1;
            }
            None => all.push((y, g.text.clone(), g.x0, g.x1)),
        }
    }
    all.sort_by_key(|r| -r.0);
    all
}
fn said(d: &Document) -> Vec<String> {
    rows(d).into_iter().map(|r| r.1.trim().to_string()).collect()
}

#[test]
fn a_paragraph_is_told_from_lines_that_only_stand_together() {
    assert_eq!(pieces(&rent("", 0)), [(RENT.join(" "), 4)]);
    // each had room for the next one's first word
    let list = drawn("BT /F1 12 Tf 15 TL 40 340 Td (Anna Berg) Tj T* (12 Long Street by the river) Tj T* (1000 Town) Tj ET", 0);
    assert_eq!(pieces(&list).iter().map(|p| p.1).collect::<Vec<_>>(), [1, 1, 1]);
    // two paragraphs with nothing between them, the second further in
    let two = drawn("BT /F1 12 Tf 15 TL 52 340 Td (The rent is 850 euros a month) Tj -12 -15 Td (and is paid on the first day.) Tj 12 -15 Td (The tenant pays for the water) Tj -12 -15 Td (and the heating.) Tj ET", 0);
    assert_eq!(pieces(&two), [("The rent is 850 euros a month and is paid on the first day.".into(), 2), ("The tenant pays for the water and the heating.".into(), 2)]);
    // a hyphen at an end is one of the word's
    let cut = drawn("BT /F1 12 Tf 15 TL 40 340 Td (The well-) Tj T* (known way) Tj ET", 0);
    assert_eq!(pieces(&cut), [("The well-known way".into(), 2)]);
}

#[test]
fn lines_are_broken_anew_from_the_change_on() {
    for turn in [0, 90, 180, 270] {
        let d = rent("BT /F1 12 Tf 40 200 Td (Signed) Tj ET", turn);
        let text = RENT.join(" ");
        // longer: words go on to the next line, and a line that begins as before stays
        let new = change(&d, 0, &text.replace("paid on", "to be paid in full on")).unwrap();
        assert_eq!(said(&new), ["The rent is 850 euros a month and is", "to be paid in full on the first day of", "each month, by bank or in cash. The", "tenant pays for water and heating.", "Signed"], "{turn}");
        assert_eq!(rows(&new)[0], rows(&d)[0]);
        assert_eq!(rows(&new)[4], rows(&d)[4]);
        let right = |d: &Document| rows(d)[..4].iter().map(|r| r.3).fold(0.0, f64::max);
        assert!(right(&new) <= right(&d) + 0.3);
        // shorter, a line fewer
        let new = change(&d, 0, &text.replace(" on the first day of each month, by bank or in cash", "")).unwrap();
        assert_eq!(said(&new), ["The rent is 850 euros a month and is", "paid. The tenant pays for water and", "heating.", "Signed"]);
        // and two more
        let new = change(&d, 0, &format!("{text} The landlord pays for repairs of the house and the roof, and for the insurance.")).unwrap();
        assert_eq!(said(&new).len(), 7);
        assert_eq!(pieces(&new)[0], (format!("{text} The landlord pays for repairs of the house and the roof, and for the insurance."), 6));
        assert_eq!(rows(&new)[3].0 - rows(&new)[4].0, 15);
    }
}

#[test]
fn a_change_that_moves_no_word_moves_nothing() {
    let d = rent("", 0);
    let new = change(&d, 0, &RENT.join(" ").replace("850", "920")).unwrap();
    let (was, now) = (rows(&d), rows(&new));
    assert_eq!(was[0].1.replace("850", "920"), now[0].1);
    assert!((was[0].3 - now[0].3).abs() < 0.05);
    assert_eq!(was[1..], now[1..]);
    assert_eq!(change(&d, 0, &RENT.join(" ")).err(), Some(Refused::Unchanged));
    // a word taken from the end of a line, and all of it taken away
    assert_eq!(said(&change(&d, 0, &RENT.join(" ").replace(" by bank", " bank")).unwrap())[1], "paid on the first day of each month,");
    assert!(said(&change(&d, 0, "").unwrap()).is_empty());
}

#[test]
fn a_word_keeps_its_font_and_colour_on_another_line() {
    let d = drawn("BT /F1 12 Tf 15 TL 40 340 Td (The rent is due on the ) Tj 1 0 0 rg /F2 12 Tf (first day) Tj 0 g /F1 12 Tf T* (of each month and is paid.) Tj ET", 0);
    assert_eq!(pieces(&d), [("The rent is due on the first day of each month and is paid.".into(), 2)]);
    let new = change(&d, 0, "The rent for the garden house is due on the first day of each month and is paid.").unwrap();
    assert_eq!(said(&new), ["The rent for the garden house", "is due on the first day of each", "month and is paid."]);
    let c = Cancel::new();
    let b = new.render_page(&first(&new), 2.0, &c).unwrap();
    let red: Vec<usize> = (0..b.height).filter(|y| (0..b.width).any(|x| { let p = b.pixel(x, *y); p[0] > 200 && p[1] < 80 })).collect();
    // on the second line, 75 points from the top, and nowhere else
    assert!(!red.is_empty() && red.iter().all(|y| (120..160).contains(y)), "{red:?}");
}

#[test]
fn lines_set_to_one_width_are_again() {
    // each stretched to end at 260
    let d = drawn("BT /F1 12 Tf 15 TL 40 340 Td 3.32 Tw (The rent is 850 euros a month and is) Tj ET", 0);
    let end = rows(&d)[0].3;
    let lines: Vec<String> = RENT.iter().enumerate().map(|(i, l)| {
        let wide = rows(&drawn(&format!("BT /F1 12 Tf 40 340 Td ({l}) Tj ET"), 0))[0].3;
        let gaps = l.matches(' ').count() as f64;
        format!("{:.4} Tw ({l}) Tj T*", if i < 3 { (end - wide) / gaps } else { 0.0 })
    }).collect();
    let d = drawn(&format!("BT /F1 12 Tf 15 TL 40 340 Td {} ET", lines.join(" ")), 0);
    let new = change(&d, 0, &RENT.join(" ").replace("each month", "each and every month")).unwrap();
    let r = rows(&new);
    assert_eq!(r.iter().map(|r| r.1.replace("  ", " ")).collect::<Vec<_>>().join(" ").replace("  ", " "), RENT.join(" ").replace("each month", "each and every month"));
    for l in &r[..r.len() - 1] {
        assert!((l.3 - end).abs() < 0.3, "{l:?} {end}");
    }
    assert!(r[r.len() - 1].3 < end);
}

#[test]
fn it_does_not_run_into_what_is_below() {
    let long = format!("{} The landlord pays for repairs of the house and the roof, and for the insurance.", RENT.join(" "));
    // other words, a picture's edge or a line
    for more in ["BT /F1 12 Tf 40 278 Td (Signed) Tj ET", "0.8 g 100 270 20 10 re f", "40 272 m 200 272 l S"] {
        let d = rent(more, 0);
        assert_eq!(change(&d, 0, &long).err(), Some(Refused::NoRoom), "{more}");
        assert!(change(&d, 0, &RENT.join(" ").replace("850", "1,020")).is_ok(), "{more}");
    }
    // the page's end
    let low = drawn("BT /F1 12 Tf 15 TL 40 22 Td (The rent is 850 euros a month and is) Tj T* (paid by bank.) Tj ET", 0);
    assert_eq!(change(&low, 0, &long).err(), Some(Refused::NoRoom));
    // and a word that is wider than all of it
    assert_eq!(change(&rent("", 0), 0, &"w".repeat(90)).err(), Some(Refused::NoRoom));
}

// the paragraph turned about its start
fn leaning(angle: f64, more: &str) -> Document {
    let (s, c) = f64::to_radians(angle).sin_cos();
    let lines: String = RENT.iter().map(|l| format!("({l}) Tj T* ")).collect();
    drawn(&format!("q 0.6 0 0 0.6 60 150 cm BT /F1 12 Tf 15 TL {c:.5} {s:.5} {:.5} {c:.5} 40 180 Tm {lines}ET Q {more}", -s), 0)
}

#[test]
fn a_paragraph_that_runs_aslant_is_broken_anew_too() {
    for angle in [10.0, 30.0, -40.0] {
        let d = leaning(angle, "");
        assert_eq!(pieces(&d), [(RENT.join(" "), 4)], "{angle}");
        let text = format!("{} The rent is paid in full, and so is the heating of the hall.", RENT.join(" ").replace("euros", "euros and fifty cents"));
        let new = change(&d, 0, &text).unwrap();
        assert_eq!(pieces(&new), [(text.clone(), 6)], "{angle}");
        if let Some(read) = support::told(new.data(), "pdftotext", &["-raw", "FILE", "-"]) {
            assert_eq!(read.split_whitespace().collect::<String>(), text.replace(' ', ""), "{angle}");
        }
        // something small below its last line is in the way; the same beside it is not
        let (s, c) = f64::to_radians(angle).sin_cos();
        let spot = |along: f64, down: f64| {
            let (x, y) = (40.0 + along * c + down * s, 180.0 + along * s - down * c);
            format!("{:.2} {:.2} 3 3 re f", 60.0 + 0.6 * x, 150.0 + 0.6 * y)
        };
        assert_eq!(change(&leaning(angle, &spot(60.0, 62.0)), 0, &text).err(), Some(Refused::NoRoom), "{angle}");
        assert!(change(&leaning(angle, &spot(-25.0, 62.0)), 0, &text).is_ok(), "{angle}");
    }
}

#[test]
fn another_program_reads_it_the_same() {
    let d = rent("", 0);
    let text = RENT.join(" ").replace("paid on", "to be paid in full on").replace("water", "water, gas");
    let new = change(&d, 0, &text).unwrap();
    support::other(new.data(), "qpdf", &["--check", "FILE"]);
    if let Some(read) = support::told(new.data(), "pdftotext", &["FILE", "-"]) {
        assert_eq!(read.split_whitespace().collect::<Vec<_>>().join(" "), text);
    }
}

#[test]
fn a_damaged_file_never_makes_it_panic() {
    let good = rent("", 0).data().to_vec();
    let mut seed = 5u32;
    let mut next = |most: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % most
    };
    for _ in 0..600 {
        let mut b = good.clone();
        for _ in 0..1 + next(4) {
            let at = next(b.len());
            b[at] = b"0123456789 ()-.TJ"[next(17)];
        }
        let c = Cancel::new();
        let Ok(d) = Document::open(b, commonty_pdf::Limits::default(), &c) else { continue };
        let Some(page) = d.pages(&c).ok().and_then(|p| p.into_iter().next()) else { continue };
        for (i, p) in typed(&d, &page, &c).unwrap_or_default().iter().enumerate() {
            for to in [String::new(), p.text.replace(' ', "  -"), format!("{0} new - well-known {0}", p.text), "x".into()] {
                let _ = retype(&d, &[(0, i, to)], &c);
            }
        }
    }
}
