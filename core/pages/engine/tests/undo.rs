// Undo and redo of a page, a step at a time (docs/design/pages.md, Editor)
use commonty_pages_engine::*;
use proptest::prelude::*;
use serde_json::{json, Value};

const ID: [u8; 16] = [5; 16];

fn doc(n: u8, lines: &[&str]) -> (Doc, Vec<String>) {
    let mut d = Doc::new(ID, &[n; 32]).unwrap();
    let ids = lines.iter().enumerate().map(|(i, l)| {
        let b = d.add_block(None, i, "text").unwrap();
        d.splice(&b, 0, 0, l).unwrap();
        b
    }).collect();
    (d, ids)
}
fn other(a: &mut Doc) -> Doc {
    a.take().unwrap();
    Doc::load(ID, &[9; 32], &a.snapshot().unwrap()).unwrap()
}
fn step(d: &mut Doc, f: impl FnOnce(&mut Doc)) {
    d.track_undo();
    f(d);
    let t = d.tracked();
    d.keep_step(t, None);
}
// the page as a person sees it: a property that is nothing is none
fn seen(d: &Doc) -> Value {
    json!(d.blocks().iter().map(|b| {
        let mut letters = vec![];
        for s in &b.text { for c in s.text.chars() { letters.push(json!([c, s.marks])); } }
        json!([b.id, b.kind, b.props.iter().filter(|(_, v)| !v.is_null()).collect::<Vec<_>>(), letters])
    }).collect::<Vec<_>>())
}
fn words(d: &Doc) -> Vec<String> {
    d.blocks().iter().map(|b| b.text.iter().map(|s| s.text.as_str()).collect()).collect()
}
fn undo(d: &mut Doc) -> Option<(String, usize)> { d.undo().unwrap().expect("a step to undo").at }
fn redo(d: &mut Doc) -> Option<(String, usize)> { d.redo().unwrap().expect("a step to redo").at }

#[test]
fn a_deleted_line_comes_back_as_it_was_where_it_was() {
    let (mut d, ids) = doc(1, &["one", "two and three", "four"]);
    d.mark(&ids[1], 4, 7, "bold", &json!(true)).unwrap();
    d.set_block_type(&ids[1], "todo").unwrap();
    d.set_block_prop(&ids[1], "checked", &json!(true)).unwrap();
    let was = seen(&d);
    step(&mut d, |d| { d.delete_block(&ids[0]).unwrap(); d.delete_block(&ids[1]).unwrap(); });
    assert_eq!(words(&d), ["four"]);
    assert_eq!(undo(&mut d), Some((ids[1].clone(), 13)));
    assert_eq!(seen(&d), was);
    redo(&mut d);
    assert_eq!(words(&d), ["four"]);
    undo(&mut d);
    assert_eq!(seen(&d), was);
    // written on, it is the same line on another device
    let mut b = other(&mut d);
    b.splice(&ids[1], 13, 0, "!").unwrap();
    d.import(&b.take().unwrap().unwrap()).unwrap();
    assert_eq!(words(&d), ["one", "two and three!", "four"]);
}

// letters that came back are new ones: the steps before still find them
#[test]
fn steps_before_one_taken_back_still_hold() {
    let (mut d, ids) = doc(1, &["start"]);
    step(&mut d, |d| d.splice(&ids[0], 5, 0, " \u{1F600}more").unwrap());
    step(&mut d, |d| d.mark(&ids[0], 6, 12, "bold", &json!(true)).unwrap());
    step(&mut d, |d| d.splice(&ids[0], 0, 12, "").unwrap());
    let all: Vec<Value> = { let mut v = vec![seen(&d)]; for _ in 0..3 { undo(&mut d); v.push(seen(&d)); } v };
    assert_eq!(words(&d), ["start"]);
    for _ in 0..3 {
        for was in all[..3].iter().rev() { redo(&mut d); assert_eq!(&seen(&d), was); }
        for was in &all[1..] { undo(&mut d); assert_eq!(&seen(&d), was); }
    }
    assert_eq!(d.can_undo(), (false, true));
    assert!(d.undo().unwrap().is_none());
}

