use commonty_git_core::collab::*;
use commonty_git_core::wire::{In, Out};
use proptest::prelude::*;

fn key(n: u8) -> Key {
    [n; 32]
}

fn at(b: u8, i: u16) -> Ref {
    Ref { batch: [b; 16], index: i }
}

fn rec(author: u8, a: Ref, time: u64, body: Body) -> Rec {
    Rec { at: a, author: key(author), time, stamp: None, body }
}

fn open(n: u64, title: &str) -> Body {
    Body::Open(Open { number: n, kind: Kind::Issue, salt: [1; 16], ticket: [2; 64], title: title.into(), body: b"text".to_vec(), head: None })
}

fn pull(n: u64, base: &str, branch: &str) -> Body {
    Body::Open(Open {
        number: n,
        kind: Kind::Pull,
        salt: [3; 16],
        ticket: [4; 64],
        title: b"A change".to_vec(),
        body: vec![],
        head: Some(Head { base: base.into(), branch: branch.into(), fork: None, draft: false }),
    })
}

fn set(thread: u64, field: Field, key: &[u8], seq: u64, value: &[u8]) -> Body {
    Body::Set(Set { thread, field, key: key.to_vec(), seq, value: value.to_vec() })
}

fn public() -> Access {
    Access { public: true, rungs: vec![(key(1), Rung::Owner), (key(2), Rung::Write), (key(3), Rung::Comment)], ..Default::default() }
}

#[test]
fn varints_have_one_form() {
    for v in [0u64, 1, 127, 128, 300, u32::MAX as u64, u64::MAX] {
        let mut o = Out::default();
        o.var(v);
        assert_eq!(In::new(&o.buf).var(), Some(v));
    }
    // a longer form of 1, and past u64
    assert_eq!(In::new(&[0x81, 0x00]).var(), None);
    assert_eq!(In::new(&[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02]).var(), None);
}

#[test]
fn every_kind_of_record_reads_back() {
    let all = vec![
        open(1, "Crash on start"),
        pull(2, "main", "fix/crash"),
        Body::Comment { thread: 1, text: b"Me too".to_vec() },
        Body::Line { thread: 2, rev: 1, at: Some(Place { path: b"src/main.rs".to_vec(), line: 10, start: 8, new_side: true }), reply: None, text: b"why?".to_vec() },
        Body::Line { thread: 2, rev: 1, at: None, reply: Some(at(9, 3)), text: b"because".to_vec() },
        set(1, Field::Label, b"bug", 1, &[1]),
        set(0, Field::LabelDef, b"bug", 1, b"\xd7\x3a\x4aSomething is wrong"),
        Body::Revision { thread: 2, n: 1, head: vec![1; 20], base: vec![2; 20], patch: vec![3; 20] },
        Body::Review { thread: 2, rev: 1, verdict: Verdict::Approve, text: vec![] },
        Body::Merged { thread: 2, rev: 1, method: Method::Squash, commit: vec![5; 20] },
    ];
    let bytes = encode_records(&all);
    assert_eq!(decode_records(&bytes), Some(all.clone()));
    // any byte changed reads as something else or nothing, never as the same
    for i in 0..bytes.len() {
        let mut b = bytes.clone();
        b[i] ^= 0x40;
        assert_ne!(decode_records(&b), Some(all.clone()));
    }
    // cut short
    assert_eq!(decode_records(&bytes[..bytes.len() - 1]), None);
    assert_eq!(decode_records(&[]), None);
}

#[test]
fn malformed_records_are_refused() {
    let bad = [
        open(0, "zero"),
        open(1, ""),
        open(1, "two\nlines"),
        Body::Comment { thread: 1, text: vec![] },
        Body::Comment { thread: 1, text: vec![0xff, 0xfe] },
        set(1, Field::State, b"", 1, &[9]),
        set(0, Field::Label, b"bug", 1, &[1]),
        set(1, Field::Block, &[1; 32], 1, &[1]),
        set(1, Field::Title, b"", 0, b"no number"),
        Body::Revision { thread: 2, n: 1, head: vec![1; 5], base: vec![2; 20], patch: vec![3; 20] },
    ];
    for b in bad {
        assert_eq!(decode_records(&encode_records(std::slice::from_ref(&b))), None, "{b:?}");
    }
}

