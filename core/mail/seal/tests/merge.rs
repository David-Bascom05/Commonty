// The inbox list's merge (index.rs): any two or three devices' changes, in
// any order and repeated.
use commonty_mail::index::{Entry, Filter, Index, ARCHIVED};
use commonty_mail::summary::Checks;
use proptest::prelude::*;
use std::time::Instant;

fn entry(n: u32) -> Entry {
    Entry {
        id: format!("{n:032x}"),
        received: u64::from(n / 3),
        from: "Shop <shop@example.net>".into(),
        from_address: "shop@example.net".into(),
        to: "ann".into(),
        subject: format!("message {n}"),
        date: "1".into(),
        size: 100,
        checks: Checks::default(),
        member: false,
        unverified: false,
        read: false,
        spam: None,
        labels: vec![],
        hash: format!("{n:064x}"),
        sent: false,
        attachments: 0,
    }
}

#[derive(Debug, Clone)]
enum Change {
    Add(u32),
    Read(u32, bool),
    Spam(u32, bool),
    Label(u32, u8, bool),
}

fn change() -> impl Strategy<Value = Change> {
    let id = 0u32..8;
    prop_oneof![
        id.clone().prop_map(Change::Add),
        (id.clone(), any::<bool>()).prop_map(|(i, v)| Change::Read(i, v)),
        (id.clone(), any::<bool>()).prop_map(|(i, v)| Change::Spam(i, v)),
        (id, 0u8..3, any::<bool>()).prop_map(|(i, l, v)| Change::Label(i, l, v)),
    ]
}

fn apply(i: &mut Index, c: &Change) {
    match c {
        Change::Add(n) => {
            i.add(entry(*n));
        }
        Change::Read(n, v) => i.get_mut(&entry(*n).id).into_iter().for_each(|e| e.read = *v),
        Change::Spam(n, v) => i.get_mut(&entry(*n).id).into_iter().for_each(|e| e.spam = Some(*v)),
        Change::Label(n, l, on) => i.get_mut(&entry(*n).id).into_iter().for_each(|e| {
            let label = format!("l{l}");
            e.labels.retain(|x| *x != label);
            if *on {
                e.labels.push(label);
                e.labels.sort();
            }
        }),
    }
}

fn changed(base: &Index, changes: &[Change]) -> Index {
    let mut i = base.clone();
    changes.iter().for_each(|c| apply(&mut i, c));
    i
}

fn list(changes: &[Change]) -> Index {
    let base = changed(&Index::default(), changes);
    Index::merge3(None, &base, &base)
}

fn some() -> impl Strategy<Value = Vec<Change>> {
    prop::collection::vec(change(), 0..24)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn the_merge_is_the_same_either_way_and_repeated(start in some(), a in some(), b in some(), known in any::<bool>()) {
        let base = list(&start);
        let (a, b) = (changed(&base, &a), changed(&base, &b));
        let from = known.then_some(&base);
        let m = Index::merge3(from, &a, &b);
        prop_assert_eq!(&m, &Index::merge3(from, &b, &a));
        prop_assert_eq!(&m, &Index::merge3(from, &m, &a));
        prop_assert_eq!(&m, &Index::merge3(from, &m, &b));
        prop_assert_eq!(&m, &Index::merge3(from, &m, &m));
        // nothing either side had is gone
        for e in a.entries.iter().chain(&b.entries) {
            prop_assert!(m.entries.iter().any(|x| x.id == e.id));
        }
    }

    // every field one side alone changed is as that side left it
    #[test]
    fn one_sides_change_is_kept_marks_taken_off_included(start in some(), a in some()) {
        let base = list(&start);
        let a = changed(&base, &a);
        let a = Index::merge3(None, &a, &a);
        prop_assert_eq!(&Index::merge3(Some(&base), &a, &base), &a);
        prop_assert_eq!(&Index::merge3(Some(&base), &base, &a), &a);
    }

    #[test]
    fn three_devices_merge_the_same_in_any_order(start in some(), a in some(), b in some(), c in some()) {
        let base = list(&start);
        let sides = [changed(&base, &a), changed(&base, &b), changed(&base, &c)];
        let of = |o: [usize; 3]| {
            let two = Index::merge3(Some(&base), &sides[o[0]], &sides[o[1]]);
            Index::merge3(Some(&base), &two, &sides[o[2]])
        };
        let first = of([0, 1, 2]);
        for o in [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            prop_assert_eq!(&of(o), &first);
        }
    }
}

