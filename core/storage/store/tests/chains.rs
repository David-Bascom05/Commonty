// One set of account chains for both who judge them: this store's Account and
// the storage Worker (workers/storage/worker.js). They are made here from
// fixed seeds, with this side's verdicts, and kept in chains.json, which
// workers/storage/worker.test.mjs reads and must agree with, case for case.
// After a change to the rules: CHAINS_WRITE=1 cargo test --test chains
use commonty_storage::account::{Account, Checkpoint, HandOver, Link, Member, Sealed};
use commonty_storage::keys::{DeviceKey, FileDeviceKey, Key, KeySigner};
use std::collections::BTreeMap;

const KEPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/chains.json");
// walks from seeds, and the links each tries
const SEEDS: u64 = 25;
const STEPS: usize = 12;

fn key(n: u8) -> FileDeviceKey {
    FileDeviceKey::from_secret([n; 32])
}

fn public(n: u8) -> Key {
    KeySigner::public(&key(n))
}

// roots are keys 1.. (1 names the account), devices 101..
const OWNER: u8 = 1;

fn member(n: u8) -> Member {
    Member { id: n as u64, name: String::new(), sign: public(n), seal: DeviceKey::seal_public(&key(n)) }
}

// a recovery key's sealing half, standing for root `n`'s
fn recovery(n: u8) -> Key {
    [n; 32]
}

// one link, as whoever writes it chooses; a rule broken is a field chosen wrong
#[derive(Clone)]
struct Draft {
    signer: u8,
    gen: u64,
    devices: Vec<u8>,
    recovery: u8,
    sealed_prev: bool,
    // the new root and the witness
    hand_over: Option<(u8, u8)>,
    protected: bool,
}

fn append(chain: &Account, d: &Draft, checkpoint: Option<Checkpoint>) -> Account {
    let mut next = chain.clone();
    let devices: Vec<Member> = d.devices.iter().map(|&n| member(n)).collect();
    // a checkpoint seals its generation to every device and the recovery half
    let seals = checkpoint.iter().flat_map(|_| devices.iter().map(|m| m.seal).chain([recovery(d.recovery)]));
    let mut link = Link {
        gen: d.gen,
        recovery: recovery(d.recovery),
        seals: seals.map(|to| Sealed { to, sealed: vec![0] }).collect(),
        devices,
        prev: if d.sealed_prev { vec![0] } else { vec![] },
        signer: public(d.signer),
        hand_over: d.hand_over.map(|(root, witness)| HandOver {
            root: public(root),
            witness: public(witness),
            proof: [0; 64],
            witnessed: [0; 64],
        }),
        checkpoint,
        protected: d.protected,
        signature: [0; 64],
    };
    let message = next.link_message(next.links.len(), &link);
    link.signature = key(d.signer).sign(&message);
    if let (Some(h), Some((root, witness))) = (&mut link.hand_over, d.hand_over) {
        h.proof = key(root).sign(&message);
        h.witnessed = key(witness).sign(&message);
    }
    next.links.push(link);
    next
}

fn first(devices: &[u8]) -> Account {
    let empty = Account { owner: public(OWNER), ..Account::default() };
    let d = Draft {
        signer: OWNER,
        gen: 0,
        devices: devices.to_vec(),
        recovery: OWNER,
        sealed_prev: false,
        hand_over: None,
        protected: false,
    };
    append(&empty, &d, None)
}

// The chains and verdicts, each chain once
#[derive(Default)]
struct Set {
    chains: Vec<(Account, bool)>,
    seen: BTreeMap<Vec<u8>, usize>,
    // (offered, held, whether it takes the held one's place)
    replaces: BTreeMap<(usize, usize), bool>,
    named: BTreeMap<&'static str, usize>,
}

impl Set {
    fn add(&mut self, a: &Account) -> usize {
        let bytes = a.encode();
        if let Some(&i) = self.seen.get(&bytes) {
            return i;
        }
        let valid = Account::decode(&bytes).is_ok_and(|a| a.valid());
        self.chains.push((a.clone(), valid));
        self.seen.insert(bytes, self.chains.len() - 1);
        self.chains.len() - 1
    }

    fn pair(&mut self, offered: &Account, held: &Account) {
        let (i, j) = (self.add(offered), self.add(held));
        // only a chain found valid is ever held
        if self.chains[j].1 {
            self.replaces.insert((i, j), offered.replaces(held));
        }
    }

    fn name(&mut self, name: &'static str, a: &Account, valid: bool) {
        let i = self.add(a);
        assert_eq!(self.chains[i].1, valid, "{name}");
        self.named.insert(name, i);
    }

