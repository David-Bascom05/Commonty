use commonty_pages_core::formula::Value;
use commonty_pages_engine::*;
use proptest::prelude::*;
use serde_json::json;

const ID: [u8; 16] = [5; 16];

fn dev(n: u8) -> [u8; 32] {
    [n; 32]
}

// two devices with the same starting page
fn pair(text: &str) -> (Doc, Doc, String) {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    let b0 = a.add_block(None, 0, "paragraph").unwrap();
    a.splice(&b0, 0, 0, text).unwrap();
    let snap = a.snapshot().unwrap();
    a.take().unwrap();
    let b = Doc::load(ID, &dev(2), &snap).unwrap();
    (a, b, b0)
}

fn exchange(a: &mut Doc, b: &mut Doc) {
    let ua = a.take().unwrap();
    let ub = b.take().unwrap();
    if let Some(u) = ua {
        b.import(&u).unwrap();
    }
    if let Some(u) = ub {
        a.import(&u).unwrap();
    }
    assert_eq!(a.json(), b.json(), "diverged");
    assert_eq!(a.state_hash(), b.state_hash());
}

fn text(d: &Doc, id: &str) -> Vec<(String, Vec<String>)> {
    let b = d.blocks().into_iter().find(|b| b.id == id).unwrap();
    b.text.iter().map(|s| (s.text.clone(), s.marks.keys().cloned().collect())).collect()
}

// T5: what a device hands out carries its own peer alone, even after it took
// another device's edits
#[test]
fn a_device_hands_out_only_its_own_edits() {
    let (mut a, mut b, id) = pair("hello");
    b.splice(&id, 5, 0, " there").unwrap();
    a.import(&b.take().unwrap().unwrap()).unwrap();
    a.splice(&id, 0, 0, ">").unwrap();
    let u = a.take().unwrap().unwrap();
    assert_eq!(inspect(&u).unwrap().peers, vec![a.peer()]);
    assert!(a.take().unwrap().is_none());
}

// T6: a mangled update is refused with the document as it was, or (a byte
// the format does not use) takes exactly the real change: never anything else
#[test]
fn mangled_updates_are_refused_and_change_nothing() {
    let (a0, mut b, id) = pair("hello world");
    let snap = a0.snapshot().unwrap();
    b.splice(&id, 0, 0, "abc").unwrap();
    let u = b.take().unwrap().unwrap();
    let before = a0.json();
    for i in 0..u.len() {
        let mut a = Doc::load(ID, &dev(1), &snap).unwrap();
        let mut bad = u.clone();
        bad[i] ^= 0x5a;
        let _ = a.import(&bad);
        let now = a.json();
        assert!(now == before || now == b.json(), "byte {i} made another document: {now}");
    }
    let mut a = Doc::load(ID, &dev(1), &snap).unwrap();
    assert!(a.import(&u[..u.len() / 2]).is_err());
    assert!(a.import(&[]).is_err());
    a.import(&u).unwrap();
    assert_eq!(a.json(), b.json());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    // T6, the fuzz target in CI: random bytes never panic the engine or change it
    #[test]
    fn random_bytes_never_panic_or_change_the_document(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        let (mut a, _b, _) = pair("hello");
        let before = a.json();
        let _ = inspect(&bytes);
        let _ = a.import(&bytes);
        prop_assert_eq!(a.json(), before);
    }
}

// T10: updates delivered in any order, each twice, give the writer's page
#[test]
fn shuffled_repeated_delivery_converges() {
    let mut w = Doc::new(ID, &dev(1)).unwrap();
    let blk = w.add_block(None, 0, "paragraph").unwrap();
    let mut ups = vec![w.take().unwrap().unwrap()];
    let mut seed = 7u64;
    for i in 0..120 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let len = w.blocks()[0].text.iter().map(|s| s.text.encode_utf16().count()).sum::<usize>();
        let pos = (seed >> 33) as usize % (len + 1);
        if i % 4 == 3 && len > 2 {
            w.splice(&blk, pos.min(len - 1), 1, "").unwrap();
        } else {
            w.splice(&blk, pos, 0, &format!("{i} ")).unwrap();
        }
        if i % 10 == 9 {
            w.mark(&blk, 0, 3, "bold", &json!(true)).unwrap();
        }
        ups.push(w.take().unwrap().unwrap());
    }
    let mut order: Vec<usize> = (0..ups.len()).chain(0..ups.len()).collect();
    for i in (1..order.len()).rev() {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        order.swap(i, (seed >> 33) as usize % (i + 1));
    }
    let mut r = Doc::new(ID, &dev(3)).unwrap();
    for i in order {
        r.import(&ups[i]).unwrap();
    }
    assert!(!r.waiting());
    assert_eq!(r.json(), w.json());
}

