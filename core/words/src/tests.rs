use super::*;

#[path = "../../pdf/tests/support/mod.rs"]
mod support;

// a package of files as they are, or packed
fn package(files: &[(&str, &str)], packed: bool) -> Vec<u8> {
    use std::io::Write;
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, text) in files {
        let data = if packed {
            let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            e.write_all(text.as_bytes()).unwrap();
            e.finish().unwrap()
        } else {
            text.as_bytes().to_vec()
        };
        let how = if packed { 8u16 } else { 0 };
        let at = out.len() as u32;
        let sizes = [&[0u8; 8][..], &(data.len() as u32).to_le_bytes(), &(text.len() as u32).to_le_bytes(), &(name.len() as u16).to_le_bytes(), &[0, 0]].concat();
        out.extend([&b"PK\x03\x04\x14\0\0\0"[..], &how.to_le_bytes(), &sizes, name.as_bytes(), &data].concat());
        list.extend([&b"PK\x01\x02\x14\0\x14\0\0\0"[..], &how.to_le_bytes(), &sizes, &[0; 10], &at.to_le_bytes(), name.as_bytes()].concat());
    }
    let at = out.len() as u32;
    out.extend(&list);
    let n = (files.len() as u16).to_le_bytes();
    out.extend([&b"PK\x05\x06\0\0\0\0"[..], &n, &n, &(list.len() as u32).to_le_bytes(), &at.to_le_bytes(), &[0, 0]].concat());
    out
}

fn all(kind: Kind, b: &[u8]) -> Text {
    read(kind, b, 1 << 20, &|| true)
}

fn found(text: &str, typed: &str) -> Option<Found> {
    let q = Query::of(typed);
    find(text, &q, &q)
}

const BOOK: &str = r#"<workbook><workbookPr/><sheets><sheet name="Costs &amp; more" r:id="a"/><sheet name="Secret" state="hidden" r:id="b"/><sheet name="Away" r:id="c"/></sheets></workbook>"#;
const LINKS: &str = r#"<Relationships><Relationship Id="a" Target="worksheets/one.xml"/><Relationship Id="b" Target="worksheets/two.xml"/><Relationship Id="c" TargetMode="External" Target="http://example.org/x.xml"/></Relationships>"#;
const STYLES: &str = r#"<styleSheet><numFmts><numFmt numFmtId="170" formatCode="[Red]dd/mm/yyyy"/><numFmt numFmtId="171" formatCode="0 &quot;days&quot;"/></numFmts><cellStyleXfs><xf numFmtId="9"/></cellStyleXfs><cellXfs><xf numFmtId="0"/><xf numFmtId="170"/><xf numFmtId="10"/><xf numFmtId="171"/><xf numFmtId="22"/></cellXfs></styleSheet>"#;

fn book(packed: bool) -> Vec<u8> {
    let one = r#"<worksheet><sheetData>
        <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>
        <row r="12"><c t="inlineStr"><is><t>Paint</t></is></c><c><v>1234.5</v></c><c s="1"><v>45000</v></c><c s="2"><v>0.125</v></c><c s="3"><v>30</v></c><c><v>0.30000000000000004</v></c></row>
        <row r="13"><c t="str"><f>A1</f><v>made</v></c><c t="b"><v>1</v></c><c s="4"><v>45000.5</v></c></row>
        </sheetData></worksheet>"#;
    package(&[("xl/workbook.xml", BOOK), ("xl/_rels/workbook.xml.rels", LINKS), ("xl/styles.xml", STYLES),
        ("xl/sharedStrings.xml", "<sst><si><t>What</t></si><si><r><t>How </t></r><r><t>much</t></r><rPh><t>sound</t></rPh></si></sst>"),
        ("xl/worksheets/one.xml", one), ("xl/worksheets/two.xml", "<worksheet><sheetData><row r=\"1\"><c><v>777</v></c></row></sheetData></worksheet>")], packed)
}