    fn json(&self) -> String {
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let chains: Vec<String> = self
            .chains
            .iter()
            .map(|(a, valid)| {
                let checked = if *valid {
                    let devices: Vec<String> = a.devices().iter().map(|d| format!("\"{}\"", hex(&d.sign))).collect();
                    format!("{{\"root\":\"{}\",\"devices\":[{}]}}", hex(&a.root()), devices.join(","))
                } else {
                    "null".into()
                };
                format!("{{\"chain\":\"{}\",\"checked\":{checked}}}", hex(&a.encode()))
            })
            .collect();
        let replaces: Vec<String> = self.replaces.iter().map(|((i, j), r)| format!("[{i},{j},{r}]")).collect();
        let named: Vec<String> = self.named.iter().map(|(n, i)| format!("\"{n}\":{i}")).collect();
        format!(
            "{{\"owner\":\"{}\",\n\"named\":{{{}}},\n\"replaces\":[{}],\n\"chains\":[\n{}\n]}}\n",
            hex(&public(OWNER)),
            named.join(","),
            replaces.join(","),
            chains.join(",\n")
        )
    }
}

// The cases that matter most, by name
fn scenarios(set: &mut Set) {
    let link = |signer: u8, gen: u64, devices: &[u8]| Draft {
        signer,
        gen,
        devices: devices.to_vec(),
        recovery: OWNER,
        sealed_prev: gen > 0,
        hand_over: None,
        protected: false,
    };
    // 101 is vouched for; 101 adds 102; the root alone adds 103, which is not
    let base = first(&[101]);
    let two = append(&base, &Draft { sealed_prev: false, ..link(101, 0, &[101, 102]) }, None);
    let held = append(&two, &Draft { sealed_prev: false, ..link(OWNER, 0, &[101, 102, 103]) }, None);
    set.name("before", &held, true);

    let by = |signer: u8, new: u8, witness: u8| Draft {
        recovery: new,
        hand_over: Some((new, witness)),
        ..link(signer, 1, &[101, 102, 103])
    };
    let handed = append(&held, &by(102, 2, 102), None);
    set.name("device-hand-over", &handed, true);
    set.pair(&handed, &held);
    set.pair(&held, &handed);
    let later = append(&handed, &Draft { sealed_prev: false, recovery: 2, ..link(2, 1, &[101, 102, 103, 104]) }, None);
    set.name("after-device-hand-over", &later, true);
    set.pair(&later, &held);
    set.pair(&later, &handed);

    let broken: [(&str, Draft); 7] = [
        ("unvouched-hand-over", by(103, 2, 103)),
        ("hand-over-witnessed-by-another", by(102, 2, 101)),
        ("hand-over-to-the-first-root", by(102, OWNER, 102)),
        ("hand-over-to-a-device", by(102, 101, 102)),
        ("hand-over-at-the-same-generation", Draft { gen: 0, ..by(102, 2, 102) }),
        ("hand-over-skipping-a-generation", Draft { gen: 2, ..by(102, 2, 102) }),
        ("hand-over-sealing-nothing-before", Draft { sealed_prev: false, ..by(102, 2, 102) }),
    ];
    for (name, d) in broken {
        set.name(name, &append(&held, &d, None), false);
    }

    // ten device links in a row, no eleventh; a device's hand-over is taken
    // then too, and counts them anew
    let mut run = base.clone();
    for g in 1..=10 {
        let devices: &[u8] = if g % 2 == 1 { &[101, 102] } else { &[101] };
        run = append(&run, &link(101, g, devices), None);
    }
    set.name("ten-device-links", &run, true);
    set.name("eleven-device-links", &append(&run, &link(101, 11, &[101, 102]), None), false);
    let over = append(&run, &Draft { recovery: 2, hand_over: Some((2, 101)), ..link(101, 11, &[101]) }, None);
    set.name("hand-over-after-ten", &over, true);
    let more = append(&over, &Draft { recovery: 2, ..link(101, 12, &[101, 102]) }, None);
    set.name("device-link-after-that", &more, true);

    // a branch carrying the protection mark, and the root's chain from a
    // checkpoint past it: the two have no common start to read the mark on
    let marked = append(&base, &Draft { protected: true, sealed_prev: false, ..link(101, 0, &[101, 102]) }, None);
    set.name("marked-branch", &marked, true);
    let ours = append(&base, &Draft { sealed_prev: false, ..link(OWNER, 0, &[101, 103]) }, None);
    let short = checkpoint(&mut Rng(0), &ours).compacted();
    set.name("from-a-checkpoint-past-it", &short, true);
    assert!(!short.protected() && short.replaces(&marked));
    set.pair(&short, &marked);
}

struct Rng(u64);

impl Rng {
    // splitmix64
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick(&mut self, from: &[u8]) -> u8 {
        from[self.below(from.len())]
    }
}

const ROOTS: [u8; 4] = [1, 2, 3, 4];
const DEVICES: [u8; 4] = [101, 102, 103, 104];

// the root in force at the chain's end, by its number
fn root_of(a: &Account) -> u8 {
    ROOTS.into_iter().find(|&n| public(n) == a.root()).unwrap_or(OWNER)
}

fn devices_of(a: &Account) -> Vec<u8> {
    DEVICES.into_iter().filter(|&n| a.member(&public(n)).is_some()).collect()
}