#[test]
fn a_comment_costs_its_text_and_under_100_bytes() {
    let text = b"Thanks, that fixed it for me on Linux too.".to_vec();
    let mut o = Out::default();
    write_header(&Header { compressed: false, author: None, device: [1, 2, 3, 4], time: 1_765_000_000, stamp: None }, &mut o);
    o.raw(&encode_records(&[Body::Comment { thread: 4242, text: text.clone() }]));
    o.raw(&[0; SIG]);
    let overhead = o.buf.len() - text.len();
    assert_eq!(overhead, 79);
    let (h, payload, _) = split_batch(&o.buf).unwrap();
    assert_eq!(h.time, 1_765_000_000);
    assert_eq!(h.author, None);
    assert!(decode_records(payload).is_some());
}

#[test]
fn a_thread_is_its_opening_and_what_follows() {
    let recs = vec![
        rec(5, at(1, 0), 10, open(1, "Crash on start")),
        rec(6, at(2, 0), 11, Body::Comment { thread: 1, text: b"Me too".to_vec() }),
        // the reporter closes their own issue; a stranger may not reopen it
        rec(5, at(3, 0), 12, set(1, Field::State, b"", 1, &[1])),
        rec(6, at(4, 0), 13, set(1, Field::State, b"", 2, &[0])),
        // a stranger may not label; a commenter may
        rec(6, at(5, 0), 14, set(1, Field::Label, b"bug", 1, &[1])),
        rec(3, at(5, 1), 14, set(1, Field::Label, b"crash", 1, &[1])),
        // a comment on a thread that does not exist counts nowhere
        rec(6, at(6, 0), 15, Body::Comment { thread: 9, text: b"lost".to_vec() }),
    ];
    let f = fold(&public(), &recs);
    assert_eq!(f.threads.len(), 1);
    let t = &f.threads[0];
    assert_eq!(t.title, b"Crash on start");
    assert_eq!(t.state, 1);
    assert_eq!(t.labels, vec![b"crash".to_vec()]);
    assert_eq!(t.comments.len(), 1);
    assert_eq!(f.last_number, 9);
    // the next state write is 2, and counts
    let reg = Reg { thread: 1, field: Field::State as u8, key: vec![], scope: None };
    assert_eq!(next_seq(&f, &reg), Some(2));
    let mut more = recs.clone();
    more.push(rec(3, at(7, 0), 16, set(1, Field::State, b"", 2, &[0])));
    assert_eq!(fold(&public(), &more).threads[0].state, 0);
}

#[test]
fn an_unauthorized_write_never_moves_or_drops_a_value() {
    use commonty_git_core::protect::{Enforcement, Rule, Ruleset, Target};
    let ruleset = |rules: Vec<Rule>| Ruleset { target: Target::Branch, enforcement: Enforcement::Active, include: vec![b"~DEFAULT_BRANCH".to_vec()], exclude: vec![], rules, bypass: vec![] }.encode();
    let rules = |v: &[u8]| set(0, Field::Ruleset, b"main", 1, v);
    let at_seq = |b: Body, seq: u64| match b {
        Body::Set(mut st) => {
            st.seq = seq;
            Body::Set(st)
        }
        b => b,
    };
    let recs = vec![
        rec(1, at(1, 0), 10, at_seq(rules(&ruleset(vec![Rule::NonFastForward])), 1)),
        // a writer without Manage, below, at and above the owner's number
        rec(2, at(2, 0), 11, at_seq(rules(b""), 1)),
        rec(2, at(0, 0), 11, at_seq(rules(b""), 2)),
        rec(6, at(3, 0), 11, at_seq(rules(b""), 9)),
        // and the owner's next one, written past them
        rec(1, at(4, 0), 12, at_seq(rules(&ruleset(vec![Rule::NonFastForward, Rule::Deletion])), 2)),
    ];
    let honest: Vec<Rec> = recs.iter().filter(|r| r.author == key(1)).cloned().collect();
    let (f, g) = (fold(&public(), &recs), fold(&public(), &honest));
    assert_eq!(f.rulesets, g.rulesets);
    assert_eq!(f.rulesets.len(), 1);
    assert_eq!(f.regs, g.regs);
}

