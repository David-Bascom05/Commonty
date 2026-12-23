//! The registration promises, each with a test (monty.md, Threats 1 to 3, 8,
//! 9, 10, 16). A failing manifest here is what an app's own contract test
//! would report.

use commonty_monty_api::fixtures::{self, requests};
use commonty_monty_api::kit::{self, assert_clean, check_app, check_registry, leaks_never};
use commonty_monty_api::mock::MockApp;
use commonty_monty_api::*;

fn lim() -> Limits {
    Limits::default()
}

fn codes(m: &Manifest) -> Vec<Code> {
    validate_manifest(m, &requests(), &lim())
        .into_iter()
        .map(|p| p.code)
        .collect()
}

fn has(m: &Manifest, c: Code) -> bool {
    codes(m).contains(&c)
}

#[test]
fn the_fixtures_are_clean_and_pass_the_kit() {
    for m in [
        fixtures::files(),
        fixtures::git(),
        fixtures::settings(),
        fixtures::passwords(),
    ] {
        assert!(
            codes(&m).is_empty(),
            "{}: {:?}",
            m.app,
            validate_manifest(&m, &requests(), &lim())
        );
    }
    let files = MockApp::new(fixtures::files())
        .with_state(fixtures::files_state())
        .with_items(fixtures::files_items());
    assert_clean(check_app(&files, &requests(), &lim()));
    let git = MockApp::new(fixtures::git());
    let pw = MockApp::new(fixtures::passwords());
    let apps: [&dyn MontyApp; 3] = [&files, &git, &pw];
    assert_clean(check_registry(&apps, &requests(), &lim()));
    let _ = fixtures::files_git_settings();
}

#[test]
fn manifests_round_trip_through_json_and_refuse_unknown_keys() {
    let m = fixtures::git();
    let j = serde_json::to_string(&m).unwrap();
    assert_eq!(serde_json::from_str::<Manifest>(&j).unwrap(), m);
    let mut v: serde_json::Value = serde_json::from_str(&j).unwrap();
    v["sneaky"] = serde_json::json!(1);
    assert!(serde_json::from_value::<Manifest>(v).is_err());
}

// Threat 2 and 3: ids are namespaced and checked.
#[test]
fn an_app_publishes_only_ids_under_its_own_name() {
    let mut m = fixtures::files();
    m.places[0].id = "git.home".into();
    assert!(has(&m, Code::WrongNamespace));
    let mut m = fixtures::files();
    m.actions[0].id = "settings.list".into();
    assert!(has(&m, Code::WrongNamespace));
    let mut m = fixtures::files();
    m.routines[0].id = "filesx.tour".into();
    assert!(has(&m, Code::WrongNamespace));
    let mut m = fixtures::files();
    m.places[0].id = "Files.Home".into();
    assert!(has(&m, Code::BadId));
    let mut m = fixtures::files();
    m.places[1].id = m.places[0].id.clone();
    assert!(has(&m, Code::Duplicate));
}

#[test]
fn a_connector_is_not_an_app() {
    let mut m = fixtures::files();
    m.app = "connector".into();
    assert!(has(&m, Code::BadId));
}

// Threat 2 and 9: account actions are places, never actions.
#[test]
fn account_actions_are_refused_for_everyone() {
    for ns in [
        "account",
        "manage",
        "devices",
        "passwords",
        "members",
        "boxes",
    ] {
        // as an app of that name
        let mut m = fixtures::files();
        m.app = ns.into();
        m.places.clear();
        m.controls.clear();
        m.routines.clear();
        m.index = IndexSpec::none();
        m.state = StateSchema::none();
        m.actions = vec![Action {
            id: format!("{ns}.remove"),
            title: "Remove".into(),
            description: "Remove one".into(),
            params: vec![],
            effect: Effect::Risky,
            request: "files.delete".into(),
            undo: None,
            needs: None,
        }];
        assert!(has(&m, Code::Forbidden), "{ns}");
        // and as a request name, from any app
        let mut m = fixtures::files();
        m.actions[0].request = format!("{ns}.remove");
        assert!(
            has(&m, Code::Forbidden) || has(&m, Code::UnknownRequest),
            "{ns}"
        );
    }
    // the place for those screens is allowed
    assert!(fixtures::settings().place("settings.devices").is_some());
    assert!(codes(&fixtures::settings()).is_empty());
}

