//! Blank pages made and found, and pages put in twice
mod support;
use commonty_pdf::{Cancel, Document};
use commonty_pdf_edit::{blanks, crop, is_blank, join, save, seen_part, Bounds, Arrangement, Placed, Refused, MOST_BLANK};
use support::{objects, open, shown, stream, table};

// a page with a scan of 300 by 400 dots over all of it, each as `dot` has it
fn scan(dot: impl Fn(usize, usize) -> u8, over: &str) -> Document {
    let mut o = objects(1);
    let at = o.len();
    o[at - 2].1 = o[at - 2].1.trim_end().trim_end_matches(">>").to_string() + "/Resources << /Font << /F1 3 0 R >> /XObject << /I 99 0 R >> >> >>";
    o[at - 2].1 = o[at - 2].1.replace("99 0 R", &format!("{} 0 R", at + 1));
    let text = format!("q 300 0 0 400 0 0 cm /I Do Q {over}");
    o[at - 1].1 = format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len());
    let hex: String = (0..400).flat_map(|y| (0..300).map(move |x| (x, y))).map(|(x, y)| format!("{:02x}", dot(x, y))).collect();
    o.push((at + 1, format!("<< /Type /XObject /Subtype /Image /Width 300 /Height 400 /BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /ASCIIHexDecode /Length {} >>\nstream\n{hex}>\nendstream", hex.len() + 1)));
    open(table(&o))
}
fn empty(d: &Document) -> bool {
    let c = Cancel::new();
    is_blank(d, &d.pages(&c).unwrap()[0], &c).unwrap()
}

#[test]
fn an_empty_sheet_is_told_from_one_with_a_stroke_on_it() {
    // paper that is not white and a little uneven, with dust
    let paper = |x: usize, y: usize| 235 - ((x * 7 + y * 13) % 5) as u8;
    let dust = |x: usize, y: usize| if (x * 31 + y * 17) % 4001 == 0 { 150 } else { paper(x, y) };
    assert!(empty(&scan(paper, "")) && empty(&scan(dust, "")));
    // a pen's stroke, a word over the scan, a dark picture, a page's text alone
    assert!(!empty(&scan(|x, y| if y == 200 && (100..160).contains(&x) { 60 } else { paper(x, y) }, "")));
    assert!(!empty(&scan(paper, "BT /F1 6 Tf 40 30 Td (7) Tj ET")));
    assert!(!empty(&scan(|_, _| 20, "")));
    assert!(!empty(&open(table(&objects(1)))));
}

fn part(d: &Document, n: usize) -> Option<Bounds> {
    let c = Cancel::new();
    seen_part(d, &d.pages(&c).unwrap()[n], &c).unwrap()
}
fn close(got: Option<Bounds>, want: Bounds, most: f64) {
    assert!(got.is_some_and(|g| g.iter().zip(want).all(|(a, b)| (a - b).abs() <= most)), "{got:?}, not {want:?}");
}

#[test]
fn a_page_without_its_white_edges_is_what_is_seen_on_it_however_it_is_turned() {
    let c = Cancel::new();
    // a box 80 wide and 40 high, 60 from the left and 100 from the top of 300 by 400
    let mut o = objects(1);
    let last = o.len() - 1;
    let text = "0 g 60 260 80 40 re f";
    o[last].1 = format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len());
    let d = open(table(&o));
    for (turn, want) in [(0, [50.0, 90.0, 150.0, 150.0]), (1, [250.0, 50.0, 310.0, 150.0]), (2, [150.0, 250.0, 250.0, 310.0]), (3, [90.0, 150.0, 150.0, 250.0])] {
        let mut a = Arrangement::of(1);
        a.rotate(0, turn);
        let d = if turn == 0 { open(d.data().to_vec()) } else { open(save(&d, &a, &c).unwrap().data().to_vec()) };
        close(part(&d, 0), want, 1.0);
        // cropped to that, nothing seen is gone and there is no more to take off
        let new = open(crop(&d, &[(0, part(&d, 0))], &c).unwrap().data().to_vec());
        let (w, h) = new.pages(&c).unwrap()[0].size();
        close(part(&new, 0), [0.0, 0.0, w, h], 1.0);
        let dark = |d: &Document| d.render_page(&d.pages(&c).unwrap()[0], 1.0, &c).unwrap().data.chunks_exact(4).filter(|p| p[0] < 40).count();
        assert!(dark(&new).abs_diff(dark(&d)) < 130 && dark(&new) > 3000, "{} {}", dark(&new), dark(&d));
    }
    assert_eq!(part(&blanks(&[(300.0, 400.0)], &c).unwrap(), 0), None);
}

