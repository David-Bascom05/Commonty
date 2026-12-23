//! W9's contract test: W2's kit over every manifest (namespacing, forbidden
//! ids, descriptions, steps name published controls and places, requests in
//! agent.md's list), plus W9's own: account things are places only, routes
//! name screens the window has, and every id has its phrasings.

use commonty_monty_w9::phrases::PHRASES;
use commonty_monty_w9::*;
use commonty_monty_api::{kit, Limits, MontyApp};
use std::collections::HashSet;

#[test]
fn monty_contract() {
    for app in all() {
        kit::assert_clean(kit::check_app(&app, &requests(), &Limits::default()));
    }
}

#[test]
fn registry_with_all_w9_apps_is_clean() {
    let apps = all();
    let refs: Vec<&dyn MontyApp> = apps.iter().map(|a| a as &dyn MontyApp).collect();
    // cross-app: other apps' places exist (the status routine goes to Backups,
    // Hardware and Network)
    kit::assert_clean(kit::check_registry(&refs, &requests(), &Limits::default()));
}

#[test]
fn account_things_are_places_only() {
    assert!(devices().actions.is_empty());
    for m in all().iter().map(|a| a.manifest()) {
        for a in &m.actions {
            for bad in ["manage", "admin", "control", "account", "devices", "passkey", "recovery", "pin", "passwords"] {
                assert!(!a.request.starts_with(bad) && !a.id.starts_with(&format!("{bad}.")), "{}", a.id);
            }
        }
    }
}

#[test]
fn the_only_request_to_agree_is_the_app_switch() {
    let std_set = commonty_monty_api::RequestSet::agent();
    let mut unlisted: Vec<String> = all()
        .iter()
        .flat_map(|a| a.manifest().actions)
        .filter(|a| std_set.floor(&a.request).is_none())
        .map(|a| a.request)
        .collect();
    unlisted.sort();
    assert_eq!(unlisted, ["settings.setApp"]);
}

#[test]
fn every_settings_place_has_its_tab_and_it_exists() {
    let js = window_js();
    for app in all() {
        for p in app.manifest().places {
            if p.route.screen == "settings" {
                let t = settings_tab(&p.id).unwrap_or_else(|| panic!("{} has no tab", p.id));
                assert!(js.contains(&format!("key: \"{t}\"")), "{}: no settings tab {t}", p.id);
            } else {
                assert!(settings_tab(&p.id).is_none(), "{}", p.id);
            }
        }
    }
}

fn window_js() -> String {
    fn walk(d: &std::path::Path, out: &mut String) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out)
            } else if p.extension().is_some_and(|x| x == "js") && !p.to_string_lossy().contains("vendor") {
                out.push_str(&std::fs::read_to_string(p).unwrap());
            }
        }
    }
    // the window's files: under Cargo, beside this crate; under Nix the
    // package gives their store path (core/monty/w9/package.nix)
    let web = std::env::var("COMMONTY_WINDOW")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../app/web"));
    let mut js = String::new();
    walk(&web, &mut js);
    assert!(!js.is_empty(), "no window files at {}", web.display());
    js
}

#[test]
fn routes_name_screens_the_window_has() {
    let js = window_js();
    for app in all() {
        for p in app.manifest().places {
            let s = &window_screen(&p.route.screen);
            if PENDING_SCREENS.contains(&s.as_str()) {
                continue;
            }
            let known = js.contains(&format!("{s}:")) || js.contains(&format!("{s},")) || js.contains(&format!("\"{s}\""));
            assert!(known, "{}: no screen {s}", p.id);
        }
    }
}

