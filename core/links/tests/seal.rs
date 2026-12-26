//! The link and the seals: what a browser must be able to open, and what
//! nobody else can.

use commonty_links::link::{Keys, Link};
use commonty_links::seal::{seal_part, sealed_len, Item, Layout, List, Sealed, SEGMENT, WHOLE};
use serde_json::json;

fn sealed(plain: &[u8]) -> (Sealed, Vec<u8>) {
    let mut out = Vec::new();
    let s = seal_part(1, 0, &mut &plain[..], &mut out).unwrap();
    (s, out)
}

fn has(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|w| w == part)
}

#[test]
fn a_link_is_read_back_and_keeps_its_secret_after_the_hash() {
    let link = Link::new().unwrap();
    let address = link.address("links.example.org");
    let (before, after) = address.split_once('#').unwrap();
    assert_eq!(before, "https://links.example.org/", "nothing of it is sent to anyone");
    assert_eq!(after.len(), 44);
    assert!(matches!(after.as_bytes()[..2], [b'A', b'Q'..=b'Z' | b'a'..=b'f']), "the version is the first byte");
    let read = Link::read(&address).unwrap();
    assert!(read == link);
    assert_eq!(read.id(), link.id());
    // what a box is told gives neither the secret nor the list's key
    let keys = link.keys(None);
    assert_ne!(keys.id, *keys.list);
    assert!(Link::new().unwrap().id() != link.id());
    // one of a version made after this is not taken for one of this
    assert!(Link::read(&address.replace("#A", "#B")).is_none());
    for bad in ["", "https://links.example.org/", "https://links.example.org/#", "#abc", &format!("{}A", *address)] {
        assert!(Link::read(bad).is_none(), "{bad}");
    }
}

#[test]
fn a_password_changes_every_key_but_the_link_and_its_id() {
    let link = Link::new().unwrap();
    let (none, one, two) = (link.keys(None), link.keys(Some("correct horse")), link.keys(Some("correct horsf")));
    assert!(none.id == one.id && one.id == two.id);
    assert!(none.list != one.list && one.list != two.list && one.proof != two.proof);
    assert!(none.lock().is_none() && one.lock() != two.lock());
    let sealed = List { title: "Summer".into(), ..List::default() }.seal(&one).unwrap();
    assert!(List::open(&sealed, &one).is_some());
    assert!(List::open(&sealed, &two).is_none() && List::open(&sealed, &none).is_none());
}

#[test]
fn a_part_opens_whole_and_in_parts_whatever_its_size() {
    for size in [0, 1, SEGMENT - 1, SEGMENT, SEGMENT + 1, 3 * SEGMENT, 3 * SEGMENT + 5] {
        let plain: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        let (s, bytes) = sealed(&plain);
        assert_eq!((s.size, bytes.len() as u64), (size as u64, sealed_len(size as u64)), "{size}");
        assert!(s.open_all(&bytes).unwrap() == plain, "{size}");
        // from the middle, as a film is played
        let from = size as u64 / 2;
        let (a, b) = s.span(from, size as u64);
        let mut got = Vec::new();
        for (i, seg) in bytes[a as usize..b as usize].chunks(SEGMENT + 16).enumerate() {
            got.extend(s.open((from / SEGMENT as u64) as u32 + i as u32, seg).unwrap());
        }
        assert!(got.ends_with(&plain[from as usize..]), "{size}");
    }
}

#[test]
fn a_box_that_alters_moves_or_cuts_what_is_sealed_is_seen() {
    let plain = vec![9u8; 2 * SEGMENT + 10];
    let (s, bytes) = sealed(&plain);
    let step = SEGMENT + 16;
    let mut altered = bytes.clone();
    altered[step + 3] ^= 1;
    assert!(s.open_all(&altered).is_none());
    let mut moved = bytes.clone();
    moved[..2 * step].rotate_left(step);
    assert!(s.open_all(&moved).is_none());
    assert!(s.open_all(&bytes[..2 * step]).is_none());
    // a list that says the part is shorter does not make a cut pass
    let shorter = Sealed { size: 2 * SEGMENT as u64, ..s.clone() };
    assert!(shorter.open_all(&bytes[..2 * step]).is_none());
    // the same bytes sealed again shows nothing of being the same
    assert!(sealed(&plain).1 != bytes);
    let link = Link::new().unwrap();
    let list = List { title: "a".into(), ..List::default() }.seal(&link.keys(None)).unwrap();
    assert!(List::open(&list, &Link::new().unwrap().keys(None)).is_none());
}

