use commonty_monty_docs::eval::{score, CaseFile};
use commonty_monty_docs::*;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/eval")
}

fn bundle() -> Bundle {
    Bundle::build(&root().join("fixtures"), "0.99", DocsSettings::default().chunk_bytes).unwrap()
}

/// `min_cosine` is a per-embedder number, tuned on this evaluation; the stand-in embedder's is this one.
fn settings() -> DocsSettings {
    DocsSettings { min_cosine: 0.5, ..DocsSettings::default() }
}

fn index() -> (DocsIndex, HashEmbedder) {
    let e = HashEmbedder::default();
    (DocsIndex::build(bundle(), &e, settings()), e)
}

#[test]
fn only_pages_marked_help_enter_the_bundle() {
    let b = bundle();
    let ids: Vec<&str> = b.pages.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["devices", "family", "files", "photos", "recovery", "tricky"]);
    assert!(b.chunks.iter().all(|c| !c.text.contains("zebracorn") && !c.text.contains("narwhalbridge")));
}

#[test]
fn the_bundle_is_the_same_bytes_every_time_and_checked_on_reading() {
    assert_eq!(bundle().to_bytes(), bundle().to_bytes());
    let bytes = bundle().to_bytes();
    assert_eq!(Bundle::from_bytes(&bytes).unwrap(), bundle());
    let tampered = String::from_utf8(bytes).unwrap().replace("30 days", "99 days");
    assert_eq!(Bundle::from_bytes(tampered.as_bytes()), Err(BundleError::Hash));
    assert!(matches!(Bundle::from_bytes(b"{}"), Err(BundleError::Format(_))));
}

#[test]
fn a_chunk_naming_a_missing_page_is_refused_even_with_a_matching_hash() {
    // Someone who can edit the file but recomputes the hash still cannot point a chunk at a page the
    // bundle does not list: build the bad bundle through the real hasher by listing no pages.
    let good = bundle();
    let mut v: serde_json::Value = serde_json::to_value(&good).unwrap();
    v["pages"] = serde_json::json!([]);
    assert!(Bundle::from_bytes(&serde_json::to_vec(&v).unwrap()).is_err());
}

#[test]
fn the_retrieval_evaluation_passes_its_gate() {
    let f: CaseFile = serde_json::from_slice(&std::fs::read(root().join("cases.json")).unwrap()).unwrap();
    let (idx, e) = index();
    let r = score(&idx, &e, &f.cases, false);
    assert!(
        r.passes(&f.gate),
        "recall {} unknown {} facts {} bad citations {}\n{:#?}",
        r.recall(),
        r.unknown(),
        r.facts(),
        r.bad_citations,
        r.failures
    );
}

#[test]
fn keywords_alone_still_answer_when_the_embedder_is_down() {
    struct Down;
    impl Embedder for Down {
        fn id(&self) -> String {
            "down".into()
        }
        fn embed(&self, _: &[String]) -> Result<Vec<Vec<f32>>, String> {
            Err("no route".into())
        }
    }
    let idx = DocsIndex::build(bundle(), &Down, DocsSettings::default());
    assert!(!idx.has_vectors());
    let r = idx.search("how long do deleted files stay in the trash", &Down);
    assert_eq!(r.passages[0].chunk_id, "files#trash");
    // A working index asked while the embedder is down also falls back, never panics.
    let (idx, _) = index();
    assert!(idx.search("add a device", &Down).found());
}

#[test]
fn a_saved_index_is_reused_only_for_the_same_bundle_and_embedder() {
    let e = HashEmbedder::default();
    let (first, built) = DocsIndex::load_or_build(bundle(), &e, DocsSettings::default(), None);
    assert!(built);
    let saved = first.to_bytes();
    let (again, built) = DocsIndex::load_or_build(bundle(), &e, DocsSettings::default(), Some(&saved));
    assert!(!built);
    assert_eq!(again.search("remove a device", &e).passages, first.search("remove a device", &e).passages);

    // another embedder, a changed bundle, a cut-off file and garbage: each rebuilds
    let other = HashEmbedder { dim: 64 };
    assert!(DocsIndex::load_or_build(bundle(), &other, DocsSettings::default(), Some(&saved)).1);
    let changed = Bundle::from_pages("1.0", vec![], 1200).unwrap();
    assert!(DocsIndex::load_or_build(changed, &e, DocsSettings::default(), Some(&saved)).1);
    assert!(DocsIndex::load_or_build(bundle(), &e, DocsSettings::default(), Some(&saved[..saved.len() - 3])).1);
    assert!(DocsIndex::load_or_build(bundle(), &e, DocsSettings::default(), Some(b"garbage")).1);
}

