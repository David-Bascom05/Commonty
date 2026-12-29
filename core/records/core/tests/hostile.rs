//! Hostile bytes into every decoder: no panic, no hang, and nothing built
//! bigger than what was sent could hold. Thousands of inputs a run;
//! `RECORDS_FUZZ=<n>` for a night of them.
use commonty_records::batch::{Extra, Stamp, Batch, Kind, Op, OpRef};
use commonty_records::checkpoint::{gather, page_names, read_cell, tree, Checkpoint, Head};
use commonty_records::disk::{entries, frame};
use commonty_records::{Cells, ListKeys, MemPages, PageStore};

fn empty() -> std::sync::Arc<dyn PageStore> {
    std::sync::Arc::new(MemPages::default())
}

fn keys() -> ListKeys {
    ListKeys { seal: [3; 32], cut: [4; 32] }
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n.max(1)
    }
}

fn samples() -> Vec<Vec<u8>> {
    let op = |i: u8, kind: Kind| Op {
        table: "table".into(),
        record: [i; 16],
        field: "field".into(),
        member: vec![i; usize::from(i % 3)],
        kind,
        time: u64::from(i) << 20,
        creates: i % 2 == 0,
        value: (i % 4 != 0).then(|| vec![i; 9]),
        replaces: vec![OpRef { log: [i; 16], n: 3, index: 1 }; usize::from(i % 3)],
        extra: (i % 4 == 1).then(|| Box::new(Extra { first: (i % 3 != 1).then_some(Stamp { num: 300, at: OpRef { log: [i; 16], n: 2, index: 700 } }), unknown: vec![(0, vec![]), (9, vec![i; 5])] })),
    };
    let ops: Vec<Op> = (0..12).map(|i| op(i, Kind::from(i % 5).unwrap())).collect();
    let batch = Batch { log: [1; 16], n: 5, num: 900, prev: [4; 32], seen: vec![([2; 16], 7), ([3; 16], 1)], ack: Some([8; 32]), ops: ops.clone() };
    let mut cells = Cells::default();
    for (i, o) in ops.iter().enumerate() {
        cells.apply(o, 4, OpRef { log: [1; 16], n: 0, index: i as u32 });
    }
    let frontier = [([1; 16], Head { count: 9, last: [5; 32], num: 40 })].into_iter().collect();
    let root = tree(&cells, &keys(), &MemPages::default()).unwrap();
    let cp = Checkpoint { access: 3, after: Some([9; 32]), frontier, floor: [([1; 16], 2)].into_iter().collect(), root };
    let mut journal = frame(1, &batch.encode());
    journal.extend(frame(3, &cp.manifest()));
    // enough cells to have pages, so that hostile bytes reach a deeper root
    for i in 0..400u32 {
        let mut o = op(1, Kind::Latest);
        o.record[..4].copy_from_slice(&i.to_be_bytes());
        cells.apply(&o, 4, OpRef { log: [1; 16], n: 1, index: i });
    }
    let deep = tree(&cells, &keys(), &MemPages::default()).unwrap();
    vec![batch.encode(), cp.root.clone(), journal, cp.manifest(), deep]
}

fn mutate(r: &mut Rng, base: &[u8]) -> Vec<u8> {
    let mut b = base.to_vec();
    for _ in 0..1 + r.below(6) {
        let at = r.below(b.len() as u64 + 1) as usize;
        match r.below(6) {
            0 if at < b.len() => b[at] ^= 1 << r.below(8),
            // a length claiming far more than there is
            1 => drop(b.splice(at..at, [0xff, 0xff, 0xff, 0xff, 0x0f])),
            2 => b.truncate(at),
            3 => {
                let end = (at + r.below(64) as usize).min(b.len());
                let copy = b[at..end].to_vec();
                b.splice(at..at, copy);
            }
            4 if at < b.len() => b[at] = r.below(256) as u8,
            _ => b.extend((0..r.below(32)).map(|_| r.below(256) as u8)),
        }
    }
    b
}

fn decode_all(bytes: &[u8]) {
    if let Some(b) = Batch::decode(bytes) {
        // what decodes, encodes to something that decodes the same
        assert_eq!(Batch::decode(&b.encode()), Some(b.clone()));
        assert!(b.ops.len() <= bytes.len() && b.seen.len() <= bytes.len());
    }
    if let Some(c) = Checkpoint::decode_manifest(bytes) {
        // what decodes, encodes to something that decodes the same
        assert_eq!(Checkpoint::decode_manifest(&c.manifest()), Some(c.clone()));
        assert!(c.root.len() <= bytes.len() && c.frontier.len() <= bytes.len());
        let _ = c.cells(&keys(), &empty());
    }
    let mut any = |_: &commonty_records::Hash| Some(bytes.to_vec());
    let _ = gather(bytes, &keys(), &MemPages::default(), Some(&mut any));
    let _ = page_names(bytes, &keys(), &MemPages::default(), None);
    // a cell's key and its bytes, cut anywhere
    for at in [0, bytes.len() / 3, bytes.len() / 2, bytes.len()] {
        let _ = read_cell(&bytes[..at], &bytes[at..]);
    }
    let read = entries(bytes);
    assert!(read.good <= bytes.len() && read.found.len() <= bytes.len());
}

#[test]
fn hostile_bytes() {
    let n: u64 = std::env::var("RECORDS_FUZZ").ok().and_then(|s| s.parse().ok()).unwrap_or(20_000);
    let samples = samples();
    for s in &samples {
        decode_all(s);
    }
    assert!(Batch::decode(&samples[0]).is_some() && Checkpoint::decode_manifest(&samples[3]).is_some());
    let mut r = Rng(1);
    for i in 0..n {
        let base = &samples[(i % samples.len() as u64) as usize];
        decode_all(&mutate(&mut r, base));
        let random: Vec<u8> = (0..r.below(200)).map(|_| r.below(256) as u8).collect();
        decode_all(&random);
        // past the magic, so random bytes reach the fields
        decode_all(&[&base[..4], &random[..]].concat());
    }
}

/// What a change carries that this version does not know goes on byte for byte,
/// from the batch into the checkpoint; items out of order, twice, or cut are refused
#[test]
fn what_a_change_carries_besides_is_kept_as_it_came() {
    let at = OpRef { log: [7; 16], n: 1, index: 2 };
    let extra = Extra { first: Some(Stamp { num: 5, at }), unknown: vec![(0, vec![1]), (300, vec![2; 40])] };
    assert_eq!(Extra::decode(&extra.encode()), Some(extra.clone()));
    for bad in [&[][..], &[0, 0, 0, 0], &[2, 0, 0, 0], &[0, 9, 1], &[1, 0], &[0x80, 0, 0]] {
        assert_eq!(Extra::decode(bad), None, "{bad:?}");
    }
    let mut cells = commonty_records::Cells::default();
    let mut op = commonty_records::replica::set("t", [1; 16], "f", Kind::Latest, b"", Some(b"x"));
    op.extra = Some(Box::new(extra.clone()));
    cells.apply(&op, 9, at);
    cells.each(|_, v| assert_eq!(v[0].extra.as_deref(), Some(&extra)));
}