#[test]
fn names_are_sealed_and_a_lists_length_does_not_tell_them() {
    let keys = Link::new().unwrap().keys(None);
    let list = |names: &[&str]| {
        let item = |n: &&str| Item { name: n.to_string(), parts: [(WHOLE.to_string(), sealed(b"x").0)].into(), about: json!({ "type": "image/jpeg" }) };
        List { kind: "photos".into(), title: "Oma's garden".into(), items: names.iter().map(item).collect(), coming: 0 }
    };
    let one = list(&["Summer/beach.jpg"]);
    let bytes = one.seal(&keys).unwrap();
    assert!(!has(&bytes, b"beach") && !has(&bytes, b"garden") && !has(&bytes, b"jpeg"));
    assert_eq!(List::open(&bytes, &keys).unwrap(), one);
    assert_eq!(bytes.len(), list(&["a", "a much longer name than the other one had"]).seal(&keys).unwrap().len());
}

// What the page's own code is held to as well: a change here breaks every link
// already given
#[test]
fn the_format_is_as_pinned() {
    let link = Link::read(&format!("x#AQIC{}", "AgIC".repeat(10))).unwrap();
    let vectors: serde_json::Value = serde_json::from_str(include_str!("vectors.json")).unwrap();
    let is = |keys: &Keys, of: &str| {
        let v = &vectors[of];
        assert_eq!(hex::encode(keys.id), v["id"], "{of}");
        assert_eq!(hex::encode(keys.list.as_slice()), v["list"], "{of}");
        assert_eq!(keys.proof.map(hex::encode).as_deref(), v["proof"].as_str(), "{of}");
    };
    is(&link.keys(None), "open");
    is(&link.keys(Some("correct horse")), "password");
    let list = hex::decode(vectors["open"]["sealed"].as_str().unwrap()).unwrap();
    let list = List::open(&list, &link.keys(None)).unwrap();
    assert_eq!(list.title, "Pinned");
    let part = hex::decode(vectors["part"].as_str().unwrap()).unwrap();
    assert_eq!(list.items[0].parts[WHOLE].open_all(&part).unwrap(), b"hello");
}

#[test]
fn a_pack_made_in_stretches_is_the_pack_made_at_once() {
    let parts: Vec<Vec<u8>> = [0, 1, SEGMENT, SEGMENT + 1, 3 * SEGMENT + 77].iter().map(|n| (0..*n).map(|i| (i * 7 + n) as u8).collect()).collect();
    let sizes: Vec<u64> = parts.iter().map(|p| p.len() as u64).collect();
    let plan = Layout::plan(4, &sizes).unwrap();
    let layout = Layout(&plan);
    let mut read = |n: usize, a: u64, b: u64| Ok(parts[n][a as usize..b as usize].to_vec());
    let whole = layout.stretch(0, layout.len(), &mut read).unwrap();
    assert_eq!(whole.len() as u64, layout.len());
    for step in [1000, SEGMENT as u64, SEGMENT as u64 + 16, 1 << 20] {
        let mut all = Vec::new();
        while (all.len() as u64) < layout.len() {
            let from = all.len() as u64;
            all.extend(layout.stretch(from, (from + step).min(layout.len()), &mut read).unwrap());
        }
        assert!(all == whole, "in steps of {step}");
    }
    for (one, plain) in plan.iter().zip(&parts) {
        let (a, b) = one.span(0, one.size);
        assert!(one.open_all(&whole[a as usize..b as usize]).as_ref() == Some(plain));
    }
    // a source that is not what it was is not sealed under the same key
    assert!(layout.stretch(0, layout.len(), &mut |_, _, _| Ok(vec![1])).is_err());
}