// T11: concurrent moves never duplicate or lose a page, the two-way cycle included
#[test]
fn concurrent_page_moves_keep_every_page_once_under_the_root() {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    let mut ids = vec![];
    for i in 0..10 {
        let top = a.add_page(None, i, &format!("p{i}"), &format!("Page {i}"), "page").unwrap();
        ids.push(top.clone());
        for j in 0..9 {
            ids.push(a.add_page(Some(&top), j, &format!("p{i}.{j}"), "Sub", "page").unwrap());
        }
    }
    let snap = a.snapshot().unwrap();
    a.take().unwrap();
    let mut b = Doc::load(ID, &dev(2), &snap).unwrap();
    a.move_page(&ids[0], Some(&ids[10]), 0).unwrap();
    b.move_page(&ids[10], Some(&ids[0]), 0).unwrap();
    exchange(&mut a, &mut b);
    assert_eq!(a.page_census(), (100, 100));
    let mut seed = 3u64;
    for (d, k) in [(&mut a, 1u64), (&mut b, 2)] {
        for _ in 0..150 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(k);
            let x = &ids[(seed >> 33) as usize % ids.len()];
            let y = &ids[(seed >> 13) as usize % ids.len()];
            let _ = d.move_page(x, Some(y), 0);
        }
    }
    exchange(&mut a, &mut b);
    assert_eq!(a.page_census(), (100, 100));
    assert_eq!(b.page_census(), (100, 100));
}

// T11 for rows: a row moved to two places at once sits in one
#[test]
fn a_row_moved_on_two_devices_appears_once() {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    for i in 0..50 {
        a.add_row(&format!("r{i:02}"), i).unwrap();
        a.set_cell(&format!("r{i:02}"), "Name", &Value::Text(format!("Row {i}"))).unwrap();
    }
    let snap = a.snapshot().unwrap();
    a.take().unwrap();
    let mut b = Doc::load(ID, &dev(2), &snap).unwrap();
    a.move_row(0, 30).unwrap();
    b.move_row(0, 45).unwrap();
    b.delete_row("r10").unwrap();
    a.move_row(9, 2).unwrap();
    a.set_cell("r05", "Done", &Value::Bool(true)).unwrap();
    exchange(&mut a, &mut b);
    let o = a.order();
    assert_eq!(o.len(), 49);
    assert_eq!(o.iter().collect::<std::collections::BTreeSet<_>>().len(), 49);
    assert_eq!(o.iter().filter(|r| *r == "r00").count(), 1);
    assert_eq!(a.rows()["r05"]["Done"], Value::Bool(true));
    assert_eq!(a.order(), b.order());
}

// T12: the formatting cases of the benchmarks converge as the design lists
#[test]
fn concurrent_formatting_converges() {
    let (mut a, mut b, id) = pair("hello world");
    a.mark(&id, 0, 7, "bold", &json!(true)).unwrap();
    b.mark(&id, 4, 11, "bold", &json!(true)).unwrap();
    exchange(&mut a, &mut b);
    assert_eq!(text(&a, &id), vec![("hello world".into(), vec!["bold".into()])]);

    let (mut a, mut b, id) = pair("hello world");
    a.mark(&id, 0, 5, "bold", &json!(true)).unwrap();
    b.splice(&id, 5, 0, "!!").unwrap();
    exchange(&mut a, &mut b);
    // bold grows at its end, so the concurrent "!!" may join it; either way
    // "hello" stays bold and both devices agree
    let first = &text(&a, &id)[0];
    assert!(first.0.starts_with("hello") && first.1 == vec!["bold".to_string()], "{first:?}");

    let (mut a, mut b, id) = pair("hello world");
    a.mark(&id, 0, 11, "link", &json!("https://a")).unwrap();
    b.mark(&id, 0, 11, "link", &json!("https://b")).unwrap();
    exchange(&mut a, &mut b);
    assert_eq!(text(&a, &id).len(), 1);

    // typing at the end of bold text stays bold; at the end of a link it does not
    let (mut a, _b, id) = pair("hi");
    a.mark(&id, 0, 2, "bold", &json!(true)).unwrap();
    a.splice(&id, 2, 0, "!").unwrap();
    assert_eq!(text(&a, &id), vec![("hi!".into(), vec!["bold".into()])]);
    a.mark(&id, 0, 3, "link", &json!("https://x")).unwrap();
    a.splice(&id, 3, 0, "?").unwrap();
    assert_eq!(text(&a, &id).last().unwrap().0, "?");
    assert!(a.mark(&id, 0, 1, "script", &json!(true)).is_err());
}

