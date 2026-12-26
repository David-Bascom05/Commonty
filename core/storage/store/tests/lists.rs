//! The paged list against a plain map: the same items, the same pages however
//! they came to be, few bytes written for a change, and nothing believed that
//! a box made up (docs/design/paged-lists.md, Threats).
use commonty_storage::lists::{Changes, Error, Keys, Name, Pages, Root, Value, MOST};
use std::collections::BTreeMap;
use std::io;

#[derive(Default, Clone)]
struct Held {
    pages: BTreeMap<Name, Vec<u8>>,
    written: usize,
}
impl Pages for Held {
    fn get(&self, name: &Name) -> io::Result<Option<Vec<u8>>> {
        Ok(self.pages.get(name).cloned())
    }
    fn put(&mut self, name: &Name, bytes: &[u8]) -> io::Result<()> {
        if self.pages.insert(*name, bytes.to_vec()).is_none() {
            self.written += bytes.len();
        }
        Ok(())
    }
}

fn keys() -> Keys {
    Keys { seal: [1; 32], cut: [2; 32] }
}

struct Rnd(u64);
impl Rnd {
    fn next(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % below
    }
}

type Model = BTreeMap<Vec<u8>, Value>;

fn key(i: u64) -> Vec<u8> {
    format!("item/{i:010}").into_bytes()
}

fn value(rnd: &mut Rnd, most: u64) -> Value {
    Value { kind: rnd.next(3) as u8, bytes: vec![rnd.next(256) as u8; rnd.next(most) as usize] }
}

fn all(root: &Root, k: Option<&Keys>, held: &Held) -> Model {
    let mut out = Model::new();
    let mut last = Vec::new();
    root.each(k, held, &mut |key, v| {
        assert!(*key > *last, "in order");
        last = key.to_vec();
        out.insert(key.to_vec(), v.clone());
    })
    .unwrap();
    out
}

/// The list built at once from what it holds
fn built(model: &Model, k: Option<&Keys>) -> (Root, Held) {
    let mut held = Held::default();
    let mut root = Root::default();
    root.change(k, model.iter().map(|(k, v)| (k.clone(), Some(v.clone()))).collect(), &mut held).unwrap();
    root.flush(k, &mut held).unwrap();
    (root, held)
}

#[test]
fn the_same_items_are_the_same_pages() {
    for (seed, sealed) in (1..=12u64).zip([true, false].into_iter().cycle()) {
        let k = sealed.then(keys);
        let k = k.as_ref();
        let mut rnd = Rnd(seed.wrapping_mul(0x9e3779b97f4a7c15));
        let (space, most) = ([100, 4_000, 40_000][seed as usize % 3], [8, 200, 3_000][(seed as usize + 1) % 3]);
        let (mut root, mut held, mut model) = (Root::default(), Held::default(), Model::new());
        let mut live = std::collections::BTreeSet::new();
        for step in 0..60 {
            let mut changes = Changes::new();
            let many = [1, 1, 3, 30, 600][rnd.next(5) as usize];
            // now and then nearly everything goes
            let clearing = rnd.next(12) == 0;
            for _ in 0..if clearing { model.len() as u64 } else { many } {
                let id = if clearing || (rnd.next(4) == 0 && !model.is_empty()) {
                    model.keys().nth(rnd.next(model.len() as u64) as usize).unwrap().clone()
                } else {
                    key(rnd.next(space))
                };
                let v = (!clearing && rnd.next(5) != 0).then(|| value(&mut rnd, most));
                changes.insert(id, v);
            }
            for (id, v) in &changes {
                match v {
                    Some(v) => model.insert(id.clone(), v.clone()),
                    None => model.remove(id),
                };
            }
            let mut diffs = vec![root.change(k, changes, &mut held).unwrap()];
            if rnd.next(3) == 0 {
                diffs.push(root.flush(k, &mut held).unwrap());
            }
            for d in diffs {
                live.extend(d.added);
                live.retain(|n| !d.dropped.contains(n));
            }
            let again = Root::decode(&root.encode()).unwrap();
            assert_eq!(again, root);
            assert_eq!(all(&again, k, &held), model, "seed {seed} step {step}");
            let from = key(rnd.next(space));
            let mut some = Vec::new();
            again.scan(k, &from, &held, &mut |key, v| {
                some.push((key.to_vec(), v.clone()));
                some.len() < 25
            })
            .unwrap();
            let want: Vec<_> = model.range(from..).take(25).map(|(k, v)| (k.clone(), v.clone())).collect();
            assert_eq!(some, want, "seed {seed} step {step}");
            for _ in 0..20 {
                let id = key(rnd.next(space));
                assert_eq!(root.get(k, &id, &held).unwrap().as_ref(), model.get(&id), "seed {seed} step {step}");
            }
        }
        let d = root.flush(k, &mut held).unwrap();
        live.extend(d.added);
        live.retain(|n| !d.dropped.contains(n));
        let (fresh, built) = built(&model, k);
        let mut streamed = Held::default();
        assert_eq!(Root::of(k, model.clone(), &mut streamed).unwrap(), fresh, "seed {seed}");
        assert_eq!(all(&fresh, k, &streamed), model, "seed {seed}");
        assert_eq!(root.encode(), fresh.encode(), "seed {seed}: another history, another root");
        assert_eq!(root.pages(k, &held).unwrap(), live, "seed {seed}: the pages under the root");
        // the differences name exactly the pages that reading asks for
        for name in &live {
            assert!(held_uses(&root, k, &held, name), "seed {seed}: kept and not used");
        }
        for name in built.pages.keys().filter(|n| !live.contains(*n)) {
            assert!(!held_uses(&root, k, &held, name), "seed {seed}: used and not named");
        }
    }
}

