// What reaches a device from a box or a mailbox, and what a person types,
// with the bytes random or altered: an answer or a refusal, never a panic,
// and nothing altered read as what was written
use commonty_storage::account::Account;
use commonty_storage::adding::{self, Kind, Offer};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::keys::{FileDeviceKey, GenKeys, Ring};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRng, TestRunner};

// a fixed generator, and nothing written beside the sources
fn runner(cases: u32) -> TestRunner {
    let config = Config { cases, failure_persistence: None, ..Config::default() };
    let rng = TestRng::deterministic_rng(config.rng_algorithm);
    TestRunner::new_with_rng(config, rng)
}

fn bytes() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..400)
}

#[derive(Clone, Debug)]
enum Change {
    // a byte changed, the end cut off, bytes added, or all of it replaced
    Flip(u16, u8),
    Cut(u16),
    Add(Vec<u8>),
    Other(Vec<u8>),
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        4 => (any::<u16>(), 1..=255u8).prop_map(|(at, x)| Change::Flip(at, x)),
        2 => any::<u16>().prop_map(Change::Cut),
        1 => prop::collection::vec(any::<u8>(), 1..40).prop_map(Change::Add),
        2 => bytes().prop_map(Change::Other),
    ]
}

fn changed(b: &[u8], c: &Change) -> Vec<u8> {
    let mut out = b.to_vec();
    match c {
        Change::Flip(at, x) if !out.is_empty() => {
            let i = *at as usize % out.len();
            out[i] ^= x;
        }
        Change::Flip(..) => {}
        Change::Cut(at) => out.truncate(*at as usize % (out.len() + 1)),
        Change::Add(more) => out.extend(more),
        Change::Other(all) => out = all.clone(),
    }
    out
}

#[test]
fn whatever_is_typed_as_a_join_code_is_answered() {
    let typed = prop_oneof![
        ".{0,80}",
        "[0-9A-TV-Za-tv-z -]{0,60}",
        // the two lengths a code has
        "[0-9A-HJKMNP-TV-Z]{16}",
        "[0-9A-HJKMNP-TV-Z]{28}",
    ];
    runner(4000)
        .run(&typed, |code| {
            if adding::is_short_code(&code) {
                prop_assert!(commonty_storage::client::parse_join_code(&code).is_ok());
            }
            let _ = commonty_storage::client::parse_join_code(&code);
            Ok(())
        })
        .unwrap();
}

// Adding a device by the mailbox, with one of the things in it changed
#[test]
fn a_changed_mailbox_is_refused_or_waited_on_never_believed() {
    let mailbox = MemStore::default();
    let dir = tempfile::tempdir().unwrap();
    let new_key = FileDeviceKey::from_secret([7; 32]);
    let offer = Offer { name: "david".into(), owner: [3; 32] };
    let (ask, code) = adding::ask(dir.path(), None, "phone", Kind::Phone, &new_key, &mailbox).unwrap();
    adding::post_offer(&code, &offer, &mailbox).unwrap();
    let asking = adding::look(&code, &mailbox).unwrap().unwrap();
    adding::challenge(&code, &asking, &mailbox).unwrap();
    let digits = adding::answer(&ask, &offer, &mailbox).unwrap().unwrap();
    assert_eq!(adding::check(&code, &asking, &offer, &mailbox).unwrap().as_deref(), Some(digits.as_str()));

    let mut held = Vec::new();
    let mut dirs = vec![String::new()];
    while let Some(d) = dirs.pop() {
        for name in mailbox.list(&d).unwrap() {
            match mailbox.get(&name) {
                Ok(b) => held.push((name, b)),
                Err(_) => dirs.push(format!("{name}/")),
            }
        }
    }
    // the request, the commitment, the offer, the challenge and the reveal
    assert!(held.len() >= 5, "{}", held.len());

    runner(3000)
        .run(&(any::<u8>(), change()), |(which, c)| {
            let which = which as usize % held.len();
            let after = changed(&held[which].1, &c);
            prop_assume!(after != held[which].1);
            let other = MemStore::default();
            for (i, (name, b)) in held.iter().enumerate() {
                other.put(name, if i == which { &after } else { b }).unwrap();
            }
            if let Ok(Some(read)) = adding::read_offer(&code, &other) {
                prop_assert_eq!(&read, &offer, "a changed offer was believed");
            }
            if let Ok(Some(seen)) = adding::look(&code, &other) {
                // whatever is shown is the request made: only what is not of
                // it (the offer, the two numbers) may have changed
                prop_assert!(seen.sign == asking.sign && seen.name == asking.name && seen.kind == asking.kind || seen.older());
            }
            if let Ok(Some(d)) = adding::answer(&ask, &offer, &other) {
                prop_assert_eq!(&d, &digits, "digits from a changed number");
            }
            if let Ok(Some(d)) = adding::check(&code, &asking, &offer, &other) {
                prop_assert_eq!(&d, &digits, "digits from a changed number");
            }
            Ok(())
        })
        .unwrap();
}

// Account chains as the store's own tests make them (chains.json), altered
#[test]
fn an_altered_chain_or_key_ring_is_read_or_refused() {
    let kept: serde_json::Value = serde_json::from_str(include_str!("chains.json")).unwrap();
    let chains: Vec<Vec<u8>> = kept["chains"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let h = c["chain"].as_str().unwrap();
            (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect()
        })
        .collect();
    let decoded = AtomicCount::default();
    runner(3000)
        .run(&(any::<u16>(), change(), bytes()), |(which, c, random)| {
            let original = &chains[which as usize % chains.len()];
            for b in [changed(original, &c), random.clone()] {
                if let Ok(a) = Account::decode(&b) {
                    decoded.add();
                    if a.valid() {
                        let _ = (a.root(), a.devices(), a.gen());
                        prop_assert_eq!(Account::decode(&a.encode()).map(|a| a.encode()).ok(), Some(a.encode()));
                    }
                    if let Ok(held) = Account::decode(original) {
                        let _ = a.replaces(&held);
                    }
                }
            }
            let _ = Ring::decode(&random);
            let _ = GenKeys::from_bytes(&random);
            Ok(())
        })
        .unwrap();
    // altered chains that still read are what reaches the checks behind
    assert!(decoded.get() >= 100, "{}", decoded.get());
}

#[derive(Default)]
struct AtomicCount(std::sync::atomic::AtomicUsize);

impl AtomicCount {
    fn add(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    fn get(&self) -> usize {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}