#[test]
fn a_write_is_judged_where_the_worker_stamped_it() {
    // key 2 had Manage from change 1 until change 5, when it was demoted
    let acc = Access { public: true, rungs: vec![(key(1), Rung::Owner)], history: vec![(key(1), Rung::Owner, 0, u64::MAX), (key(2), Rung::Manage, 1, 5)], newest: 6 };
    let block = |who: u8| Body::Set(Set { thread: 0, field: Field::Block, key: vec![who; 32], seq: 1, value: vec![1] });
    let stamped = |author: u8, a: Ref, stamp: Option<u64>, body: Body| Rec { at: a, author: key(author), time: 10, stamp, body };
    // stamped while it had Manage: counts after the demotion too
    let f = fold(&acc, &[stamped(2, at(1, 0), Some(3), block(7))]);
    assert_eq!(f.blocked, vec![[7; 32]]);
    // stamped after the demotion, not stamped (judged now), or stamped past what is held: never
    for stamp in [Some(5), None, Some(9)] {
        let f = fold(&acc, &[stamped(2, at(1, 0), stamp, block(7))]);
        assert!(f.blocked.is_empty(), "{stamp:?}");
    }
}

#[test]
fn nobody_pins_a_register() {
    let recs = vec![
        rec(5, at(1, 0), 10, open(1, "x")),
        rec(1, at(2, 0), 11, set(1, Field::Title, b"", 1, b"one")),
        // the owner's own write far past what anyone saw counts for nothing
        rec(1, at(3, 0), 12, set(1, Field::Title, b"", u64::MAX, b"pinned")),
    ];
    let f = fold(&public(), &recs);
    assert_eq!(f.threads[0].title, b"one");
    let reg = Reg { thread: 1, field: Field::Title as u8, key: vec![], scope: None };
    assert_eq!(next_seq(&f, &reg), Some(2));
    // and a commenter moves it on from there
    let mut more = recs.clone();
    more.push(rec(3, at(4, 0), 13, set(1, Field::Title, b"", 2, b"two")));
    assert_eq!(fold(&public(), &more).threads[0].title, b"two");
}

#[test]
fn ties_go_to_the_higher_record() {
    let recs = vec![
        rec(5, at(1, 0), 10, open(1, "x")),
        rec(3, at(2, 0), 11, set(1, Field::Title, b"", 1, b"two")),
        rec(2, at(9, 0), 11, set(1, Field::Title, b"", 1, b"nine")),
    ];
    assert_eq!(fold(&public(), &recs).threads[0].title, b"nine");
}

#[test]
fn a_number_given_twice_is_shown_as_such() {
    let recs = vec![rec(5, at(1, 0), 10, open(1, "one")), rec(6, at(2, 0), 10, open(1, "another"))];
    let f = fold(&public(), &recs);
    assert!(f.threads.is_empty());
    assert_eq!(f.disputed, vec![1]);
    // the same record held twice, in two batches, is one thread
    let same = vec![rec(5, at(1, 0), 10, open(1, "one")), rec(5, at(3, 0), 10, open(1, "one"))];
    let f = fold(&public(), &same);
    assert_eq!(f.threads.len(), 1);
    assert!(f.disputed.is_empty());
}

#[test]
fn a_private_repository_takes_only_its_people() {
    let private = Access { public: false, rungs: vec![(key(1), Rung::Owner), (key(3), Rung::Comment), (key(4), Rung::Read)], ..Default::default() };
    let recs = vec![rec(6, at(1, 0), 10, open(1, "stranger")), rec(4, at(2, 0), 10, open(2, "reader")), rec(3, at(3, 0), 10, open(3, "commenter"))];
    let f = fold(&private, &recs);
    assert_eq!(f.threads.iter().map(|t| t.number).collect::<Vec<_>>(), vec![3]);
}

