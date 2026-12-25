//! Marks put on a page and taken off, as other programs read them too
mod support;
use commonty_pdf::{Cancel, Document, Limits};
use commonty_pdf_edit::{mark, marks, save, words, Arrangement, Bounds, Change, Mark, Refused, Shape};
use support::{objects, open, shown, stream, swap, table};

const YELLOW: [u8; 3] = [255, 230, 109];

fn over(b: &[Bounds]) -> Mark {
    Mark { color: YELLOW, shape: Shape::Highlight(b.to_vec()) }
}
fn put(d: &Document, gone: &[(usize, usize)], new: &[(usize, Mark)]) -> Result<Document, Refused> {
    let off = gone.iter().map(|(page, at)| (*page, Change::Off(*at)));
    change(d, &off.chain(new.iter().map(|(page, m)| (*page, Change::On(m.clone())))).collect::<Vec<_>>())
}
fn change(d: &Document, changes: &[(usize, Change)]) -> Result<Document, Refused> {
    let new = mark(d, changes, &Cancel::new())?;
    assert!(new.data().starts_with(d.data()), "the original bytes are first, unchanged");
    Ok(open(new.data().to_vec()))
}
fn on(d: &Document, page: usize) -> Vec<(usize, Mark)> {
    marks(d, &d.pages(&Cancel::new()).unwrap()[page])
}
fn near(a: &[Bounds], b: &[Bounds]) -> bool {
    a.len() == b.len() && a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| (a - b).abs() < 0.02)
}
fn boxes(m: &Mark) -> &[Bounds] {
    let Shape::Highlight(b) = &m.shape;
    b
}

#[test]
fn a_highlight_is_where_it_was_drawn_however_the_page_is_turned() {
    for f in [table(&objects(4)), stream(&objects(4))] {
        for turn in 0..4 {
            let mut d = open(f.clone());
            let mut a = Arrangement::of(4);
            a.rotate(1, turn);
            if turn > 0 {
                d = save(&d, &a, &Cancel::new()).unwrap();
            }
            let want = [[40.0, 80.0, 120.5, 100.0], [40.0, 110.25, 90.0, 130.0]];
            let new = put(&d, &[], &[(1, over(&want))]).unwrap();
            let got = on(&new, 1);
            assert_eq!((got.len(), got[0].0, got[0].1.color), (1, 0, YELLOW));
            assert!(near(boxes(&got[0].1), &want), "turn {turn}: {got:?}");
            assert!(on(&new, 0).is_empty());
            assert_eq!(shown(&new), shown(&d));
            // turned with its page, it stays on the same words
            let mut a = Arrangement::of(4);
            a.rotate(1, 1);
            let (_, h) = d.pages(&Cancel::new()).unwrap()[1].size();
            let turned = save(&new, &a, &Cancel::new()).unwrap();
            let there: Vec<Bounds> = want.iter().map(|[l, t, r, b]| [h - b, *l, h - t, *r]).collect();
            assert!(near(boxes(&on(&turned, 1)[0].1), &there));
        }
    }
}

#[test]
fn marks_are_added_to_those_there_and_taken_off_again() {
    let d = open(table(&objects(3)));
    let one = put(&d, &[], &[(0, over(&[[1.0, 1.0, 2.0, 2.0]])), (2, over(&[[3.0, 3.0, 4.0, 4.0]]))]).unwrap();
    let two = put(&one, &[], &[(0, over(&[[5.0, 5.0, 6.0, 6.0]]))]).unwrap();
    assert_eq!(on(&two, 0).len(), 2);
    let three = put(&two, &[(0, 0)], &[(0, over(&[[7.0, 7.0, 8.0, 8.0]]))]).unwrap();
    let left: Vec<_> = on(&three, 0).iter().map(|(_, m)| boxes(m)[0][0].round()).collect();
    assert_eq!(left, [5.0, 7.0]);
    assert_eq!(on(&three, 2).len(), 1);
    // a page taken out takes its marks along
    let mut a = Arrangement::of(3);
    a.delete(0);
    let without = save(&three, &a, &Cancel::new()).unwrap();
    assert_eq!((on(&without, 0).len(), on(&without, 1).len()), (0, 1));
    assert_eq!(String::from_utf8_lossy(without.data()).matches("/Highlight").count(), 1);
}