#[test]
fn typing_at_one_place_on_two_devices_does_not_interleave() {
    let (mut a, mut b, id) = pair("");
    for c in ["d", "c", "b", "a"] {
        a.splice(&id, 0, 0, c).unwrap();
    }
    for c in ["z", "y", "x", "w"] {
        b.splice(&id, 0, 0, c).unwrap();
    }
    exchange(&mut a, &mut b);
    let t: String = a.blocks()[0].text.iter().map(|s| s.text.clone()).collect();
    assert!(t == "abcdwxyz" || t == "wxyzabcd", "{t}");
}

// T19: a guest's update that adds a page or a row is seen before it is taken
#[test]
fn an_update_that_creates_pages_is_seen_before_import() {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    a.add_page(None, 0, "p0", "Home", "page").unwrap();
    a.add_row("r1", 0).unwrap();
    let blk = a.add_block(None, 0, "paragraph").unwrap();
    let snap = a.snapshot().unwrap();
    let first = a.pages()[0].id.clone();
    // each case from a fresh guest device, so its update depends only on what `a` has
    let guest = |n: u8| Doc::load(ID, &dev(n), &snap).unwrap();
    let mut g = guest(9);
    g.set_page(&first, "title", "Renamed").unwrap();
    g.splice(&blk, 0, 0, "hello").unwrap();
    g.add_block(None, 1, "todo").unwrap();
    g.set_cell("r1", "Done", &Value::Bool(true)).unwrap();
    let ordinary = g.take().unwrap().unwrap();
    assert!(!a.would_create(&ordinary).unwrap(), "ordinary editing creates nothing");
    let mut g = guest(10);
    g.add_page(None, 1, "p1", "New", "page").unwrap();
    assert!(a.would_create(&g.take().unwrap().unwrap()).unwrap());
    assert_eq!(a.pages().len(), 1, "asking changed nothing");
    // made and deleted in one update: still a creation
    let mut g = guest(11);
    let p = g.add_page(None, 1, "p2", "Gone", "page").unwrap();
    g.delete_page(&p).unwrap();
    assert!(a.would_create(&g.take().unwrap().unwrap()).unwrap());
    let mut g = guest(12);
    g.add_row("r2", 1).unwrap();
    g.delete_row("r2").unwrap();
    assert!(a.would_create(&g.take().unwrap().unwrap()).unwrap());
    let mut g = guest(13);
    g.set_block_type(&blk, "page").unwrap();
    g.set_block_type(&blk, "paragraph").unwrap();
    assert!(a.would_create(&g.take().unwrap().unwrap()).unwrap());
    // moving a page back that the receiver has deleted brings it back: a creation
    let mut b = Doc::load(ID, &dev(2), &snap).unwrap();
    let mut g = guest(15);
    b.delete_page(&first).unwrap();
    a.import(&b.take().unwrap().unwrap()).unwrap();
    assert_eq!(a.page_census().0, 0);
    for i in 0..5 {
        g.set_page(&first, "icon", &format!("{i}")).unwrap();
    }
    g.move_page(&first, None, 0).unwrap();
    let back = g.take().unwrap().unwrap();
    let revived = a.would_create(&back).unwrap();
    let mut probe = Doc::load(ID, &dev(16), &a.snapshot().unwrap()).unwrap();
    probe.import(&back).unwrap();
    assert!(revived || probe.page_census().0 == 0, "a page came back unseen");
    // an update whose earlier changes are missing cannot be judged yet
    let mut g = guest(14);
    g.set_page(&first, "icon", "x").unwrap();
    g.take().unwrap();
    g.add_page(None, 1, "p3", "Later", "page").unwrap();
    let later = g.take().unwrap().unwrap();
    assert_eq!(a.would_create(&later), Err(Error::Waiting));
}