#[test]
fn pull_requests_revisions_reviews_and_merging() {
    let recs = vec![
        rec(5, at(1, 0), 10, pull(1, "main", "fix")),
        rec(5, at(1, 1), 10, Body::Revision { thread: 1, n: 1, head: vec![1; 20], base: vec![0; 20], patch: vec![7; 20] }),
        // a stranger cannot push a revision; the author can
        rec(6, at(2, 0), 11, Body::Revision { thread: 1, n: 2, head: vec![9; 20], base: vec![0; 20], patch: vec![9; 20] }),
        rec(5, at(3, 0), 12, Body::Revision { thread: 1, n: 2, head: vec![2; 20], base: vec![0; 20], patch: vec![7; 20] }),
        // the author's own approval is not a review
        rec(5, at(4, 0), 13, Body::Review { thread: 1, rev: 2, verdict: Verdict::Approve, text: vec![] }),
        rec(2, at(5, 0), 13, Body::Review { thread: 1, rev: 1, verdict: Verdict::Approve, text: b"ok".to_vec() }),
        // a review of a revision that does not exist
        rec(2, at(6, 0), 13, Body::Review { thread: 1, rev: 3, verdict: Verdict::Approve, text: vec![] }),
        // a stranger cannot merge; a writer can
        rec(6, at(7, 0), 14, Body::Merged { thread: 1, rev: 2, method: Method::Merge, commit: vec![4; 20] }),
        rec(2, at(8, 0), 15, Body::Merged { thread: 1, rev: 2, method: Method::Squash, commit: vec![3; 20] }),
    ];
    let f = fold(&public(), &recs);
    let t = &f.threads[0];
    assert_eq!(t.revisions.len(), 2);
    assert_eq!(t.revisions[1].head, vec![2; 20]);
    assert_eq!(t.reviews.len(), 1);
    assert_eq!(t.reviews[0].rev, 1);
    let m = t.merged.as_ref().unwrap();
    assert_eq!((m.by, m.method), (key(2), Method::Squash));
    assert_eq!(t.state, 1);
}

#[test]
fn moderation_edits_and_reactions() {
    let c = at(2, 0);
    let recs = vec![
        rec(5, at(1, 0), 10, open(1, "x")),
        rec(6, c, 11, Body::Comment { thread: 1, text: b"first".to_vec() }),
        // its author edits it; someone else cannot
        rec(6, at(3, 0), 12, set(1, Field::Edit, &key_of(&c), 1, b"first, edited")),
        rec(7, at(3, 1), 12, set(1, Field::Edit, &key_of(&c), 2, b"vandal")),
        // reactions are each person's own
        rec(7, at(4, 0), 13, set(1, Field::Reaction, &[key_of(&c), vec![0]].concat(), 1, &[1])),
        rec(8, at(4, 1), 13, set(1, Field::Reaction, &[key_of(&c), vec![0]].concat(), 1, &[1])),
        rec(8, at(4, 2), 13, set(1, Field::Reaction, &[key_of(&c), vec![0]].concat(), 2, &[0])),
    ];
    let f = fold(&public(), &recs);
    let cm = &f.threads[0].comments[0];
    assert_eq!(cm.text, b"first, edited");
    assert!(cm.edited);
    assert_eq!(cm.reactions, vec![(0, vec![key(7)])]);
    // the owner deletes it: its text is gone
    let mut more = recs.clone();
    more.push(rec(1, at(5, 0), 14, set(1, Field::Hidden, &key_of(&c), 1, &[2])));
    let f = fold(&public(), &more);
    assert_eq!(f.threads[0].comments[0].hidden, 2);
    assert!(f.threads[0].comments[0].text.is_empty());
    // a commenter cannot hide
    let mut more = recs.clone();
    more.push(rec(3, at(5, 0), 14, set(1, Field::Hidden, &key_of(&c), 1, &[1])));
    assert_eq!(fold(&public(), &more).threads[0].comments[0].hidden, 0);
}

