//! The page's own text changed a line at a time
mod support;
use commonty_pdf::{Cancel, Document, Page};
use commonty_pdf_edit::{retype, typed, Refused};
use support::{objects, open, stream, table};

const FONTS: &str = "/F1 3 0 R /F2 << /Type /Font /Subtype /Type1 /BaseFont /Times-Bold >>";

// one page that draws this
fn drawn(content: &str, turn: i32) -> Document {
    let mut o = objects(1);
    for (_, b) in &mut o {
        if b.contains("stream\n") {
            *b = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
        }
        *b = b.replace("/F1 3 0 R", FONTS).replace("/Note (a\\rb)", &format!("/Rotate {turn} /Resources << /Font << {FONTS} >> /Properties << /P << /ActualText (Page 1) /MCID 3 >> >> >>"));
    }
    open(stream(&o))
}
fn first(d: &Document) -> Page {
    d.pages(&Cancel::new()).unwrap().remove(0)
}
fn lines(d: &Document) -> Vec<String> {
    typed(d, &first(d), &Cancel::new()).unwrap().into_iter().map(|l| l.text).collect()
}
fn change(d: &Document, line: usize, to: &str) -> Result<Document, Refused> {
    let new = retype(d, &[(0, line, to.into())], &Cancel::new())?;
    Ok(open(new.data().to_vec()))
}
// where each letter of the page begins, and what it is
fn letters(d: &Document) -> Vec<(String, i64, i64)> {
    d.page_text(&first(d), &Cancel::new()).unwrap().glyphs.iter().map(|g| (g.text.clone(), (g.x0 * 10.0).round() as i64, (g.y * 10.0).round() as i64)).collect()
}
fn says(d: &Document, what: &str) -> bool {
    let c = Cancel::new();
    let inside = |b: &[u8]| b.windows(what.len()).any(|w| w == what.as_bytes());
    let hex: String = what.bytes().map(|b| format!("{b:02X}")).collect();
    inside(d.data()) || (1..d.size()).filter_map(|n| d.get(commonty_pdf::ObjId::new(n, 0)).ok()).filter_map(|o| d.stream_data(&o, &c).ok()).any(|b| inside(&b) || b.windows(hex.len()).any(|w| w == hex.as_bytes()))
}

#[test]
fn a_line_says_what_was_typed_and_the_rest_stays() {
    for turn in [0, 90, 180, 270] {
        let d = drawn("BT /F1 12 Tf 40 300 Td (Rent is 850 euros) Tj 0 -20 Td (Paid on Monday) Tj ET", turn);
        assert_eq!(lines(&d), ["Rent is 850 euros", "Paid on Monday"]);
        let new = change(&d, 0, "Rent is 1,020 euros").unwrap();
        assert_eq!(lines(&new), ["Rent is 1,020 euros", "Paid on Monday"]);
        // what was before and below is where it was, and the old words are nowhere in the file
        let (was, now) = (letters(&d), letters(&new));
        assert_eq!((&was[..8], &was[17..]), (&now[..8], &now[19..]));
        assert!(!says(&new, "850") && !says(&new, "Rent is 850"));
    }
    // a whole line taken away, and one with nothing changed
    let d = drawn("BT /F1 12 Tf 40 300 Td (Rent is 850 euros) Tj 0 -20 Td (Paid on Monday) Tj ET", 0);
    let none = change(&d, 0, "").unwrap();
    assert_eq!(lines(&none), ["Paid on Monday"]);
    assert_eq!(letters(&none)[..], letters(&d)[17..]);
    assert_eq!(change(&d, 0, "Rent is 850 euros").err(), Some(Refused::Unchanged));
    assert_eq!(lines(&d).len(), 2);
}