#[test]
fn undo_takes_back_only_this_devices_edits() {
    let (mut a, mut b, id) = pair("hello ");
    a.track_undo();
    a.splice(&id, 6, 0, "world").unwrap();
    b.splice(&id, 0, 0, ">> ").unwrap();
    a.import(&b.take().unwrap().unwrap()).unwrap();
    assert!(a.undo().unwrap().is_some());
    let t: String = a.blocks()[0].text.iter().map(|s| s.text.clone()).collect();
    assert_eq!(t, ">> hello ");
    assert!(a.redo().unwrap().is_some());
    let t: String = a.blocks()[0].text.iter().map(|s| s.text.clone()).collect();
    assert_eq!(t, ">> hello world");
}

#[test]
fn positions_are_utf16_as_the_window_counts() {
    let (mut a, _b, id) = pair("a😀b");
    a.splice(&id, 3, 0, "c").unwrap();
    let t: String = a.blocks()[0].text.iter().map(|s| s.text.clone()).collect();
    assert_eq!(t, "a😀cb");
    a.mark(&id, 1, 3, "bold", &json!(true)).unwrap();
    assert_eq!(text(&a, &id)[1], ("😀".into(), vec!["bold".into()]));
}

#[test]
fn blocks_nest_move_and_keep_props() {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    let t = a.add_block(None, 0, "toggle").unwrap();
    let c = a.add_block(Some(&t), 0, "todo").unwrap();
    a.set_block_prop(&c, "checked", &json!(true)).unwrap();
    let p = a.add_block(None, 1, "paragraph").unwrap();
    a.move_block(&p, None, 0).unwrap();
    let bl = a.blocks();
    assert_eq!(bl[0].id, p);
    assert_eq!(bl[1].children[0].props["checked"], json!(true));
    // a block cannot go inside its own child
    assert!(a.move_block(&t, Some(&c), 0).is_err());
    a.set_block_type(&p, "heading1").unwrap();
    a.delete_block(&t).unwrap();
    assert_eq!(a.block_count(), 1);
    assert_eq!(a.blocks()[0].kind, "heading1");
}

#[test]
fn snapshots_load_with_and_without_history() {
    let (mut a, _b, id) = pair("hello");
    for i in 0..50 {
        a.splice(&id, 0, 0, &format!("{i}")).unwrap();
    }
    a.splice(&id, 0, 20, "").unwrap();
    let full = Doc::load(ID, &dev(4), &a.snapshot().unwrap()).unwrap();
    let shallow = Doc::load(ID, &dev(5), &a.shallow().unwrap()).unwrap();
    assert_eq!(full.json(), a.json());
    assert_eq!(shallow.json(), a.json());
    assert_eq!(shallow.state_hash(), a.state_hash());
    assert!(a.shallow().unwrap().len() < a.snapshot().unwrap().len());
    // an update missing from a device is found by its version
    let mut c = Doc::load(ID, &dev(6), &a.snapshot().unwrap()).unwrap();
    a.splice(&id, 0, 0, "new").unwrap();
    a.take().unwrap();
    c.import(&a.missing_since(&c.version()).unwrap()).unwrap();
    assert_eq!(c.json(), a.json());
}

#[test]
fn schema_views_and_entries() {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    a.set_schema("Status", &json!({"name": "Status", "type": "select", "options": ["Todo", "Done"]})).unwrap();
    a.set_view("v1", &json!({"type": "board", "group_by": "Status"})).unwrap();
    a.put_entry("threads", "t1", &json!({"anchor": [0, 3], "replies": [{"by": "ann", "text": "hi"}]})).unwrap();
    assert_eq!(a.schema()["Status"]["type"], json!("select"));
    assert_eq!(a.views()["v1"]["group_by"], json!("Status"));
    assert_eq!(a.entries("threads")["t1"]["replies"][0]["text"], json!("hi"));
    assert!(a.put_entry("elsewhere", "x", &json!(1)).is_err());
}

