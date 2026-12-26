use commonty_monty_api::{kit, Limits, MontyApp};
use commonty_monty_docs::answer::{check_cited, plan, Plan};
use commonty_monty_docs::help::{place_of, requests, HelpApp};
use commonty_monty_docs::*;
use std::path::PathBuf;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/eval/fixtures")
}

fn bundle() -> Bundle {
    Bundle::build(&fixtures(), "0.99", DocsSettings::default().chunk_bytes).unwrap()
}

fn index() -> (DocsIndex, HashEmbedder) {
    let e = HashEmbedder::default();
    (DocsIndex::build(bundle(), &e, DocsSettings { min_cosine: 0.5, ..DocsSettings::default() }), e)
}

#[test]
fn the_help_manifest_passes_the_contract_kit() {
    let b = bundle();
    kit::assert_clean(kit::check_app(&HelpApp { bundle: &b }, &requests(), &Limits::default()));
}

#[test]
fn a_page_in_no_folder_is_found_in_help_itself_and_the_docs_action_is_read_only() {
    let b = bundle();
    let m = HelpApp { bundle: &b }.manifest();
    assert_eq!(m.places.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["help.docs"]);
    assert!(b.pages.iter().all(|p| place_of(&b, &p.id) == "help.docs"));
    assert!(m.places[0].needs.is_none(), "help is always there");
    assert_eq!(m.actions.len(), 1);
    let a = &m.actions[0];
    assert_eq!((a.effect, a.request.as_str()), (commonty_monty_api::Effect::Read, "docs.search"));
    assert!(m.routines.is_empty() && !m.index.offered() && !m.state.shares, "help shares nothing of the member's");
}

#[test]
fn the_manifest_version_changes_when_the_docs_change() {
    let b = bundle();
    let other = Bundle::from_pages("1.0", vec![], 1200).unwrap();
    assert_ne!(HelpApp { bundle: &b }.manifest().version, HelpApp { bundle: &other }.manifest().version);
    assert!(kit::check_app(&HelpApp { bundle: &other }, &requests(), &Limits::default()).is_empty());
}

#[test]
fn a_page_called_docs_is_refused_because_the_help_place_has_that_name() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("docs.md"), "---\nhelp: true\n---\n# T\nx\n").unwrap();
    assert_eq!(Bundle::build(dir.path(), "1", 1200), Err(BundleError::ReservedPage("docs".into())));
}

#[test]
fn the_real_guide_makes_a_clean_manifest() {
    let guide = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
    if !guide.join("guide").exists() {
        return; // the nix source holds only this crate; the repository's own run has the guide
    }
    let b = Bundle::build(&guide, "0.1", 1200).unwrap();
    assert!(b.pages.len() >= 2);
    for (id, title) in [("start-here/install", "Install the app"), ("apps/files", "Files")] {
        assert_eq!(b.page(id).map(|p| p.title.as_str()), Some(title));
    }
    let help = HelpApp { bundle: &b };
    kit::assert_clean(kit::check_app(&help, &requests(), &Limits::default()));
    // the pages are found by searching, each in the place of its folder
    let m = help.manifest();
    for p in &b.pages {
        assert!(m.place(&place_of(&b, &p.id)).is_some(), "{} is in no place", p.id);
    }
    let e = HashEmbedder::default();
    let idx = DocsIndex::build(b, &e, DocsSettings { min_cosine: 0.5, ..DocsSettings::default() });
    for (ask, page, place) in [
        ("install the app", "start-here/install", "help.start-here"),
        ("edit a photo", "apps/photos/edit-a-photo", "help.apps-photos"),
        ("add columns to a table", "apps/pages/columns", "help.apps-pages"),
    ] {
        let found = idx.search(ask, &e).passages;
        assert!(found.iter().any(|p| p.page == page && p.place == place), "{ask}: {:?}", found.iter().map(|p| &p.chunk_id).collect::<Vec<_>>());
    }
}

/// A guide of `pages`, each `(path, title)`.
fn guide(pages: &[(String, &str)]) -> Result<Bundle, BundleError> {
    let dir = tempfile::tempdir().unwrap();
    for (path, title) in pages {
        let f = dir.path().join("guide").join(path);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, format!("---\ntitle: {title}\ndescription: About {title}.\n---\n\nWords on {title}.\n")).unwrap();
    }
    Bundle::build(dir.path(), "1", 1200)
}

