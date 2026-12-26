//! Files', Photos' and Movies' manifests against the app's screens: every
//! control is there to point at, and every place opens one
use commonty_monty_api::Manifest;
use commonty_monty_w5::routes::open_place;

fn three() -> [Manifest; 3] {
    [commonty_monty_w5::files::manifest(), commonty_photos_monty::manifest(), commonty_movies_monty::manifest()]
}

/// A file of the app's window: beside this crate, or where its Nix build has it
fn web(file: &str) -> String {
    let at = std::env::var("COMMONTY_WINDOW")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../app/web"));
    std::fs::read_to_string(at.join(file)).unwrap()
}

/// Every control a manifest publishes is marked in its screen, and every mark in
/// those screens is a published control: the routines can point at what is there
#[test]
fn controls_are_marked_in_the_screens() {
    let screens = [
        web("screens/files/files.js"),
        web("screens/files/view.js"),
        web("screens/photos/photos.js"),
        web("screens/photos/viewer.js"),
        web("screens/photos/editor.js"),
        web("screens/movies/movies.js"),
    ]
    .join("\n");
    // a mark is `dataset: { monty: "id" }` or `x.dataset.monty = "id"`
    let mut marked: Vec<String> = screens.split("monty: \"").skip(1).chain(screens.split("dataset.monty = \"").skip(1)).map(|p| p.split('"').next().unwrap().to_string()).collect();
    marked.sort();
    marked.dedup();
    let mut published: Vec<String> = three().iter().flat_map(|m| m.controls.iter().map(|c| c.id.clone())).collect();
    published.sort();
    assert_eq!(marked, published);
}

/// Files' search is the header's: the frame hands it the screen's mark
#[test]
fn the_header_takes_the_marks_of_a_screens_search() {
    assert!(web("app.js").contains("monty: screen.monty"));
    assert!(web("kit/header.js").contains("this.opt(\"monty\")"));
}

/// The sidebar lets a section carry its control id, and Movies opens the tab it is told
#[test]
fn the_kit_and_movies_take_the_marks_and_the_tab() {
    assert!(web("kit/sidenav.js").contains("t.monty"));
    assert!(web("screens/movies/movies.js").contains("p?.tab"));
    assert!(web("screens/movies/movies.js").contains("p?.title"), "movies/title opens a title");
}

#[test]
fn every_place_has_a_route_and_only_the_items_that_fit() {
    for m in three() {
        for p in &m.places {
            let it = match p.id.as_str() {
                "files.folder" => Some("files:folder:Taxes/2026"),
                "files.file" => Some("files:file:Taxes/a.pdf"),
                "photos.album" => Some("photos:album:alb1"),
                "movies.title" => Some("movies:title:f1"),
                _ => None,
            };
            assert!(open_place(&p.id, it).is_ok(), "{}", p.id);
            if !p.params.is_empty() {
                assert!(open_place(&p.id, None).is_err(), "{} opens with no item", p.id);
                assert!(open_place(&p.id, Some("movies:title:f1")).is_err() || p.id == "movies.title", "{} takes another app's item", p.id);
            }
        }
    }
}