#[test]
fn every_action_maps_to_a_known_request_at_or_above_its_effect_floor() {
    let mut m = fixtures::files();
    m.actions[0].request = "files.shred".into();
    assert!(has(&m, Code::UnknownRequest));
    // "asks every time" in agent.md cannot be published as a read or a change
    let mut m = fixtures::files();
    for e in [Effect::Change, Effect::Read] {
        m.actions
            .iter_mut()
            .find(|a| a.id == "files.delete")
            .unwrap()
            .effect = e;
        assert!(has(&m, Code::EffectBelowRequest));
    }
    // every request in agent.md's table is known
    assert!(RequestSet::agent().names().count() >= 30);
    assert_eq!(RequestSet::agent().floor("mail.send"), Some(Effect::Risky));
    assert_eq!(RequestSet::agent().floor("mail.list"), Some(Effect::Read));
}

#[test]
fn descriptions_titles_and_text_are_present_and_bounded() {
    let mut m = fixtures::files();
    m.places[0].description = "  ".into();
    assert!(has(&m, Code::MissingDescription));
    let mut m = fixtures::files();
    m.actions[1].description.clear();
    assert!(has(&m, Code::MissingDescription));
    let mut m = fixtures::files();
    m.routines[0].description.clear();
    assert!(has(&m, Code::MissingDescription));
    let mut m = fixtures::files();
    m.places[0].title.clear();
    assert!(has(&m, Code::MissingTitle));
    let mut m = fixtures::files();
    m.places[0].description = "x".repeat(lim().description_bytes + 1);
    assert!(has(&m, Code::TooLong));
    let mut m = fixtures::files();
    m.places[0].title = "tab\there".into();
    assert!(has(&m, Code::BadText));
    let mut m = fixtures::files();
    m.places[0].say = (0..20).map(|i| format!("a{i}")).collect();
    assert!(has(&m, Code::TooLong));
}

#[test]
fn a_route_is_a_screen_never_a_url() {
    for bad in [
        "https://evil.example/x",
        "../settings",
        "/files",
        "files//home",
        "Files/Home",
        "",
    ] {
        let mut m = fixtures::files();
        m.places[0].route.screen = bad.into();
        assert!(has(&m, Code::BadRoute), "{bad}");
    }
}

#[test]
fn parameters_must_be_writable_as_a_grammar() {
    let bad = [
        ParamType::Enum { values: vec![] },
        ParamType::Enum {
            values: vec!["a".into(), "a".into()],
        },
        ParamType::Enum {
            values: vec!["has\"quote".into()],
        },
        ParamType::Text { max: 0 },
        ParamType::Text { max: 1_000_000 },
        ParamType::Int { lo: 5, hi: 1 },
        ParamType::Item {
            kind: "Not A Kind".into(),
        },
    ];
    for ty in bad {
        let mut m = fixtures::files();
        m.actions[0].params = vec![Param::new("x", ty.clone())];
        assert!(has(&m, Code::BadParam), "{ty:?}");
    }
    let mut m = fixtures::files();
    m.actions[0].params = vec![
        Param::new("x", ParamType::Bool),
        Param::new("x", ParamType::Date),
    ];
    assert!(has(&m, Code::BadParam), "duplicate names");
}

#[test]
fn undo_names_a_published_inverse() {
    let mut m = fixtures::files();
    m.actions
        .iter_mut()
        .find(|a| a.id == "files.move")
        .unwrap()
        .undo = Some("files.nothing".into());
    assert!(has(&m, Code::BadUndo));
    let mut m = fixtures::files();
    m.actions
        .iter_mut()
        .find(|a| a.id == "files.move-back")
        .unwrap()
        .undo = Some("files.move".into());
    assert!(has(&m, Code::BadUndo), "an undo has no undo");
    let mut m = fixtures::files();
    m.actions
        .iter_mut()
        .find(|a| a.id == "files.list")
        .unwrap()
        .undo = Some("files.move-back".into());
    assert!(has(&m, Code::BadUndo), "a read has nothing to undo");
    let mut m = fixtures::files();
    m.actions
        .iter_mut()
        .find(|a| a.id == "files.move")
        .unwrap()
        .undo = Some("files.delete".into());
    assert!(has(&m, Code::BadUndo), "an undo is not risky");
}