// a time is in whole seconds: what another device wrote right after is the newest all the
// same, though it has written less, and did not take out what it never touched
#[test]
fn history_of_one_second_goes_by_what_knew_of_what() {
    let mut a = Doc::new([7; 16], &[1; 32]).unwrap();
    for i in 0..20 { a.add_block(None, i, "text").unwrap(); }
    let mut b = Doc::load([7; 16], &[2; 32], &a.snapshot().unwrap()).unwrap();
    b.add_block(None, 20, "text").unwrap();
    a.import(&b.snapshot().unwrap()).unwrap();
    let h = a.history().unwrap();
    assert_eq!(h[0].peer, b.peer());
    assert_eq!(a.blocks_at(&h[0]).unwrap().len(), 21);
    assert_eq!(a.blocks_at(&h[1]).unwrap().len(), 20);
}

#[test]
fn history_lists_changes_and_shows_the_page_as_it_was() {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    let b = a.add_block(None, 0, "paragraph").unwrap();
    a.splice(&b, 0, 0, "one").unwrap();
    a.splice(&b, 3, 0, " two").unwrap();
    a.splice(&b, 7, 0, " three").unwrap();
    let h = a.history().unwrap();
    assert!(h.len() >= 3, "{h:?}");
    // newest first, each a place the page can be seen at
    assert!(h.windows(2).all(|w| w[0].at >= w[1].at));
    let text_at = |v: &Version| a.blocks_at(v).unwrap().iter().map(|b| b.text.iter().map(|s| s.text.clone()).collect::<String>()).collect::<Vec<_>>();
    assert_eq!(text_at(&h[0]), vec!["one two three"]);
    let texts: Vec<Vec<String>> = h.iter().map(text_at).collect();
    assert!(texts.contains(&vec!["one".to_string()]), "{texts:?}");
    assert!(texts.contains(&vec!["one two".to_string()]), "{texts:?}");
    // looking at the past changes nothing and hands out the same edits as before
    assert_eq!(text(&a, &b).iter().map(|(t, _)| t.as_str()).collect::<String>(), "one two three");
    assert!(a.take().unwrap().is_some());
    assert!(a.blocks_at(&Version { peer: 1, counter: 9999, at: 0 }).is_err() || a.blocks_at(&Version { peer: 1, counter: 9999, at: 0 }).is_ok());
}

// a clock that went back between two changes of one device: what comes back
// after it is still a change like any other
#[test]
fn a_block_comes_back_after_the_clock_went_back() {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    let (one, two) = (a.add_block(None, 0, "text").unwrap(), a.add_block(None, 1, "text").unwrap());
    a.splice(&one, 0, 0, "one").unwrap();
    a.splice(&two, 0, 0, "two").unwrap();
    let mut b = Doc::load(ID, &dev(2), &a.snapshot().unwrap()).unwrap();
    b.splice(&two, 3, 0, "XY").unwrap();
    a.delete_block(&two).unwrap();
    let since = a.version();
    a.import(&b.missing_since(&since).unwrap()).unwrap();
    // this device writes on with its clock a minute ahead, then the clock is put right
    let raw = loro::LoroDoc::new();
    raw.import(&a.snapshot().unwrap()).unwrap();
    raw.set_peer_id(a.peer()).unwrap();
    let ahead = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 + 60;
    raw.set_next_commit_timestamp(ahead);
    raw.get_map("meta").insert("k", 1).unwrap();
    raw.commit();
    let mut a = Doc::load(ID, &dev(1), &raw.export(loro::ExportMode::Snapshot).unwrap()).unwrap();
    assert!(a.give_back().unwrap());
    a.splice(&one, 3, 0, "!").unwrap();
    b.import(&a.missing_since(&b.version()).unwrap()).unwrap();
    for d in [&a, &b] {
        assert_eq!(d.blocks().iter().map(|b| b.text.iter().map(|s| s.text.as_str()).collect::<String>()).collect::<Vec<_>>(), ["one!", "XY"]);
        let own: Vec<_> = d.history().unwrap().into_iter().filter(|v| v.peer == a.peer()).collect();
        assert!(own.iter().all(|x| own.iter().all(|y| x.counter < y.counter || x.at >= y.at)), "{own:?}");
    }
    assert_eq!(a.state_hash(), b.state_hash());
}

