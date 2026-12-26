//! The whole registry (monty.md, Registration; the guide in every app): the
//! manifests of every workstream, together, in one registry.

use commonty_monty_all::*;
use commonty_monty_api::*;

#[test]
fn every_manifest_together_is_one_clean_registry() {
    let r = registry().unwrap_or_else(|p| panic!("{}", p.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n")));
    let apps: Vec<&str> = r.manifests().iter().map(|m| m.app.as_str()).collect();
    for a in PRESENT.iter().filter(|a| **a != "help") {
        assert!(apps.contains(a), "{a} has no manifest");
    }
    for a in NOT_YET {
        assert!(apps.contains(a), "{a}'s manifest is built and tested");
    }
}

#[test]
fn apps_that_are_not_there_yet_stay_quiet() {
    // the app runs on `live()`: nothing of an absent app is in any list
    let r = live().unwrap_or_else(|p| panic!("{}", p.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n")));
    for app in NOT_YET {
        assert!(r.app(app).is_none(), "{app} is in the live registry");
    }
    let a = r.available(&space());
    for app in NOT_YET {
        assert!(a.places.iter().all(|(m, _)| m.app != *app), "{app} place listed");
        assert!(a.actions.iter().all(|(m, _)| m.app != *app), "{app} action listed");
        assert!(a.routines.iter().all(|(m, _)| m.app != *app), "{app} routine listed");
    }
    // while the full registry, with them, is valid and larger
    let full = registry().unwrap();
    let with = full.available(&SpaceView::new(&["dictation", "files"]));
    assert!(with.places.iter().any(|(m, _)| m.app == "dictation"), "the manifest works once its app is on");
}

#[test]
fn the_present_apps_offer_places_and_tours() {
    let r = live().unwrap();
    let a = r.available(&space());
    assert!(a.places.len() >= 20, "{} places", a.places.len());
    assert!(a.routines.len() >= 5, "{} routines", a.routines.len());
    for app in ["files", "mail", "git", "settings", "music", "pages", "projects"] {
        assert!(a.places.iter().any(|(m, _)| m.app == app), "{app} offers no place");
    }
}

#[test]
fn passwords_and_account_screens_publish_no_forbidden_action() {
    let r = registry().unwrap();
    for m in r.manifests() {
        for a in &m.actions {
            assert!(!ids::forbidden_action(&a.id) && !ids::forbidden_action(&a.request), "{}", a.id);
        }
    }
    let r = live().unwrap();
    // Passwords is on main: it is live, with places and routines only
    let pw = r.app("passwords").expect("Passwords is live");
    assert!(pw.actions.is_empty() && !pw.state.shares && !pw.index.offered());
}

#[test]
fn every_action_is_a_known_request() {
    let r = requests();
    for m in registry().unwrap().manifests() {
        for a in &m.actions {
            assert!(r.floor(&a.request).is_some(), "{} maps to unknown request {}", a.id, a.request);
        }
    }
}

#[test]
fn the_apps_registry_is_the_live_one_through_the_adapter() {
    // what app/tauri/src/monty.rs hands the decision: places, tours and
    // actions of the apps this build has, nothing of the absent ones
    let live = live().unwrap();
    let reg = commonty_monty::adapt::registry(&live.available(&space()));
    assert!(reg.places.iter().any(|p| p.id == "files.home" || p.id.starts_with("files.")));
    assert!(!reg.places.is_empty() && !reg.routines.is_empty());
    for app in NOT_YET {
        let pre = format!("{app}.");
        assert!(reg.places.iter().all(|p| !p.id.starts_with(&pre)));
        assert!(reg.routines.iter().all(|p| !p.id.starts_with(&pre)));
        assert!(reg.actions.iter().all(|p| !p.id.starts_with(&pre)));
    }
    let _again = reg.clone();
}

#[test]
fn a_screens_state_json_reads_into_the_decisions_state_and_never_fields_stay_out() {
    // what the window sends (the page's state as JSON, from W9's hook) is read
    // by the `monty` command as W1's AppState: same names, same enums
    let r = registry().unwrap();
    let m = r.app("settings").unwrap();
    let st = commonty_monty_w9::settings_state("settings.apps", &["games"]);
    let st = st.normalize(m, &Limits::default()).unwrap();
    let json = serde_json::to_value(&st).unwrap();
    let read: commonty_monty::types::AppState = serde_json::from_value(json).unwrap();
    assert_eq!(read.app, "settings");
    assert_eq!(read.place, "settings.apps");
    assert!(!read.fields.is_empty());
    // nothing marked never is in what is read for the decision
    for f in &st.view(Audience::Decision).fields {
        assert_ne!(f.share, Share::Never);
    }
}

#[test]
fn an_app_switched_off_in_settings_disappears_from_the_lists() {
    let r = live().unwrap();
    let all = r.available(&space());
    assert!(all.places.iter().any(|(m, _)| m.app == "games"));
    let off = r.available(&space_without(&["games", "files"]));
    for (m, _) in off.places.iter() {
        assert!(m.app != "games" && m.app != "files", "{} still listed", m.app);
    }
    assert!(off.actions.iter().all(|(m, _)| m.app != "files"));
    assert!(off.routines.iter().all(|(m, _)| m.app != "files"));
    // other apps stay, and a name that is not a service changes nothing
    assert!(off.places.iter().any(|(m, _)| m.app == "mail"));
    assert_eq!(r.available(&space_without(&["nonsense"])).places.len(), all.places.len());
    assert_eq!(r.available(&space_without::<&str>(&[])).places.len(), all.places.len());
}
