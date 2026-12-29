//! The contract tests of Photos for Monty (monty.md, Tests), on W2's kit.
use commonty_monty_api::kit::{assert_clean, check_app};
use commonty_monty_api::manifest::Effect;
use commonty_monty_api::state::Audience;
use commonty_monty_api::{phrasings, Limits, MontyApp, RequestSet};
use commonty_photos_core::library::{Album, Item, Library as PhotosLib};
use commonty_photos_monty::{self as photos, Photos};

fn hex_of(id: &[u8; 32]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

fn item(name: &str, taken: i64, n: u8) -> Item {
    let mut it: Item = serde_json::from_value(serde_json::json!({
        "id": "00".repeat(32), "fp": "00".repeat(32), "content": "", "taken": taken, "bytes": 1, "width": 1, "height": 1,
        "media": 0, "duration_ms": 0, "name": name, "kind": "image/jpeg", "changed": taken,
    }))
    .expect("an item");
    it.id = [n; 32];
    it
}

fn photos_app(view: &str) -> Photos {
    let mut lib = PhotosLib::default();
    let mut ids = vec![];
    for (n, (name, taken)) in [("a.jpg", 1_700_000_000i64), ("b.jpg", 1_710_000_000), ("secret.jpg", 1_705_000_000)].into_iter().enumerate() {
        let mut it = item(name, taken, n as u8 + 1);
        it.hidden = name == "secret.jpg";
        ids.push(it.id);
        lib.items.insert(hex_of(&it.id), it);
    }
    lib.albums.insert("alb1".into(), Album { name: "Lisbon 2026".into(), items: ids.clone(), created: 5, other: Default::default() });
    let names: Vec<String> = ids.iter().map(hex_of).collect();
    Photos { lib, view: view.into(), selected: names.clone(), visible: names, backup: "Backed up 2 hours ago".into() }
}

#[test]
fn it_passes_the_kit() {
    for app in [&photos_app("timeline") as &dyn MontyApp, &photos_app("hidden")] {
        assert_clean(check_app(app, &RequestSet::agent(), &Limits::default()));
    }
}

#[test]
fn every_place_routine_and_action_has_five_phrasings() {
    assert_eq!(phrasings::check(&photos::manifest(), &photos::phrasings()), Vec::<String>::new());
}

#[test]
fn effects_and_undo_are_as_agent_md_has_them() {
    let p = photos::manifest();
    let get = |id: &str| p.action(id).unwrap();
    assert_eq!(get("photos.move-to-trash").effect, Effect::Risky);
    assert_eq!(get("photos.list").effect, Effect::Read);
    assert_eq!(get("photos.album-add").undo.as_deref(), Some("photos.album-remove"));
}

#[test]
fn photos_hidden_view_and_hidden_photos_share_nothing() {
    let h = photos_app("hidden").state().unwrap();
    assert_eq!(h.summary, "Photos, Hidden");
    assert!(h.selection.is_empty() && h.visible.is_empty());
    let t = photos_app("timeline").state().unwrap();
    assert_eq!(t.visible.len(), 2, "the hidden photo is not named though the screen names it");
    assert!(!serde_json::to_string(&t).unwrap().contains("secret"));
    assert!(t.view(Audience::Decision).fields.iter().any(|f| f.name == "backup"));
    let idx = photos_app("timeline").index().unwrap().items("personal");
    assert_eq!(idx[0].description, "2 photos, 2023-11-14 to 2024-03-09");
}

#[test]
fn photos_day_is_right() {
    assert_eq!(photos::day(0), "1970-01-01");
    assert_eq!(photos::day(951_782_400), "2000-02-29");
    assert_eq!(photos::day(-86_400), "1969-12-31");
}
