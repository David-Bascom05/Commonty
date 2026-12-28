//! Blank pages made and found, and pages put in twice
mod support;
use commonty_pdf::{Cancel, Document};
use commonty_pdf_edit::{blanks, is_blank, join, save, Arrangement, Placed, Refused, MOST_BLANK};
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
