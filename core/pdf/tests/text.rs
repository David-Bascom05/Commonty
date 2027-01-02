mod support;
use commonty_pdf::{Cancel, Document, Limits};

fn text_of(file: Vec<u8>) -> String {
    let d = Document::open(file, Limits::default(), &Cancel::new()).unwrap();
    let pages = d.pages(&Cancel::new()).unwrap();
    d.page_text(&pages[0], &Cancel::new()).unwrap().plain()
}

fn page_with(content: &str, font: &str, extra: &[(u32, &str)]) -> Vec<u8> {
    let c = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
    let mut objs: Vec<(u32, String)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".into()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into()),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject << /X1 8 0 R >> >> >>".into()),
        (4, c),
        (5, font.to_string()),
    ];
    for (n, b) in extra {
        objs.push((*n, b.to_string()));
    }
    let refs: Vec<(u32, &str)> = objs.iter().map(|(n, s)| (*n, s.as_str())).collect();
    support::classic(&refs)
}

const HELV: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";

#[test]
fn plain_text_in_a_line() {
    assert_eq!(text_of(support::one_page("Hello world")), "Hello world");
}

#[test]
fn lines_words_and_the_text_operators() {
    let c = "BT /F1 12 Tf 14 TL 72 700 Td (First line) Tj T* [(Sec) 20 (ond) -300 (line)] TJ 0 -30 Td (Third) ' ET";
    assert_eq!(text_of(page_with(c, HELV, &[])), "First line\nSecond line\nThird");
}

#[test]
fn a_gap_between_two_shows_is_a_space_and_a_kern_is_not() {
    let c = "BT /F1 12 Tf 72 700 Td (AV) Tj 100 0 Td (next) Tj ET BT /F1 12 Tf 72 600 Td [(A) 80 (V)] TJ ET";
    assert_eq!(text_of(page_with(c, HELV, &[])), "AV next\nAV");
}

#[test]
fn win_ansi_accents_and_differences() {
    let c = "BT /F1 12 Tf 72 700 Td (caf\\351) Tj ET";
    assert_eq!(text_of(page_with(c, HELV, &[])), "caf\u{e9}");
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Foo /Encoding << /BaseEncoding /WinAnsiEncoding /Differences [65 /Euro /fi /uni263A] >> >>";
    let c = "BT /F1 12 Tf 72 700 Td (ABCD) Tj ET";
    assert_eq!(text_of(page_with(c, font, &[])), "\u{20ac}\u{fb01}\u{263a}D");
}

#[test]
fn a_to_unicode_map_wins() {
    let cmap = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n1 begincodespacerange <00> <ff> endcodespacerange\n2 beginbfchar <41> <0058> <42> <00590059> endbfchar\n1 beginbfrange <43> <45> <0061> endbfrange\nendcmap";
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Foo /ToUnicode 6 0 R >>";
    let stream = format!("<< /Length {} >>\nstream\n{cmap}\nendstream", cmap.len());
    let c = "BT /F1 12 Tf 72 700 Td (ABCDE) Tj ET";
    assert_eq!(text_of(page_with(c, font, &[(6, &stream)])), "XYYabc");
}

#[test]
fn a_composite_font_reads_two_byte_codes_by_its_to_unicode() {
    let cmap = "begincmap 1 begincodespacerange <0000> <ffff> endcodespacerange 2 beginbfchar <0001> <0048> <0002> <0069> endbfchar endcmap";
    let stream = format!("<< /Length {} >>\nstream\n{cmap}\nendstream", cmap.len());
    let font = "<< /Type /Font /Subtype /Type0 /BaseFont /Foo /Encoding /Identity-H /DescendantFonts [7 0 R] /ToUnicode 6 0 R >>";
    let cid = "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Foo /DW 600 /W [1 [500 300]] >>";
    let c = "BT /F1 12 Tf 72 700 Td <00010002> Tj ET";
    assert_eq!(text_of(page_with(c, font, &[(6, &stream), (7, cid)])), "Hi");
}

#[test]
fn text_in_a_form_xobject_with_its_own_matrix() {
    let form = "<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Matrix [1 0 0 1 100 0] /Resources << /Font << /F1 5 0 R >> >> /Length 38 >>\nstream\nBT /F1 12 Tf 0 0 Td (inside) Tj ET\nendstream";
    let c = "BT /F1 12 Tf 72 700 Td (outside) Tj ET q 1 0 0 1 0 -50 cm /X1 Do Q";
    let f = page_with(c, HELV, &[(8, form)]);
    let d = Document::open(f, Limits::default(), &Cancel::new()).unwrap();
    let pages = d.pages(&Cancel::new()).unwrap();
    let t = d.page_text(&pages[0], &Cancel::new()).unwrap();
    let lines = t.lines();
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["outside", "inside"]);
    // the form's matrix and the cm moved it: 100 right, 50 down
    assert!((lines[1].glyphs[0].x0 - 100.0).abs() < 1e-6 && (lines[1].glyphs[0].y - -50.0).abs() < 1e-6, "{:?}", lines[1].glyphs[0]);
}

