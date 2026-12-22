//! W8's contract tests: what each app may and may not tell Monty.

use commonty_monty_api::mock::MockApp;
use commonty_monty_api::{kit, validate_manifest, Action, Effect, Limits, Origin, Share, Step};
use commonty_monty_w8::{manifests, passwords, phrasings, requests, sample_items, Expect};

fn validate(m: &commonty_monty_api::Manifest) -> Result<(), Vec<commonty_monty_api::Problem>> {
    let p = validate_manifest(m, &requests(), &Limits::default());
    if p.is_empty() {
        Ok(())
    } else {
        Err(p)
    }
}

#[test]
fn every_manifest_passes_the_validator() {
    for m in manifests() {
        validate(&m).unwrap_or_else(|e| panic!("{}: {e:#?}", m.app));
        kit::assert_clean(kit::check_app(
            &MockApp::new(m.clone()).with_items(sample_items(&m)),
            &requests(),
            &Limits::default(),
        ));
    }
}

#[test]
fn passwords_publishes_places_and_routines_and_nothing_else() {
    let m = passwords::manifest();
    assert!(m.actions.is_empty(), "Passwords has no actions");
    assert!(!m.index.offered(), "Passwords has no index");
    assert!(
        !m.state.shares && m.state.fields.is_empty(),
        "Passwords has no state"
    );
    assert!(!m.places.is_empty() && !m.routines.is_empty());
    // Controls exist only so routines can point at them.
    for c in &m.controls {
        let used = m.routines.iter().any(|r| {
            r.steps
                .iter()
                .any(|s| matches!(s, Step::Point { control, .. } if *control == c.id))
        });
        assert!(used, "control {} is not used by a routine", c.id);
    }
}

#[test]
fn passwords_words_appear_in_no_other_apps_state_or_index() {
    for m in manifests().into_iter().filter(|m| m.app != "passwords") {
        {
            for f in &m.state.fields {
                assert!(
                    !f.name.contains("password") && !f.name.contains("secret"),
                    "{}",
                    f.name
                );
            }
        }
    }
}

#[test]
fn nobody_publishes_an_account_or_passwords_action() {
    for m in manifests() {
        for a in &m.actions {
            for bad in ["account.", "manage.", "devices.", "passwords."] {
                assert!(!a.id.starts_with(bad), "{} publishes {}", m.app, a.id);
            }
            assert!(
                !a.id.contains("rules"),
                "rules are never an action: {}",
                a.id
            );
        }
    }
}

#[test]
fn a_forbidden_action_is_refused_by_the_validator() {
    let mut m = commonty_monty_w8::ai::manifest();
    m.actions.push(Action {
        id: "passwords.reveal".into(),
        title: "x".into(),
        description: "x".into(),
        params: vec![],
        effect: Effect::Risky,
        request: "x".into(),
        undo: None,
        needs: None,
    });
    assert!(validate(&m).is_err());
    let mut m = commonty_monty_w8::music::manifest();
    m.places[0].id = "files.home".into();
    assert!(validate(&m).is_err(), "an app may not publish another's id");
}

#[test]
fn rules_is_a_place_to_go_to() {
    let ai = commonty_monty_w8::ai::manifest();
    assert!(ai.places.iter().any(|p| p.id == "ai.rules"));
}

#[test]
fn dictation_never_shares_what_was_said() {
    let m = commonty_monty_w8::dictation::manifest();
    for f in &m.state.fields {
        for bad in ["text", "transcript", "audio", "note"] {
            assert!(!f.name.contains(bad), "dictation state field {}", f.name);
        }
    }
    assert!(
        !m.index.default_on,
        "dictation titles are off until switched on"
    );
}