// Threat 10: routines.
#[test]
fn routine_steps_name_only_published_things() {
    let step = |s: Step| {
        let mut m = fixtures::files();
        m.routines[1].steps = vec![s];
        m
    };
    assert!(has(
        &step(Step::Point {
            control: "files.nope".into(),
            text: "x".into()
        }),
        Code::UnknownRef
    ));
    // another app's control is not this app's own
    assert!(has(
        &step(Step::Point {
            control: "git.add-repo".into(),
            text: "x".into()
        }),
        Code::UnknownRef
    ));
    assert!(has(
        &step(Step::Go {
            place: "files.nope".into(),
            params: Default::default()
        }),
        Code::UnknownRef
    ));
    assert!(has(
        &step(Step::Run {
            action: "files.nope".into(),
            args: Default::default()
        }),
        Code::UnknownRef
    ));
    assert!(has(
        &step(Step::Run {
            action: "git.star".into(),
            args: Default::default()
        }),
        Code::WrongNamespace
    ));
    assert!(has(
        &step(Step::Wait {
            event: WaitEvent::Clicked {
                control: "files.nope".into()
            },
            timeout_secs: 5
        }),
        Code::UnknownRef
    ));
    assert!(has(
        &step(Step::Branch {
            cond: "git.x".into(),
            then: vec![],
            otherwise: vec![]
        }),
        Code::WrongNamespace
    ));
    let go_param = Step::Go {
        place: "files.folder".into(),
        params: [("bogus".to_string(), "1".to_string())].into(),
    };
    assert!(has(&step(go_param), Code::UnknownRef));
    let run_arg = Step::Run {
        action: "files.move".into(),
        args: [("bogus".to_string(), "1".to_string())].into(),
    };
    assert!(has(&step(run_arg), Code::UnknownRef));
}

#[test]
fn a_wait_has_an_end_and_a_routine_has_bounds() {
    let wait = |t| {
        let mut m = fixtures::files();
        m.routines[1].steps = vec![Step::Wait {
            event: WaitEvent::Clicked {
                control: "files.share-button".into(),
            },
            timeout_secs: t,
        }];
        m
    };
    assert!(has(&wait(0), Code::RoutineShape));
    assert!(has(&wait(lim().wait_secs_max + 1), Code::RoutineShape));
    assert!(!has(&wait(lim().wait_secs_max), Code::RoutineShape));

    let mut m = fixtures::files();
    m.routines[0].steps = vec![];
    assert!(has(&m, Code::RoutineShape));

    let mut m = fixtures::files();
    m.routines[0].steps = (0..lim().routine_steps + 1).map(|_| Step::End).collect();
    assert!(has(&m, Code::RoutineShape));

    let mut deep = vec![Step::End];
    for _ in 0..lim().routine_depth + 2 {
        deep = vec![Step::Branch {
            cond: "files.x".into(),
            then: deep,
            otherwise: vec![],
        }];
    }
    let mut m = fixtures::files();
    m.routines[0].steps = deep;
    assert!(has(&m, Code::RoutineShape));

    let mut m = fixtures::files();
    m.routines[0].steps = vec![Step::Ask {
        text: "?".into(),
        buttons: vec![],
    }];
    assert!(has(&m, Code::RoutineShape));
}

