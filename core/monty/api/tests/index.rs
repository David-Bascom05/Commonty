//! The device's index and its shortlist (monty.md, The index; Navigation;
//! Threats 16): sealed at rest, per-app switch, space scope, recall.

use commonty_monty_api::fixtures::{self, requests};
use commonty_monty_api::shortlist::{shortlist, HashEmbedder};
use commonty_monty_api::store::{IndexStore, Sealer};
use commonty_monty_api::*;

/// Not secure; it only makes sealed bytes differ from the plain ones, and
/// refuses anything it did not make.
struct TestSealer;
impl Sealer for TestSealer {
    fn seal(&self, plain: &[u8]) -> Vec<u8> {
        let mut v: Vec<u8> = plain.iter().map(|b| b ^ 0x5a).collect();
        v.extend_from_slice(b"SEAL");
        v
    }
    fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        let body = sealed.strip_suffix(b"SEAL")?;
        Some(body.iter().map(|b| b ^ 0x5a).collect())
    }
}

fn item(app: &str, n: usize, kind: &str, title: &str, desc: &str) -> IndexItem {
    IndexItem {
        id: format!("{app}:{n}"),
        kind: kind.into(),
        title: title.into(),
        description: desc.into(),
        place: format!("{app}.folder"),
        origin: Origin::Member,
        updated: 1_000 + n as u64,
    }
}

fn filled() -> IndexStore {
    let lim = Limits::default();
    let mut s = IndexStore::new();
    s.replace(&fixtures::files(), "home", fixtures::files_items(), &lim)
        .unwrap();
    s
}

#[test]
fn what_reaches_storage_holds_no_title_in_the_clear() {
    let s = filled();
    let sealed = s.to_sealed(&TestSealer);
    let hay = String::from_utf8_lossy(&sealed).to_string();
    assert!(!hay.contains("Taxes") && !hay.contains("files:d1") && !hay.contains("tax papers"));
    let back = IndexStore::from_sealed(&sealed, &TestSealer).unwrap();
    assert_eq!(back.items("home").count(), 2);
    // anything that is not the sealer's own output, or was altered, is refused
    assert!(IndexStore::from_sealed(b"{\"off\":[],\"sets\":[]}", &TestSealer).is_err());
    let mut bad = sealed.clone();
    bad.truncate(bad.len() - 1);
    assert!(IndexStore::from_sealed(&bad, &TestSealer).is_err());
}

#[test]
fn items_are_scoped_to_their_space() {
    let lim = Limits::default();
    let mut s = filled();
    s.replace(
        &fixtures::files(),
        "work",
        vec![item("files", 9, "folder", "Budget", "Team budget")],
        &lim,
    )
    .unwrap();
    assert_eq!(s.items("home").count(), 2);
    assert_eq!(s.items("work").count(), 1);
    assert_eq!(s.items("nowhere").count(), 0);
    assert!(shortlist(&s, "budget", "home", 12, None).is_empty());
    assert_eq!(shortlist(&s, "budget", "work", 12, None).len(), 1);
}

#[test]
fn an_app_switched_off_contributes_none_and_is_forgotten() {
    let lim = Limits::default();
    let mut s = filled();
    assert!(s.enabled(&fixtures::files()));
    s.set_enabled("files", false);
    assert_eq!(s.len(), 0, "forgotten at once");
    assert!(!s.enabled(&fixtures::files()));
    // a refresh while it is off adds nothing
    s.replace(&fixtures::files(), "home", fixtures::files_items(), &lim)
        .unwrap();
    assert!(s.is_empty());
    s.set_enabled("files", true);
    s.replace(&fixtures::files(), "home", fixtures::files_items(), &lim)
        .unwrap();
    assert_eq!(s.len(), 2);
    // the switch survives a restart
    let back = IndexStore::from_sealed(
        &{
            s.set_enabled("files", false);
            s.to_sealed(&TestSealer)
        },
        &TestSealer,
    )
    .unwrap();
    assert!(!back.enabled(&fixtures::files()));
}

#[test]
fn a_bad_item_refuses_the_whole_set_and_nothing_enters_for_passwords() {
    let lim = Limits::default();
    let mut s = filled();
    let mut items = fixtures::files_items();
    items.push(item("files", 5, "folder", "", "empty title"));
    assert!(s.replace(&fixtures::files(), "home", items, &lim).is_err());
    assert_eq!(s.len(), 2, "the old set stands");
    let login = item("passwords", 1, "login", "My bank", "bank login");
    assert!(s
        .replace(&fixtures::passwords(), "home", vec![login], &lim)
        .is_err());
    assert!(s.items("home").all(|i| !i.id.starts_with("passwords")));
    // an app that declares no index has no default-on switch
    assert!(!s.enabled(&fixtures::settings()));
    let _ = requests();
}

#[test]
fn the_shortlist_finds_the_right_thing_among_thousands() {
    let lim = Limits {
        id_bytes: 64,
        ..Limits::default()
    };
    let mut items: Vec<IndexItem> = (0..5000)
        .map(|n| {
            item(
                "files",
                n,
                "folder",
                &format!("Folder {n}"),
                &format!("Misc stuff number {n}"),
            )
        })
        .collect();
    items.push(item(
        "files",
        9000,
        "folder",
        "Taxes 2026",
        "Tax papers, 41 files",
    ));
    items.push(item(
        "files",
        9001,
        "folder",
        "Holiday photos",
        "Summer pictures",
    ));
    let mut s = IndexStore::new();
    s.replace(&fixtures::files(), "home", items, &lim).unwrap();

    for e in [
        None,
        Some(&HashEmbedder as &dyn commonty_monty_api::shortlist::Embedder),
    ] {
        let hits = shortlist(&s, "taxes folder", "home", 12, e);
        assert!(hits.len() <= 12);
        assert!(
            hits.iter().any(|h| h.item.id == "files:9000"),
            "recall: {:?}",
            hits.iter().map(|h| &h.item.id).collect::<Vec<_>>()
        );
        assert_eq!(hits[0].item.id, "files:9000", "best first");
    }
    // by a word only the description has
    assert!(shortlist(&s, "summer", "home", 12, None)
        .iter()
        .any(|h| h.item.id == "files:9001"));
    // a prefix finds it
    assert_eq!(
        shortlist(&s, "holi", "home", 3, None)[0].item.id,
        "files:9001"
    );
    // the embedding reaches what the words do not
    assert!(shortlist(&s, "taxe", "home", 12, Some(&HashEmbedder))
        .iter()
        .any(|h| h.item.id == "files:9000"));
}

#[test]
fn the_shortlist_is_deterministic_bounded_and_empty_for_nothing() {
    let s = filled();
    let a: Vec<_> = shortlist(&s, "taxes", "home", 12, Some(&HashEmbedder))
        .iter()
        .map(|h| h.item.id.clone())
        .collect();
    let b: Vec<_> = shortlist(&s, "taxes", "home", 12, Some(&HashEmbedder))
        .iter()
        .map(|h| h.item.id.clone())
        .collect();
    assert_eq!(a, b);
    assert_eq!(shortlist(&s, "taxes", "home", 1, None).len(), 1);
    assert!(shortlist(&s, "taxes", "home", 0, None).is_empty());
    assert!(shortlist(&s, "   ", "home", 12, None).is_empty());
    assert!(shortlist(&s, "zzzzqqq", "home", 12, None).is_empty());
    // ties go to the newer: 2026 before 2025 for "taxes"
    assert_eq!(
        shortlist(&s, "taxes", "home", 2, None)[0].item.id,
        "files:d1"
    );
}