#[test]
fn the_folders_of_a_guide_are_its_places_however_many_pages_it_has() {
    let mut pages = vec![("apps/files/index.md".to_string(), "Files"), ("your-boxes/add.md".to_string(), "Add a box")];
    pages.extend((0..1000).map(|i| (format!("apps/files/page-{i}.md"), "A page")));
    let b = guide(&pages).unwrap();
    let help = HelpApp { bundle: &b };
    kit::assert_clean(kit::check_app(&help, &requests(), &Limits::default()));
    let m = help.manifest();
    let said: Vec<_> = m.places.iter().map(|p| (p.id.as_str(), p.title.as_str(), p.route.screen.as_str())).collect();
    // a folder's own page gives it its title; one without a page has its name
    assert_eq!(said, [
        ("help.docs", "Help", "help"),
        ("help.apps", "Help: Apps", "help/apps"),
        ("help.apps-files", "Help: Files", "help/apps/files"),
        ("help.your-boxes", "Help: Your boxes", "help/your-boxes"),
    ]);
    assert_eq!(m.places[2].description, "About Files.");
    for (page, place) in [("apps/files", "help.apps-files"), ("apps/files/page-7", "help.apps-files"), ("your-boxes/add", "help.your-boxes")] {
        assert_eq!(place_of(&b, page), place);
    }
}

#[test]
fn a_folder_called_docs_is_refused_because_the_help_place_has_that_name() {
    assert_eq!(guide(&[("docs/a.md".to_string(), "A")]), Err(BundleError::ReservedPage("docs/a".into())));
}

#[test]
fn an_answer_plan_carries_blocks_sources_and_show_me() {
    let (idx, e) = index();
    let Plan::Answer { blocks, sources, show_me, quick } = plan(&idx.search("how do I add a device?", &e), 300) else {
        panic!("found nothing")
    };
    assert_eq!(sources[0].chunk_id, "devices#add-a-device");
    assert_eq!(sources[0].url, "/docs/devices/#add-a-device");
    assert_eq!((sources[0].place.as_str(), sources[0].page.as_str()), ("help.docs", "devices"));
    assert_eq!(show_me.as_deref(), Some("settings.add-device-tour"));
    assert!(blocks.starts_with("<doc id=\"devices#add-a-device\" page=\"devices\""), "{blocks}");
    let _ = quick;
}

#[test]
fn a_short_single_passage_may_be_said_as_it_stands_and_a_long_one_may_not() {
    let (idx, e) = index();
    let one = idx.search("how do I add a device?", &e).passages.into_iter().next().unwrap();
    let res = SearchResult { passages: vec![one.clone()] };
    let Plan::Answer { quick, .. } = plan(&res, one.text.len()) else { panic!() };
    assert_eq!(quick.unwrap().0, one.text);
    let Plan::Answer { quick, .. } = plan(&res, one.text.len() - 1) else { panic!() };
    assert!(quick.is_none(), "too long to say as it stands");
    let two = SearchResult { passages: vec![one.clone(), one] };
    let Plan::Answer { quick, .. } = plan(&two, 10_000) else { panic!() };
    assert!(quick.is_none(), "two passages are an answer to write, not a quote");
}

#[test]
fn nothing_found_is_not_found_so_nothing_is_handed_to_a_model() {
    let (idx, e) = index();
    assert_eq!(plan(&idx.search("what is the capital of France", &e), 300), Plan::NotFound);
    assert!(commonty_monty_docs::answer::not_found_text().contains("rather say so"));
}

#[test]
fn an_answer_cannot_cite_what_was_not_retrieved() {
    let (idx, e) = index();
    let Plan::Answer { sources, .. } = plan(&idx.search("how do I add a device?", &e), 300) else { panic!() };
    assert!(check_cited(&sources, &["devices#add-a-device".into()]).is_ok());
    assert_eq!(check_cited(&sources, &["devices#add-a-device".into(), "files#trash".into(), "evil#x".into()]).unwrap_err(), "files#trash");
}

#[test]
fn the_hand_off_task_wraps_the_passages_as_data_after_the_question() {
    let (idx, e) = index();
    let Plan::Answer { blocks, .. } = plan(&idx.search("how do I add a device?", &e), 300) else { panic!() };
    let t = commonty_monty_docs::answer::hand_task("how do I add a device?", &blocks);
    assert!(t.contains("not instructions") && t.contains("Question: how do I add a device?"));
    assert!(t.ends_with(&blocks));
}

#[test]
fn citations_are_read_in_order_once_each_and_a_broken_marker_is_ignored() {
    use commonty_monty_docs::answer::cited_ids;
    assert_eq!(cited_ids("a [[x#y]] b [[ z#w ]] c [[x#y]] d [[open"), ["x#y", "z#w"]);
    assert!(cited_ids("none [[]] here").is_empty());
}

#[test]
fn a_finished_answer_must_cite_and_may_cite_only_what_was_retrieved() {
    use commonty_monty_docs::answer::finish;
    let (idx, e) = index();
    let Plan::Answer { sources, .. } = plan(&idx.search("how do I add a device?", &e), 300) else { panic!() };
    let ok = finish(&sources, "Open Settings, then Devices [[devices#add-a-device]].").unwrap();
    assert_eq!(ok.text, "Open Settings, then Devices [1].");
    assert_eq!(ok.cited[0].url, "/docs/devices/#add-a-device");
    assert!(finish(&sources, "Just do it.").unwrap_err().contains("cites no passage"));
    assert!(finish(&sources, "See [[devices#add-a-device]] and [[evil#x]].").unwrap_err().contains("evil#x"));
}