#[test]
fn what_others_wrote_stays() {
    let (mut a, ids) = doc(1, &["milk eggs bread", "x"]);
    let mut b = other(&mut a);
    let mut new = String::new();
    step(&mut a, |a| { a.splice(&ids[0], 5, 4, "ham").unwrap(); });
    step(&mut a, |a| { new = a.add_block(None, 1, "text").unwrap(); a.splice(&new, 0, 0, "mine").unwrap(); });
    step(&mut a, |a| a.set_block_type(&ids[1], "h1").unwrap());
    b.import(&a.take().unwrap().unwrap()).unwrap();
    b.splice(&ids[0], 0, 0, "2 ").unwrap();
    b.splice(&ids[0], 16, 0, "!").unwrap();
    b.splice(&new, 2, 0, "[theirs]").unwrap();
    b.set_block_type(&ids[1], "quote").unwrap();
    a.import(&b.take().unwrap().unwrap()).unwrap();
    assert_eq!(words(&a), ["2 milk ham bread!", "mi[theirs]ne", "x"]);
    // theirs since: nothing is left of that step, so the one before it goes
    undo(&mut a);
    assert_eq!(a.blocks()[2].kind, "quote");
    assert_eq!(words(&a), ["2 milk ham bread!", "[theirs]", "x"]);
    undo(&mut a);
    assert_eq!(words(&a), ["2 milk eggs bread!", "[theirs]", "x"]);
    b.import(&a.take().unwrap().unwrap()).unwrap();
    assert_eq!(b.json(), a.json());
}

// deleted here, given back there with only what was new to the deletion: undo
// has all of it again, once
#[test]
fn a_line_another_device_gave_back_is_whole_after_undo() {
    let (mut a, ids) = doc(1, &["hello", "x"]);
    let mut b = other(&mut a);
    b.splice(&ids[0], 5, 0, " there").unwrap();
    step(&mut a, |a| a.delete_block(&ids[0]).unwrap());
    b.import(&a.take().unwrap().unwrap()).unwrap();
    assert!(b.give_back().unwrap());
    assert_eq!(words(&b), [" there", "x"]);
    a.import(&b.take().unwrap().unwrap()).unwrap();
    undo(&mut a);
    assert_eq!(words(&a), ["hello there", "x"]);
}

// edits made on the page as it was drawn, while another device's change is in
// the document already
#[test]
fn edits_made_in_the_other_copy_are_taken_back_here() {
    let (mut main, ids) = doc(1, &["one two"]);
    let mut b = other(&mut main);
    let mut view = main.branch().unwrap();
    b.splice(&ids[0], 0, 0, "zero ").unwrap();
    main.import(&b.take().unwrap().unwrap()).unwrap();
    for (key, at, t) in [(1, 7, " th"), (1, 10, "ree"), (2, 13, "!")] {
        view.track_undo();
        view.splice(&ids[0], at, 0, t).unwrap();
        let t = view.tracked();
        assert!(main.follow(&view).unwrap());
        main.keep_step(t, Some(key));
    }
    assert_eq!(words(&main), ["zero one two three!"]);
    undo(&mut main);
    assert_eq!(words(&main), ["zero one two three"]);
    assert_eq!(undo(&mut main), Some((ids[0].clone(), 12)));
    assert_eq!(words(&main), ["zero one two"]);
    redo(&mut main);
    assert_eq!(words(&main), ["zero one two three"]);
    // a new edit ends what could be made again
    step(&mut main, |d| d.splice(&ids[0], 0, 0, ".").unwrap());
    assert!(main.redo().unwrap().is_none());
}

#[test]
fn what_is_kept_of_steps_has_an_end() {
    let (mut d, ids) = doc(1, &[""]);
    for _ in 0..MAX_STEPS + 5 { step(&mut d, |d| d.splice(&ids[0], 0, 0, "a").unwrap()); }
    let mut n = 0;
    while d.undo().unwrap().is_some() { n += 1; }
    assert_eq!((n, words(&d)), (MAX_STEPS, vec!["aaaaa".to_string()]));
    // and by how much it holds; the last one stays, whatever its size
    for i in 0..9 { step(&mut d, |d| d.set_block_prop(&ids[0], "name", &json!(format!("{i}").repeat(1 << 20))).unwrap()); }
    let mut n = 0;
    while d.undo().unwrap().is_some() { n += 1; }
    assert!((1..=3).contains(&n), "{n}");
    step(&mut d, |d| d.set_block_prop(&ids[0], "name", &json!("x".repeat(5 << 20))).unwrap());
    assert!(d.undo().unwrap().is_some());
}

#[derive(Clone, Debug)]
enum Op { Write(usize, usize, usize, String), Mark(usize, usize, usize, usize, bool), Kind(usize, bool), Check(usize, bool), Add(usize), Delete(usize), Split(usize, usize), Join(usize), Move(usize, usize) }