#[test]
fn every_id_has_at_least_five_phrasings() {
    let published: HashSet<String> = all()
        .iter()
        .flat_map(|a| {
            let m = a.manifest();
            m.places.iter().map(|p| p.id.clone())
                .chain(m.actions.iter().map(|a| a.id.clone()))
                .chain(m.routines.iter().map(|r| r.id.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    let phrased: HashSet<String> = PHRASES.iter().map(|(id, _)| id.to_string()).collect();
    assert_eq!(published, phrased, "ids without phrasings, or phrasings for unknown ids");
    for (id, ps) in PHRASES {
        assert!(ps.len() >= 5, "{id}");
        assert_eq!(ps.iter().collect::<HashSet<_>>().len(), ps.len(), "{id} repeats a phrasing");
    }
}

/// every control the manifests publish is marked `data-monty` in the window
#[test]
fn published_controls_are_marked_in_the_window() {
    let js = window_js();
    for app in all() {
        for c in app.manifest().controls {
            assert!(js.contains(&format!("monty: \"{}\"", c.id)), "{} is not marked in app/web", c.id);
        }
    }
}

#[test]
fn settings_and_home_state_fit_their_schema_and_say_nothing_of_the_account() {
    let lim = Limits::default();
    let s = W9App::new(settings()).with_state(settings_state("settings.apps", &["games", "sites"]));
    kit::assert_clean(kit::check_app(&s, &requests(), &lim));
    let h = W9App::new(home()).with_state(home_state("home.start", &[]));
    kit::assert_clean(kit::check_app(&h, &requests(), &lim));
    let st = s.state().unwrap();
    assert!(st.summary.contains("Apps") && st.summary.contains("games, sites"));
    // no field outside the two the schema lists, and no selection
    assert!(st.fields.iter().all(|f| f.name == "page" || f.name == "apps-off"));
    assert!(st.selection.is_empty() && st.visible.is_empty());
    // an app that shares no state returns none
    assert!(W9App::new(devices()).state().is_none());
}

#[test]
fn a_state_for_an_unknown_place_is_refused() {
    let lim = Limits::default();
    let bad = W9App::new(settings()).with_state(settings_state("settings.nowhere", &[]));
    assert!(!kit::check_app(&bad, &requests(), &lim).is_empty());
}

#[test]
fn the_written_evaluation_cases_are_the_phrasings() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("eval/w9.jsonl");
    if std::env::var("COMMONTY_WRITE_EVAL").is_ok() {
        std::fs::write(&path, commonty_monty_w9::phrases::eval_jsonl()).unwrap();
    }
    let written = std::fs::read_to_string(&path).expect("eval/w9.jsonl (COMMONTY_WRITE_EVAL=1 writes it)");
    assert_eq!(written, commonty_monty_w9::phrases::eval_jsonl(), "eval/w9.jsonl is out of date");
    for line in written.lines() {
        // each case is a JSON object with the fields W3's format needs
        assert!(line.starts_with('{') && line.ends_with('}') && line.contains("\"expect\":"), "{line}");
    }
}

/// the window's table of places (app/web/screens/monty-w9.js) is the manifests'
/// routes: the same places, the same screens and tabs
#[test]
fn the_windows_table_of_places_is_the_manifests() {
    let path = std::env::var("COMMONTY_WINDOW")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../app/web"))
        .join("screens/monty-w9.js");
    let js = std::fs::read_to_string(path).unwrap();
    let mut table = std::collections::BTreeMap::new();
    for line in js.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix('"') {
            if let Some((id, tail)) = rest.split_once("\": [\"") {
                let (screen, tab) = tail.split_once("\", ").unwrap();
                let tab = tab.trim_end_matches("],").trim_end_matches(']').trim_matches('"');
                table.insert(id.to_string(), (screen.to_string(), tab.to_string()));
            }
        }
    }
    let mut want = std::collections::BTreeMap::new();
    for app in all() {
        for p in app.manifest().places {
            let screen = window_screen(&p.route.screen);
            if PENDING_SCREENS.contains(&screen.as_str()) {
                continue;
            }
            let tab = settings_tab(&p.id).map(str::to_string).unwrap_or_else(|| "null".into());
            want.insert(p.id.clone(), (screen, tab));
        }
    }
    assert_eq!(table, want);
}

/// the bundled "What's new" is for the version the app is, so a version bump
/// that forgets the notes fails here
#[test]
fn whats_new_names_the_apps_version() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let notes = std::fs::read_to_string(
        std::env::var("COMMONTY_WINDOW").map(std::path::PathBuf::from).unwrap_or_else(|_| root.join("app/web")).join("whatsnew.txt"),
    )
    .unwrap();
    let conf = std::fs::read_to_string(root.join("app/tauri/tauri.conf.json"));
    // under Nix only the window's files are there: the version check runs
    // under Cargo, and the notes are still required to name one
    let first = notes.lines().next().unwrap().trim();
    assert!(!first.is_empty() && first.chars().all(|c| c.is_ascii_digit() || c == '.'), "first line is a version: {first}");
    if let Ok(conf) = conf {
        assert!(conf.contains(&format!("\"version\": \"{first}\"")), "whatsnew.txt is for {first}, the app is not");
    }
}