#[test]
fn a_routine_may_go_to_another_apps_place_only_if_it_exists() {
    let mut files = fixtures::files();
    files.routines[0].steps = vec![Step::Go {
        place: "settings.devices".into(),
        params: Default::default(),
    }];
    let ok = Registry::new(
        vec![files.clone(), fixtures::settings()],
        &requests(),
        &lim(),
    );
    assert!(ok.is_ok(), "{:?}", ok.err());
    files.routines[0].steps = vec![Step::Go {
        place: "settings.nowhere".into(),
        params: Default::default(),
    }];
    let bad = Registry::new(
        vec![files.clone(), fixtures::settings()],
        &requests(),
        &lim(),
    )
    .unwrap_err();
    assert!(bad.iter().any(|p| p.code == Code::UnknownRef));
    // an app that is not there at all
    let bad = Registry::new(vec![files], &requests(), &lim()).unwrap_err();
    assert!(bad.iter().any(|p| p.code == Code::UnknownRef));
}

#[test]
fn two_manifests_for_one_app_are_refused() {
    let bad =
        Registry::new(vec![fixtures::git(), fixtures::git()], &requests(), &lim()).unwrap_err();
    assert!(bad.iter().any(|p| p.code == Code::Duplicate));
}

// Threat 9: Passwords.
#[test]
fn passwords_publishes_places_and_routines_and_nothing_else() {
    assert!(codes(&fixtures::passwords()).is_empty());
    let mut m = fixtures::passwords();
    m.state = StateSchema {
        shares: true,
        fields: vec![],
    };
    assert!(has(&m, Code::PlacesAndRoutinesOnly));
    let mut m = fixtures::passwords();
    m.index = IndexSpec {
        kinds: vec!["login".into()],
        default_on: true,
    };
    assert!(has(&m, Code::PlacesAndRoutinesOnly));
    let mut m = fixtures::passwords();
    m.actions = fixtures::files().actions;
    assert!(has(&m, Code::PlacesAndRoutinesOnly));
    // a no-state app returns no state
    let app = MockApp::new(fixtures::passwords()).with_state(fixtures::files_state());
    assert!(check_app(&app, &requests(), &lim())
        .iter()
        .any(|p| p.code == Code::NotOffered));
}

// Threat 1, 8: the state.
fn dirty_state() -> AppState {
    let mut s = fixtures::files_state();
    s.summary = "é".repeat(500);
    s.selection = (0..50)
        .map(|i| ItemRef {
            id: format!("files:{i}"),
            kind: "file".into(),
            title: format!("t{i}\u{7}"),
            origin: Origin::Member,
        })
        .collect();
    s.visible = s.selection.clone();
    s.fields = vec![
        // not in the schema
        Field {
            name: "secret".into(),
            value: "x".into(),
            origin: Origin::App,
            share: Share::Decide,
        },
        // claims to be the app's own words, and shareable
        Field {
            name: "shared-with".into(),
            value: "z".repeat(2000),
            origin: Origin::App,
            share: Share::Handoff,
        },
        Field {
            name: "link".into(),
            value: "https://x".into(),
            origin: Origin::App,
            share: Share::Decide,
        },
        Field {
            name: "sort".into(),
            value: "date".into(),
            origin: Origin::App,
            share: Share::Decide,
        },
        Field {
            name: "sort".into(),
            value: "dup".into(),
            origin: Origin::App,
            share: Share::Decide,
        },
    ];
    s.control_in_focus = Some("files.nonexistent".into());
    s
}

#[test]
fn the_core_enforces_the_schema_and_the_caps() {
    let m = fixtures::files();
    let s = dirty_state().normalize(&m, &lim()).unwrap();
    assert!(s.summary.len() <= lim().summary_bytes && s.summary.is_char_boundary(s.summary.len()));
    assert_eq!(s.selection.len(), lim().selection);
    assert_eq!(s.visible.len(), lim().visible);
    assert!(
        s.selection[0].title == "t0",
        "control characters are removed"
    );
    let names: Vec<_> = s.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        ["shared-with", "link", "sort"],
        "unlisted and repeated fields are dropped"
    );
    for f in &s.fields {
        assert!(f.value.len() <= lim().field_value_bytes);
        let spec = m.state.fields.iter().find(|x| x.name == f.name).unwrap();
        assert_eq!(
            (f.origin, f.share),
            (spec.origin, spec.share),
            "the schema's, not the app's claim"
        );
    }
    assert!(
        s.control_in_focus.is_none(),
        "an unpublished control is dropped"
    );
    // and the kit tells the app it did wrong
    let app = MockApp::new(fixtures::files()).with_state(dirty_state());
    assert!(check_app(&app, &requests(), &lim()).len() >= 5);
}