/// Whether reading the list asks for this page
fn held_uses(root: &Root, k: Option<&Keys>, held: &Held, name: &Name) -> bool {
    let mut without = held.clone();
    without.pages.remove(name);
    root.each(k, &without, &mut |_, _| {}).is_err()
}

#[test]
fn a_change_writes_a_few_pages() {
    let mut rnd = Rnd(7);
    let model: Model = (0..10_000).map(|i| (key(i * 10), Value { kind: 0, bytes: vec![0; 128] })).collect();
    let k = keys();
    let (root, held) = built(&model, Some(&k));
    let (mut most, mut total) = (0, 0);
    for _ in 0..200 {
        let (mut root, mut held) = (root.clone(), held.clone());
        held.written = 0;
        root.change(Some(&k), Changes::from([(key(rnd.next(100_000)), Some(Value { kind: 0, bytes: vec![1; 128] }))]), &mut held).unwrap();
        assert_eq!(held.written, 0, "one change waits in the root");
        root.flush(Some(&k), &mut held).unwrap();
        most = most.max(held.written);
        total += held.written;
    }
    println!("10,000 items: one change writes {} bytes on average, {most} at most", total / 200);
    assert!(total / 200 < 40 << 10 && most < 100 << 10);
    // no page but the last of a level is under 4 KiB, none over 64
    let small = held.pages.values().filter(|p| p.len() < 4 << 10).count();
    assert!(small <= 3 && held.pages.values().all(|p| p.len() <= MOST + 16), "{small}");
}

#[test]
fn keys_chosen_to_cut_badly_still_make_pages_in_bounds() {
    // an open list: its cut hash is public, so names can be picked against it
    for len in [0, 1_000, 16_000] {
        let model: Model = (0..2_000).map(|i| (key(i), Value { kind: 0, bytes: vec![0; len] })).collect();
        let (_, held) = built(&model, None);
        assert!(held.pages.values().all(|p| p.len() <= MOST), "{len}");
        assert!(held.pages.values().filter(|p| p.len() < 4 << 10).count() <= 3, "{len}");
    }
    let mut root = Root::default();
    let big = Value { kind: 0, bytes: vec![0; 16 << 10] };
    assert!(matches!(root.change(None, Changes::from([(key(0), Some(big))]), &mut Held::default()), Err(Error::TooLarge)));
}