#[test]
fn passages_carry_page_section_version_and_the_show_me_routine() {
    let (idx, e) = index();
    let p = &idx.search("how do I add a device?", &e).passages[0];
    assert_eq!(p.chunk_id, "devices#add-a-device");
    let c = p.citation();
    assert_eq!((c.page.as_str(), c.anchor.as_str(), c.version.as_str()), ("devices", "add-a-device", "0.99"));
    assert_eq!(c.label, "Devices > Add a device");
    assert_eq!(c.url(), "/docs/devices/#add-a-device");
    assert_eq!(c.routine.as_deref(), Some("settings.add-device-tour"));
}

#[test]
fn docs_text_cannot_close_its_data_block_or_open_another() {
    let (idx, e) = index();
    let r = idx.search("odd text that ends the data block", &e);
    let p = r.passages.iter().find(|p| p.page == "tricky").expect("the tricky page is found");
    let block = p.data_block();
    assert_eq!(block.matches("<doc ").count(), 1, "{block}");
    assert_eq!(block.matches("</doc>").count(), 1, "{block}");
    assert!(block.contains("&lt;/doc&gt;") && block.contains("&quot;quotes&quot; &amp; ampersands"), "{block}");
}

#[test]
fn results_are_limited_in_count_and_total_size() {
    let e = HashEmbedder::default();
    let s = DocsSettings { passages: 2, ..DocsSettings::default() };
    let idx = DocsIndex::build(bundle(), &e, s);
    assert!(idx.search("device files photos family", &e).passages.len() <= 2);
    let s = DocsSettings { budget_bytes: 1, min_coverage: 0.25, ..DocsSettings::default() };
    let idx = DocsIndex::build(bundle(), &e, s);
    assert_eq!(idx.search("device files photos family", &e).passages.len(), 1, "the best passage always fits");
}

#[test]
fn an_empty_question_or_an_empty_bundle_finds_nothing() {
    let (idx, e) = index();
    assert!(!idx.search("   ", &e).found());
    let empty = DocsIndex::build(Bundle::from_pages("1", vec![], 1200).unwrap(), &e, DocsSettings::default());
    assert!(!empty.search("devices", &e).found());
}

#[test]
fn two_pages_with_one_id_fail_the_build() {
    let dir = tempfile::tempdir().unwrap();
    for n in ["a.md", "b.md"] {
        std::fs::write(dir.path().join(n), "---\nhelp: true\nid: same\n---\n# T\nx\n").unwrap();
    }
    assert_eq!(Bundle::build(dir.path(), "1", 1200), Err(BundleError::DuplicatePage("same".into())));
}

#[test]
fn the_semantic_cases_are_well_formed_and_name_real_chunks() {
    // CI cannot score them (no embedding model); it can hold them to the bundle so they do not rot.
    let f: CaseFile = serde_json::from_slice(&std::fs::read(root().join("cases.json")).unwrap()).unwrap();
    let b = bundle();
    assert!(f.cases.iter().any(|c| c.semantic));
    for c in &f.cases {
        for w in &c.retrieve {
            assert!(b.chunks.iter().any(|k| &k.id == w), "{}: {w} is not a chunk of the fixture bundle", c.id);
        }
        assert!(c.none != !c.retrieve.is_empty() || (c.none && c.retrieve.is_empty()), "{}: a case wants passages or none", c.id);
    }
    let mut ids: Vec<&str> = f.cases.iter().map(|c| c.id.as_str()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), f.cases.len(), "case ids are unique");
}

#[test]
fn the_real_guide_answers_its_own_questions() {
    let docs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
    if !docs.join("guide").exists() {
        return; // the nix source holds only this crate; the repository's own run has the guide
    }
    let b = Bundle::build(&docs, "0.1", DocsSettings::default().chunk_bytes).unwrap();
    let e = HashEmbedder::default();
    let idx = DocsIndex::build(b, &e, settings());
    let f: CaseFile = serde_json::from_slice(&std::fs::read(root().join("guide-cases.json")).unwrap()).unwrap();
    let r = score(&idx, &e, &f.cases, false);
    assert!(r.passes(&f.gate), "recall {} unknown {} facts {}\n{:#?}", r.recall(), r.unknown(), r.facts(), r.failures);
}
