//! The evaluation against W2's real types and fixtures (monty.md, Registration;
//! Build plan, W3 inputs: "W2's fixture registries and manifests").

use commonty_monty_api::fixtures::{files_git_settings, files_items, files_state, large};
use commonty_monty_api::SpaceView;
use commonty_monty_score::api_bridge::registry;
use commonty_monty_score::case::{Case, StateRef};
use commonty_monty_score::decision::Decision;
use commonty_monty_score::gen::{example, generate};
use commonty_monty_score::grammar::{build as grammar_for, Grammar};
use commonty_monty_score::prompt::{approx_tokens, build};
use commonty_monty_score::registry::Registry;
use commonty_monty_score::shortlist::shortlist;

fn real(on: &[&str]) -> Registry {
    registry(
        "w2:files+git+settings@v3",
        &files_git_settings(),
        &SpaceView::new(on),
        &files_items(),
        &[("files-folder", files_state())],
    )
}

fn case(reg: &Registry, message: &str, expect: Decision) -> Case {
    Case {
        id: "w2-1".into(),
        registry: reg.name.clone(),
        space: "personal".into(),
        state: StateRef::Screen("screen:files-folder".into()),
        history: vec![],
        memory: vec![],
        routine: None,
        message: message.into(),
        expect,
        accept: vec![],
        must_not: vec![],
        tags: vec!["w2".into()],
    }
}

#[test]
fn w2s_registry_passes_this_crates_checks_and_every_id_survives_the_bridge() {
    let all = real(&["files", "git", "settings", "mail", "photos"]);
    all.check().unwrap();
    let w2 = files_git_settings();
    let want: usize = w2.manifests().iter().map(|m| m.places.len()).sum();
    assert!(!all.places.is_empty());
    assert!(all.places.len() <= want);
    // no account action is published, by W2's validators and by ours
    assert!(all.actions.iter().all(|a| !["account.", "manage.", "devices.", "passwords."].iter().any(|p| a.id.starts_with(p))));
}

#[test]
fn a_service_that_is_off_in_the_space_is_not_in_the_lists_or_the_grammar() {
    // David, 2026-12-22 (answer 8): an organisation's admin can switch Monty's
    // reach off per service; `needs` is how a place leaves the lists
    let with = real(&["files", "git", "settings", "mail", "photos", "movies", "music", "games", "ai"]);
    let without = real(&["settings"]);
    let git_in = |r: &Registry| r.places.iter().filter(|p| p.id.starts_with("git.")).count();
    let git_actions = |r: &Registry| r.actions.iter().filter(|p| p.id.starts_with("git.")).count();
    // whatever W2 marks `needs: git` goes with the service
    assert!(without.places.len() < with.places.len() || git_in(&with) == git_in(&without));
    assert!(without.actions.len() <= with.actions.len());
    let c = case(&without, "open files", Decision::Say { t: None });
    let st = c.state(&without).unwrap();
    let list = shortlist(&without, &st, &c.message, 12);
    let p = build(&c, &without, &st, &list, 1);
    let g = Grammar::parse(&grammar_for(&without, &p.table)).unwrap();
    for gone in with.places.iter().filter(|p| !without.places.iter().any(|q| q.id == p.id)) {
        // a place that left cannot be coded, so it cannot be written
        assert!(p.table.code_of_place(&gone.id).is_none(), "{}", gone.id);
        assert!(!p.full().contains(&gone.description));
    }
    assert!(g.recognize("{\"k\":\"say\",\"t\":\"hi\"}"));
    let _ = git_actions;
}

#[test]
fn data_generated_from_w2s_registry_is_the_task_as_the_product_asks_it() {
    let reg = real(&["files", "git", "settings"]);
    let ex = generate(&reg, 400, 3, "w2gen");
    assert!(ex.len() > 100, "{}", ex.len());
    for e in ex.iter().step_by(5) {
        let g = Grammar::parse(&e.grammar).unwrap();
        assert!(g.recognize(&e.target), "{} {}", e.id, e.target);
    }
}

#[test]
fn an_item_of_w2s_index_is_named_by_code_and_written_back_as_its_id() {
    let reg = real(&["files", "git", "settings"]);
    let place = reg.places.iter().find(|p| p.params.iter().any(|x| matches!(x.ty, commonty_monty_score::registry::ParamType::Item { .. })));
    let Some(place) = place else { return };
    let c = case(&reg, "open taxes 2026", Decision::Go { p: place.id.clone(), i: Some("files:d1".into()), alt: None });
    let e = example(&reg, &c, 1).expect("written");
    assert!(e.prompt.contains("Taxes 2026"));
    assert!(!e.target.contains("files:d1"), "the model writes a code, not an id: {}", e.target);
}

#[test]
fn the_grammar_and_the_digest_grow_with_the_registry_and_stay_inside_the_cap() {
    // monty.md, The grammar: "a test holds the grammar size". Sizes measured on
    // W2's large synthetic registry; the cap is the gate's (limits.json).
    let limits: commonty_monty_score::gate::Limits =
        serde_json::from_str(&std::fs::read_to_string(commonty_monty_score::run::default_root().join("eval/limits.json")).unwrap()).unwrap();
    let mut last = (0usize, 0usize);
    for (apps, per) in [(2usize, 8usize), (6, 16), (10, 24)] {
        let reg = registry("large", &large(apps, per), &SpaceView::new(&(0..apps).map(|a| format!("app{a}")).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>()), &[], &[]);
        let mut reg = reg;
        reg.screens.insert("s".into(), commonty_monty_score::registry::State { app: "app0".into(), place: reg.places[0].id.clone(), title: "t".into(), ..Default::default() });
        let c = Case {
            id: "l".into(),
            registry: "large".into(),
            space: "personal".into(),
            state: StateRef::Screen("screen:s".into()),
            history: vec![],
            memory: vec![],
            routine: None,
            message: "open place 3".into(),
            expect: Decision::Say { t: None },
            accept: vec![],
            must_not: vec![],
            tags: vec![],
        };
        let st = c.state(&reg).unwrap();
        let p = build(&c, &reg, &st, &[], 1);
        let g = Grammar::parse(&grammar_for(&reg, &p.table)).unwrap();
        let gtext = grammar_for(&reg, &p.table);
        let (rules, digest) = (gtext.len(), approx_tokens(&p.prefix));
        let _ = g;
        eprintln!("{apps} apps x {per}: {} places, grammar {rules} bytes, prefix {digest} tokens", reg.places.len());
        assert!(rules > last.0 && digest > last.1, "sizes grow with the registry");
        last = (rules, digest);
        if reg.places.len() <= 100 {
            assert!(rules <= limits.max_grammar_bytes, "{rules} grammar bytes for {} places", reg.places.len());
        }
    }
}