#[test]
fn a_box_can_only_fail_to_give_a_page() {
    let model: Model = (0..3_000).map(|i| (key(i), Value { kind: 0, bytes: b"a secret".to_vec() })).collect();
    let k = keys();
    let (root, held) = built(&model, Some(&k));
    for p in held.pages.values() {
        assert!(!p.windows(8).any(|w| w == b"a secret" || w == b"item/000"), "a page tells what is in it");
    }
    // another owner's pages of the same items are other bytes
    let (_, other) = built(&model, Some(&Keys { seal: [9; 32], cut: [2; 32] }));
    assert!(held.pages.keys().all(|n| !other.pages.contains_key(n)));

    for name in held.pages.keys() {
        let mut gone = held.clone();
        let mut wrong = held.clone();
        gone.pages.remove(name);
        wrong.pages.get_mut(name).unwrap()[5] ^= 1;
        for held in [gone, wrong] {
            // said to be unknown, over a range, and never read as not there
            let Err(Error::Missing { after, through }) = root.each(Some(&k), &held, &mut |_, _| {}) else { panic!("read as whole") };
            assert!(after < through);
            assert!(matches!(root.get(Some(&k), &through, &held), Err(Error::Missing { .. })));
            let mut changed = root.clone();
            changed.change(Some(&k), Changes::from([(through.clone(), None)]), &mut held.clone()).unwrap();
            let before = changed.clone();
            assert!(changed.flush(Some(&k), &mut held.clone()).is_err());
            assert_eq!(changed, before, "a change that could not be made changes nothing");
        }
    }
}

#[test]
fn a_root_from_a_newer_app() {
    let (root, _) = built(&Model::from([(key(1), Value { kind: 200, bytes: vec![1] })]), None);
    let bytes = root.encode();
    // what it need not understand is kept and written back
    let more = [bytes.clone(), b"later".to_vec()].concat();
    assert_eq!(Root::decode(&more).unwrap().encode(), more);
    for (at, v) in [(0, 2), (1, 1), (2, 2)] {
        let mut newer = bytes.clone();
        newer[at] = v;
        assert!(matches!(Root::decode(&newer), Err(Error::Newer)));
    }
    let mut deep = bytes.clone();
    deep[3] = 9;
    assert!(matches!(Root::decode(&deep), Err(Error::Bad(_))));
    for n in 0..bytes.len() {
        assert!(Root::decode(&bytes[..n]).is_err());
    }
}

#[test]
fn a_count_or_depth_that_lies_is_refused() {
    let model: Model = (0..3_000).map(|i| (key(i), Value { kind: 0, bytes: vec![0; 32] })).collect();
    let k = keys();
    let (root, held) = built(&model, Some(&k));
    let bytes = root.encode();
    // the first line of the root: its key, a kind, a length, a name and the key
    // that opens it, then how many are under it
    let at = 16 + 2 + usize::from(u16::from_le_bytes([bytes[16], bytes[17]])) + 3 + 64;
    let mut more = bytes.clone();
    more[at] ^= 1;
    let lying = Root::decode(&more).unwrap();
    assert!(matches!(lying.each(Some(&k), &held, &mut |_, _| {}), Err(Error::Bad(_))));
    assert!(matches!(lying.get(Some(&k), &key(0), &held), Err(Error::Bad(_))));
    let mut deeper = bytes.clone();
    deeper[3] += 1;
    assert!(matches!(Root::decode(&deeper).unwrap().get(Some(&k), &key(0), &held), Err(Error::Bad(_))));

    // no bytes read as a root, and then read, do worse than fail
    let mut rnd = Rnd(11);
    for _ in 0..20_000 {
        let mut any = bytes.clone();
        for _ in 0..=rnd.next(3) {
            let i = rnd.next(any.len() as u64) as usize;
            any[i] = rnd.next(256) as u8;
        }
        if let Ok(mut root) = Root::decode(&any) {
            let _ = root.get(Some(&k), &key(rnd.next(4_000)), &held);
            let _ = root.each(Some(&k), &held, &mut |_, _| {});
            let _ = root.change(Some(&k), Changes::from([(key(rnd.next(4_000)), None)]), &mut held.clone());
            let _ = root.flush(Some(&k), &mut held.clone());
        }
    }
}
