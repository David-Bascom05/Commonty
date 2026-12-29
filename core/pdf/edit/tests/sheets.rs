//! Several pages on a sheet: each whole, upright and in its place, as another program sees it too
mod support;
use commonty_pdf::{Cancel, Document, Page};
use commonty_pdf_edit::{mark, sheets, Change, Mark, Refused, Shape, Sheets};
use support::{objects, open, shown, stream, table};

// what is not white of a part of a page (from the top left, in parts of its sides), in the same parts of that part
fn ink(d: &Document, p: &Page, part: [f64; 4]) -> Option<[f64; 4]> {
    let m = d.render_page(p, 3.0, &Cancel::new()).unwrap();
    let (w, h) = (m.width as f64, m.height as f64);
    let (x0, y0, x1, y1) = ((part[0] * w) as usize, (part[1] * h) as usize, (part[2] * w) as usize, (part[3] * h) as usize);
    let mut b: Option<[usize; 4]> = None;
    for y in y0..y1.min(m.height) {
        for x in x0..x1.min(m.width) {
            if m.data[(y * m.width + x) * 4 + 1] < 128 {
                let c = b.get_or_insert([x, y, x, y]);
                *c = [c[0].min(x), c[1].min(y), c[2].max(x), c[3].max(y)];
            }
        }
    }
    b.map(|b| [(b[0] - x0) as f64 / 3.0, (b[1] - y0) as f64 / 3.0, (b[2] - x0) as f64 / 3.0, (b[3] - y0) as f64 / 3.0])
}
const ALL: [f64; 4] = [0.0, 0.0, 1.0, 1.0];

#[test]
fn every_page_is_whole_and_in_its_place_on_its_sheet() {
    let c = Cancel::new();
    for f in [table(&objects(7)), stream(&objects(7))] {
        let d = open(f);
        let pages = d.pages(&c).unwrap();
        for (how, across, down, order) in [(Sheets::Of(2), 2, 1, vec![0, 1, 2, 3, 4, 5, 6]), (Sheets::Of(4), 2, 2, vec![0, 1, 2, 3, 4, 5, 6]), (Sheets::Of(6), 3, 2, vec![0, 1, 2, 3, 4, 5, 6]), (Sheets::Of(9), 3, 3, vec![0, 1, 2, 3, 4, 5, 6]), (Sheets::Booklet, 2, 1, vec![7, 0, 1, 6, 5, 2, 3, 4])] {
            let new = open(sheets(&d, how, &c).unwrap().data().to_vec());
            let there = new.pages(&c).unwrap();
            assert_eq!(there.len(), order.len().div_ceil(across * down), "{how:?}");
            for (at, n) in order.iter().enumerate() {
                let sheet = &there[at / (across * down)];
                let (col, row) = ((at % (across * down)) % across, (at % (across * down)) / across);
                let part = [col as f64 / across as f64, row as f64 / down as f64, (col + 1) as f64 / across as f64, (row + 1) as f64 / down as f64];
                let got = ink(&new, sheet, part);
                let Some(page) = pages.get(*n) else { assert_eq!(got, None); continue };
                let (got, was, (w, h), s) = (got.unwrap(), ink(&d, page, ALL).unwrap(), page.size(), sheet.size());
                let cell = (s.0 / across as f64, s.1 / down as f64);
                let free = if how == Sheets::Booklet { 0.0 } else { 7.5 };
                let by = ((cell.0 - 2.0 * free) / w).min((cell.1 - 2.0 * free) / h);
                let want = [was[0] * by + (cell.0 - w * by) / 2.0, was[1] * by + (cell.1 - h * by) / 2.0, was[2] * by + (cell.0 - w * by) / 2.0, was[3] * by + (cell.1 - h * by) / 2.0];
                assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1.0), "{how:?} page {n}: {got:?} {want:?}");
            }
        }
        // the words can still be searched, and another program reads them in the same order
        let four = sheets(&d, Sheets::Of(4), &c).unwrap();
        assert!(shown(&four)[1].0.contains("Page 7"));
        let f = std::env::temp_dir().join(format!("commonty-sheets-{}.pdf", std::process::id()));
        std::fs::write(&f, four.data()).unwrap();
        let run = |p: &str, a: &[&str]| std::process::Command::new(p).args(a).arg(&f).args(if p == "pdftotext" { vec!["-"] } else { vec![] }).output().unwrap();
        assert!(run("qpdf", &["--check"]).status.success());
        let text = String::from_utf8(run("pdftotext", &["-raw"]).stdout).unwrap();
        std::fs::remove_file(&f).unwrap();
        assert_eq!(text.split_whitespace().filter(|w| *w != "Page").collect::<Vec<_>>(), ["1", "2", "3", "4", "5", "6", "7"]);
    }
}

#[test]
fn what_is_marked_is_printed_and_what_leads_nowhere_stays_behind() {
    let c = Cancel::new();
    let mut o = objects(2);
    let page = o.iter().position(|(_, s)| s.contains("/Type /Page ")).unwrap();
    let was = o[page].1.trim_end().trim_end_matches(">>").to_string();
    o[page].1 = format!("{was} /Annots [<< /Type /Annot /Subtype /Link /Rect [0 0 50 50] /A << /S /URI /URI (https://secret.example) >> >>] >>");
    o[0].1 = "<< /Type /Catalog /Pages 2 0 R /OpenAction << /S /JavaScript /JS (SECRET) >> >>".into();
    let d = open(table(&o));
    let line = Mark { color: [200, 0, 0], shape: Shape::Draw { lines: vec![vec![[50.0, 200.0], [250.0, 200.0]]], width: 8.0 }, text: String::new() };
    let d = open(mark(&d, &[(1, Change::On(line))], &c).unwrap().data().to_vec());
    let new = open(sheets(&d, Sheets::Of(2), &c).unwrap().data().to_vec());
    let p = new.pages(&c).unwrap().remove(0);
    let m = new.render_page(&p, 1.0, &c).unwrap();
    let red = |x: usize| (0..m.height).any(|y| { let i = (y * m.width + x) * 4; m.data[i] > 150 && m.data[i + 1] < 80 });
    // on the right half alone
    assert!(red(m.width * 3 / 4) && !red(m.width / 4));
    assert!(!new.data().windows(6).any(|w| w == b"SECRET" || w == b"secret"));
    assert!(new.trailer().get(&commonty_pdf::Name::new("Info")).is_some());
    assert_eq!((Sheets::each(3), Sheets::each(0)), (None, Some(Sheets::Booklet)));
    // content that closes what it did not open
    let mut o = objects(1);
    for (_, s) in &mut o {
        *s = s.replace("BT /F1", "Q  /F1");
    }
    assert!(matches!(sheets(&open(table(&o)), Sheets::Of(2), &c), Err(Refused::CannotOn(0, _))));
}
