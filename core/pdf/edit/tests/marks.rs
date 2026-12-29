//! Marks put on a page and taken off, as other programs read them too
mod support;
use commonty_pdf::{Cancel, Document, Limits, Name};
use commonty_pdf_edit::{laid, mark, marks, save, stamped, words, Answer, Arrangement, Bounds, Change, Figure, Mark, Refused, Shape};
use support::{objects, open, shown, stream, swap, table};

const YELLOW: [u8; 3] = [255, 230, 109];

fn over(b: &[Bounds]) -> Mark {
    Mark { color: YELLOW, shape: Shape::Highlight(b.to_vec()), text: String::new() }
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
    marks(d, &d.pages(&Cancel::new()).unwrap()[page]).into_iter().map(|f| (f.at, f.mark)).collect()
}
fn near(a: &[Bounds], b: &[Bounds]) -> bool {
    a.len() == b.len() && a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| (a - b).abs() < 0.02)
}
fn boxes(m: &Mark) -> &[Bounds] {
    match &m.shape { Shape::Highlight(b) => b, _ => panic!("a highlight") }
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
fn a_line_under_or_through_words_is_where_it_was_drawn_and_turns_with_its_page() {
    let want = vec![[40.0, 80.0, 120.5, 100.0], [40.0, 110.25, 90.0, 130.0]];
    for through in [false, true] {
        for turn in 0..4 {
            let mut a = Arrangement::of(4);
            a.rotate(1, turn);
            let d = open(table(&objects(4)));
            let d = if turn > 0 { save(&d, &a, &Cancel::new()).unwrap() } else { d };
            let m = Mark { color: [200, 30, 30], shape: Shape::Line { boxes: want.clone(), through }, text: "why".into() };
            let new = put(&d, &[], &[(1, m.clone())]).unwrap();
            let got = on(&new, 1);
            let Shape::Line { boxes, through: is } = &got[0].1.shape else { panic!("{got:?}") };
            assert!(near(boxes, &want) && *is == through && got[0].1.text == "why", "turn {turn}: {got:?}");
            // its look, as any program draws it: red in the line, and nothing above it
            let page = &new.pages(&Cancel::new()).unwrap()[1];
            let b = new.render_page(page, 4.0, &Cancel::new()).unwrap();
            let line = 80.0 + 20.0 * if through { 0.6 } else { 0.95 };
            let at = |y: f64| b.pixel(100 * 4, (y * 4.0) as usize);
            assert_eq!((at(line)[0], at(line)[1] < 60, at(line - 3.0)[0] == 200), (200, true, false), "turn {turn}");
            // the page turned under it: the line lies as the words do, so it is left to the picture
            let mut a = Arrangement::of(4);
            a.rotate(1, 1);
            let turned = save(&new, &a, &Cancel::new()).unwrap();
            assert!(on(&turned, 1).iter().all(|(_, m)| matches!(m.shape, Shape::Kept(_))));
        }
    }
    // without its places, or in one off the page, there is no line
    let off = |boxes| put(&open(table(&objects(4))), &[], &[(1, Mark { color: YELLOW, shape: Shape::Line { boxes, through: false }, text: String::new() })]).err();
    assert_eq!((off(vec![]), off(vec![[9000.0, 0.0, 9001.0, 9.0]]), off(vec![[f64::NAN, 0.0, 1.0, 9.0]])), (Some(Refused::OffPage), Some(Refused::OffPage), Some(Refused::TooMuch)));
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
    let green = Mark { color: [168, 230, 176], shape: Shape::Highlight(vec![[1.0, 392.0, 9.0, 398.0]]), text: "A comment".into() };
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

fn note(at: [f64; 2], text: &str) -> Mark {
    Mark { color: YELLOW, shape: Shape::Note(at), text: text.into() }
}
fn bytes_say(d: &Document, what: &str) -> bool {
    d.data().windows(what.len()).any(|w| w == what.as_bytes())
}

#[test]
fn a_note_says_what_was_typed_wherever_the_page_is_turned() {
    let said = "Ask Zoë: 850 € (or less)?\n\\ второй line\t";
    for turn in 0..4 {
        let mut d = open(stream(&objects(2)));
        if turn > 0 {
            let mut a = Arrangement::of(2);
            a.rotate(0, turn);
            d = save(&d, &a, &Cancel::new()).unwrap();
        }
        let (w, h) = d.pages(&Cancel::new()).unwrap()[0].size();
        let new = put(&d, &[], &[(0, note([30.0, 50.0], said)), (0, note([w - 3.0, h + 50.0], "Plain"))]).unwrap();
        let got = on(&new, 0);
        assert_eq!(got[0].1.text, said.trim_end(), "a tab is no part of it");
        let spot = |m: &Mark| match m.shape { Shape::Note(at) => at.map(f64::round), _ => panic!("a note") };
        assert_eq!((spot(&got[0].1), spot(&got[1].1)), ([30.0, 50.0], [(w - 20.0).round(), (h - 20.0).round()]), "turn {turn}");
    }
    let d = open(table(&objects(1)));
    assert_eq!(put(&d, &[], &[(0, note([f64::INFINITY, 0.0], ""))]).err(), Some(Refused::TooMuch));
    assert_eq!(put(&d, &[], &[(0, note([0.0, 0.0], &"é".repeat(20_001)))]).err(), Some(Refused::TooMuch));
}

#[test]
fn words_taken_off_are_not_left_in_the_file() {
    for f in [table(&objects(2)), stream(&objects(2))] {
        let one = put(&open(f), &[], &[(0, note([30.0, 50.0], "First words")), (1, note([30.0, 50.0], "Others"))]).unwrap();
        assert!(bytes_say(&one, "First words"));
        // changed, then taken off: neither is in the bytes, and the rest is as it was
        let two = mark(&one, &[(0, Change::To(0, note([30.0, 50.0], "Second words")))], &Cancel::new()).unwrap();
        assert!(!bytes_say(&two, "First words"));
        assert_eq!(on(&two, 0)[0].1.text, "Second words");
        let three = mark(&two, &[(0, Change::Off(0))], &Cancel::new()).unwrap();
        assert!(on(&three, 0).is_empty() && !bytes_say(&three, "Second words"));
        assert_eq!((on(&three, 1)[0].1.text.as_str(), shown(&three)), ("Others", shown(&one)));
        // a colour alone is added to the end, as nothing was taken off
        let mut green = note([30.0, 50.0], "First words");
        green.color = [1, 2, 3];
        change(&one, &[(0, Change::To(0, green))]).unwrap();
    }
}

#[test]
fn answers_are_read_with_what_they_answer_and_go_with_it() {
    let note = |more: &str| format!("<< /Subtype /Text /Rect [0 0 9 9] {more} >>");
    let d = with("[9 0 R 10 0 R 11 0 R 12 0 R 13 0 R]", &[
        "null",
        &note("/T (Anna) /Contents (Rent went up)"),
        &note("/T (Bo) /IRT 9 0 R /Contents (By how much)"),
        &note("/T (Anna) /IRT 10 0 R /Contents (By fifty)"),
        // in a ring, and to nothing here: notes of their own
        &note("/IRT 12 0 R /Contents (Ring)"),
        &note("/IRT 3 0 R /Contents (Stray)"),
    ]);
    let page = &d.pages(&Cancel::new()).unwrap()[0];
    let got = marks(&d, page);
    assert_eq!(got.iter().map(|f| f.mark.text.as_str()).collect::<Vec<_>>(), ["Rent went up", "Ring", "Stray"]);
    let said = |at, by: &str, text: &str| Answer { at, by: by.into(), text: text.into() };
    assert_eq!((got[0].by.as_str(), &got[0].answers), ("Anna", &vec![said(1, "Bo", "By how much"), said(2, "Anna", "By fifty")]));
    let new = mark(&d, &[(0, Change::Off(0))], &Cancel::new()).unwrap();
    assert_eq!(on(&new, 0).len(), 2);
    for gone in ["Rent went up", "By how much", "By fifty"] {
        assert!(!bytes_say(&new, gone), "{gone}");
    }
}

#[test]
fn a_mark_is_answered_and_an_answer_taken_off_leaves_the_talk() {
    let note = |more: &str| format!("<< /Subtype /Text /Rect [0 0 9 9] {more} >>");
    // the second mark is not an object of its own: it becomes one
    let d = with(&format!("[9 0 R 10 0 R 11 0 R {}]", note("/Contents (Second)")), &[
        "null",
        &note("/T (Anna) /Contents (Rent went up)"),
        &note("/T (Bo) /IRT 9 0 R /Contents (By how much)"),
        &note("/T (Anna) /IRT 10 0 R /Contents (By fifty)"),
    ]);
    let does = |d: &Document, c: &[(usize, Change)]| mark(d, c, &Cancel::new());
    let talk = |d: &Document, i: usize| -> Vec<String> { marks(d, &d.pages(&Cancel::new()).unwrap()[0])[i].answers.iter().map(|a| a.text.clone()).collect() };
    let new = does(&d, &[(0, Change::Answer(0, "Since May\nfor all".into())), (0, Change::Answer(0, "Grüße".into())), (0, Change::Answer(3, "Yes".into()))]).unwrap();
    assert_eq!(on(&new, 0).len(), 2);
    assert_eq!(talk(&new, 0), ["By how much", "By fifty", "Since May\nfor all", "Grüße"]);
    assert_eq!(talk(&new, 1), ["Yes"]);
    // no sign of it is on the page: as other programs write theirs
    let page = &new.pages(&Cancel::new()).unwrap()[0];
    let list = new.dict_get(&page.dict, "Annots").unwrap();
    let last = new.resolve(list.as_array().unwrap().last().unwrap());
    let last = last.as_dict().unwrap();
    assert_eq!((last[&Name::new("F")].as_i64(), last[&Name::new("RT")].as_name().and_then(Name::as_str)), (Some(30), Some("R")));
    // one answer off: its words are gone from the file, and what answered it stays
    let new = does(&new, &[(0, Change::Off(1))]).unwrap();
    assert_eq!(talk(&new, 0), ["By fifty", "Since May\nfor all", "Grüße"]);
    assert_eq!(on(&new, 0).len(), 2);
    assert!(!bytes_say(&new, "By how much"));
    // a mark and an answer to it off at once, and the mark changed and answered at once
    assert_eq!(on(&does(&new, &[(0, Change::Off(0)), (0, Change::Off(1))]).unwrap(), 0).len(), 1);
    let mut other = on(&new, 0)[0].1.clone();
    other.text = "Rent goes up".into();
    let both = does(&new, &[(0, Change::To(0, other)), (0, Change::Answer(0, "Ok".into()))]).unwrap();
    assert_eq!((on(&both, 0)[0].1.text.as_str(), talk(&both, 0).len()), ("Rent goes up", 4));
    // nothing said, an answer to what goes or to an answer, or changed as if a mark
    for c in [vec![Change::Answer(0, " ".into())], vec![Change::Answer(0, "x".repeat(20_001))], vec![Change::Off(0), Change::Answer(0, "x".into())],
        vec![Change::Answer(1, "x".into())], vec![Change::Answer(99, "x".into())], vec![Change::To(1, on(&new, 0)[0].1.clone())]] {
        assert!(does(&new, &c.into_iter().map(|c| (0, c)).collect::<Vec<_>>()).is_err());
    }
}

#[test]
fn a_signed_file_is_only_added_to() {
    let mut o = objects(1);
    let page = o.iter_mut().find(|(_, b)| b.contains("/Type /Page ")).unwrap();
    page.1 = page.1.replace(" >>", " /Annots [8 0 R << /Subtype /Widget /FT /Sig /V << /ByteRange [0 1 2 3] >> >>] >>");
    o.push((8, "<< /Subtype /Text /Rect [0 0 9 9] /Contents (Signed over) >>".into()));
    let new = put(&open(table(&o)), &[(0, 0)], &[]).unwrap();
    assert!(on(&new, 0).is_empty());
}

#[test]
fn a_drawing_is_where_it_was_drawn_however_the_page_is_turned() {
    let blue = |lines: Vec<Vec<[f64; 2]>>, width| Mark { color: [29, 78, 216], shape: Shape::Draw { lines, width }, text: String::new() };
    let one = blue(vec![vec![[10.0, 20.0], [30.0, 25.0], [31.0, 60.0]], vec![[50.0, 50.0]]], 2.0);
    for turn in 0..4 {
        let mut d = open(table(&objects(2)));
        if turn > 0 {
            let mut a = Arrangement::of(2);
            a.rotate(0, turn);
            d = save(&d, &a, &Cancel::new()).unwrap();
        }
        let new = put(&d, &[], &[(0, one.clone())]).unwrap();
        assert_eq!(on(&new, 0), [(0, one.clone())], "turn {turn}");
        assert!(put(&new, &[(0, 0)], &[]).is_ok_and(|n| on(&n, 0).is_empty()));
    }
    let d = open(table(&objects(1)));
    for (lines, width, why) in [
        (vec![], 2.0, Refused::OffPage),
        (vec![vec![]], 2.0, Refused::OffPage),
        (vec![vec![[f64::NAN, 0.0]]], 2.0, Refused::TooMuch),
        (vec![vec![[0.0, 0.0]]], f64::NAN, Refused::TooMuch),
        (vec![vec![[0.0, 0.0]; 50_001]], 2.0, Refused::TooMuch),
    ] {
        assert_eq!(put(&d, &[], &[(0, blue(lines, width))]).err(), Some(why));
    }
    // another program's: the width where older ones say it, a line of no use left out
    let d = with("[<< /Subtype /Ink /Rect [0 0 9 9] /C [0 0 1] /Border [0 0 3] /InkList [[1 390 2 391 7] (x) [] [/A 4]] >> << /Subtype /Ink /Rect [0 0 9 9] /InkList [[]] >>]", &[]);
    assert_eq!(on(&d, 0), [(0, Mark { color: [0, 0, 255], ..blue(vec![vec![[1.0, 10.0], [2.0, 9.0]]], 3.0) })]);
}

const FIGURES: [Figure; 4] = [Figure::Line, Figure::Arrow, Figure::Rect, Figure::Ellipse];

fn figure(figure: Figure, from: [f64; 2], to: [f64; 2], width: f64) -> Mark {
    Mark { color: [200, 30, 30], shape: Shape::Figure { figure, from, to, width }, text: String::new() }
}

#[test]
fn a_figure_is_where_it_was_drawn_however_the_page_is_turned() {
    for turn in 0..4 {
        let mut a = Arrangement::of(2);
        a.rotate(0, turn);
        let d = open(table(&objects(2)));
        let d = if turn > 0 { save(&d, &a, &Cancel::new()).unwrap() } else { d };
        for f in FIGURES {
            let one = Mark { text: "Too high".into(), ..figure(f, [10.25, 20.0], [130.1, 60.7], 1.5) };
            let new = put(&d, &[], &[(0, one.clone())]).unwrap();
            assert_eq!(on(&new, 0), [(0, one.clone())], "turn {turn}");
            // made larger, and its words kept
            let other = Mark { shape: figure(f, [10.0, 20.0], [90.0, 90.0], 4.0).shape, ..one };
            let new = change(&new, &[(0, Change::To(0, other.clone()))]).unwrap();
            assert_eq!(on(&new, 0), [(0, other)], "turn {turn}");
            assert!(mark(&new, &[(0, Change::Off(0))], &Cancel::new()).is_ok_and(|n| on(&n, 0).is_empty()));
        }
    }
    let d = open(table(&objects(1)));
    // drawn to the left and up: a line keeps its direction, a figure its corners
    let back = put(&d, &[], &[(0, figure(Figure::Arrow, [90.0, 80.0], [10.0, 20.0], 2.0)), (0, figure(Figure::Rect, [90.0, 80.0], [10.0, 20.0], 2.0))]).unwrap();
    assert_eq!(on(&back, 0).into_iter().map(|m| m.1).collect::<Vec<_>>(), [figure(Figure::Arrow, [90.0, 80.0], [10.0, 20.0], 2.0), figure(Figure::Rect, [10.0, 20.0], [90.0, 80.0], 2.0)]);
    for (from, to, width, why) in [
        ([10.0, 10.0], [10.0, 10.0], 2.0, Refused::OffPage),
        ([-9.0, 10.0], [-5.0, 10.0], 2.0, Refused::OffPage),
        ([f64::NAN, 0.0], [9.0, 9.0], 2.0, Refused::TooMuch),
        ([0.0, 0.0], [9.0, 9.0], 0.0, Refused::TooMuch),
        ([0.0, 0.0], [9.0, 9.0], f64::INFINITY, Refused::TooMuch),
    ] {
        for f in FIGURES {
            assert_eq!(put(&d, &[], &[(0, figure(f, from, to, width))]).err(), Some(why.clone()));
        }
    }
}

#[test]
fn another_programs_figure_is_taken_only_where_it_is_no_more_than_one() {
    let red = |f, from, to, width| Mark { color: [255, 0, 0], ..figure(f, from, to, width) };
    let d = with("[<< /Subtype /Line /Rect [0 0 99 99] /C [1 0 0] /L [10 390 50 350] /LE [/OpenArrow /None] /IT /LineArrow >> << /Subtype /Circle /Rect [10 300 60 340] /C [1 0 0] /BS << /W 4 /S /S >> >>]", &[]);
    assert_eq!(on(&d, 0), [(0, red(Figure::Arrow, [50.0, 50.0], [10.0, 10.0], 1.0)), (1, red(Figure::Ellipse, [12.0, 62.0], [58.0, 98.0], 4.0))]);
    for more in ["/IC [1 1 0]", "/BE << /S /C /I 1 >>", "/RD [3 3 3 3]", "/BS << /W 2 /S /D /D [3] >>", "/Border [0 0 1 [3]]", "/BS << /W 0 >>", "/BS << /W 60 >>", "/F 2"] {
        assert!(on(&with(&format!("[<< /Subtype /Square /Rect [10 10 50 50] /C [1 0 0] {more} >>]"), &[]), 0).is_empty(), "{more}");
    }
    for more in ["/LE [/ClosedArrow /None]", "/LE [/OpenArrow /OpenArrow]", "/LL 12", "/Cap true", "/IT /LineDimension", "/L [1 2 3]"] {
        assert!(on(&with(&format!("[<< /Subtype /Line /Rect [10 10 50 50] /C [1 0 0] {} {more} >>]", if more.starts_with("/L ") { "" } else { "/L [10 10 50 50]" }), &[]), 0).is_empty(), "{more}");
    }
    assert!(on(&with("[<< /Subtype /Square /Rect [10 10 50 50] >> << /Subtype /Square /Rect [10 10 50 50] /C [] >>]", &[]), 0).is_empty());
}

#[test]
fn text_on_a_page_is_where_and_what_was_typed() {
    let said = "Zoë paid 850 €\n(half) \\ in “March”";
    let boxed = |at, wide| Mark { color: [29, 78, 216], shape: Shape::Text { at, size: 12.0, wide }, text: said.into() };
    for turn in 0..4 {
        let mut d = open(stream(&objects(2)));
        if turn > 0 {
            let mut a = Arrangement::of(2);
            a.rotate(0, turn);
            d = save(&d, &a, &Cancel::new()).unwrap();
        }
        let (rows, wide) = laid(said, 12.0, 20.0, d.pages(&Cancel::new()).unwrap()[0].size().0).unwrap();
        assert_eq!(rows, ["Zoë paid 850 €", "(half) \\ in “March”"]);
        let one = put(&d, &[], &[(0, boxed([20.0, 40.0], wide))]).unwrap();
        let got = on(&one, 0);
        let Shape::Text { at, size, wide: w } = got[0].1.shape else { panic!("text") };
        assert!((at[0] - 20.0).abs() < 0.01 && (at[1] - 40.0).abs() < 0.01 && (w - wide).abs() < 0.02 && size == 12.0, "turn {turn}");
        assert_eq!((got[0].1.text.as_str(), got[0].1.color), (said, [29, 78, 216]));
        assert_eq!(commonty_pdf_edit::lines::lines(said, 12.0, w - 4.0), rows, "read, it breaks as it was written");
        // deleted, its words are gone
        let none = mark(&one, &[(0, Change::Off(0))], &Cancel::new()).unwrap();
        assert!(on(&none, 0).is_empty() && !bytes_say(&none, "850") && !bytes_say(&none, "5a6feb"));
    }
    let d = open(table(&objects(1)));
    let with = |text: &str, at, size, wide| put(&d, &[], &[(0, Mark { color: YELLOW, shape: Shape::Text { at, size, wide }, text: text.into() })]).err();
    assert_eq!(with("да", [0.0, 0.0], 12.0, 50.0), Some(Refused::Letter('д')));
    assert_eq!(with("a", [5000.0, 0.0], 12.0, 50.0), Some(Refused::OffPage));
    for (text, at, size, wide) in [(" ", [0.0; 2], 12.0, 50.0), ("a", [0.0, f64::NAN], 12.0, 50.0), ("a", [0.0; 2], 0.0, 50.0), ("a", [0.0; 2], 12.0, f64::INFINITY), (&"a".repeat(20_001), [0.0; 2], 12.0, 50.0)] {
        assert_eq!(with(text, at, size, wide), Some(Refused::TooMuch));
    }
}

#[test]
fn long_text_is_broken_between_words() {
    let (rows, wide) = laid("The rent is paid on the first day of each month", 12.0, 100.0, 200.0).unwrap();
    assert!(rows.len() > 2 && wide <= 100.0, "{rows:?} {wide}");
    assert_eq!(rows.join(" "), "The rent is paid on the first day of each month");
    let (rows, _) = laid(&"m".repeat(30), 12.0, 100.0, 200.0).unwrap();
    assert_eq!((rows.len(), rows.concat().len()), (4, 30));
    // no room at all: a letter a line, and no end of time
    assert_eq!(laid("abc\n\nd", 12.0, 500.0, 200.0).unwrap().0, ["a", "b", "c", "", "d"]);
}

#[test]
fn text_of_other_programs_is_read_as_far_as_it_says() {
    let free = |more: &str| format!("<< /Subtype /FreeText /Rect [10 300 110 340] {more} >>");
    let d = with("[9 0 R 10 0 R 11 0 R 12 0 R]", &[
        "null",
        &free("/Contents (Hello there) /C [1 1 0] /RC (<p>Hello</p>) /DA (1 0 0 rg /Arial 0 Tf /Arial 14 Tf)"),
        &free("/Contents (Plain) /DA (nonsense 5 ] rg)"),
        &free("/DA (0 g)"),
        &free("/Contents (Framed) /BS << /W 2 >> /AP << /N 9 0 R >>"),
    ]);
    let got = on(&d, 0);
    assert_eq!(got.len(), 2, "one without words is none, one with a look of its own stays in the picture");
    assert_eq!((got[0].1.color, &got[0].1.shape), ([255, 0, 0], &Shape::Text { at: [10.0, 60.0], size: 14.0, wide: 100.0 }));
    assert_eq!((got[1].1.color, &got[1].1.shape), ([0, 0, 0], &Shape::Text { at: [10.0, 60.0], size: 12.0, wide: 100.0 }));
    // changed, nothing contradicts what it says now
    let new = mark(&d, &[(0, Change::To(0, Mark { text: "Goodbye".into(), ..got[0].1.clone() }))], &Cancel::new()).unwrap();
    assert_eq!(on(&new, 0)[0].1.text, "Goodbye");
    assert!(!bytes_say(&new, "Hello"));
}

#[test]
fn a_stamp_is_where_and_what_was_put_there() {
    let said = "PAID\n26 Dec 2026";
    let stamp = |at, size, text: &str| Mark { color: [200, 30, 30], shape: Shape::Stamp { at, size }, text: text.into() };
    let turned = |d: &Document, turn| { let mut a = Arrangement::of(2); a.rotate(0, turn); save(d, &a, &Cancel::new()).unwrap() };
    let laid = stamped(said, 24.0).unwrap();
    assert!(laid.rows.len() == 2 && laid.rows.iter().all(|(_, _, x, y, w)| *x > 0.0 && (2.0 * x + w - laid.wide).abs() < 0.01 && *y < laid.tall));
    for turn in 0..4 {
        let mut d = open(stream(&objects(2)));
        if turn > 0 {
            d = turned(&d, turn);
        }
        let one = put(&d, &[], &[(0, stamp([60.0, 40.0], 24.0, said))]).unwrap();
        let got = on(&one, 0);
        let Shape::Stamp { at, size } = got[0].1.shape else { panic!("a stamp") };
        assert!((at[0] - 60.0).abs() < 0.01 && (at[1] - 40.0).abs() < 0.01 && (size - 24.0).abs() < 0.02, "turn {turn}: {at:?} {size}");
        assert_eq!((got[0].1.text.as_str(), got[0].1.color), (said, [200, 30, 30]));
        // its ink lies in its box as the page is seen, frame and all
        let page = &one.pages(&Cancel::new()).unwrap()[0];
        let b = one.render_page(page, 2.0, &Cancel::new()).unwrap();
        let red: Vec<(f64, f64)> = b.data.chunks(4).enumerate().filter(|(_, p)| p[0] > 150 && p[1] < 80).map(|(i, _)| ((i % b.width) as f64 / 2.0, (i / b.width) as f64 / 2.0)).collect();
        let (x0, x1) = (red.iter().map(|p| p.0).fold(f64::MAX, f64::min), red.iter().map(|p| p.0).fold(f64::MIN, f64::max));
        let (y0, y1) = (red.iter().map(|p| p.1).fold(f64::MAX, f64::min), red.iter().map(|p| p.1).fold(f64::MIN, f64::max));
        for (is, want) in [(x0, 60.0), (x1, 60.0 + laid.wide), (y0, 40.0), (y1, 40.0 + laid.tall)] {
            assert!((is - want).abs() < 1.5, "turn {turn}: {is} for {want}");
        }
        // the page turned after: the picture has it as it lies, and nothing is drawn over it
        assert!(on(&turned(&one, 1), 0).iter().all(|(_, m)| matches!(m.shape, Shape::Kept(_))));
        let none = mark(&one, &[(0, Change::Off(0))], &Cancel::new()).unwrap();
        assert!(on(&none, 0).is_empty() && !bytes_say(&none, "PAID") && !bytes_say(&none, "50414944"));
    }
    let d = open(table(&objects(1)));
    let with = |text: &str, at, size| put(&d, &[], &[(0, stamp(at, size, text))]).err();
    assert_eq!(with("да", [0.0; 2], 12.0), Some(Refused::Letter('д')));
    assert_eq!(with("a", [5000.0, 0.0], 12.0), Some(Refused::OffPage));
    for (text, at, size) in [(" ", [0.0; 2], 12.0), ("a", [f64::NAN, 0.0], 12.0), ("a", [0.0; 2], 0.0), ("a", [0.0; 2], f64::NAN), ("a\nb\nc\nd", [0.0; 2], 12.0), (&"a".repeat(61), [0.0; 2], 12.0)] {
        assert_eq!(with(text, at, size), Some(Refused::TooMuch));
    }
    // another program's is not ours to change
    let other = with_stamp();
    assert!(on(&other, 0).is_empty());
}

fn with_stamp() -> Document {
    with("<< /Type /Annot /Subtype /Stamp /Name /Approved /Rect [10 10 100 40] /Contents (Approved) >>", &[])
}

#[test]
fn a_text_on_a_page_turned_after_is_left_as_it_lies() {
    let d = open(stream(&objects(2)));
    let one = put(&d, &[], &[(0, Mark { color: YELLOW, shape: Shape::Text { at: [20.0, 40.0], size: 12.0, wide: 80.0 }, text: "here".into() })]).unwrap();
    let mut a = Arrangement::of(2);
    a.rotate(0, 1);
    assert_eq!(on(&one, 0).len(), 1);
    let got = on(&save(&one, &a, &Cancel::new()).unwrap(), 0);
    assert!(matches!(&got[..], [(0, Mark { shape: Shape::Kept(k), text, .. })] if k.kind == "FreeText" && k.worded && text == "here"), "{got:?}");
}

// where poppler draws red on the first page, in points from its top left: [left, top, right, bottom], and how much of it. None: it is not here
fn red_in_poppler(d: &Document, name: &str) -> Option<(Bounds, usize)> {
    if std::process::Command::new("pdftoppm").arg("-v").output().is_err() {
        assert!(std::env::var_os("COMMONTY_PDF_TOOLS").is_none(), "pdftoppm is not installed");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (pdf, ppm) = (dir.join("a.pdf"), dir.join("a"));
    std::fs::write(&pdf, d.data()).unwrap();
    assert!(std::process::Command::new("pdftoppm").args(["-r", "144", "-f", "1", "-l", "1", "-singlefile"]).arg(&pdf).arg(&ppm).status().unwrap().success());
    let raw = std::fs::read(dir.join("a.ppm")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let page = &d.pages(&Cancel::new()).unwrap()[0];
    let wide = (page.size().0 * 2.0).ceil() as usize;
    let high = (page.size().1 * 2.0).ceil() as usize;
    let data = &raw[raw.len() - wide * high * 3..];
    let red: Vec<(f64, f64)> = data.chunks(3).enumerate().filter(|(_, p)| p[0] > 150 && p[1] < 80).map(|(i, _)| ((i % wide) as f64 / 2.0, (i / wide) as f64 / 2.0)).collect();
    Some((red.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, (x, y)| [b[0].min(*x), b[1].min(*y), b[2].max(*x), b[3].max(*y)]), red.len()))
}

fn turned(turn: i32) -> Document {
    let mut a = Arrangement::of(2);
    a.rotate(0, turn);
    let d = open(stream(&objects(2)));
    if turn > 0 { save(&d, &a, &Cancel::new()).unwrap() } else { d }
}

fn about(is: Bounds, want: Bounds, what: &str) {
    assert!(is.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1.5), "{what}: {is:?} for {want:?}");
}

// upright and in its place there too, however the page is turned
#[test]
fn a_stamp_is_drawn_alike_by_poppler() {
    for turn in 0..4 {
        let m = Mark { color: [200, 30, 30], shape: Shape::Stamp { at: [60.0, 40.0], size: 24.0 }, text: "PAID\n26 Dec 2026".into() };
        let laid = stamped("PAID\n26 Dec 2026", 24.0).unwrap();
        let Some((red, _)) = red_in_poppler(&put(&turned(turn), &[], &[(0, m)]).unwrap(), "stamp") else { return };
        about(red, [60.0, 40.0, 60.0 + laid.wide, 40.0 + laid.tall], &format!("turn {turn}"));
    }
}

#[test]
fn figures_are_drawn_alike_by_poppler() {
    for turn in 0..4 {
        let d = turned(turn);
        for (f, long) in [(Figure::Rect, 2.0 * (100.0 + 60.0)), (Figure::Ellipse, 255.3), (Figure::Line, 116.6), (Figure::Arrow, 116.6 + 20.0)] {
            let Some((red, dots)) = red_in_poppler(&put(&d, &[], &[(0, figure(f, [40.0, 50.0], [140.0, 110.0], 2.0))]).unwrap(), "figure") else { return };
            about(red, [39.0, 49.0, 141.0, 111.0], &format!("{f:?}, turn {turn}"));
            // as much ink as a line this long, 2 points wide, four dots to a point
            let want = long * 2.0 * 4.0;
            assert!((dots as f64 - want).abs() < want * 0.15, "{f:?}, turn {turn}: {dots} dots for {want}");
        }
    }
}

const LOOK: &str = "<< /Type /XObject /Subtype /Form /BBox [0 0 100 50] /Length 32 >>\nstream\n1 0 0 rg 10 10 30 20 re f       \nendstream";

// one of another program's marks on the first page, with a look of its own: object 8, its look 9
fn foreign(body: &str) -> Document {
    with("[9 0 R]", &["null", &format!("<< /Type /Annot /AP << /N 10 0 R >> {body} >>"), LOOK])
}

fn kept(d: &Document) -> commonty_pdf_edit::Kept {
    match on(d, 0).into_iter().next().map(|(_, m)| m.shape) {
        Some(Shape::Kept(k)) => k,
        other => panic!("not kept: {other:?}"),
    }
}

fn annotation(d: &Document, i: usize) -> commonty_pdf::Dict {
    let page = &d.pages(&Cancel::new()).unwrap()[0];
    let list = d.dict_get(&page.dict, "Annots").unwrap().as_array().unwrap().to_vec();
    d.resolve(&list[i]).as_dict().unwrap().clone()
}

fn places(d: &Document, of: &commonty_pdf::Dict, k: &str) -> Vec<f64> {
    d.dict_get(of, k).unwrap().as_array().unwrap().iter().map(|x| d.resolve(x).as_f64().unwrap()).collect()
}

fn to(mut k: commonty_pdf_edit::Kept, by: [f64; 2]) -> Shape {
    for p in [&mut k.from, &mut k.to] {
        *p = [p[0] + by[0], p[1] + by[1]];
    }
    Shape::Kept(k)
}

#[test]
fn a_mark_with_a_look_of_its_own_is_moved_with_all_it_says() {
    for (body, places_at) in [
        ("/Subtype /Polygon /Rect [10 300 110 350] /Vertices [10 300 110 300 60 350] /IC [1 1 0] /BE << /S /C /I 1 >> /CA 0.5", "Vertices"),
        ("/Subtype /Line /Rect [10 300 110 350] /L [12.3456 302 108 348] /LE [/ClosedArrow /Diamond] /LL 12 /Cap true", "L"),
        ("/Subtype /Square /Rect [10 300 110 350] /C [1 0 0] /BS << /W 2 /S /D /D [3 2] >>", "Rect"),
        ("/Subtype /Squiggly /Rect [10 300 110 350] /QuadPoints [10 350 110 350 10 300 110 300]", "QuadPoints"),
        ("/Subtype /FreeText /Rect [10 300 110 350] /CL [10 300 30 320 40 330] /Contents (Framed) /RC (<p>Framed</p>)", "CL"),
        ("/Subtype /Stamp /Rect [10 300 110 350] /Name /Approved /Contents (By Anna)", "Rect"),
        ("/Subtype /Caret /Rect [10 300 110 350]", "Rect"),
    ] {
        let d = foreign(body);
        let (k, was) = (kept(&d), annotation(&d, 0));
        assert_eq!((k.from, k.to), ([10.0, 50.0], [110.0, 100.0]), "{body}");
        let one = on(&d, 0)[0].1.clone();
        let new = change(&d, &[(0, Change::To(0, Mark { shape: to(k.clone(), [30.0, 20.0]), ..one.clone() }))]).unwrap();
        let is = annotation(&new, 0);
        assert_eq!(kept(&new).from, [40.0, 70.0], "{body}");
        let (a, b) = (places(&d, &was, places_at), places(&new, &is, places_at));
        assert!(a.iter().zip(&b).enumerate().all(|(i, (a, b))| (b - a - if i % 2 == 0 { 30.0 } else { -20.0 }).abs() < 1e-3), "{body}: {a:?} {b:?}");
        // all else is as it was
        for (k, v) in &was {
            if !["Rect", "L", "Vertices", "QuadPoints", "CL"].iter().any(|p| *k == **p) {
                assert_eq!(is.get(k), Some(v), "{body}: {k:?}");
            }
        }
        // larger: a stamp alone
        let wide = Mark { shape: Shape::Kept(commonty_pdf_edit::Kept { to: [210.0, 150.0], ..k.clone() }), ..one.clone() };
        assert_eq!(change(&d, &[(0, Change::To(0, wide))]).is_ok(), k.grows, "{body}");
        // what stands on the page is not said otherwise beside it
        let other = Mark { text: "Other".into(), ..one.clone() };
        // what was said is not left in the file, which is written anew
        let said = mark(&d, &[(0, Change::To(0, other))], &Cancel::new());
        assert_eq!(said.is_ok(), !k.worded, "{body}");
        if let Ok(said) = said {
            assert_eq!((on(&said, 0)[0].1.text.as_str(), places(&said, &annotation(&said, 0), "Rect")), ("Other", places(&d, &was, "Rect")));
        }
        // gone, with its look
        let gone = mark(&d, &[(0, Change::Off(0))], &Cancel::new()).unwrap();
        assert!(on(&gone, 0).is_empty() && !bytes_say(&gone, "10 10 30 20 re"), "{body}");
        // never made here, nor out of another
        assert!(put(&d, &[], &[(0, one)]).is_err());
        assert!(change(&d, &[(0, Change::To(0, over(&[[1.0, 1.0, 9.0, 9.0]])))]).is_err());
    }
}

#[test]
fn what_cannot_go_without_loss_stays_and_says_why() {
    use commonty_pdf_edit::Stays;
    let why = |d: &Document, i: usize| marks(d, &d.pages(&Cancel::new()).unwrap()[0])[i].stays;
    for (body, stays) in [
        ("/Subtype /Polygon /F 128 /Rect [10 300 110 350]", Stays::Locked),
        ("/Subtype /Highlight /F 68 /C [1 1 0] /Rect [10 300 110 350]", Stays::Locked),
        ("/Subtype /FileAttachment /Rect [10 300 110 350]", Stays::File),
        ("/Subtype /Redact /F 128 /Rect [10 300 110 350]", Stays::Redaction),
    ] {
        let d = foreign(body);
        assert_eq!(why(&d, 0), Some(stays), "{body}");
        let one = on(&d, 0)[0].1.clone();
        assert_eq!(put(&d, &[(0, 0)], &[]).err(), Some(Refused::OtherFile), "{body}");
        assert_eq!(change(&d, &[(0, Change::To(0, one))]).err(), Some(Refused::OtherFile), "{body}");
        // answered, it is as it was
        let new = change(&d, &[(0, Change::Answer(0, "Why?".into()))]).unwrap();
        assert_eq!(annotation(&new, 0), annotation(&d, 0));
        assert_eq!(marks(&new, &new.pages(&Cancel::new()).unwrap()[0])[0].answers.len(), 1);
    }
    // a word struck out, and the sign for the one to put there. The line alone can go, and then so can the sign
    let d = with("[9 0 R 10 0 R]", &["null", "<< /Subtype /Caret /Rect [10 300 30 320] /AP << /N 11 0 R >> >>",
        "<< /Subtype /StrikeOut /C [1 0 0] /Rect [30 300 90 320] /QuadPoints [30 320 90 320 30 300 90 300] /IRT 9 0 R /RT /Group >>", LOOK]);
    assert_eq!((why(&d, 0), why(&d, 1)), (Some(Stays::Grouped), None));
    assert_eq!(why(&put(&d, &[(0, 1)], &[]).unwrap(), 0), None);
    // without a look, or hidden, there is nothing to take
    assert!(on(&with("[<< /Subtype /Polygon /Rect [10 300 110 350] >>]", &[]), 0).is_empty());
    assert!(on(&foreign("/Subtype /Polygon /F 2 /Rect [10 300 110 350]"), 0).is_empty());
}

#[test]
fn a_mark_that_keeps_its_look_is_drawn_where_it_went() {
    for turn in 0..4 {
        let d = foreign("/Subtype /Stamp /Name /Approved /Rect [20 300 120 350]");
        let mut a = Arrangement::of(1);
        a.rotate(0, turn);
        let d = if turn > 0 { save(&d, &a, &Cancel::new()).unwrap() } else { d };
        let Some((was, much)) = red_in_poppler(&d, "kept") else { return };
        let one = on(&d, 0)[0].1.clone();
        let new = change(&d, &[(0, Change::To(0, Mark { shape: to(kept(&d), [25.0, 15.0]), ..one }))]).unwrap();
        let (is, now) = red_in_poppler(&new, "kept").unwrap();
        about(is, [was[0] + 25.0, was[1] + 15.0, was[2] + 25.0, was[3] + 15.0], &format!("turn {turn}"));
        assert!(now.abs_diff(much) < much / 20, "turn {turn}");
        // the picture the window drags is clear but for the box, and leaves the page's as it is
        let page = &d.pages(&Cancel::new()).unwrap()[0];
        let png = commonty_pdf_edit::pictured(&d, page, 0, &Cancel::new()).unwrap();
        assert!(png.starts_with(b"\x89PNG") && png[25] == 6, "it has no clear dots");
        let red = |gone: &[usize]| d.render_page(&commonty_pdf_edit::unmarked(&d, page, gone), 1.0, &Cancel::new()).unwrap().data.chunks(4).filter(|p| p[0] > 200 && p[1] < 50).count();
        assert!(red(&[]) > 500 && red(&[0]) == 0, "turn {turn}: {} {}", red(&[]), red(&[0]));
    }
}