// the first page of one of ours with `annots` on it, and more objects from number 8
fn with(annots: &str, more: &[&str]) -> Document {
    let mut o = objects(1);
    let n = o.len();
    let page = o.iter_mut().find(|(_, b)| b.contains("/Type /Page ")).unwrap();
    page.1 = page.1.replace(" >>", &format!(" /Annots {annots} >>"));
    o.extend(more.iter().enumerate().map(|(i, b)| (n + 1 + i, b.to_string())));
    open(table(&o))
}

#[test]
fn marks_of_other_programs_are_read_and_the_rest_left_alone() {
    // in the page itself; half as strong; with the window its words open in; one hidden, one a link
    let d = with("8 0 R", &[
        "[<< /Subtype /Link /Rect [0 0 9 9] >> 9 0 R 10 0 R << /Subtype /Highlight /F 2 /Rect [0 0 9 9] >> << /Subtype /Highlight /C [0.5] /Rect [9 8 1 2] >>]",
        "<< /Subtype /Highlight /C [1 0 0] /CA 0.5 /QuadPoints [10 390 60 390 10 370 60 370] /Popup 10 0 R >>",
        "<< /Subtype /Popup /Rect [0 0 9 9] /Parent 9 0 R >>",
    ]);
    let got = on(&d, 0);
    assert_eq!(got.iter().map(|(i, m)| (*i, m.color)).collect::<Vec<_>>(), [(1, [255, 128, 128]), (4, [128; 3])]);
    assert_eq!(boxes(&got[0].1), [[10.0, 10.0, 60.0, 30.0]]);
    let new = put(&d, &[(0, 1)], &[]).unwrap();
    let page = &new.pages(&Cancel::new()).unwrap()[0];
    let left = new.dict_get(&page.dict, "Annots").unwrap().as_array().unwrap().len();
    assert_eq!((left, on(&new, 0).len()), (3, 1), "the mark and its window went");
}

#[test]
fn a_mark_changed_keeps_what_else_it_holds() {
    let answer = "<< /Subtype /Text /Rect [0 0 9 9] /IRT 9 0 R /Contents (An answer) >>";
    let d = with("[9 0 R << /Subtype /Highlight /T (Bo) /Rect [9 8 1 2] >> 10 0 R]", &["null", "<< /Subtype /Highlight /T (Anna) /Contents (A comment) /CA 0.5 /Rect [1 2 9 8] >>", answer]);
    let green = Mark { color: [168, 230, 176], shape: Shape::Highlight(vec![[1.0, 392.0, 9.0, 398.0]]) };
    let new = change(&d, &[(0, Change::To(0, green.clone())), (0, Change::To(1, green.clone()))]).unwrap();
    let got = on(&new, 0);
    assert_eq!(got, [(0, green.clone()), (1, green.clone())]);
    let page = &new.pages(&Cancel::new()).unwrap()[0];
    let list = new.dict_get(&page.dict, "Annots").unwrap().as_array().unwrap().to_vec();
    let says = |i: usize, k: &str| new.dict_get(new.resolve(&list[i]).as_dict().unwrap(), k);
    for (i, k, want) in [(0, "T", "Anna"), (0, "Contents", "A comment"), (1, "T", "Bo"), (2, "Contents", "An answer")] {
        assert!(matches!(says(i, k).as_deref(), Some(commonty_pdf::Object::String(s)) if s.bytes == want.as_bytes()), "{k}");
    }
    assert_eq!(says(2, "IRT"), says(0, "Nothing").or(Some(new.resolve(&list[0]))), "the answer is still to it");
    // each once
    assert_eq!(change(&d, &[(0, Change::Off(0)), (0, Change::To(0, green))]).err(), Some(Refused::OtherFile));
}