#[test]
fn dust_and_grey_paper_are_edges_of_a_scan_and_a_small_word_is_not() {
    let paper = |x: usize, y: usize| if (x * 31 + y * 17) % 4001 == 0 { 150 } else { 235 - ((x * 7 + y * 13) % 5) as u8 };
    let line = |x: usize, y: usize| if (160..163).contains(&y) && (80..200).contains(&x) { 40 } else { paper(x, y) };
    close(part(&scan(line, ""), 0), [70.0, 150.0, 210.0, 178.0], 8.0);
    // a number at the foot of the page, over the scan
    let got = part(&scan(line, "BT /F1 6 Tf 40 30 Td (7) Tj ET"), 0).unwrap();
    assert!(got[0] <= 40.0 && got[3] >= 370.0, "{got:?}");
    assert_eq!(part(&scan(paper, ""), 0), None);
    // a photo over all of the page has no edges
    assert_eq!(part(&scan(|_, _| 20, ""), 0), Some([0.0, 0.0, 300.0, 400.0]));
}

#[test]
fn a_dot_in_a_corner_leaves_a_page_that_may_be() {
    let c = Cancel::new();
    for at in ["0 0", "298 398", "150 200", "0 398"] {
        let mut o = objects(1);
        let last = o.len() - 1;
        let text = format!("0 g {at} 2 2 re f");
        o[last].1 = format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len());
        let d = open(table(&o));
        assert!(crop(&d, &[(0, part(&d, 0))], &c).is_ok(), "{at}: {:?}", part(&d, 0));
    }
}

#[test]
fn blank_pages_are_made_as_large_as_asked() {
    let c = Cancel::new();
    let d = blanks(&[(300.0, 400.0), (595.276, 841.89)], &c).unwrap();
    let pages = d.pages(&c).unwrap();
    assert_eq!(pages.iter().map(|p| p.size()).collect::<Vec<_>>(), [(300.0, 400.0), (595.276, 841.89)]);
    assert!(pages.iter().all(|p| is_blank(&d, p, &c).unwrap()));
    for bad in [vec![], vec![(0.0, 5.0)], vec![(f64::NAN, 100.0)], vec![(100.0, 1e9)], vec![(100.0, 100.0); MOST_BLANK + 1]] {
        assert_eq!(blanks(&bad, &c).err(), Some(Refused::TooMuch));
    }
}

#[test]
fn a_page_is_put_in_twice_with_an_empty_one_between() {
    let c = Cancel::new();
    for f in [table(&objects(4)), stream(&objects(4))] {
        let d = open(f.clone());
        let new = join(&d, &[(&d, vec![3, 0]), (&d, vec![3]), (&blanks(&[(200.0, 100.0)], &c).unwrap(), vec![0])], &c).unwrap();
        let to = Arrangement::placed(8, [3, 7, 4, 6, 0].map(|page| Placed { page, quarters: 0 }).to_vec()).unwrap();
        let new = open(save(&new, &to, &c).unwrap().data().to_vec());
        let say = |s: &str, turn| (s.to_string(), turn);
        assert_eq!(shown(&new), [say("Page 4", 90), say("", 0), say("Page 4", 90), say("Page 4", 90), say("Page 1", 0)]);
        // each is a page of its own
        let pages = new.pages(&c).unwrap();
        assert!(pages[0].id != pages[2].id && pages[2].id != pages[3].id);
        assert_eq!(new.render_page(&pages[0], 1.0, &c).unwrap().data, new.render_page(&pages[2], 1.0, &c).unwrap().data);
    }
}
