//! W9's contract test: the rules monty.md's Registration section sets for every
//! manifest (namespacing, forbidden ids, descriptions, steps name published
//! controls and places), plus W9's own: account things are places only, and
//! every id has its phrasings.

use commonty_monty_w9::phrases::PHRASES;
use commonty_monty_w9::*;
use std::collections::HashSet;

fn ids(m: &stand_in::Manifest) -> Vec<&'static str> {
    m.places.iter().map(|p| p.id)
        .chain(m.actions.iter().map(|a| a.id))
        .chain(m.routines.iter().map(|r| r.id))
        .chain(m.controls.iter().map(|c| c.id))
        .collect()
}

#[test]
fn ids_are_namespaced_and_unique() {
    let mut seen = HashSet::new();
    for m in all() {
        for id in ids(&m) {
            assert!(id.starts_with(&format!("{}.", m.app)), "{id} is outside {}", m.app);
            assert!(seen.insert(id), "{id} published twice");
        }
    }
}

#[test]
fn everything_has_a_description() {
    for m in all() {
        for p in &m.places {
            assert!(!p.title.is_empty() && !p.description.is_empty(), "{}", p.id);
        }
        for a in &m.actions {
            assert!(!a.title.is_empty() && !a.description.is_empty(), "{}", a.id);
        }
        for r in &m.routines {
            assert!(!r.title.is_empty() && !r.description.is_empty() && !r.steps.is_empty(), "{}", r.id);
        }
    }
}

#[test]
fn account_things_are_places_only() {
    for m in all() {
        for a in &m.actions {
            for f in FORBIDDEN_ACTION_PREFIXES {
                assert!(!a.id.starts_with(f), "{} is an account action", a.id);
            }
            // nothing here may name a request for devices, passkeys, boxes,
            // the PIN, the password, the recovery key, members or invites
            for bad in ["manage", "admin", "control", "account", "devices", "passkey", "recovery", "pin"] {
                assert!(!a.request.starts_with(bad), "{} asks {}", a.id, a.request);
            }
        }
    }
    // Devices publishes no action at all
    assert!(devices().actions.is_empty());
}

#[test]
fn actions_map_to_a_listed_request_or_one_to_agree() {
    for m in all() {
        for a in &m.actions {
            assert!(
                AGENT_REQUESTS.contains(&a.request) || REQUESTS_TO_AGREE.contains(&a.request),
                "{}: request {} is in neither list", a.id, a.request
            );
        }
    }
    // every request to agree is used (the list names no stale ones)
    for r in REQUESTS_TO_AGREE {
        assert!(all().iter().any(|m| m.actions.iter().any(|a| a.request == *r)));
    }
}

#[test]
fn routines_name_published_places_and_controls() {
    let ms = all();
    let places: HashSet<_> = ms.iter().flat_map(|m| m.places.iter().map(|p| p.id)).collect();
    let controls: HashSet<_> = ms.iter().flat_map(|m| m.controls.iter().map(|c| c.id)).collect();
    for m in &ms {
        for c in &m.controls {
            assert!(places.contains(c.place), "control {} is on unknown place {}", c.id, c.place);
        }
        for r in &m.routines {
            for s in &r.steps {
                match s {
                    stand_in::Step::Go(p) => assert!(places.contains(p), "{}: place {p}", r.id),
                    stand_in::Step::Point { control, .. } => assert!(controls.contains(control), "{}: control {control}", r.id),
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn routes_name_screens_the_window_has() {
    fn walk(d: &std::path::Path, out: &mut String) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() { walk(&p, out) } else if p.extension().is_some_and(|x| x == "js") && !p.to_string_lossy().contains("vendor") {
                out.push_str(&std::fs::read_to_string(p).unwrap());
            }
        }
    }
    let mut app = String::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../app/web"), &mut app);
    for m in all() {
        for p in &m.places {
            let s = p.route.screen;
            if PENDING_SCREENS.contains(&s) { continue; }
            // a screen is a key of the window's table or one of the photos/etc tables
            let known = app.contains(&format!("{s}:")) || app.contains(&format!("{s},")) || app.contains(&format!("\"{s}\""));
            assert!(known, "{}: no screen {s}", p.id);
            if let Some(t) = p.route.tab {
                assert!(app.contains(&format!("key: \"{t}\"")), "{}: no settings tab {t}", p.id);
            }
        }
    }
}

#[test]
fn every_id_has_at_least_three_phrasings() {
    let published: HashSet<_> = all().iter().flat_map(|m| {
        m.places.iter().map(|p| p.id).chain(m.actions.iter().map(|a| a.id)).chain(m.routines.iter().map(|r| r.id)).collect::<Vec<_>>()
    }).collect();
    let phrased: HashSet<_> = PHRASES.iter().map(|(id, _)| *id).collect();
    assert_eq!(published, phrased, "ids without phrasings, or phrasings for unknown ids");
    for (id, ps) in PHRASES {
        assert!(ps.len() >= 3, "{id}");
        assert_eq!(ps.iter().collect::<HashSet<_>>().len(), ps.len(), "{id} repeats a phrasing");
    }
}