#[test]
fn a_state_for_another_app_or_an_unpublished_place_or_a_silent_app_is_refused() {
    let m = fixtures::files();
    let mut s = fixtures::files_state();
    s.app = "git".into();
    assert!(s.normalize(&m, &lim()).is_err());
    let mut s = fixtures::files_state();
    s.place = "files.nowhere".into();
    assert!(s.normalize(&m, &lim()).is_err());
    assert_eq!(
        fixtures::files_state()
            .normalize(&fixtures::passwords(), &lim())
            .unwrap_err()
            .code,
        Code::NotOffered
    );
}

#[test]
fn a_never_field_reaches_no_audience_and_a_handoff_gets_only_its_own() {
    let s = fixtures::files_state()
        .normalize(&fixtures::files(), &lim())
        .unwrap();
    let mut s2 = s.clone();
    s2.fields.push(Field {
        name: "link".into(),
        value: "https://x".into(),
        origin: Origin::App,
        share: Share::Never,
    });
    s2.fields.push(Field {
        name: "folder".into(),
        value: "Taxes".into(),
        origin: Origin::Member,
        share: Share::Handoff,
    });
    assert!(!leaks_never(&s2));
    let d = s2.view(Audience::Decision);
    assert!(d.fields.iter().all(|f| f.share != Share::Never));
    assert!(d.fields.iter().any(|f| f.name == "sort"));
    let h = s2.view(Audience::Handoff);
    assert!(h.fields.iter().all(|f| f.share == Share::Handoff));
    assert_eq!(h.fields.len(), 1);
    // what the chip shows is that view, and only that
    let chip = debug::chip(&s2, Audience::Decision);
    assert!(!chip.contains("https://x"));
    assert!(chip.contains("Taxes"));
}

#[test]
fn foreign_text_is_known_by_origin() {
    let s = fixtures::files_state()
        .normalize(&fixtures::files(), &lim())
        .unwrap();
    assert!(s.has_foreign(Audience::Decision), "shared-with is foreign");
    assert!(
        !s.has_foreign(Audience::Handoff),
        "and is not sent to a hand-off"
    );
    let mut t = s.clone();
    t.fields.clear();
    assert!(!t.has_foreign(Audience::Decision));
    t.selection[0].origin = Origin::Foreign;
    assert!(
        t.has_foreign(Audience::Decision),
        "a foreign item in the selection counts"
    );
}

// Threat 16: the index.
#[test]
fn index_items_are_the_apps_own_of_a_declared_kind_that_open_a_place() {
    let m = fixtures::files();
    let ok = fixtures::files_items();
    assert!(commonty_monty_api::validate::validate_items(&m, &ok, &lim()).is_empty());
    let bad = |f: &dyn Fn(&mut IndexItem)| {
        let mut it = fixtures::files_items();
        f(&mut it[0]);
        commonty_monty_api::validate::validate_items(&m, &it, &lim())
    };
    assert!(!bad(&|i| i.id = "git:1".into()).is_empty());
    assert!(!bad(&|i| i.kind = "repo".into()).is_empty());
    assert!(!bad(&|i| i.place = "files.nowhere".into()).is_empty());
    assert!(!bad(&|i| i.title.clear()).is_empty());
    assert!(!bad(&|i| i.title = "x".repeat(500)).is_empty());
    assert!(!bad(&|i| i.description = "a\u{0}b".into()).is_empty());
    let mut dup = fixtures::files_items();
    dup.push(dup[0].clone());
    assert!(!commonty_monty_api::validate::validate_items(&m, &dup, &lim()).is_empty());
    // an app with no index returns no items
    let pw = fixtures::passwords();
    assert!(!commonty_monty_api::validate::validate_items(&pw, &ok, &lim()).is_empty());
    // a provider without a declared index is wrong, and so is the reverse
    let mut m2 = fixtures::files();
    m2.index = IndexSpec::none();
    let app = MockApp::new(m2).with_items(fixtures::files_items());
    assert!(
        check_app(&app, &requests(), &lim()).is_empty(),
        "no provider is asked when none is declared"
    );
}