// what a kept document says of a deleted block: read from the disk again, by
// this device or another, the words come back all the same
#[test]
fn a_kept_document_gives_back_what_no_deletion_had_seen() {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    let (one, two) = (a.add_block(None, 0, "text").unwrap(), a.add_block(None, 1, "text").unwrap());
    a.splice(&one, 0, 0, "one").unwrap();
    a.splice(&two, 0, 0, "two").unwrap();
    let mut b = Doc::load(ID, &dev(2), &a.snapshot().unwrap()).unwrap();
    b.splice(&two, 3, 0, "XY").unwrap();
    a.delete_block(&two).unwrap();
    a.import(&b.missing_since(&a.version()).unwrap()).unwrap();
    let texts = |d: &Doc| d.blocks().iter().map(|b| b.text.iter().map(|s| s.text.as_str()).collect::<String>()).collect::<Vec<_>>();
    let mut said = vec![];
    for (how, bytes) in [("snapshot", a.snapshot().unwrap()), ("shallow", a.shallow().unwrap())] {
        for d in [1, 2] {
            let mut c = Doc::load(ID, &dev(d), &bytes).unwrap();
            let r = c.give_back();
            said.push(format!("{how}, device {d}: {r:?} {:?}", texts(&c)));
        }
    }
    assert!(said.iter().all(|s| s.contains("Ok(true) [\"one\", \"XY\"]")), "{said:#?}");
}

// a shortened copy that begins after the deletion opens as it is, and takes the
// words from a device that has the whole history
#[test]
fn a_shortened_copy_takes_what_another_device_gives_back() {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    let (one, two) = (a.add_block(None, 0, "text").unwrap(), a.add_block(None, 1, "text").unwrap());
    a.splice(&one, 0, 0, "one").unwrap();
    a.splice(&two, 0, 0, "two").unwrap();
    let mut b = Doc::load(ID, &dev(2), &a.snapshot().unwrap()).unwrap();
    b.splice(&two, 3, 0, "XY").unwrap();
    a.delete_block(&two).unwrap();
    a.import(&b.missing_since(&a.version()).unwrap()).unwrap();
    a.splice(&one, 3, 0, "!").unwrap();
    let texts = |d: &Doc| d.blocks().iter().map(|b| b.text.iter().map(|s| s.text.as_str()).collect::<String>()).collect::<Vec<_>>();
    let mut c = Doc::load(ID, &dev(3), &a.shallow().unwrap()).unwrap();
    assert!(!c.give_back().unwrap());
    assert_eq!(texts(&c), ["one!"]);
    assert!(a.give_back().unwrap());
    c.import(&a.missing_since(&c.version()).unwrap()).unwrap();
    assert!(!c.give_back().unwrap());
    assert_eq!(texts(&c), ["one!", "XY"]);
}

// run by hand: what the look over a whole page costs
#[test]
#[ignore]
fn cost_of_the_look() {
    for blocks in [10, 1_000, 10_000] {
        for gone in [blocks / 10, blocks] {
            let mut a = Doc::new(ID, &dev(1)).unwrap();
            let line = "a line of forty letters, as people write";
            let ids: Vec<String> = (0..blocks + gone).map(|i| { let b = a.add_block(None, i, "text").unwrap(); a.splice(&b, 0, 0, line).unwrap(); b }).collect();
            for b in ids.iter().step_by((blocks + gone) / gone).take(gone) { a.delete_block(b).unwrap(); }
            let bytes = a.snapshot().unwrap();
            let t = std::time::Instant::now();
            let mut c = Doc::load(ID, &dev(2), &bytes).unwrap();
            let load = t.elapsed();
            let t = std::time::Instant::now();
            let n = c.blocks().len();
            let read = t.elapsed();
            let t = std::time::Instant::now();
            let r = c.give_back().unwrap();
            let first = t.elapsed();
            let t = std::time::Instant::now();
            c.give_back().unwrap();
            println!("COST {n} blocks, {gone} deleted: load {load:?}, read {read:?}, look {first:?}, again {:?} ({r})", t.elapsed());
        }
    }
}