fn op() -> impl Strategy<Value = Op> {
    let n = 0..64usize;
    prop_oneof![
        4 => (n.clone(), n.clone(), 0..6usize, "[a-c \u{1F600}é]{0,5}").prop_map(|(b, at, del, t)| Op::Write(b, at, del, t)),
        3 => (n.clone(), n.clone(), 1..9usize, 0..3usize, any::<bool>()).prop_map(|(b, at, len, k, on)| Op::Mark(b, at, len, k, on)),
        1 => (n.clone(), any::<bool>()).prop_map(|(b, k)| Op::Kind(b, k)),
        1 => (n.clone(), any::<bool>()).prop_map(|(b, c)| Op::Check(b, c)),
        1 => n.clone().prop_map(Op::Add),
        2 => n.clone().prop_map(Op::Delete),
        2 => (n.clone(), n.clone()).prop_map(|(b, at)| Op::Split(b, at)),
        1 => n.clone().prop_map(Op::Join),
        2 => (n.clone(), n).prop_map(|(b, to)| Op::Move(b, to)),
    ]
}

fn run(d: &mut Doc, op: &Op) {
    let blocks = d.blocks();
    let line = |i: usize| blocks.get(i % blocks.len().max(1)).map(|b| (b.id.clone(), b.text.iter().map(|s| s.text.as_str()).collect::<String>()));
    // a place between two letters, in UTF-16 units
    let at = |t: &str, i: usize| t.chars().take(i % (t.chars().count() + 1)).map(char::len_utf16).sum::<usize>();
    let upto = |t: &str, from: usize, n: usize| { let i = t.char_indices().scan(0, |u, (_, c)| { let s = *u; *u += c.len_utf16(); Some((s, c.len_utf16())) }).filter(|x| x.0 >= from).take(n).map(|x| x.1).sum::<usize>(); from + i };
    match op {
        Op::Write(b, i, del, t) => if let Some((id, x)) = line(*b) { let s = at(&x, *i); d.splice(&id, s, upto(&x, s, *del) - s, t).unwrap() },
        Op::Mark(b, i, n, k, on) => if let Some((id, x)) = line(*b) { let s = at(&x, *i); d.mark(&id, s, upto(&x, s, *n), ["bold", "italic", "code"][*k], &json!(on)).unwrap() },
        Op::Kind(b, k) => if let Some((id, _)) = line(*b) { d.set_block_type(&id, if *k { "h1" } else { "todo" }).unwrap() },
        Op::Check(b, c) => if let Some((id, _)) = line(*b) { d.set_block_prop(&id, "checked", &json!(c)).unwrap() },
        Op::Add(i) => { d.add_block(None, i % (blocks.len() + 1), "text").unwrap(); }
        Op::Delete(b) => if let Some((id, _)) = line(*b) { d.delete_block(&id).unwrap() },
        Op::Move(b, to) => if let Some((id, _)) = line(*b) { d.move_block(&id, None, to % blocks.len()).unwrap() },
        Op::Split(b, i) => if let Some((id, x)) = line(*b) {
            let s = at(&x, *i);
            let new = d.add_block(None, b % blocks.len() + 1, "text").unwrap();
            let rest = String::from_utf16(&x.encode_utf16().skip(s).collect::<Vec<_>>()).unwrap();
            d.splice(&new, 0, 0, &rest).unwrap();
            d.splice(&id, s, usize::MAX >> 1, "").unwrap();
        },
        Op::Join(b) => if blocks.len() > 1 {
            let i = 1 + b % (blocks.len() - 1);
            let ((into, x), (id, t)) = (line(i - 1).unwrap(), line(i).unwrap());
            d.splice(&into, x.encode_utf16().count(), 0, &t).unwrap();
            d.delete_block(&id).unwrap();
        },
    }
}