// a next link, mostly as the rules have it, now and then not
fn draft(rng: &mut Rng, a: &Account) -> Draft {
    let (root, mut devices) = (root_of(a), devices_of(a));
    let listed = devices.clone();
    let by_root = listed.is_empty() || rng.one_in(3);
    let signer = if by_root { root } else { rng.pick(&listed) };
    let mut d = Draft {
        signer,
        gen: a.gen(),
        devices: vec![],
        recovery: root,
        sealed_prev: false,
        hand_over: None,
        protected: a.links.last().is_some_and(|l| l.protected),
    };
    match rng.below(8) {
        0 | 1 => devices.push(rng.pick(&DEVICES)),
        2 if !devices.is_empty() => {
            devices.remove(rng.below(devices.len()));
            d.gen += 1;
        }
        3 => d.protected = true,
        4..=6 => {
            // a hand-over, by the root in force or by a device
            let new = if rng.one_in(6) { rng.pick(&ROOTS) } else { root % 4 + 1 };
            let witness = match listed.as_slice() {
                [] => rng.pick(&DEVICES),
                l if by_root || rng.one_in(5) => rng.pick(l),
                _ => signer,
            };
            d.hand_over = Some((new, witness));
            d.recovery = new;
            d.gen += 1;
        }
        _ => d.gen += 1,
    }
    devices.sort();
    devices.dedup();
    d.devices = devices;
    d.sealed_prev = d.gen > a.gen();
    if rng.one_in(8) {
        match rng.below(6) {
            0 => d.gen += 1,
            1 => d.sealed_prev = !d.sealed_prev,
            2 => d.signer = rng.pick(&ROOTS),
            3 => d.signer = rng.pick(&DEVICES),
            4 => d.recovery = rng.pick(&ROOTS),
            _ => d.protected = !d.protected,
        }
    }
    d
}

// a checkpoint the root in force signs, its lists read off the chain
fn checkpoint(rng: &mut Rng, a: &Account) -> Account {
    let root = root_of(a);
    let sorted = |mut v: Vec<Key>| {
        v.sort();
        v.dedup();
        v
    };
    let mut c = Checkpoint {
        root: public(root),
        vouched: sorted(a.vouched()),
        roots: sorted(
            [a.owner].into_iter().chain(a.links.iter().filter_map(|l| l.hand_over.as_ref().map(|h| h.root))).collect(),
        ),
        devices: sorted(a.links.iter().flat_map(|l| l.devices.iter().map(|d| d.sign)).collect()),
        archive: vec![],
    };
    if rng.one_in(6) {
        c.vouched = sorted(devices_of(a).into_iter().map(public).collect());
    }
    let d = Draft {
        signer: root,
        gen: a.gen(),
        devices: devices_of(a),
        recovery: root,
        sealed_prev: false,
        hand_over: None,
        protected: a.links.last().is_some_and(|l| l.protected),
    };
    append(a, &d, Some(c))
}

fn walk(set: &mut Set, seed: u64) {
    let mut rng = Rng(seed);
    let devices: &[u8] = if rng.one_in(3) { &[101, 102] } else { &[101] };
    let mut kept = vec![first(devices)];
    set.add(&kept[0]);
    for _ in 0..STEPS {
        // from the newest chain, or a branch off an earlier one
        let from = if rng.one_in(4) { kept[rng.below(kept.len())].clone() } else { kept[kept.len() - 1].clone() };
        // a chain that starts at a checkpoint takes no further one here
        let whole = from.start == 0 && from.links.iter().all(|l| l.checkpoint.is_none());
        let next = if whole && rng.one_in(12) { checkpoint(&mut rng, &from) } else { append(&from, &draft(&mut rng, &from), None) };
        let at = set.add(&next);
        set.pair(&next, &from);
        if !set.chains[at].1 {
            continue;
        }
        let other = kept[rng.below(kept.len())].clone();
        set.pair(&next, &other);
        set.pair(&other, &next);
        if next.links.last().is_some_and(|l| l.checkpoint.is_some()) {
            let short = next.compacted();
            set.pair(&short, &from);
        }
        kept.push(next);
    }
}

#[test]
fn the_chains_the_worker_is_checked_against_are_judged_so_here() {
    let mut set = Set::default();
    scenarios(&mut set);
    for seed in 0..SEEDS {
        walk(&mut set, seed);
    }
    // the walks reach what they are for
    let by_device = set
        .chains
        .iter()
        .filter(|(a, ok)| *ok && a.links.iter().enumerate().any(|(i, l)| l.hand_over.is_some() && l.signer != a.root_at(i)))
        .count();
    let refused = set.chains.iter().filter(|(_, ok)| !ok).count();
    let taken = set.replaces.values().filter(|r| **r).count();
    assert!(by_device >= 20 && refused >= 50 && taken >= 100, "{by_device} {refused} {taken}");

    let made = set.json();
    if std::env::var_os("CHAINS_WRITE").is_some() {
        std::fs::write(KEPT, &made).unwrap();
    }
    // (compiled in: CI runs tests away from their sources)
    assert!(
        std::env::var_os("CHAINS_WRITE").is_some() || include_str!("chains.json") == made,
        "chains.json is not what is made here: CHAINS_WRITE=1"
    );
}
