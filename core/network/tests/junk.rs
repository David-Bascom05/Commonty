// What reads bytes from outside never panics on junk
// (docs/design/testing/network.md): the feed's frames, records, a keeper
// given them, DNS questions, packets off the private network, and the written
// forms of addresses. Random bytes, and bytes near enough to the real thing
// to get past the first checks: a valid one cut short or with bytes changed.

use commonty_feed::wire::Frame;
use commonty_feed::{SpaceId, Topic};
use commonty_network::addr::NetId;
use commonty_network::dns::{self, Names};
use commonty_network::kept::{Keeper, Rec, Signers};
use commonty_network::packet;
use commonty_transport::{NodeAddr, NodeKey, RelaySpec};
use proptest::prelude::*;
use std::net::IpAddr;

fn bytes() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..600)
}

// `real` cut short, with some bytes changed, and with something after it
fn near(real: Vec<u8>) -> impl Strategy<Value = Vec<u8>> {
    let changes = prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..6);
    (Just(real), any::<prop::sample::Index>(), any::<bool>(), changes, prop::collection::vec(any::<u8>(), 0..8)).prop_map(|(mut b, at, cut, changes, more)| {
        if cut {
            b.truncate(at.index(b.len() + 1));
        }
        for (i, v) in changes {
            if !b.is_empty() {
                let i = i.index(b.len());
                b[i] = v;
            }
        }
        b.extend(more);
        b
    })
}

fn frames() -> impl Strategy<Value = Vec<u8>> {
    let space = SpaceId::of("o/x/");
    let real = vec![
        Frame::Followed { space, ok: true, run: 1, seq: 2 }.encode(),
        Frame::Signal { space, seq: 3, topic: Topic::Shared }.encode(),
        Frame::Records(vec![b"one".to_vec(), vec![0; 40]]).encode(),
        Frame::Interest { spaces: vec![space], present: vec![[7; 32]] }.encode(),
        Frame::Again.encode(),
    ];
    // every kind's first byte, then anything
    let tagged = (0u8..16, bytes()).prop_map(|(tag, mut b)| {
        b.insert(0, tag);
        b
    });
    prop_oneof![bytes(), tagged, prop::sample::select(real).prop_flat_map(near)]
}

fn records() -> impl Strategy<Value = Vec<u8>> {
    let real = [
        r#"{"log":{"from":0,"records":[]}}"#,
        r#"{"head":{"head":{"owner":"","count":1,"head":"","sig":""}}}"#,
        r#"{"chain":{"chain":"AAAAAAAA"}}"#,
        r#"{"invites":{"body":"{}","by":"00","sig":"00"}}"#,
        r#"{"placement":{}}"#,
    ];
    prop_oneof![bytes(), prop::sample::select(real.to_vec()).prop_flat_map(|r| near(r.as_bytes().to_vec()))]
}

// a UDP packet over either family, then spoiled
fn packets() -> impl Strategy<Value = Vec<u8>> {
    let v4: IpAddr = "10.0.0.1".parse().unwrap();
    let v6: IpAddr = "fd00::1".parse().unwrap();
    let real = [packet::make_udp(v4, 1, v4, 53, b"hello").unwrap(), packet::make_udp(v6, 1, v6, 53, b"hello").unwrap()];
    prop_oneof![bytes(), prop::sample::select(real.to_vec()).prop_flat_map(near)]
}

fn question() -> Vec<u8> {
    let mut q = vec![0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    q.extend(b"\x03box\x08internal\x00\x00\x01\x00\x01");
    q
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn frames_read_junk_without_a_panic(b in frames()) {
        // what does read, reads back the same once written
        if let Ok(f) = Frame::decode(&b) {
            let written = f.encode();
            prop_assert_eq!(Frame::decode(&written).unwrap().encode(), written);
        }
    }

    #[test]
    fn records_and_a_keeper_take_junk_without_a_panic(b in records()) {
        let _ = Rec::decode(&b);
        let k = Keeper::new(Signers { owner: [1; 32], admins: vec![], controller: [2; 32], names: [3; 32] }, None);
        let (kept, _) = k.take(&[b], 1_000);
        // nothing that nobody signed is kept
        prop_assert!(kept.is_empty(), "kept {:?}", kept);
    }

    #[test]
    fn dns_answers_junk_without_a_panic(b in prop_oneof![bytes(), near(question())]) {
        let names = Names::for_node(&[], &NetId([0; 32]), "box");
        if let Some(a) = dns::answer(&names, &b) {
            prop_assert!(a.len() <= 1500, "an answer of {} bytes", a.len());
        }
    }

    #[test]
    fn packets_read_junk_without_a_panic(b in packets()) {
        let _ = packet::addrs(&b);
        if let Some((_, _, payload)) = packet::udp(&b) {
            prop_assert!(payload.len() <= b.len());
        }
    }

    #[test]
    fn written_addresses_read_junk_without_a_panic(s in "[a-z0-9=&:./\\[\\] %-]{0,80}", t in "\\PC{0,80}") {
        let key = NodeKey([1; 32]);
        for s in [s, t] {
            if let Some(a) = NodeAddr::parse(key, &s) {
                prop_assert_eq!(NodeAddr::parse(key, &a.spec()), Some(a));
            }
            if let Some(r) = RelaySpec::parse(&s) {
                prop_assert_eq!(r.to_string(), s);
            }
        }
    }
}