// 50,000 messages: what an app 0.12 writes is read back unchanged in size and
// shape, and reading, merging and writing stay within a few seconds
#[test]
fn fifty_thousand_messages_merge_quickly() {
    let base = Index { entries: (0..50_000).rev().map(entry).collect() };
    let (mut a, mut b) = (base.clone(), base.clone());
    for e in a.entries.iter_mut().step_by(7) {
        e.read = true;
    }
    for e in b.entries.iter_mut().step_by(11) {
        e.spam = Some(true);
    }
    let bytes = [base.encode(), a.encode(), b.encode()];
    let t = Instant::now();
    let [base, a, b] = bytes.map(|x| Index::decode(&x).unwrap());
    let m = Index::merge3(Some(&base), &a, &b);
    let out = m.encode();
    let took = t.elapsed();
    assert_eq!(m.entries.len(), 50_000);
    assert!(!out.is_empty());
    // unoptimised test builds: the release build is several times faster
    assert!(took.as_secs() < 10, "{took:?}");
}

// Archived: out of the inbox and its count, still under its label and address,
// and back with the label taken off
#[test]
fn an_archived_message_leaves_the_inbox_alone() {
    let mut e = entry(1);
    e.labels = vec!["house".into(), ARCHIVED.into()];
    let mut index = Index { entries: vec![e] };
    let seen = |i: &Index, f: Filter| i.list(&f).len();
    assert_eq!((seen(&index, Filter::default()), index.unread()), (0, 0));
    assert_eq!(seen(&index, Filter { archived: true, ..Filter::default() }), 1);
    assert_eq!(seen(&index, Filter { label: Some("house".into()), ..Filter::default() }), 1);
    assert_eq!(seen(&index, Filter { to: Some("ann".into()), ..Filter::default() }), 1);
    // a search looks there too, and among what was sent; in spam only when asked
    let all = || Filter { everywhere: true, ..Filter::default() };
    assert_eq!(seen(&index, all()), 1);
    index.entries[0].sent = true;
    assert_eq!(seen(&index, all()), 1);
    index.entries[0].sent = false;
    index.entries[0].spam = Some(true);
    assert_eq!(seen(&index, all()), 0);
    assert_eq!((seen(&index, Filter { archived: true, ..Filter::default() }), seen(&index, Filter { spam: true, ..Filter::default() })), (0, 1));
    index.entries[0].spam = None;
    index.entries[0].labels.pop();
    assert_eq!((seen(&index, Filter::default()), index.unread()), (1, 1));
    // a person's own label of that name, from a version without an Archive
    index.entries[0].labels.push("archived".into());
    assert_eq!((seen(&index, Filter::default()), index.unread()), (1, 1));
}

// Every message is in one folder, whatever was marked of it: what the member
// sent stays in Sent
#[test]
fn every_message_is_in_one_folder() {
    let mut entries = Vec::new();
    for (sent, spam) in [(false, None), (false, Some(true)), (false, Some(false)), (true, None), (true, Some(true)), (true, Some(false))] {
        entries.push(Entry { sent, spam, ..entry(entries.len() as u32) });
    }
    let index = Index { entries };
    let folder = |sent, spam| index.list(&Filter { sent, spam, ..Filter::default() });
    let (inbox, sent, spam) = (folder(false, false), folder(true, false), folder(false, true));
    assert_eq!((inbox.len(), sent.len(), spam.len()), (2, 3, 1));
    assert!(sent.iter().all(|e| e.sent));
}