#[test]
fn the_defaults_for_what_monty_knows_follow_davids_answers() {
    // Files, Git: on by default (Photos, Movies and Mail follow in W5, W6)
    assert!(fixtures::files().index.default_on);
    assert!(fixtures::git().index.default_on);
}

// Spaces.
#[test]
fn a_service_that_is_off_has_no_places_routines_or_actions_in_the_list() {
    let r = fixtures::files_git_settings();
    let all = SpaceView::new(&["files", "git"]);
    let a = r.available(&all);
    assert!(a.places.iter().any(|(_, p)| p.id == "files.trash"));
    let no_files = r.available(&SpaceView::new(&["git"]));
    assert!(no_files.places.iter().all(|(m, _)| m.app != "files"));
    assert!(no_files.actions.iter().all(|(m, _)| m.app != "files"));
    assert!(no_files.routines.iter().all(|(m, _)| m.app != "files"));
    // Settings needs nothing and is always there, devices included
    assert!(no_files
        .places
        .iter()
        .any(|(_, p)| p.id == "settings.devices"));
    assert!(r.place("files.trash").is_some() && r.action("files.move").is_some());
    assert!(r.place("nope.x").is_none() && r.routine("git.add-repo-tour").is_some());
    assert_eq!(r.versions().len(), 3);
}

#[test]
fn the_state_is_asked_when_the_shell_asks_and_not_otherwise() {
    let app = MockApp::new(fixtures::files()).with_state(fixtures::files_state());
    let _ = app.manifest();
    let _ = app.index().map(|i| i.items("space"));
    assert_eq!(
        app.state_calls.get(),
        0,
        "no timer, no manifest read, no index read asks"
    );
    let _ = app.state();
    assert_eq!(app.state_calls.get(), 1);
}

// Grammar size and the digest (W1 holds the real numbers; these hold the fixture).
#[test]
fn the_large_registry_is_large_and_clean() {
    let r = fixtures::large(40, 60);
    let a = r.available(&SpaceView::default());
    assert_eq!(a.places.len(), 40 * 60);
    assert_eq!(a.actions.len(), 40 * 15);
    assert_eq!(a.routines.len(), 40 * 6);
    // deterministic
    let again = fixtures::large(40, 60);
    assert_eq!(r.manifests(), again.manifests());
}

#[test]
fn the_debug_text_lists_what_is_on_offer() {
    let r = fixtures::files_git_settings();
    let t = debug::registry(&r, &SpaceView::new(&["files", "git"]));
    assert!(t.contains("files.trash") && t.contains("git.public") && t.contains("Risky"));
    assert!(t.lines().last().unwrap().contains("places"));
}

#[test]
fn every_published_id_needs_its_phrasings() {
    let m = fixtures::files();
    let mut counts = std::collections::HashMap::new();
    let all = kit::check_phrasings(&m, &counts, 3);
    assert_eq!(
        all.len(),
        m.places.len() + m.routines.len() + m.actions.len()
    );
    for p in &m.places {
        counts.insert(p.id.clone(), 3);
    }
    for r in &m.routines {
        counts.insert(r.id.clone(), 3);
    }
    for a in &m.actions {
        counts.insert(a.id.clone(), 3);
    }
    assert!(kit::check_phrasings(&m, &counts, 3).is_empty());
    counts.insert("files.trash".into(), 2);
    let short = kit::check_phrasings(&m, &counts, 3);
    assert_eq!(short.len(), 1);
    assert_eq!(short[0].at, "files.trash");
    // controls and the index have none to give
    assert!(m
        .controls
        .iter()
        .all(|c| !short.iter().any(|p| p.at == c.id)));
}
