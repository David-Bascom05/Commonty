//! A page taken out is out of the file: every place its words can be in, and
//! what the other pages use stays
mod support;
use commonty_pdf::{Cancel, Document, Object};
use commonty_pdf_edit::{may_delete, save, Arrangement, Refused};
use support::{open, shown, stream, swap, table};

fn streamed(dict: &str, data: &str) -> String {
    format!("<< {dict} /Length {} >>\nstream\n{data}\nendstream", data.len())
}

/// Three pages which share one list of resources. "SECRET" is only of the
/// second, "KEEP" of the others
fn objects() -> Vec<(usize, String)> {
    let page = |contents: usize, annots: &str| format!("<< /Type /Page /Parent 2 0 R /Contents {contents} 0 R /StructParents 0 /Annots [{annots}] >>");
    let form = |text: &str| streamed("/Type /XObject /Subtype /Form /BBox [0 0 300 400]", text);
    let o: Vec<String> = vec![
        /* 1 */ "<< /Type /Catalog /Pages 2 0 R /Outlines 16 0 R /AcroForm 21 0 R /StructTreeRoot 25 0 R /Names 29 0 R /OpenAction [6 0 R /Fit] >>".into(),
        /* 2 */ "<< /Type /Pages /Kids [5 0 R 6 0 R 7 0 R] /Count 3 /MediaBox [0 0 300 400] /Resources 8 0 R >>".into(),
        /* 3 */ "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        /* 4 */ "<< /Title (KEEP title) >>".into(),
        /* 5 */ page(9, "14 0 R 22 0 R"),
        /* 6 */ page(10, "15 0 R 23 0 R 24 0 R"),
        /* 7 */ page(11, ""),
        /* 8 */ "<< /Font << /F1 3 0 R >> /XObject << /Im#31 12 0 R /Im2 13 0 R /Im3 31 0 R >> >>".into(),
        /* 9 */ streamed("", "BT /F1 24 Tf 40 300 Td (KEEP one) Tj ET /Im1 Do"),
        /* 10 */ streamed("", "BT /F1 24 Tf 40 300 Td (SECRET two) Tj ET /Im2 Do"),
        /* 11 */ streamed("", "BT /F1 24 Tf 40 300 Td (KEEP three) Tj ET"),
        /* 12 */ form("BT /F1 9 Tf 40 200 Td (KEEP picture) Tj ET /Im3 Do"),
        /* 13 */ form("BT /F1 9 Tf 40 200 Td (SECRET picture) Tj ET"),
        /* 14 */ "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /Contents (KEEP link) /Dest [6 0 R /Fit] >>".into(),
        /* 15 */ "<< /Type /Annot /Subtype /Text /Rect [0 0 9 9] /P 6 0 R /Contents (SECRET note) >>".into(),
        /* 16 */ "<< /Type /Outlines /First 17 0 R /Last 20 0 R /Count 4 >>".into(),
        /* 17 */ "<< /Title (KEEP chapter) /Parent 16 0 R /Next 20 0 R /First 18 0 R /Last 19 0 R /Count 2 /Dest [5 0 R /Fit] >>".into(),
        /* 18 */ "<< /Title (SECRET part) /Parent 17 0 R /Next 19 0 R /Dest (SECRET place) >>".into(),
        /* 19 */ "<< /Title (KEEP part) /Parent 17 0 R /Prev 18 0 R /Dest (KEEP place) >>".into(),
        /* 20 */ "<< /Title (SECRET chapter) /Parent 16 0 R /Prev 17 0 R /A << /S /GoTo /D [6 0 R /Fit] >> >>".into(),
        /* 21 */ "<< /Fields [22 0 R 23 0 R 30 0 R] /DR << /Font << /F1 3 0 R >> >> >>".into(),
        /* 22 */ "<< /Type /Annot /Subtype /Widget /Rect [0 0 9 9] /FT /Tx /T (a) /V (KEEP typed) >>".into(),
        /* 23 */ "<< /Type /Annot /Subtype /Widget /Rect [0 0 9 9] /FT /Tx /T (b) /V (SECRET typed) >>".into(),
        /* 24 */ "<< /Type /Annot /Subtype /Widget /Rect [0 0 9 9] /Parent 30 0 R >>".into(),
        /* 25 */ "<< /Type /StructTreeRoot /K [26 0 R 27 0 R 28 0 R] >>".into(),
        /* 26 */ "<< /S /P /P 25 0 R /Pg 5 0 R /K 0 /ActualText (KEEP tag) >>".into(),
        /* 27 */ "<< /S /P /P 25 0 R /Pg 6 0 R /K 0 /ActualText (SECRET tag) >>".into(),
        /* 28 */ "<< /S /P /P 25 0 R /K << /Type /MCR /Pg 6 0 R /MCID 1 >> /ActualText (SECRET mark) >>".into(),
        /* 29 */ "<< /Dests << /Names [(KEEP place) [7 0 R /Fit] (SECRET place) [6 0 R /Fit]] >> >>".into(),
        /* 30 */ "<< /FT /Tx /T (c) /V (SECRET parent) /Kids [24 0 R] >>".into(),
        /* 31 */ form("BT /F1 9 Tf 40 100 Td (KEEP inner) Tj ET"),
    ];
    o.into_iter().enumerate().map(|(i, b)| (i + 1, b)).collect()
}