#[test]
fn what_cannot_be_put_there_is_refused() {
    let d = open(table(&objects(2)));
    let b = over(&[[1.0, 1.0, 2.0, 2.0]]);
    let why = |gone: &[(usize, usize)], new: &[(usize, Mark)]| put(&d, gone, new).err().unwrap();
    assert_eq!(why(&[], &[]), Refused::Unchanged);
    assert_eq!(why(&[], &[(2, b.clone())]), Refused::OtherFile);
    assert_eq!(why(&[(0, 0)], &[]), Refused::OtherFile);
    assert_eq!(why(&[], &[(0, over(&[]))]), Refused::OffPage);
    assert_eq!(why(&[], &[(0, over(&[[900.0, 900.0, 990.0, 990.0]]))]), Refused::OffPage);
    assert_eq!(why(&[], &[(0, over(&[[f64::NAN, 1.0, 2.0, 2.0]]))]), Refused::TooMuch);
    assert_eq!(why(&[], &vec![(0, b); 10_001]), Refused::TooMuch);
    // only marks can be taken off, nothing else a page has
    let d = with("[<< /Subtype /Link /Rect [0 0 9 9] >>]", &[]);
    assert_eq!(put(&d, &[(0, 0)], &[]).err(), Some(Refused::OtherFile));
    // a list that is none could be one the reader lost
    let d = with("(none)", &[]);
    assert!(matches!(put(&d, &[], &[(0, over(&[[1.0, 1.0, 2.0, 2.0]]))]), Err(Refused::Damaged(_))));
}

#[test]
fn words_are_apart_and_columns_too() {
    let mut o = objects(1);
    let text = "BT /F1 10 Tf 40 300 Td (Left one) Tj 0 -12 Td (two) Tj 160 12 Td (Right) Tj ET";
    let n = o.len();
    o[n - 1].1 = format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len());
    let d = open(table(&o));
    let c = Cancel::new();
    let page = &d.pages(&c).unwrap()[0];
    let w = words(&d.page_text(page, &c).unwrap(), page);
    assert_eq!(w.iter().map(|w| w.run).collect::<Vec<_>>(), [0, 0, 1, 2]);
    assert!((w[0].bounds[0] - 40.0).abs() < 0.01 && w[0].bounds[2] < w[1].bounds[0]);
    assert!((w[0].bounds[3] - 102.0).abs() < 0.01 && (w[3].bounds[0] - 200.0).abs() < 0.01);
}

#[test]
fn a_file_changed_anywhere_is_marked_right_or_refused() {
    let mut x = 0xface_u64;
    let mut next = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n as u64) as usize
    };
    let base = put(&open(stream(&objects(4))), &[], &[(0, over(&[[1.0, 1.0, 9.0, 9.0]]))]).unwrap().data().to_vec();
    let mut saved = 0;
    for _ in 0..3000 {
        let mut f = base.clone();
        for _ in 0..1 + next(3) {
            let at = next(f.len());
            f[at] = b"0123 <>[]/()R\xff"[next(14)];
        }
        let c = Cancel::new();
        let Ok(d) = Document::open(f, Limits::default(), &c) else { continue };
        let Ok(pages) = d.pages(&c) else { continue };
        let Some(page) = pages.first() else { continue };
        let was = marks(&d, page).len();
        if let Ok(new) = put(&d, &[], &[(0, over(&[[20.0, 20.0, 30.0, 30.0]]))]) {
            assert_eq!(on(&new, 0).len(), was + 1);
            assert_eq!(new.pages(&c).unwrap().len(), pages.len());
            saved += 1;
        }
    }
    assert!(saved > 300, "the test saves some: {saved}");
    // a list not closed
    let d = open(swap(&base, "/Annots [", "/Annots  "));
    assert!(put(&d, &[], &[(0, over(&[[20.0, 20.0, 30.0, 30.0]]))]).is_err());
}
