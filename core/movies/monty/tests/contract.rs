//! The contract tests of Movies for Monty (monty.md, Tests), on W2's kit.
use commonty_monty_api::kit::{assert_clean, check_app};
use commonty_monty_api::state::Origin;
use commonty_monty_api::{phrasings, Limits, MontyApp, RequestSet};
use commonty_movies_core::library::{Kind, Library as MoviesLib, Title, Video};
use commonty_movies_monty::Movies;

fn movies_app() -> Movies {
    let mut lib = MoviesLib::default();
    let title = |id: &str, kind, name: &str, year| Title { id: id.into(), kind, name: name.into(), year, tmdb: None, unmatched: false, added: 7, main: None, still: None, trashed: None };
    lib.titles.insert("f1".into(), title("f1", Kind::Film, "Alien", Some(1979)));
    lib.titles.insert("s1".into(), title("s1", Kind::Show, "Severance", None));
    lib.titles.insert("f2".into(), title("f2", Kind::Film, "No file", None));
    let mut gone = title("f3", Kind::Film, "Trashed", None);
    gone.trashed = Some(9);
    lib.titles.insert("f3".into(), gone);
    for (id, t, season) in [("v1", "f1", None), ("v2", "s1", Some(1)), ("v3", "s1", Some(2)), ("v4", "f3", None)] {
        let v: Video = serde_json::from_value(serde_json::json!({
            "id": id, "content": "", "name": id, "size": 1, "duration_ms": 1, "container": "mkv", "tracks": [],
            "parsed": serde_json::to_value(commonty_movies_core::name::Parsed::default()).unwrap(),
            "title": t, "season": season, "added": 1,
        }))
        .expect("a video");
        lib.videos.insert(id.into(), v);
    }
    Movies { lib, tab: "films".into(), visible: vec!["f1".into(), "f3".into(), "nope".into()] }
}

#[test]
fn it_passes_the_kit() {
    for app in [&movies_app() as &dyn MontyApp] {
        assert_clean(check_app(app, &RequestSet::agent(), &Limits::default()));
    }
}

#[test]
fn every_place_routine_and_action_has_five_phrasings() {
    assert_eq!(phrasings::check(&commonty_movies_monty::manifest(), &commonty_movies_monty::phrasings()), Vec::<String>::new());
}

#[test]
fn it_has_no_actions() {
    assert!(movies_app().manifest().actions.is_empty(), "agent.md has no Movies request");
}

#[test]
fn movies_index_and_state() {
    let app = movies_app();
    let idx = app.index().unwrap().items("personal");
    assert_eq!(idx.len(), 2);
    assert!(idx.iter().all(|i| i.origin == Origin::Foreign));
    assert_eq!(idx.iter().find(|i| i.title == "Severance").unwrap().description, "Show, 2 seasons");
    let s = app.state().unwrap();
    assert_eq!(s.place, "movies.films");
    assert_eq!(s.visible.len(), 1);
}