#[test]
fn positions_follow_the_font_size_and_the_matrix() {
    let c = "BT /F1 10 Tf 2 0 0 2 100 200 Tm (A) Tj ET";
    let f = page_with(c, "<< /Type /Font /Subtype /Type1 /BaseFont /Foo /FirstChar 65 /Widths [600] >>", &[]);
    let d = Document::open(f, Limits::default(), &Cancel::new()).unwrap();
    let pages = d.pages(&Cancel::new()).unwrap();
    let g = &d.page_text(&pages[0], &Cancel::new()).unwrap().glyphs[0];
    assert_eq!((g.x0, g.y, g.size), (100.0, 200.0, 20.0));
    // 600/1000 of 10 points, doubled
    assert!((g.x1 - 112.0).abs() < 1e-9);
}

#[test]
fn a_hostile_content_stream_is_bounded() {
    let c = "BT ".to_string() + &"(a) Tj ".repeat(100_000) + "ET";
    let f = page_with(&c, HELV, &[]);
    let d = Document::open(f.clone(), Limits { operators: 1000, ..Limits::default() }, &Cancel::new()).unwrap();
    let pages = d.pages(&Cancel::new()).unwrap();
    assert!(matches!(d.page_text(&pages[0], &Cancel::new()), Err(commonty_pdf::Error::Limit(_))));
    // stopped
    let d = Document::open(f, Limits::default(), &Cancel::new()).unwrap();
    let stop = Cancel::new();
    stop.stop();
    assert!(matches!(d.page_text(&d.pages(&Cancel::new()).unwrap()[0], &stop), Err(commonty_pdf::Error::Cancelled)));
}

#[test]
fn random_content_never_panics() {
    let mut seed = 0x1234_5678_9abc_def1u64;
    let mut next = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    let base = "BT /F1 12 Tf 72 700 Td (Hello) Tj [(a) -50 (b)] TJ T* ET q 1 0 0 1 5 5 cm /X1 Do Q BI /W 1 /H 1 ID x EI";
    for _ in 0..500 {
        let mut b = base.as_bytes().to_vec();
        for _ in 0..(1 + next() % 6) {
            let i = (next() as usize) % b.len();
            match next() % 3 { 0 => b[i] = next() as u8, 1 => { b.remove(i); } _ => b.insert(i, next() as u8) }
        }
        let c = String::from_utf8_lossy(&b).replace('\0', " ");
        let f = page_with(&c, HELV, &[]);
        if let Ok(d) = Document::open(f, Limits::default(), &Cancel::new()) {
            if let Ok(p) = d.pages(&Cancel::new()) {
                if let Some(p) = p.first() {
                    let _ = d.page_text(p, &Cancel::new());
                }
            }
        }
    }
}

#[test]
fn a_standard_font_without_widths_goes_as_far_as_every_reader_has_it() {
    let end = |font: &str, s: &str| {
        let d = Document::open(page_with(&format!("BT /F1 10 Tf 0 700 Td ({s}) Tj ET"), &format!("<< /Type /Font /Subtype /Type1 /BaseFont /{font} >>"), &[]), Limits::default(), &Cancel::new()).unwrap();
        let p = d.pages(&Cancel::new()).unwrap();
        let g = d.page_text(&p[0], &Cancel::new()).unwrap().glyphs;
        g.last().unwrap().x1 * 100.0
    };
    // the sums of the letters' published widths
    for (font, s, wide) in [("Courier", "iiWW", 2400.0), ("Courier-Bold", "iiWW", 2400.0), ("Helvetica", "Will", 1610.0), ("Helvetica-Bold", "Will", 1778.0), ("Helvetica-Oblique", "Will", 1610.0), ("Times-Roman", "Will", 1778.0), ("Symbol", "ab", 1180.0)] {
        assert!((end(font, s) - wide).abs() < 1.5, "{font}: {}", end(font, s));
    }
}

#[test]
fn a_line_that_goes_another_way_is_read_as_a_line() {
    use commonty_pdf::{Cancel, Document, Limits};
    // up the page, down it, on its head, aslant, and a level one; the box is as wide as the words are long
    for (m, turned) in [("0 1 -1 0 100 100", 1), ("0 -1 1 0 100 300", 1), ("-1 0 0 -1 300 200", 0), ("0.8 0.6 -0.6 0.8 60 60", 2), ("1 0.02 -0.02 1 40 90", 0)] {
        let text = format!("BT /F1 12 Tf {m} Tm (Rent for) Tj ( two rooms) Tj ET BT /F1 12 Tf 40 380 Td (Level words that are more than the others) Tj ET");
        let f = format!("%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 400] /Contents 4 0 R /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>\nendobj\n4 0 obj\n<< /Length {} >>\nstream\n{text}\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n", text.len());
        let d = Document::open(f.into_bytes(), Limits::default(), &Cancel::new()).unwrap();
        let page = &d.pages(&Cancel::new()).unwrap()[0];
        let lines = d.page_text(page, &Cancel::new()).unwrap().lines();
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Level words that are more than the others", "Rent for two rooms"], "{m}");
        let b = lines[1].view_box(page);
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        assert!(match turned { 0 => w > 90.0 && h < 16.0, 1 => h > 90.0 && (h > w * 7.0) && w < 13.0, _ => w > 70.0 && h > 50.0 }, "{m}: {b:?}");
    }
}