// ----- the same cell or title written on two devices at once -----

// a row and a page both have
fn table() -> (Doc, Doc, String) {
    let mut a = Doc::new(ID, &dev(1)).unwrap();
    a.add_row("r1", 0).unwrap();
    a.set_cell("r1", "n", &Value::Text("first".into())).unwrap();
    let page = a.add_page(None, 0, "p1", "Plan", "page").unwrap();
    let snap = a.snapshot().unwrap();
    a.take().unwrap();
    (a, Doc::load(ID, &dev(2), &snap).unwrap(), page)
}
fn meet(a: &mut Doc, b: &mut Doc) {
    for _ in 0..3 {
        let (ua, ub) = (a.missing_since(&b.version()).unwrap(), b.missing_since(&a.version()).unwrap());
        if !b.holds(&ua).unwrap() { b.import(&ua).unwrap(); b.settle().unwrap(); }
        if !a.holds(&ub).unwrap() { a.import(&ub).unwrap(); a.settle().unwrap(); }
    }
    assert_eq!((a.rows(), a.order(), a.pages()), (b.rows(), b.order(), b.pages()), "diverged");
}
fn wait() { std::thread::sleep(std::time::Duration::from_millis(1100)); }

#[test]
fn of_two_texts_written_at_once_the_later_stands_and_the_other_is_found() {
    let (mut a, mut b, page) = table();
    // many changes on one side, then one, later, on the other
    for t in ["o", "on", "one"] { a.set_cell("r1", "n", &Value::Text(t.into())).unwrap(); a.set_page(&page, "title", &format!("Plan {t}")).unwrap(); }
    wait();
    b.set_cell("r1", "n", &Value::Text("two".into())).unwrap();
    b.set_page(&page, "title", "Plan two").unwrap();
    wait();
    meet(&mut a, &mut b);
    for d in [&a, &b] {
        assert_eq!(d.rows()["r1"]["n"], Value::Text("two".into()));
        assert_eq!(d.pages()[0].title, "Plan two");
        let of = |id: &str| d.writes(Some(id)).unwrap().into_iter().filter(|w| w.lost).map(|w| w.value.to_string()).collect::<Vec<_>>();
        assert!(of("r1").iter().any(|v| v.contains("\"one\"")) && !of("r1").iter().any(|v| v.contains("first") || v.contains("two")), "{:?}", of("r1"));
        assert!(of(&page).contains(&"\"Plan one\"".to_string()));
    }
    // the other is put back, and is then the one that stands everywhere
    let lost = a.writes(Some("r1")).unwrap().into_iter().find(|w| w.lost && w.value.to_string().contains("\"one\"")).unwrap();
    a.put_written("r1", lost.peer, lost.counter).unwrap();
    meet(&mut a, &mut b);
    assert_eq!(b.rows()["r1"]["n"], Value::Text("one".into()));
}

#[test]
fn a_third_device_that_comes_late_is_weighed_by_when_it_wrote() {
    let (mut a, mut b, _) = table();
    let mut c = Doc::load(ID, &dev(3), &a.snapshot().unwrap()).unwrap();
    for t in ["x", "y"] { a.set_cell("r1", "n", &Value::Text(t.into())).unwrap(); }
    wait();
    b.set_cell("r1", "n", &Value::Text("b".into())).unwrap();
    wait();
    // later than both, sent long after the two have met
    c.set_cell("r1", "n", &Value::Text("c".into())).unwrap();
    wait();
    meet(&mut a, &mut b);
    assert_eq!(a.rows()["r1"]["n"], Value::Text("b".into()));
    meet(&mut a, &mut c);
    meet(&mut b, &mut c);
    meet(&mut a, &mut b);
    for d in [&a, &b, &c] { assert_eq!(d.rows()["r1"]["n"], Value::Text("c".into())); }
}