#[test]
fn a_moved_line_goes_back_unless_another_device_moved_it_too() {
    let (mut d, ids) = doc(1, &["one", "two", "three"]);
    step(&mut d, |d| d.move_block(&ids[0], None, 2).unwrap());
    step(&mut d, |d| d.move_block(&ids[0], None, 1).unwrap());
    step(&mut d, |d| d.delete_block(&ids[0]).unwrap());
    for want in [["two", "one", "three"], ["two", "three", "one"], ["one", "two", "three"]] { undo(&mut d); assert_eq!(words(&d), want); }
    for want in [["two", "three", "one"], ["two", "one", "three"]] { redo(&mut d); assert_eq!(words(&d), want); }
    let mut b = other(&mut d);
    b.move_block(&ids[0], None, 2).unwrap();
    d.import(&b.take().unwrap().unwrap()).unwrap();
    assert!(d.undo().unwrap().is_none());
    assert_eq!(words(&d), ["two", "three", "one"]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]
    // alone: every step back is the page as it was, every step again as it became
    #[test]
    fn every_step_back_and_again_is_the_page_as_it_was(steps in proptest::collection::vec(proptest::collection::vec(op(), 1..4), 1..9), turns in 1..3usize) {
        let (mut d, ids) = doc(1, &["one two", "three", "\u{1F600}four five"]);
        d.mark(&ids[0], 2, 5, "bold", &json!(true)).unwrap();
        let mut was = vec![seen(&d)];
        for s in &steps {
            step(&mut d, |d| for o in s { run(d, o); });
            let now = seen(&d);
            // (a step that changed nothing is none)
            if d.can_undo().0 && was.last() != Some(&now) { was.push(now); }
        }
        let known = |d: &Doc, was: &[Value]| was.contains(&seen(d));
        for _ in 0..turns {
            while d.undo().unwrap().is_some() { prop_assert!(known(&d, &was), "{} is none of {was:#?}", seen(&d)); }
            prop_assert_eq!(&seen(&d), &was[0]);
            while d.redo().unwrap().is_some() { prop_assert!(known(&d, &was), "{} is none of {was:#?}", seen(&d)); }
            prop_assert_eq!(&seen(&d), was.last().unwrap());
        }
    }

    // with another device writing: nothing fails, both have the same in the end,
    // and what the other wrote after the last edit here is still there
    #[test]
    fn undo_beside_another_device_converges(ours in proptest::collection::vec(op(), 1..8), theirs in proptest::collection::vec(op(), 1..8), back in 1..9usize) {
        let (mut a, _) = doc(1, &["one two", "three", "four five"]);
        let mut b = other(&mut a);
        for (i, o) in ours.iter().enumerate() {
            step(&mut a, |a| run(a, o));
            if let Some(t) = theirs.get(i) { run(&mut b, t); }
            if i % 3 == 2 {
                if let Some(u) = b.take().unwrap() { a.import(&u).unwrap(); }
                if let Some(u) = a.take().unwrap() { b.import(&u).unwrap(); }
            }
        }
        if let Some(u) = b.take().unwrap() { a.import(&u).unwrap(); }
        if let Some(u) = a.take().unwrap() { b.import(&u).unwrap(); }
        if let Some(id) = b.blocks().first().map(|x| x.id.clone()) { b.splice(&id, 0, 0, "THEIRS").unwrap(); a.import(&b.take().unwrap().unwrap()).unwrap(); }
        let there = words(&a).concat().contains("THEIRS");
        for _ in 0..back { a.undo().unwrap(); }
        prop_assert_eq!(words(&a).concat().contains("THEIRS"), there);
        for _ in 0..back / 2 { a.redo().unwrap(); }
        if let Some(u) = a.take().unwrap() { b.import(&u).unwrap(); }
        prop_assert_eq!(a.json(), b.json());
    }
}

#[test]
fn a_block_added_with_others_in_it_goes_and_comes_back_whole() {
    let (mut d, _) = doc(1, &["one"]);
    let (mut row, mut cell) = (String::new(), String::new());
    step(&mut d, |d| {
        row = d.add_block(None, 1, "row").unwrap();
        cell = d.add_block_with(Some(&row), 0, "cell", "col", &json!("x")).unwrap();
        d.splice(&cell, 0, 0, "mine").unwrap();
    });
    let was = json!(d.blocks());
    // deleted with what is in it, and again after coming back
    step(&mut d, |d| d.delete_block(&row).unwrap());
    undo(&mut d);
    assert_eq!(json!(d.blocks()), was);
    redo(&mut d);
    assert_eq!(words(&d), ["one"]);
    undo(&mut d);
    // someone wrote in what is in it: it stays, with their words and what it is
    let mut b = other(&mut d);
    b.splice(&cell, 4, 0, " and theirs").unwrap();
    d.import(&b.take().unwrap().unwrap()).unwrap();
    undo(&mut d);
    let left = &d.blocks()[1].children[0];
    assert_eq!((left.text[0].text.as_str(), left.props.get("col")), (" and theirs", Some(&json!("x"))));
}