#[test]
fn repository_settings_need_manage() {
    let recs = vec![
        rec(2, at(1, 0), 10, set(0, Field::Posting, b"", 1, &[1, 0])),
        rec(1, at(2, 0), 10, set(0, Field::Block, &[6; 32], 1, &[1])),
        rec(3, at(3, 0), 10, set(0, Field::LabelDef, b"bug", 1, b"\xff\x00\x00Broken")),
    ];
    let f = fold(&public(), &recs);
    assert_eq!(f.posting, 0);
    assert_eq!(f.blocked, vec![[6; 32]]);
    assert_eq!(f.labels.len(), 1);
}

// one star for an account however many devices or batches say so, taken back
// by its own writer alone, none for someone blocked or who may not read
#[test]
fn a_star_is_one_for_each_account() {
    let star = |seq, v: u8| set(0, Field::Star, b"", seq, &[v]);
    let mut recs = vec![
        rec(7, at(1, 0), 10, star(1, 1)),
        // the same member's other device, not having seen the first
        rec(7, at(2, 0), 11, star(1, 1)),
        rec(8, at(3, 0), 12, star(1, 2)),
        rec(6, at(4, 0), 13, star(1, 1)),
        rec(1, at(5, 0), 13, set(0, Field::Block, &[6; 32], 1, &[1])),
    ];
    let who = |f: &Fold| f.stars.iter().map(|s| (s.who[0], s.listed)).collect::<Vec<_>>();
    assert_eq!(who(&fold(&public(), &recs)), [(7, true), (8, false)]);
    // someone else's write, even the owner's, takes nothing back
    recs.push(rec(1, at(6, 0), 14, star(2, 0)));
    assert_eq!(who(&fold(&public(), &recs)), [(7, true), (8, false)]);
    recs.push(rec(7, at(7, 0), 15, star(2, 0)));
    assert_eq!(who(&fold(&public(), &recs)), [(8, false)]);
    // a private repository's: only of those who may read it
    let private = Access { public: false, rungs: vec![(key(1), Rung::Owner), (key(8), Rung::Read)], ..Default::default() };
    assert_eq!(who(&fold(&private, &recs[..3])), [(8, false)]);
    assert!(!Body::Set(Set { thread: 1, field: Field::Star, key: vec![], seq: 1, value: vec![1] }).shape_ok());
    assert!(!star(1, 3).shape_ok());
}