#[test]
fn numbers_dates_and_lists_are_the_same_when_put_there_again() {
    for v in [Value::Num(3.0), Value::Num(0.1), Value::Date(1_700_000_000_000), Value::Bool(true), Value::Empty, Value::List(vec![Value::Text("a".into()), Value::Num(2.0)])] {
        let (mut a, mut b, _) = table();
        for t in ["o", "on", "one"] { a.set_cell("r1", "n", &Value::Text(t.into())).unwrap(); }
        wait();
        b.set_cell("r1", "n", &v).unwrap();
        meet(&mut a, &mut b);
        assert_eq!((&a.rows()["r1"]["n"], &b.rows()["r1"]["n"]), (&v, &v));
    }
}

#[test]
fn what_two_devices_changed_in_one_column_is_joined() {
    let (mut a, mut b, _) = table();
    a.set_schema("s", &json!({ "name": "Status", "type": "select", "options": ["To do", "Done"], "colours": { "Done": "green" } })).unwrap();
    b.import(&a.take().unwrap().unwrap()).unwrap();
    let mut c = Doc::load(ID, &dev(3), &a.snapshot().unwrap()).unwrap();
    let set = |d: &mut Doc, v: serde_json::Value| d.set_schema("s", &v).unwrap();
    set(&mut a, json!({ "name": "Status", "type": "select", "options": ["To do", "Waiting", "Done"], "colours": { "Done": "green" } }));
    set(&mut a, json!({ "name": "Status", "type": "select", "options": ["To do", "Waiting", "Done"], "colours": { "Done": "green", "Waiting": "red" } }));
    wait();
    // one more, one taken out, and another name
    set(&mut b, json!({ "name": "State", "type": "select", "options": ["Done", "Dropped"], "colours": { "Done": "blue" } }));
    set(&mut c, json!({ "name": "Status", "type": "select", "options": ["To do", "Done", "Later"], "colours": { "Done": "green" } }));
    meet(&mut a, &mut b);
    let two = json!({ "name": "State", "type": "select", "options": ["Done", "Dropped", "Waiting"], "colours": { "Done": "blue", "Waiting": "red" } });
    for d in [&a, &b] { assert_eq!(d.schema()["s"], two); }
    for _ in 0..2 { meet(&mut a, &mut c); meet(&mut b, &mut c); }
    meet(&mut a, &mut b);
    for d in [&a, &b, &c] {
        let mut all: Vec<String> = serde_json::from_value(d.schema()["s"]["options"].clone()).unwrap();
        all.sort();
        assert_eq!((all, &d.schema()["s"]), (["Done", "Dropped", "Later", "Waiting"].map(str::to_string).to_vec(), &a.schema()["s"]));
    }
    // and it comes to rest
    for _ in 0..2 { meet(&mut a, &mut c); meet(&mut b, &mut c); }
    let ends = a.version();
    meet(&mut a, &mut b);
    assert_eq!((a.version(), b.version()), (ends.clone(), ends));
}

#[test]
fn a_column_that_was_deleted_does_not_come_back() {
    let (mut a, mut b, _) = table();
    a.set_schema("s", &json!({ "name": "Status", "type": "select", "options": [] })).unwrap();
    b.import(&a.take().unwrap().unwrap()).unwrap();
    b.set_schema("s", &json!({ "name": "Status", "type": "select", "options": ["x"] })).unwrap();
    a.set_schema("s", &json!({ "name": "State", "type": "select", "options": [] })).unwrap();
    a.set_schema("s", &json!({ "name": "Stat", "type": "select", "options": [] })).unwrap();
    a.remove_schema("s").unwrap();
    meet(&mut a, &mut b);
    assert!(!a.schema().contains_key("s") && !b.schema().contains_key("s"));
}

#[test]
fn nothing_is_written_where_one_side_knew_the_other() {
    let (mut a, mut b, _) = table();
    a.set_cell("r1", "n", &Value::Text("one".into())).unwrap();
    b.import(&a.take().unwrap().unwrap()).unwrap();
    assert!(!b.settle().unwrap());
    b.set_cell("r1", "n", &Value::Text("two".into())).unwrap();
    a.import(&b.take().unwrap().unwrap()).unwrap();
    assert!(!a.settle().unwrap());
    assert!(a.take().unwrap().is_none() && a.writes(Some("r1")).unwrap().iter().all(|w| !w.lost));
}