fn without(d: &Document, page: usize) -> Result<Document, Refused> {
    let mut a = Arrangement::of(3);
    a.delete(page);
    Ok(open(save(d, &a, &Cancel::new())?.data().to_vec()))
}

/// Everything the file says, its streams decoded, and its own bytes
fn all_of(d: &Document) -> String {
    let c = Cancel::new();
    let mut s = String::from_utf8_lossy(d.data()).into_owned();
    for l in d.located() {
        let o = d.get(l.id).unwrap();
        s += &told(&o);
        if let Object::Stream(_) = &*o {
            s += &String::from_utf8_lossy(&d.stream_data(&o, &c).unwrap());
        }
    }
    s
}

fn told(o: &Object) -> String {
    match o {
        Object::String(s) => format!("({})", String::from_utf8_lossy(&s.bytes)),
        Object::Name(n) => String::from_utf8_lossy(&n.0).into_owned(),
        Object::Array(a) => a.iter().map(told).collect(),
        o => o.as_dict().into_iter().flatten().map(|(k, v)| String::from_utf8_lossy(&k.0).into_owned() + &told(v)).collect(),
    }
}

const KEPT: [&str; 11] = [
    "KEEP title", "KEEP one", "KEEP three", "KEEP picture", "KEEP inner", "KEEP link", "KEEP chapter", "KEEP part", "KEEP typed", "KEEP tag", "KEEP place",
];

#[test]
fn nothing_of_a_page_taken_out_is_left_and_nothing_else_is_lost() {
    for f in [table(&objects()), stream(&objects())] {
        // an earlier version of the page is in the file as well
        let d = open(f);
        let mut turn = Arrangement::of(3);
        turn.rotate(1, 1);
        for d in [open(save(&d, &turn, &Cancel::new()).unwrap().data().to_vec()), d] {
            let new = without(&d, 1).unwrap();
            let all = all_of(&new);
            assert!(all_of(&d).contains("SECRET") && !all.contains("SECRET"), "{all}");
            for k in KEPT {
                assert!(all.contains(k), "{k}");
            }
            assert_eq!(shown(&new), [shown(&d)[0].clone(), shown(&d)[2].clone()]);
            assert!(new.data().len() < d.data().len());
        }
    }
}

#[test]
fn bookmarks_left_are_linked_to_one_another() {
    let new = without(&open(table(&objects())), 1).unwrap();
    let cat = new.catalog().unwrap();
    let top = new.dict_get(cat.as_dict().unwrap(), "Outlines").unwrap();
    let get = |o: &Object, k: &str| new.dict_get(o.as_dict().unwrap(), k);
    assert_eq!(get(&top, "Count").unwrap().as_i64(), Some(2));
    let chapter = get(&top, "First").unwrap();
    assert_eq!(get(&top, "Last"), Some(chapter.clone()));
    assert_eq!((get(&chapter, "Next"), get(&chapter, "Count").unwrap().as_i64()), (None, Some(1)));
    let part = get(&chapter, "First").unwrap();
    assert_eq!((get(&chapter, "Last"), get(&part, "Prev"), get(&part, "Next")), (Some(part.clone()), None, None));
}

