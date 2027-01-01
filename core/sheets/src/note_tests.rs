use crate::package::Package;
use crate::shift_tests::file;
use crate::tests::{set, NOW};
use crate::tree::Node;
use crate::{empty, Area, Book, Merge};

const LIST: &str = "xl/comments1.xml";
const BOXES: &str = "xl/drawings/vmlDrawing1.vml";
const TYPES: &str = "[Content_Types].xml";

fn bare() -> Book {
    let mut b = Book::open(empty().unwrap()).unwrap();
    set(&mut b, 0, &[("A1", "Month"), ("B1", "In"), ("A2", "Jan"), ("B2", "10")]).unwrap();
    b
}
fn has(xml: &str, all: &[&str], not: &[&str]) {
    for p in all { assert!(xml.contains(p), "{p}\n{xml}") }
    for p in not { assert!(!xml.contains(p), "{p} is there\n{xml}") }
}
fn note(b: &mut Book, (r, c): (u32, u32), words: &str) -> Result<bool, crate::Refused> {
    b.note(0, r, c, words, NOW).map(|c| c.file.is_some())
}
/// A workbook that has notes as Excel writes them
fn excel(more: &str) -> Book {
    let mut b = bare();
    note(&mut b, (1, 1), "x").unwrap();
    let p = Package::open(b.save().unwrap()).unwrap();
    let list = format!(r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>Ann</author></authors><commentList><comment ref="B2" authorId="0" shapeId="0"><text><r><rPr><b/><sz val="9"/></rPr><t>Ann:</t></r><r><rPr><sz val="9"/><rFont val="Arial"/></rPr><t xml:space="preserve">
is it?</t></r></text></comment></commentList>{more}</comments>"#);
    Book::open(p.with(&[(LIST.to_string(), Some(list))].into()).unwrap()).unwrap()
}

#[test]
fn a_note_is_written_with_the_box_excel_needs_and_taken_off_with_all_it_brought() {
    let mut b = bare();
    let was = b.save().unwrap();
    assert!(note(&mut b, (1, 1), "First & <second>\r\n  line _x0041_ \n").unwrap());
    let new = b.save().unwrap();
    has(&file(&new, LIST), &[r#"<authors><author></author></authors>"#, r#"<comment ref="B2" authorId="0">"#, "First &amp; &lt;second&gt;\n  line _x005F_x0041_</t>"], &[]);
    has(&file(&new, BOXES), &["<x:Row>1</x:Row><x:Column>1</x:Column>", "<x:Anchor>2, 15, 0, 10, 4, 50, 4, 10</x:Anchor>", "visibility:hidden", r#"id="_x0000_s1025""#], &[]);
    has(&file(&new, TYPES), &[r#"Extension="vml""#, "spreadsheetml.comments+xml"], &[]);
    has(&file(&new, "xl/worksheets/sheet1.xml"), &["<legacyDrawing "], &[]);
    // the same again is nothing, a second goes beside it, in the cell's first of those made one
    assert!(!note(&mut b, (1, 1), "First & <second>\n  line _x0041_").unwrap());
    b.merge(0, Area { top: 4, left: 0, bottom: 5, right: 1 }, Merge::One, NOW).unwrap();
    assert!(note(&mut b, (5, 1), "Two").unwrap());
    let both = b.save().unwrap();
    has(&file(&both, LIST), &[r#"ref="B2""#, r#"ref="A5""#], &["B6"]);
    has(&file(&both, BOXES), &["_x0000_s1026"], &[]);
    assert_eq!(file(&both, BOXES).matches("<v:shapetype").count(), 1);
    // one off leaves the other, both off leave the file as it was
    note(&mut b, (1, 1), " ").unwrap();
    has(&file(&b.save().unwrap(), LIST), &["A5"], &["B2"]);
    has(&file(&b.save().unwrap(), BOXES), &["_x0000_s1026"], &["_x0000_s1025"]);
    note(&mut b, (4, 0), "").unwrap();
    let none = Package::open(b.save().unwrap()).unwrap();
    assert!(!none.has(LIST) && !none.has(BOXES));
    has(&none.text("xl/worksheets/sheet1.xml").unwrap(), &[], &["legacyDrawing"]);
    has(&none.text(TYPES).unwrap(), &[], &["comments"]);
    assert!(!note(&mut b, (4, 0), "").unwrap());
    // undone, all the way
    for _ in 0..6 { b.undo(); }
    assert_eq!(Package::open(b.save().unwrap()).unwrap().names(), Package::open(was).unwrap().names());
}

#[test]
fn a_changed_note_keeps_whose_it_was_its_letters_and_its_box() {
    let mut b = excel(r#"<extLst><ext uri="u"/></extLst>"#);
    note(&mut b, (1, 1), "Yes").unwrap();
    let list = file(&b.save().unwrap(), LIST);
    has(&list, &[r#"<author>Ann</author></authors>"#, r#"authorId="0"><text><r><rPr><sz val="9"/><rFont val="Arial"/></rPr><t xml:space="preserve">Yes</t>"#, r#"<ext uri="u"/>"#], &["<b/>"]);
    // more words, and the box is higher; another cell's has nobody's name
    note(&mut b, (1, 1), &"many words ".repeat(60)).unwrap();
    note(&mut b, (8, 0), "New").unwrap();
    let new = b.save().unwrap();
    has(&file(&new, LIST), &["<author>Ann</author><author></author></authors>", r#"ref="A9" authorId="1""#], &[]);
    has(&file(&new, BOXES), &["2, 15, 0, 10, 4, 50, 20, 10"], &["4, 50, 4, 10"]);
}

#[test]
fn a_note_is_refused_where_it_can_t_be_and_changes_nothing() {
    let mut b = excel("");
    assert!(note(&mut b, (1, 1), &"x".repeat(32_768)).unwrap_err().0.contains("32,767"));
    assert!(b.note(0, 1_048_576, 0, "x", NOW).is_err() && b.note(7, 0, 0, "x", NOW).is_err());
    // at the end of the sheet there is room all the same
    note(&mut b, (1_048_575, 16_383), &"x\n".repeat(900)).unwrap();
    has(&file(&b.save().unwrap(), BOXES), &["16381, 15, 1048535, 10, 16383, 50, 1048575, 10"], &[]);
    // a conversation of newer Excels has both; only its own cell is refused
    let p = Package::open(excel("").save().unwrap()).unwrap();
    let rels = "xl/worksheets/_rels/sheet1.xml.rels";
    let new = p.text(rels).unwrap().replace("</Relationships>", r#"<Relationship Id="t" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/></Relationships>"#);
    let talk = r#"<ThreadedComments><threadedComment ref="B2" id="{1}"><text>so?</text></threadedComment></ThreadedComments>"#;
    let mut b = Book::open(p.grown(&[(rels.to_string(), Some(new))].into(), &[("xl/threadedComments/threadedComment1.xml".to_string(), talk.to_string())].into()).unwrap()).unwrap();
    let was = b.save().unwrap();
    assert!(note(&mut b, (1, 1), "").unwrap_err().0.contains("conversation"));
    assert_eq!(b.save().unwrap(), was);
    assert!(note(&mut b, (3, 1), "beside it").unwrap());
}

// the workbook as LibreOffice writes it once it has read it
fn through(file: &[u8]) -> Option<Vec<u8>> {
    std::env::var("PATH").ok()?.split(':').map(|d| std::path::Path::new(d).join("soffice")).find(|p| p.exists())?;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("in.xlsx"), file).unwrap();
    std::process::Command::new("soffice").arg(format!("-env:UserInstallation=file://{}/profile", dir.path().display())).args(["--headless", "--convert-to", "xlsx", "--outdir"]).arg(dir.path().join("out")).arg(dir.path().join("in.xlsx")).output().unwrap();
    Some(std::fs::read(dir.path().join("out/in.xlsx")).unwrap())
}

#[test]
fn libreoffice_shows_a_note_that_was_written_and_one_that_was_changed() {
    let mut b = excel("");
    note(&mut b, (1, 1), "Ask <Ann> & me\nsoon").unwrap();
    note(&mut b, (0, 0), "The month").unwrap();
    let Some(new) = through(&b.save().unwrap()) else { eprintln!("LibreOffice is not installed: not looked at"); return };
    let p = Package::open(new).unwrap();
    let list = p.names().into_iter().find(|n| n.starts_with("xl/comments")).map(|n| p.text(&n).unwrap()).unwrap();
    assert_eq!(list.matches("<comment ").count(), 2, "{list}");
    has(&list, &[r#"ref="B2""#, "Ask &lt;Ann&gt; &amp; me", "soon", r#"ref="A1""#, "The month"], &["is it?"]);
}

/// SHEETS_REAL=<folder> SHEETS_OUT=<folder> cargo test -p commonty-sheets real_ -- --nocapture
#[test]
fn real_workbooks_take_notes() {
    let Ok(dir) = std::env::var("SHEETS_REAL") else { return };
    let out = std::env::var("SHEETS_OUT").ok();
    let (mut books, mut done, mut refused) = (0, 0, std::collections::BTreeMap::<&str, usize>::new());
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let Ok(mut b) = Book::open(std::fs::read(f.path()).unwrap_or_default()) else { continue };
        books += 1;
        let was = Package::open(b.save().unwrap()).unwrap();
        let mut any = 0;
        for s in 0..b.sheets.len().min(4) {
            // one there is changed, one written, one written and taken off
            let list = b.sheets[s].file.clone().and_then(|f| crate::load::links(&was, &f).ok()).and_then(|l| l.into_values().find(|(k, _)| k == "comments")).and_then(|(_, n)| was.text(&n).ok());
            let first = list.as_deref().and_then(|x| x.split(" ref=\"").nth(1)).and_then(|x| Area::read(x.split('"').next()?));
            for (r, c, words) in first.iter().map(|a| (a.top, a.left, "Changed note 7")).chain([(3, 2, "Written note 7"), (900, 5, "gone"), (900, 5, "")]) {
                match b.note(s, r, c, words, NOW) {
                    Ok(x) => { any += 1; done += usize::from(x.file.is_some()) }
                    Err(e) => { *refused.entry(e.0).or_default() += 1; if e == crate::DAMAGED { println!("DAMAGED {name} sheet {s} {:?}", b.sheets[s].file) } }
                }
            }
        }
        let new = b.save().unwrap();
        let p = Package::open(new.clone()).unwrap();
        for n in p.names().iter().filter(|n| n.contains("comments") || n.ends_with(".vml")) {
            assert!(Node::read(&p.text(n).unwrap(), "").is_ok() || was.has(n) && was.text(n).unwrap() == p.text(n).unwrap(), "{name} {n}");
        }
        if let (true, Some(out)) = (any > 0, &out) { std::fs::write(format!("{out}/{name}"), &new).unwrap() }
        while b.undo().file.is_some() {}
        assert_eq!(Package::open(b.save().unwrap()).unwrap().packed(), was.packed(), "{name}");
    }
    println!("DONE {books} workbooks, {done} notes, refused {refused:?}");
}
