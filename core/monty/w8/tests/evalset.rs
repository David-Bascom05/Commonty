//! The generated evaluation files are well formed, name only published ids,
//! and (in a checkout) match what is committed.

use commonty_monty_w8::evalset::generate;
use commonty_monty_w8::{manifests, phrasings};

#[test]
fn one_case_per_phrasing_with_published_ids() {
    let (fixture, cases) = generate();
    let n: usize = manifests().iter().map(|m| phrasings(&m.app).len()).sum();
    assert_eq!(cases.lines().count(), n);
    for m in manifests() {
        for p in m.places.iter() {
            assert!(fixture.contains(&format!("\"id\": \"{}\"", p.id)));
        }
    }
    assert!(!cases.contains("\"a\": \"passwords."));
    assert!(cases
        .lines()
        .all(|l| l.starts_with('{') && l.ends_with('}')));
}

#[test]
fn committed_files_match_the_generator() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/monty");
    let f = root.join("fixtures/w8@v1.json");
    let c = root.join("eval/w8.jsonl");
    // Absent in the crate's own Nix sandbox, which sees only this directory.
    if !f.exists() || !c.exists() {
        return;
    }
    let (fixture, cases) = generate();
    assert_eq!(std::fs::read_to_string(f).unwrap(), fixture, "run w8-eval");
    assert_eq!(std::fs::read_to_string(c).unwrap(), cases, "run w8-eval");
}