#[test]
fn a_line_of_many_pieces_moves_along() {
    // words set one by one, in two fonts, with steps, spacing and the two operators that begin a line
    for (content, old) in [
        ("BT /F1 12 Tf 40 300 Td (Rent is ) Tj /F2 12 Tf (850) Tj /F1 12 Tf ( euros a month) Tj ET", "Rent is 850 euros a month"),
        ("BT /F1 12 Tf 1 0 0 1 40 300 Tm (Rent is ) Tj 1 0 0 1 82 300 Tm (850) Tj 1 0 0 1 106 300 Tm (euros a month) Tj ET", "Rent is 850 euros a month"),
        ("BT /F1 12 Tf 14 TL 40 314 Td [(Re) 20 (nt) -300 (is) -300 (8) 5 (50) -300 (euros) -300 (a month)] TJ ET", "Rent is 850 euros a month"),
        ("BT /F1 12 Tf 14 TL 40 314 Td 2 0.5 (Rent is 850 euros a month) \" ET", "Rent is 850 euros a month"),
        ("q 2 0 0 2 0 0 cm BT /F1 1 Tf 6 0 0 6 20 150 Tm 80 Tz (Rent is 850 euros a month) Tj ET Q", "Rent is 850 euros a month"),
        ("BT /F1 -12 Tf -1 0 0 -1 40 300 Tm (Rent is 850 euros a month) ' ET", "Rent is 850 euros a month"),
    ] {
        let d = drawn(&format!("{content}\nBT /F1 12 Tf 40 200 Td (After) Tj ET"), 0);
        assert_eq!(lines(&d), [old, "After"], "{content}");
        for (from, to) in [("850", "1,020"), ("850 ", ""), ("is", "was"), ("month", "week"), ("Rent", "The rent"), ("850 euros a", "half a")] {
            let say = old.replacen(from, to, 1);
            let new = change(&d, 0, &say).unwrap();
            assert_eq!(lines(&new), [say.as_str(), "After"], "{content}");
            assert_eq!(letters(&new)[letters(&new).len() - 5..], letters(&d)[letters(&d).len() - 5..]);
            // the words after are as far from it as they were
            if from == "850" {
                let gap = |d: &Document| {
                    let g = d.page_text(&first(d), &Cancel::new()).unwrap().glyphs;
                    let at = g.iter().position(|g| g.text == "u").unwrap();
                    let digit = g[..at].iter().rposition(|g| g.text == "0").unwrap();
                    g[at].x0 - g[digit].x1
                };
                assert!((gap(&new) - gap(&d)).abs() < 0.1, "{content}");
            }
        }
    }
}