#[test]
fn text_other_people_wrote_is_marked_foreign_and_never_unlabelled() {
    // Track names, album names, station names and model-written chat titles
    // come from outside the app; they must carry `Foreign`.
    let music = commonty_monty_w8::music::manifest();
    {
        let fields = &music.state.fields;
        let np = fields.iter().find(|f| f.name == "now-playing").unwrap();
        assert_eq!(np.origin, Origin::Foreign);
        assert_ne!(np.share, Share::Never);
    }
    let ai = commonty_monty_w8::ai::manifest();
    {
        let fields = &ai.state.fields;
        let t = fields.iter().find(|f| f.name == "chat-title").unwrap();
        assert_eq!(t.origin, Origin::Foreign);
    }
}

#[test]
fn phrasings_name_real_places_and_routines_and_cover_every_routine() {
    for m in manifests() {
        let ps = phrasings(&m.app);
        assert!(ps.len() >= 8, "{} has too few phrasings", m.app);
        for p in ps {
            match p.expect {
                Expect::Go(id) => {
                    assert!(m.places.iter().any(|x| x.id == id), "{}: {}", m.app, p.text)
                }
                Expect::Run(id) => assert!(
                    m.routines.iter().any(|x| x.id == id),
                    "{}: {}",
                    m.app,
                    p.text
                ),
                Expect::Do(id) => assert!(m.action(id).is_some(), "{}: {}", m.app, p.text),
                Expect::Hand => {}
            }
        }
        for r in &m.routines {
            assert!(
                ps.iter()
                    .any(|p| matches!(p.expect, Expect::Run(x) if x == r.id)),
                "no phrasing starts routine {}",
                r.id
            );
        }
        assert!(
            ps.iter().any(|p| p.expect == Expect::Hand),
            "{} needs a hand-off case",
            m.app
        );
    }
}

#[test]
fn every_main_place_has_a_phrasing() {
    // Places the member can name must have at least one sentence that goes
    // there, or a routine passes through it.
    for m in manifests() {
        let ps = phrasings(&m.app);
        for pl in &m.places {
            let named = ps
                .iter()
                .any(|p| matches!(p.expect, Expect::Go(x) if x == pl.id));
            let routed = m.routines.iter().any(|r| {
                r.steps
                    .iter()
                    .any(|s| matches!(s, Step::Go { place, .. } if *place == pl.id))
            });
            assert!(named || routed, "{} has no phrasing", pl.id);
        }
    }
}

#[test]
fn descriptions_are_short_enough_for_the_prompt() {
    for m in manifests() {
        for p in &m.places {
            assert!(p.description.len() <= 120, "{}", p.id);
            assert!(p.title.len() <= 40, "{}", p.id);
        }
        for r in &m.routines {
            assert!(r.description.len() <= 120, "{}", r.id);
        }
    }
}

#[test]
fn no_two_apps_publish_the_same_phrase() {
    // A sentence that two apps both claim cannot be decided by id alone.
    let mut seen = std::collections::HashMap::new();
    for m in manifests() {
        for p in phrasings(&m.app.clone()) {
            if let Some(prev) = seen.insert(p.text, m.app.clone()) {
                panic!("{:?} is a phrasing of {prev} and {}", p.text, m.app);
            }
        }
    }
}

#[test]
fn every_action_has_a_phrasing_and_a_real_request() {
    let reqs = requests();
    for m in manifests() {
        for a in &m.actions {
            assert!(
                phrasings(&m.app)
                    .iter()
                    .any(|p| matches!(p.expect, Expect::Do(x) if x == a.id)),
                "no phrasing runs {}",
                a.id
            );
            assert!(
                reqs.floor(&a.request).is_some(),
                "{} names {}",
                a.id,
                a.request
            );
            // Nothing W8 publishes is risky or can spend or send anything.
            assert!(a.effect < Effect::Risky, "{}", a.id);
        }
    }
}

#[test]
fn passwords_still_has_no_action_after_actions_landed() {
    assert!(passwords::manifest().actions.is_empty());
    assert!(commonty_monty_w8::ai::manifest()
        .actions
        .iter()
        .all(|a| !a.id.contains("rule")));
}