#[test]
fn a_signed_file_says_so_before_a_page_is_taken_out() {
    let c = Cancel::new();
    let mut o = objects();
    assert_eq!(may_delete(&open(table(&o)), &c), Ok(false));
    o[21].1 = "<< /Type /Annot /Subtype /Widget /Rect [0 0 9 9] /FT /Sig /T (a) /V << /Type /Sig /ByteRange [0 1 2 3] /Contents <00> >> >>".into();
    assert_eq!(may_delete(&open(table(&o)), &c), Ok(true));
}

#[test]
fn what_cannot_be_read_whole_is_not_written_anew() {
    let f = table(&objects());
    // an object that is not closed, and content in a filter nobody knows: what it uses is not known
    let mut o = objects();
    o[8].1 = streamed("/Filter /Nobody", "BT ET");
    for f in [swap(&f, "(KEEP tag) >>", "(KEEP tag)   "), table(&o)] {
        let d = open(f);
        assert!(matches!(may_delete(&d, &Cancel::new()), Err(Refused::Damaged(_))));
        assert!(matches!(without(&d, 1), Err(Refused::Damaged(_))));
    }
}

#[test]
fn tags_and_bookmarks_in_a_loop_or_too_deep_end() {
    let f = table(&objects());
    without(&open(swap(&f, "/K [26 0 R 27 0 R 28 0 R]", "/K [26 0 R 25 0 R 25 0 R]")), 1).unwrap();
    without(&open(swap(&f, "/Next 19 0 R", "/Next 18 0 R")), 1).unwrap();
    let mut o = objects();
    let n = o.len();
    o[24].1 = format!("<< /Type /StructTreeRoot /K {} 0 R >>", n + 1);
    for i in 1..=5000 {
        o.push((n + i, format!("<< /S /Div /K {} 0 R >>", n + i + 1)));
    }
    o.push((n + 5001, "<< /S /P >>".into()));
    assert!(matches!(without(&open(table(&o)), 1), Err(Refused::Damaged(_))));
}

#[test]
fn a_file_changed_anywhere_loses_only_the_page_or_is_refused() {
    let mut x = 0xd1ceu64;
    let mut next = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n as u64) as usize
    };
    let mut saved = 0;
    for round in 0..3000 {
        let mut f = if round % 2 == 0 { table(&objects()) } else { stream(&objects()) };
        for _ in 0..1 + next(3) {
            let at = next(f.len());
            f[at] = b"0123 <>[]/()R\xff"[next(14)];
        }
        let Ok(d) = Document::open(f, commonty_pdf::Limits::default(), &Cancel::new()) else { continue };
        // one whose text our reader refuses has nothing to be compared with
        let c = Cancel::new();
        let Ok(pages) = d.pages(&c) else { continue };
        if pages.len() != 3 || pages.iter().any(|p| d.page_text(p, &c).is_err()) {
            continue;
        }
        let was = shown(&d);
        if let Ok(new) = without(&d, 1) {
            assert_eq!(shown(&new), [was[0].clone(), was[2].clone()], "round {round}");
            saved += 1;
        }
    }
    assert!(saved > 300, "the test saves some: {saved}");
}

#[test]
fn what_another_page_draws_with_is_never_taken_along() {
    let f = table(&objects());
    // the note of the second page is the third's content; the form is a picture
    let two = without(&open(swap(&f, "/Annots [15 0 R", "/Annots [11 0 R")), 1);
    assert_eq!(two.err(), Some(Refused::Damaged("a page taken out holds a part of another")));
    let new = without(&open(swap(&f, "/AcroForm 21 0 R", "/AcroForm 31 0 R")), 1).unwrap();
    assert!(shown(&new)[0].0.contains("KEEP inner"));
}
