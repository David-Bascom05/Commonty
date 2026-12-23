//! The chain of who may write, over links from anyone in any mix: what a
//! limited device signs changes nothing but its own joining, and every device
//! that folds the same links holds the same.
use commonty_records::Limits;
use commonty_records_store::chain::{Chain, Change, Link, MOST_LOGS};
use proptest::prelude::*;

const DEVICES: u8 = 4;

fn change() -> impl Strategy<Value = Change> {
    let device = 0..DEVICES;
    let log = 0..24u8;
    prop_oneof![
        4 => (log.clone(), device.clone()).prop_map(|(l, d)| Change::Admit { log: [l; 16], signer: [d; 32], start: Vec::new() }),
        1 => (log.clone(), 0..3u64).prop_map(|(l, count)| Change::Remove { log: [l; 16], count, last: [0; 32] }),
        1 => (log, 0..3u64).prop_map(|(l, count)| Change::SetAside { log: [l; 16], count, last: [0; 32] }),
        2 => (device, proptest::option::of(0..100u64)).prop_map(|(d, bytes)| Change::Limit { signer: [d; 32], limits: bytes.map(|bytes| Limits { tables: vec!["notes".into()], bytes }) }),
    ]
}

proptest! {
    #[test]
    fn a_limited_device_changes_only_its_own_joining(links in proptest::collection::vec((0..DEVICES, change()), 0..120)) {
        let (mut chain, mut again) = (Chain::default(), Chain::default());
        for (by, change) in links {
            let by = [by; 32];
            let limited = chain.limited.contains_key(&by);
            let before = chain.clone();
            let plain = chain.next(change.clone()).encode();
            prop_assert_eq!(Link::decode(&plain).map(|l| l.change), Some(change.clone()));
            prop_assert!(chain.take(&plain, &by) && again.take(&plain, &by));
            // each link takes its number, whatever it may do
            prop_assert_eq!(chain.length, before.length + 1);
            if limited && !matches!(change, Change::Admit { signer, .. } if signer == by) {
                prop_assert_eq!(&chain.access, &before.access);
                prop_assert_eq!(&chain.limited, &before.limited);
                prop_assert_eq!(&chain.signers, &before.signers);
            }
            // whoever limits stays free to
            prop_assert!(limited || !chain.limited.contains_key(&by));
            for device in chain.limited.keys() {
                let open = chain.access.open().filter(|l| chain.signers.get(*l) == Some(device) && chain.access.limits(l).is_some()).count();
                prop_assert!(open <= MOST_LOGS);
            }
        }
        prop_assert_eq!(&chain.access, &again.access);
    }

    #[test]
    fn hostile_links_do_not_panic(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = Link::decode(&bytes);
        let _ = Link::decode(&[b"CRA1".as_slice(), &bytes].concat());
    }
}