#[test]
fn excel_is_read_row_by_row_as_its_cells_are_shown() {
    for packed in [false, true] {
        let t = all(Kind::Excel, &book(packed));
        assert!(t.whole);
        assert_eq!(t.text, "\u{c}sCosts & more\n\u{e}1\u{f}What\tHow much\n\u{e}12\u{f}Paint\t1234.5\t2023-03-15\t12.5%\t30\t0.3\n\u{e}13\u{f}made\tTRUE\t2023-03-15 12:00\n");
        let f = found(&t.text, "paint 1,234.5").unwrap();
        assert_eq!((f.sheet.as_deref(), f.row), (Some("Costs & more"), Some(12)));
        // neither a sheet that is hidden, nor a row's number, nor how a word sounds
        for none in ["777", "Secret", "13", "sound"] {
            assert_eq!(found(&t.text, none), None, "{none}");
        }
    }
}

#[test]
fn days_are_counted_as_excel_counts_them() {
    let at = |n| super::book::date(n, false).unwrap();
    assert_eq!([at(1.0), at(59.0), at(61.0), at(36526.0), at(0.25)], ["1900-01-01", "1900-02-28", "1900-03-01", "2000-01-01", "06:00"]);
    assert_eq!(super::book::date(0.5 + 1.0, true).unwrap(), "1904-01-02 12:00");
    assert_eq!(super::book::date(1e300, false), None);
    assert_eq!(super::book::date(-1.0, false), None);
}

#[test]
fn word_is_read_paragraph_by_paragraph_without_what_is_not_shown() {
    let doc = r#"<w:document xmlns:w="w"><w:body>
        <w:p><w:pPr><w:tabs><w:tab w:val="left"/></w:tabs></w:pPr><w:r><w:t>The gar</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>den</w:t><w:tab/><w:t>wall &lt;1&gt;</w:t></w:r></w:p>
        <w:p><w:del><w:r><w:delText>gone</w:delText></w:r></w:del><w:moveFrom><w:r><w:t>moved</w:t></w:r></w:moveFrom><w:r><w:instrText>PAGE</w:instrText><w:t>kept</w:t></w:r></w:p>
        <mc:AlternateContent><mc:Choice><w:p><w:r><w:t>box</w:t></w:r></w:p></mc:Choice><mc:Fallback><w:p><w:r><w:t>box</w:t></w:r></w:p></mc:Fallback></mc:AlternateContent>
        </w:body></w:document>"#;
    let b = package(&[("word/document.xml", doc), ("word/footnotes.xml", "<w:footnotes><w:footnote><w:p><w:r><w:t>a note</w:t></w:r></w:p></w:footnote></w:footnotes>")], true);
    assert_eq!(all(Kind::Word, &b), Text { text: "The garden\twall <1>\nkept\nbox\na note\n".into(), whole: true });
}

#[test]
fn opendocument_is_read_as_it_shows() {
    let text = "<office:document-content><office:body><office:text><text:tracked-changes><text:p>old</text:p></text:tracked-changes><text:h>Plan</text:h><text:p>one<text:s text:c=\"2\"/>two<office:annotation><text:p>hm</text:p></office:annotation></text:p></office:text></office:body></office:document-content>";
    assert_eq!(all(Kind::OpenText, &package(&[("content.xml", text)], true)).text, "Plan\none  two\n");
    let sheets = "<c><automatic-styles><style:style style:name=\"h\"><style:table-properties table:display=\"false\"/></style:style></automatic-styles><office:body><table:table table:name=\"A\"><table:table-row table:number-rows-repeated=\"9\"><table:table-cell/></table:table-row><table:table-row><table:table-cell office:value=\"0.5\"><text:p>50 %</text:p></table:table-cell><table:table-cell><text:p>half</text:p></table:table-cell></table:table-row></table:table><table:table table:name=\"B\" table:style-name=\"h\"><table:table-row><table:table-cell><text:p>no</text:p></table:table-cell></table:table-row></table:table></office:body></c>";
    assert_eq!(all(Kind::OpenSheets, &package(&[("content.xml", sheets)], true)).text, "\u{c}sA\n\u{e}10\u{f}50 %\thalf\n");
}

#[test]
fn text_is_read_in_the_ways_it_is_written() {
    assert_eq!(all(Kind::Text, b"\xef\xbb\xbfa\r\nb\x0c\x0e").text, "a\nb");
    assert_eq!(all(Kind::Text, b"\xff\xfeh\0i\0").text, "hi");
    // a program under a text's name
    assert_eq!(all(Kind::Text, b"\x7fELF\0\0text").text, "");
}

