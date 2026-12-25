mod support;
use commonty_pdf::{Cancel, Document, Entry, Limits, Name, ObjId, Object, RevisionKind};

fn open(b: Vec<u8>) -> Document {
    Document::open(b, Limits::default(), &Cancel::new()).unwrap()
}

#[test]
fn a_classic_file_is_read_with_its_bytes_kept() {
    let file = support::one_page("Hello");
    let d = open(file.clone());
    assert_eq!((d.header().major, d.header().minor), (1, 4));
    assert_eq!(d.revisions().len(), 1);
    assert_eq!(d.revisions()[0].kind, RevisionKind::Table);
    assert!(d.warnings().is_empty(), "{:?}", d.warnings());
    assert_eq!(d.size(), 6);
    assert_eq!(d.root(), Some(ObjId::new(1, 0)));
    // an object nobody changed is its own bytes, whole
    let raw = d.raw(3).unwrap();
    assert!(raw.starts_with(b"3 0 obj\n<< /Type /Page") && raw.ends_with(b"endobj"));
    assert!(file.windows(raw.len()).any(|w| w == raw));
    let page = d.get(ObjId::new(3, 0)).unwrap();
    assert_eq!(page.as_dict().unwrap().get(&Name::new("Parent")), Some(&Object::Ref(ObjId::new(2, 0))));
    // the bytes after the last %%EOF
    assert!(d.trailing().len() <= 1, "only the last line end");
}

#[test]
fn an_incremental_update_is_a_revision_and_its_object_wins() {
    let mut file = support::one_page("Hello");
    let first_end = file.len();
    // a second revision changes object 5 (the font) and says so in a table of its own
    let off = file.len();
    file.extend_from_slice(b"5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>\nendobj\n");
    let x = file.len();
    let prev = {
        let s = String::from_utf8_lossy(&file[..first_end]).to_string();
        s.rsplit("startxref\n").next().unwrap().lines().next().unwrap().to_string()
    };
    file.extend_from_slice(format!("xref\n5 1\n{off:010} 00000 n \ntrailer\n<< /Size 6 /Root 1 0 R /Prev {prev} >>\nstartxref\n{x}\n%%EOF\n").as_bytes());
    let d = open(file);
    assert_eq!(d.revisions().len(), 2);
    assert_eq!(d.locate(5).unwrap().revision, 1);
    assert_eq!(d.locate(3).unwrap().revision, 0);
    let font = d.get(ObjId::new(5, 0)).unwrap();
    assert_eq!(font.as_dict().unwrap().get(&Name::new("BaseFont")), Some(&Object::Name(Name::new("Courier"))));
    assert!(matches!(d.revisions()[1].entries.get(&5), Some(Entry::InUse { .. })));
    // the first revision still says what it said
    assert!(matches!(d.revisions()[0].entries.get(&5), Some(Entry::InUse { offset, .. }) if *offset < off));
}

#[test]
fn a_damaged_cross_reference_is_read_by_scanning() {
    let mut file = support::one_page("Hello");
    // the offsets are wrong now
    let p = file.windows(4).position(|w| w == b"xref").unwrap();
    for b in &mut file[p + 25..p + 60] {
        if b.is_ascii_digit() { *b = b'9'; }
    }
    let d = open(file);
    assert_eq!(d.revisions()[0].kind, RevisionKind::Repaired);
    assert!(!d.warnings().is_empty());
    assert!(d.get(ObjId::new(3, 0)).is_ok());
    assert_eq!(d.root(), Some(ObjId::new(1, 0)));
}

#[test]
fn a_file_with_no_cross_reference_at_all_is_read_by_scanning() {
    let file = support::one_page("Hello");
    let cut = file.windows(4).position(|w| w == b"xref").unwrap();
    let d = open(file[..cut].to_vec());
    assert_eq!(d.revisions()[0].kind, RevisionKind::Repaired);
    // no trailer: the catalog is the object that says so
    assert_eq!(d.root(), Some(ObjId::new(1, 0)));
}

#[test]
fn what_is_no_pdf_or_too_large_or_stopped_is_said() {
    assert_eq!(Document::open(b"hello".to_vec(), Limits::default(), &Cancel::new()).err(), Some(commonty_pdf::Error::NotPdf));
    let small = Limits { file_bytes: 10, ..Limits::default() };
    assert!(matches!(Document::open(support::one_page("x"), small, &Cancel::new()).err(), Some(commonty_pdf::Error::Limit(_))));
}

#[test]
fn junk_before_the_header_and_after_the_end_is_kept_and_read_round() {
    let mut file = b"garbage before\n".to_vec();
    file.extend_from_slice(&support::one_page("Hello"));
    file.extend_from_slice(b"\ntrailing junk");
    let d = open(file);
    assert_eq!(d.header().at, 15);
    assert!(!d.trailing().is_empty());
    assert!(d.get(ObjId::new(4, 0)).is_ok());
}

#[test]
fn bytes_changed_at_random_never_panic_or_hang() {
    let base = support::one_page("Hello world, a page of text");
    let mut seed = 0x2545f4914f6cdd1du64;
    let mut next = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    for _ in 0..600 {
        let mut b = base.clone();
        for _ in 0..(1 + next() % 12) {
            let i = (next() as usize) % b.len();
            match next() % 4 { 0 => b[i] = next() as u8, 1 => { b.remove(i); } 2 => b.insert(i, next() as u8), _ => { let n = (next() as usize) % b.len(); b.truncate(n.max(20)); } }
        }
        let _ = Document::open(b, Limits::default(), &Cancel::new());
    }
}

#[test]
fn the_next_object_number_does_not_overflow_at_the_highest_number() {
    // no table: the repair scan finds the objects, one of them numbered 4294967295
    let f = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n4294967295 0 obj\n<< >>\nendobj\ntrailer\n<< /Root 1 0 R /Size 3 >>\n".to_vec();
    let d = Document::open(f, Limits::default(), &Cancel::new()).unwrap();
    // there is no number after it: the sum stops at the top instead of wrapping (or panicking)
    assert_eq!(d.size(), u32::MAX);
}

#[test]
fn a_table_that_starts_at_the_top_of_the_numbers_does_not_overflow() {
    let f = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\nxref\n9223372036854775807 3\n0000000000 65535 f \n0000000009 00000 n \n0000000009 00000 n \ntrailer\n<< /Root 1 0 R /Size 3 >>\nstartxref\n120\n%%EOF\n".to_vec();
    // it may open by repair or refuse; it must not panic
    let _ = Document::open(f, Limits::default(), &Cancel::new());
}