#[test]
fn letters_the_font_lacks_come_from_one_that_looks_like_it() {
    // a font of which the file has a part: only the letters that are used are sure to be there
    let content = "BT /F2 12 Tf 40 300 Td (Rent is 850 euros) Tj ET";
    let mut o = objects(1);
    for (_, b) in &mut o {
        if b.contains("stream\n") {
            *b = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
        }
        *b = b.replace("/F1 3 0 R", "/F2 << /Type /Font /Subtype /Type1 /BaseFont /ABCDEF+Times-Bold >>");
    }
    let d = open(table(&o));
    let fonts = |d: &Document| {
        let p = first(d);
        let f = d.dict_get(d.dict_get(&p.dict, "Resources").unwrap().as_dict().unwrap(), "Font").unwrap().as_dict().unwrap().clone();
        f.values().map(|f| d.dict_get(d.resolve(f).as_dict().unwrap(), "BaseFont").unwrap().as_name().unwrap().as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let own = change(&d, 0, "Rent is 580 euros").unwrap();
    assert_eq!(fonts(&own), ["ABCDEF+Times-Bold"]);
    let other = change(&d, 0, "Rent is 8505 € euros").unwrap();
    assert_eq!((lines(&other), fonts(&other).len()), (vec!["Rent is 8505 € euros".to_string()], 2));
    assert!(fonts(&other).contains(&"Times-Bold".to_string()));
    // a whole word, not the one letter: every "e" of it is in one font
    let zoe = change(&d, 0, "Rent is 850 Zoës").unwrap();
    assert_eq!(lines(&zoe), ["Rent is 850 Zoës"]);
    assert_eq!(change(&d, 0, "Rent is 850 да").err(), Some(Refused::Letter('д')));
}

#[test]
fn what_the_page_said_instead_goes_too() {
    let d = drawn("/Span << /ActualText (Page 1) /MCID 0 >> BDC BT /F1 12 Tf 40 300 Td (Page 1) Tj ET EMC /Span /P BDC BT 40 200 Td (Page 1) Tj ET EMC", 0);
    let new = retype(&d, &[(0, 0, "Leaf 2".into()), (0, 1, "Leaf 3".into())], &Cancel::new()).unwrap();
    assert_eq!(lines(&new), ["Leaf 2", "Leaf 3"]);
    let content = new.page_content(&first(&new), &Cancel::new()).unwrap();
    let content = String::from_utf8_lossy(&content);
    assert!(!content.contains("ActualText") && content.contains("/MCID 0") && content.contains("/MCID 3"), "{content}");
}

#[test]
fn what_cannot_be_changed_is_not_offered_or_refused() {
    // unseen, a letter alone as of a word along a curve, letters seen in a mirror, and pictures of words
    for content in ["BT 3 Tr /F1 12 Tf 40 300 Td (Hidden) Tj ET", "BT /F1 12 Tf 0.7 0.7 -0.7 0.7 40 200 Tm (A) Tj 0.8 0.6 -0.6 0.8 48 209 Tm (s) Tj ET", "BT /F1 12 Tf 0.7 0.7 0.7 -0.7 40 200 Tm (Mirror) Tj ET", "0 0 100 100 re f", "BT (No font) Tj ET"] {
        assert!(lines(&drawn(content, 0)).is_empty(), "{content}");
    }
    let d = drawn("BT /F1 12 Tf 40 300 Td (Rent) Tj ET", 0);
    let err = |changes: &[(usize, usize, String)]| retype(&d, changes, &Cancel::new()).err();
    assert_eq!(err(&[]), Some(Refused::Unchanged));
    assert_eq!(err(&[(0, 1, "a".into())]), Some(Refused::OtherFile));
    assert_eq!(err(&[(1, 0, "a".into())]), Some(Refused::OtherFile));
    assert_eq!(err(&[(0, 0, "W".repeat(100))]), Some(Refused::OffPage));
    for text in ["a\nb".to_string(), "a".repeat(2001)] {
        assert_eq!(err(&[(0, 0, text)]), Some(Refused::TooMuch));
    }
    assert_eq!(err(&[(0, 0, "a".into()), (0, 0, "b".into())]), Some(Refused::TooMuch));
    // columns are lines of their own, and one changed leaves the other
    let d = drawn("BT /F1 12 Tf 40 300 Td [(Left) -9000 (Right)] TJ ET", 0);
    assert_eq!(lines(&d), ["Left", "Right"]);
    let new = change(&d, 0, "Left side").unwrap();
    assert_eq!((lines(&new), &letters(&new)[9..]), (vec!["Left side".to_string(), "Right".to_string()], &letters(&d)[4..]));
}

// a line that starts at the middle of the page and runs `angle` degrees against the clock
fn aslant(words: &str, angle: f64, more: &str, turn: i32) -> Document {
    let (s, c) = angle.to_radians().sin_cos();
    drawn(&format!("BT /F1 12 Tf {c:.5} {s:.5} {:.5} {c:.5} 150 200 Tm {words} Tj ET {more}", -s), turn)
}

#[test]
fn a_line_that_runs_aslant_is_changed_where_it_runs() {
    for turn in [0, 90, 180, 270] {
        for angle in [3.0, 20.0, 45.0, 60.0, 135.0, 200.0, 315.0] {
            let d = aslant("(Rent is 850 euros)", angle, "BT /F1 9 Tf 1 0 0 1 20 20 Tm (Paid) Tj ET", turn);
            let page = first(&d);
            let was = typed(&d, &page, &Cancel::new()).unwrap();
            assert_eq!(lines(&d), ["Rent is 850 euros", "Paid"], "{angle} {turn}");
            let new = change(&d, 0, "Rent is 1,020 euros").unwrap();
            assert_eq!(lines(&new), ["Rent is 1,020 euros", "Paid"]);
            assert!(!says(&new, "850"));
            let now = typed(&new, &first(&new), &Cancel::new()).unwrap();
            // it begins where it did, turned as it was: with the clock, as the page is shown
            let l = &now[0];
            assert!((l.at.0 - was[0].at.0).hypot(l.at.1 - was[0].at.1) < 0.1);
            let off = (l.turn - (f64::from(turn) - angle)).rem_euclid(360.0);
            assert!(off < 0.1 || off > 359.9, "{} at {angle} {turn}", l.turn);
            assert!((l.turn - was[0].turn).abs() < 1e-6);
            // the box turned about its middle has that corner
            let ([x0, y0, x1, y1], (s, c)) = (l.bounds, l.turn.to_radians().sin_cos());
            let (w, h) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
            let at = ((x0 + x1) / 2.0 - w * c + h * s, (y0 + y1) / 2.0 - w * s - h * c);
            assert!((at.0 - l.at.0).hypot(at.1 - l.at.1) < 0.01);
            assert!((y1 - y0 - 12.0 * 1.07).abs() < 0.01 && x1 - x0 > was[0].bounds[2] - was[0].bounds[0] + 5.0);
            // each letter lies on the line it lay on
            let (s, c) = angle.to_radians().sin_cos();
            for g in &new.page_text(&first(&new), &Cancel::new()).unwrap().glyphs[..19] {
                assert!(((g.y - 200.0) * c - (g.x0 - 150.0) * s).abs() < 0.05, "{angle}: {g:?}");
            }
            // the one after is untouched
            assert_eq!((now[1].turn, &now[1].bounds), (0.0, &was[1].bounds));
        }
    }
}

#[test]
fn words_across_the_page_change_and_what_they_cross_stays() {
    // a pale word from corner to corner over lines of text, in pieces and with a letter the font lacks
    let under: String = (0..20).map(|i| format!("1 0 0 1 20 {} Tm (Line {i} of the contract, which nobody changed) Tj ", 380 - 18 * i)).collect();
    let content = format!("BT /F1 10 Tf {under}ET q 0.8 g BT /F2 40 Tf 0.6 0.8 -0.8 0.6 70 60 Tm [(DR) 30 (AFT)] TJ ( ONE) Tj ET Q");
    let d = drawn(&content, 0);
    let at = lines(&d).iter().position(|l| l == "DRAFT ONE").unwrap();
    for to in ["FINAL", "DRAFT TWO", "DRAFT €1", ""] {
        let new = change(&d, at, to).unwrap();
        let (mut was, now) = (lines(&d), lines(&new));
        if to.is_empty() { was.remove(at); } else { was[at] = to.into(); }
        assert_eq!(now, was);
        assert_eq!(letters(&new)[..600], letters(&d)[..600]);
        support::other(new.data(), "qpdf", &["--check", "FILE"]);
        if let Some(read) = support::told(new.data(), "pdftotext", &["-raw", "FILE", "-"]) {
            let read: String = read.split_whitespace().collect();
            assert!(read.contains(&to.replace(' ', "")) && !read.contains("DRAFTONE"), "{read}");
        }
    }
    // one that leaves the page
    assert_eq!(change(&d, at, "DRAFT THAT IS MUCH TOO LONG").err(), Some(Refused::OffPage));
}

#[test]
fn pages_that_share_their_instructions_are_changed_apart() {
    let mut o = objects(2);
    let shared = o.iter().find(|(_, b)| b.contains("stream\n")).unwrap().0;
    for (_, b) in &mut o {
        if b.contains("/Type /Page ") {
            let at = b.find("/Contents ").unwrap();
            let end = b[at..].find(" R").unwrap() + at;
            b.replace_range(at..end, &format!("/Contents {shared} 0"));
        }
    }
    let d = open(stream(&o));
    let new = change(&d, 0, "Page 7").unwrap();
    assert_eq!(support::shown(&new).iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["Page 7", "Page 1"]);
}

#[test]
fn a_damaged_file_never_makes_it_panic() {
    let whole = drawn("BT /F1 12 Tf 40 300 Td [(Re) 20 (nt)] TJ (is) ' 2 1 (850) \" ET /Span /P BDC BT 40 200 Td (Page 1) Tj ET EMC", 0).data().to_vec();
    let mut s = 7u64;
    for _ in 0..1500 {
        let mut b = whole.clone();
        for _ in 0..3 {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let at = (s >> 33) as usize % b.len();
            b[at] = (s >> 20) as u8;
        }
        let c = Cancel::new();
        let Ok(d) = Document::open(b, commonty_pdf::Limits::default(), &c) else { continue };
        let Ok(pages) = d.pages(&c) else { continue };
        for (n, p) in pages.iter().enumerate() {
            for (i, l) in typed(&d, p, &c).unwrap_or_default().iter().enumerate() {
                let _ = retype(&d, &[(n, i, format!("{} x", l.text))], &c);
            }
        }
    }
}
