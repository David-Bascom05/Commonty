use commonty_monty_api::{fixtures, Manifest};
use commonty_monty_docs::coverage::{check, Gap};
use commonty_monty_docs::page::parse_page;
use commonty_monty_docs::Bundle;

fn bundle(pages: &[(&str, &str)]) -> Bundle {
    let ps = pages
        .iter()
        .map(|(id, header)| parse_page(id, &format!("---\nhelp: true\n{header}\n---\n# T\ntext\n"), false).unwrap().unwrap())
        .collect();
    Bundle::from_pages("1", ps, 1200).unwrap()
}

fn manifests() -> Vec<Manifest> {
    fixtures::files_git_settings().manifests().to_vec()
}

#[test]
fn a_routine_or_required_place_no_page_covers_is_a_gap() {
    let ms = manifests();
    let routine = ms.iter().flat_map(|m| m.routines.iter()).next().expect("the fixtures have a routine").id.clone();
    let place = ms.iter().flat_map(|m| m.places.iter()).find(|p| p.id.starts_with("settings.")).expect("a settings place").id.clone();
    let gaps = check(&bundle(&[("one", "title: One")]), &ms, &["settings."]);
    assert!(gaps.contains(&Gap::Undocumented { id: routine.clone() }));
    assert!(gaps.contains(&Gap::Undocumented { id: place.clone() }));

    let covers = format!("covers: {routine}, {place}");
    let gaps = check(&bundle(&[("one", &covers)]), &ms, &["settings."]);
    assert!(!gaps.contains(&Gap::Undocumented { id: routine }));
    assert!(!gaps.contains(&Gap::Undocumented { id: place }));
}

#[test]
fn a_page_that_covers_or_starts_something_nobody_publishes_is_stale() {
    let ms = manifests();
    let gaps = check(&bundle(&[("old", "covers: settings.gone\nroutine: files.no-such-tour")]), &ms, &[]);
    assert!(gaps.contains(&Gap::Stale { page: "old".into(), id: "settings.gone".into() }));
    assert!(gaps.contains(&Gap::Stale { page: "old".into(), id: "files.no-such-tour".into() }));
}

#[test]
fn nothing_published_and_nothing_claimed_is_clean() {
    assert!(check(&bundle(&[("one", "title: One")]), &[], &["settings."]).is_empty());
}