// a narrower rule stops what comes after it, takes away nothing before it,
// and only its owner makes one
#[test]
fn who_may_take_part_is_held_by_every_reader() {
    let mut recs = vec![
        rec(5, at(1, 0), 10, open(1, "before")),
        rec(6, at(2, 0), 11, Body::Comment { thread: 1, text: b"before".to_vec() }),
        // a number nobody was given, only mentioned: it opens nothing later
        rec(6, at(2, 1), 11, Body::Comment { thread: 1 << 40, text: b"far".to_vec() }),
    ];
    let level = [PEOPLE, OFF, MEMBERS, MEMBERS, MEMBERS];
    let w = fold(&public(), &recs).say(level, 1_000);
    assert_eq!((w.last, Ways::decode(&w.encode())), (1, Some(w)));
    let say = |who: u8, n: u8, w: Ways| rec(who, at(n, 0), 1_000, set(0, Field::Ways, b"", 1, &w.encode()));
    // someone else's rule is no rule
    recs.push(say(6, 3, fold(&public(), &recs).say([OFF; WAYS], 5)));
    assert_eq!(fold(&public(), &recs).takes(), [MEMBERS; WAYS]);
    recs.push(say(1, 4, w));
    recs.extend([
        rec(5, at(5, 0), 12, open(2, "after, whatever time it gives")),
        rec(1, at(6, 0), 2_000, open(3, "the owner's")),
        rec(6, at(7, 0), 2_000, Body::Comment { thread: 1, text: b"after".to_vec() }),
        rec(1, at(8, 0), 2_000, Body::Comment { thread: 1, text: b"the owner's".to_vec() }),
        rec(6, at(9, 0), 2_000, set(1, Field::Reaction, &[key_of(&at(2, 0)), vec![0]].concat(), 1, &[1])),
        // their own issue is still theirs to close
        rec(5, at(10, 0), 2_000, set(1, Field::State, b"", 1, &[1])),
    ]);
    let f = fold(&public(), &recs);
    assert_eq!(f.threads.iter().map(|t| t.number).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(f.threads[0].comments.iter().map(|c| c.text.as_slice()).collect::<Vec<_>>(), [&b"before"[..], b"the owner's"]);
    assert_eq!((f.threads[0].comments[0].reactions.len(), f.threads[0].state), (1, 1));
    // a private repository's people are its access record's alone
    let private = Access { public: false, rungs: vec![(key(1), Rung::Owner), (key(5), Rung::Comment)], ..Default::default() };
    assert_eq!(fold(&private, &recs).threads.len(), 3);
    // reacting needs an account; a level past the last is no rule
    for bad in [[MEMBERS, MEMBERS, MEMBERS, MEMBERS, ANYONE], [4, 0, 0, 0, 0]] {
        assert!(Ways::decode(&Ways { level: bad, last: 0, since: 0 }.encode()).is_none());
    }
}

fn arb_rec() -> impl Strategy<Value = Rec> {
    let body = prop_oneof![
        (1u64..4).prop_map(|n| open(n, "t")),
        (1u64..4, 1u8..3).prop_map(|(n, x)| Body::Comment { thread: n, text: vec![b'a' + x] }),
        (1u64..4, 1u64..4, 0u8..4).prop_map(|(n, s, v)| set(n, Field::State, b"", s, &[v])),
        (1u64..4, 1u64..4, 0u8..2).prop_map(|(n, s, v)| set(n, Field::Label, b"bug", s, &[v])),
        (1u64..4, 1u64..4).prop_map(|(n, s)| set(n, Field::Title, b"", s, format!("t{s}").as_bytes())),
    ];
    (1u8..7, 0u8..6, 0u16..3, 0u64..5, body).prop_map(|(a, b, i, t, body)| rec(a, at(b, i), t, body))
}

proptest! {
    // the fold is of the set: any order, any repeats, the same answer
    #[test]
    fn the_fold_does_not_depend_on_order(recs in prop::collection::vec(arb_rec(), 0..24), seed in any::<u64>()) {
        // one record per place, as a batch's id names its bytes
        let mut recs = recs;
        recs.sort_by_key(|a| a.at);
        recs.dedup_by(|a, b| a.at == b.at);
        let mut shuffled = recs.clone();
        let mut s = seed;
        for i in (1..shuffled.len()).rev() {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            shuffled.swap(i, (s >> 33) as usize % (i + 1));
        }
        if let Some(first) = recs.first() {
            shuffled.push(first.clone());
        }
        prop_assert_eq!(fold(&public(), &recs), fold(&public(), &shuffled));
    }

    // holding more records never moves a register back
    #[test]
    fn more_records_never_move_a_register_back(recs in prop::collection::vec(arb_rec(), 0..24), extra in prop::collection::vec(arb_rec(), 0..8)) {
        let mut recs = recs;
        recs.sort_by_key(|a| a.at);
        recs.dedup_by(|a, b| a.at == b.at);
        let mut all = recs.clone();
        for e in extra {
            if !all.iter().any(|r| r.at == e.at) {
                all.push(e);
            }
        }
        let before = fold(&public(), &recs);
        let after = fold(&public(), &all);
        for (reg, seq, at) in &before.regs {
            // threads disputed by the extra records drop out whole; the rest go forward
            if after.disputed.contains(&reg.thread) {
                continue;
            }
            let now = after.regs.iter().find(|(r, _, _)| r == reg);
            prop_assert!(now.is_some_and(|(_, s, a)| (*s, *a) >= (*seq, *at)));
        }
        prop_assert!(after.last_number >= before.last_number);
    }

    // writes someone may not make change nothing, whatever their numbers
    #[test]
    fn writes_not_allowed_change_nothing(recs in prop::collection::vec(arb_rec(), 0..20), junk in prop::collection::vec((0u8..6, 1u64..6, 0u8..2, any::<u64>()), 0..10)) {
        let mut recs = recs;
        recs.sort_by_key(|a| a.at);
        recs.dedup_by(|a, b| a.at == b.at);
        let mut all = recs.clone();
        for (i, (b, thread, field, seq)) in junk.into_iter().enumerate() {
            // a stranger (key 9, never an author above) on settings, labels and pins
            let body = match field {
                0 => set(0, Field::Block, &[1; 32], seq % 4 + 1, &[1]),
                _ => set(thread, Field::Pinned, b"", seq, &[1]),
            };
            all.push(rec(9, at(100 + b, i as u16), 20, body));
        }
        prop_assert_eq!(fold(&public(), &recs).regs, fold(&public(), &all).regs);
    }

    #[test]
    fn any_bytes_decode_or_not_without_harm(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        if let Some(r) = decode_records(&bytes) {
            prop_assert_eq!(encode_records(&r), bytes.clone());
        }
        let _ = split_batch(&bytes);
    }
}

#[test]
fn a_ticket_covers_the_record_but_not_its_number() {
    let Body::Open(mut o) = open(7, "Crash") else { unreachable!() };
    let before = ticket_subject(&key(1), &o);
    o.number = 8;
    o.ticket = [9; 64];
    assert_eq!(ticket_subject(&key(1), &o), before);
    o.title = b"Crash!".to_vec();
    assert_ne!(ticket_subject(&key(1), &o), before);
    assert_ne!(ticket_subject(&key(2), &o), ticket_subject(&key(1), &o));
}

#[test]
fn a_stamp_fits_one_batch() {
    let h = Header { compressed: false, author: None, device: [1, 2, 3, 4], time: 50, stamp: Some((3, [7; 64])) };
    let base = stamp_subject(&[1; 16], &key(1), &h, b"records");
    // the stamp itself is not in what it covers
    let mut other = h.clone();
    other.stamp = Some((9, [8; 64]));
    assert_eq!(stamp_subject(&[1; 16], &key(1), &other, b"records"), base);
    // anything else is
    let mut moved = h.clone();
    moved.time = 51;
    let mut device = h.clone();
    device.device = [9, 2, 3, 4];
    for s in [
        stamp_subject(&[2; 16], &key(1), &h, b"records"),
        stamp_subject(&[1; 16], &key(2), &h, b"records"),
        stamp_subject(&[1; 16], &key(1), &moved, b"records"),
        stamp_subject(&[1; 16], &key(1), &device, b"records"),
        stamp_subject(&[1; 16], &key(1), &h, b"recordz"),
    ] {
        assert_ne!(s, base);
    }
}

#[test]
fn a_hundred_thousand_writes_fold_fast() {
    let start = std::time::Instant::now();
    let mut recs = vec![rec(5, at(1, 0), 10, open(1, "x"))];
    // one stranger and one commenter writing one register over and over
    for i in 0..100_000u32 {
        let b = (i / 1000) as u8;
        let who = if i % 2 == 0 { 6 } else { 3 };
        recs.push(Rec { at: Ref { batch: [b.wrapping_add(10); 16], index: (i % 1000) as u16 }, author: key(who), time: 11, stamp: None, body: set(1, Field::State, b"", (i / 2 + 1) as u64, &[1]) });
    }
    let f = fold(&public(), &recs);
    assert_eq!(f.threads[0].state, 1);
    // the commenter's writes past MOST_WRITES are passed over
    let reg = Reg { thread: 1, field: Field::State as u8, key: vec![], scope: None };
    assert_eq!(next_seq(&f, &reg), Some(MOST_WRITES as u64 + 1));
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}