#[test]
fn a_pdf_is_read_page_by_page() {
    let b = support::one_page("The garden wall");
    let t = all(Kind::Pdf, &b);
    assert!(t.whole);
    let f = found(&t.text, "wall garden").expect(&t.text);
    assert_eq!((f.page, f.sheet), (Some(1), None));
    assert_eq!(f.line, "The garden wall");
}

#[test]
fn a_file_that_is_damaged_or_too_much_ends_and_says_so() {
    let whole = book(true);
    for kind in [Kind::Pdf, Kind::Word, Kind::Excel, Kind::OpenText, Kind::OpenSheets] {
        for b in [&b""[..], b"PK\x05\x06", b"%PDF-1.7\ntrailer", &[0xff; 4000]] {
            assert!(!all(kind, b).whole, "{kind:?}");
        }
    }
    // cut and changed anywhere: an end, whatever it is
    for n in 0..whole.len() {
        all(Kind::Excel, &whole[..n]);
        let mut b = whole.clone();
        b[n] ^= 0x5a;
        all(Kind::Excel, &b);
    }
    let words = "<d>".to_string() + &"<p><r><t>word word word</t></r></p>".repeat(10_000) + "</d>";
    let b = package(&[("word/document.xml", &words)], true);
    let some = read(Kind::Word, &b, 1000, &|| true);
    assert!(some.text.len() <= 1000 && !some.whole && found(&some.text, "word").is_some());
    // nobody wants it any more
    assert!(read(Kind::Word, &b, 1 << 20, &|| false).text.len() < 100);
    // tags inside one another without end
    assert!(!all(Kind::Word, &package(&[("word/document.xml", &"<p>".repeat(100_000))], true)).whole);
}

#[test]
fn a_package_that_unpacks_without_end_is_stopped() {
    // 600 MB of nothing in under a megabyte: none of it is held
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    let blank = vec![b' '; 1 << 20];
    std::io::Write::write_all(&mut e, b"<d><p>").unwrap();
    for _ in 0..600 {
        std::io::Write::write_all(&mut e, &blank).unwrap();
        std::io::Write::write_all(&mut e, b"<x/>").unwrap();
    }
    let data = e.finish().unwrap();
    let mut b = package(&[("word/document.xml", "")], true);
    // the same package, with these bytes for its file
    let empty = 30 + "word/document.xml".len();
    let list = b.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    let old = list - empty;
    b.splice(empty..list, data.iter().copied());
    let list = list + data.len() - old;
    b[list + 20..list + 24].copy_from_slice(&(data.len() as u32).to_le_bytes());
    let end = b.len() - 22;
    b[end + 16..end + 20].copy_from_slice(&(list as u32).to_le_bytes());
    assert!(!all(Kind::Word, &b).whole);
}

#[test]
fn the_line_found_is_the_one_with_the_most_of_the_words() {
    let text = "a red house\nthe wall\nThe red garden wall, said twice\nred garden wall";
    let f = found(text, "WALL red").unwrap();
    assert_eq!((f.line.as_str(), f.number), ("The red garden wall, said twice", 3));
    assert_eq!(found(text, "red blue"), None);
    // words far apart: found, by the first line with one
    assert_eq!(found("one\ntwo", "two one").unwrap().number, 1);
    // a word the name says is not asked of the text
    let all = Query::of("budget wall");
    assert_eq!(find(text, &all.without("budget.txt"), &all).unwrap().number, 2);
    // a long line, around the word
    let f = found(&format!("{} İstanbul needle {}", "straw ".repeat(100), "hay ".repeat(100)), "needle").unwrap();
    assert!(f.line.starts_with('…') && f.line.ends_with('…') && f.line.contains("needle") && f.line.chars().count() <= 162, "{}", f.line);
}

#[test]
fn a_search_typed_on_looks_only_where_the_last_one_found() {
    let w = |a, b| Query::of(a).widens(&Query::of(b));
    assert!(w("gar", "garden") && w("gar", "red garden") && w("gar", "gar") && w("1", "1,2"));
    assert!(!w("garden", "gar") && !w("gar red", "garden") && !w("1,2", "1,23"));
}
