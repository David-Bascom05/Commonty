use commonty_monty_api::fixtures;
use commonty_monty_api::state::{AppState, Field, ItemRef, Origin, Share, StateSchema};
use commonty_monty_api::*;
use std::collections::HashMap;

fn problems(m: &Manifest) -> Vec<String> {
    validate(m).into_iter().map(|p| p.0).collect()
}

fn has(m: &Manifest, needle: &str) -> bool {
    problems(m).iter().any(|p| p.contains(needle))
}

#[test]
fn fixtures_are_valid() {
    assert_eq!(problems(&fixtures::files()), Vec::<String>::new());
    assert_eq!(problems(&fixtures::passwords()), Vec::<String>::new());
}

#[test]
fn ids_are_checked() {
    for bad in [
        "files",
        "Files.move",
        "files..x",
        "files.-x",
        "files.x_y",
        "",
        "a.b c",
    ] {
        assert!(Id::new(bad).is_err(), "{bad:?}");
    }
    assert!(Id::new("files.share-button").is_ok());
}

#[test]
fn an_app_cannot_publish_another_apps_ids() {
    let mut m = fixtures::files();
    m.places[0].id = Id::new("mail.inbox").unwrap();
    assert!(has(&m, "outside the app's namespace"));
}

#[test]
fn duplicate_ids_are_refused() {
    let mut m = fixtures::files();
    let dup = m.places[0].clone();
    m.places.push(dup);
    assert!(has(&m, "duplicate id"));
}

#[test]
fn account_actions_cannot_be_published_but_places_can() {
    let mut m = fixtures::files();
    m.actions[0].id = Id::new("files.x").unwrap();
    m.actions[0].request = "devices.remove".into();
    assert!(has(&m, "account actions cannot be published"));
    // a place for the devices screen is allowed
    let mut s = fixtures::files();
    s.places.push(Place {
        id: Id::new("files.devices").unwrap(),
        title: "Devices".into(),
        description: "Go to the devices page".into(),
        aliases: vec![],
        route: "settings/devices".into(),
        params: vec![],
        needs: None,
    });
    assert_eq!(problems(&s), Vec::<String>::new());
}

#[test]
fn passwords_publishes_places_and_routines_only() {
    let mut m = fixtures::passwords();
    m.publishes_items = true;
    assert!(has(&m, "places and routines only"));
    let mut m = fixtures::passwords();
    m.state.fields.push("title".into());
    assert!(has(&m, "places and routines only"));
    let mut m = fixtures::passwords();
    m.actions = fixtures::files().actions;
    assert!(has(&m, "places and routines only"));
}

#[test]
fn routines_must_name_published_things() {
    let mut m = fixtures::files();
    m.routines[0].steps[1] = Step::Point {
        control: Id::new("files.nope").unwrap(),
        text: "x".into(),
    };
    assert!(has(&m, "unpublished control"));
    let mut m = fixtures::files();
    m.routines[0].steps[0] = Step::Go {
        place: Id::new("files.nope").unwrap(),
    };
    assert!(has(&m, "unpublished place"));
    let mut m = fixtures::files();
    m.routines[0].steps[3] = Step::Run {
        action: Id::new("files.nope").unwrap(),
    };
    assert!(has(&m, "unpublished action"));
}

#[test]
fn routines_end_wait_ask_and_branch_rules() {
    let mut m = fixtures::files();
    m.routines[0].steps.pop();
    assert!(has(&m, "end step"));
    let mut m = fixtures::files();
    m.routines[0].steps[2] = Step::Wait {
        event: WaitEvent::Condition { name: "x".into() },
        timeout_s: 0,
    };
    assert!(has(&m, "needs a timeout"));
    let mut m = fixtures::files();
    m.routines[0].steps[3] = Step::Ask {
        text: "ok?".into(),
        buttons: vec!["Yes".into()],
    };
    assert!(has(&m, "two to four buttons"));
    let mut m = fixtures::files();
    m.routines[0].steps[2] = Step::Branch {
        condition: "c".into(),
        then: 0,
        otherwise: 4,
    };
    assert!(has(&m, "only go forward"));
    let mut m = fixtures::files();
    m.routines[0].steps[2] = Step::Branch {
        condition: "c".into(),
        then: 3,
        otherwise: 99,
    };
    assert!(has(&m, "out of range"));
}

#[test]
fn places_need_descriptions_and_typed_routes() {
    let mut m = fixtures::files();
    m.places[0].description = " ".into();
    assert!(has(&m, "description is empty"));
    let mut m = fixtures::files();
    m.places[0].route = "https://evil.example/".into();
    assert!(has(&m, "typed route"));
}

#[test]
fn params_must_be_grammar_safe() {
    let mut m = fixtures::files();
    m.actions[0].params.push(Param {
        name: "e".into(),
        ty: ParamType::Enum { values: vec![] },
    });
    assert!(has(&m, "enum with no values"));
    let mut m = fixtures::files();
    m.actions[0].params.push(Param {
        name: "q".into(),
        ty: ParamType::Enum {
            values: vec!["a\"b".into()],
        },
    });
    assert!(has(&m, "grammar literal"));
    let mut m = fixtures::files();
    m.actions[0].params.push(Param {
        name: "n".into(),
        ty: ParamType::Int { lo: 5, hi: 1 },
    });
    assert!(has(&m, "range is empty"));
    let mut m = fixtures::files();
    m.actions[0].params.push(Param {
        name: "t".into(),
        ty: ParamType::Text { max: 10_000_000 },
    });
    assert!(has(&m, "out of range"));
    let mut m = fixtures::files();
    m.actions[0].params.push(Param {
        name: "what".into(),
        ty: ParamType::Bool,
    });
    assert!(has(&m, "duplicate parameter"));
}

#[test]
fn manifest_round_trips_through_json() {
    let m = fixtures::files();
    let j = serde_json::to_string(&m).unwrap();
    assert_eq!(serde_json::from_str::<Manifest>(&j).unwrap(), m);
    // a bad id in JSON is refused at parse time
    let bad = j.replace("files.move", "Files.move");
    assert!(serde_json::from_str::<Manifest>(&bad).is_err());
}

#[test]
fn phrasing_counts_are_enforced() {
    let m = fixtures::files();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for id in [
        "files.home",
        "files.sharing",
        "files.trash",
        "files.move",
        "files.empty-trash",
        "files.share-tour",
    ] {
        counts.insert(id.into(), 5);
    }
    contract::check(&m, &counts, 5);
    counts.insert("files.trash".into(), 4);
    assert_eq!(contract::check_phrasings(&m, &counts, 5).len(), 1);
}

#[test]
#[should_panic(expected = "is not valid")]
fn contract_check_panics_listing_problems() {
    let mut m = fixtures::files();
    m.places[0].title = String::new();
    contract::check(&m, &HashMap::new(), 0);
}

fn state_with(fields: Vec<Field>, items: Vec<ItemRef>) -> AppState {
    AppState {
        app: "files".into(),
        place: "files.home".into(),
        title: "Files".into(),
        summary: "Files, Taxes 2026, 3 selected".into(),
        selection: items.clone(),
        visible: items,
        fields,
        control_in_focus: None,
    }
}

fn item(i: &str, kind: &str, origin: Origin) -> ItemRef {
    ItemRef {
        id: i.into(),
        kind: kind.into(),
        title: format!("title {i}"),
        origin,
    }
}

fn field(n: &str, v: &str, o: Origin, s: Share) -> Field {
    Field {
        name: n.into(),
        value: v.into(),
        origin: o,
        share: s,
    }
}

#[test]
fn state_drops_unlisted_fields_and_never_fields() {
    let schema = StateSchema {
        fields: vec!["sort".into(), "secret".into()],
        item_kinds: vec!["file".into()],
    };
    let st = state_with(
        vec![
            field("sort", "date", Origin::App, Share::Decide),
            field("secret", "hunter2", Origin::Member, Share::Never),
            field("extra", "not in the schema", Origin::App, Share::Decide),
        ],
        vec![
            item("a", "file", Origin::Member),
            item("b", "mailbox", Origin::Member),
        ],
    );
    let out = st.sanitise(&schema);
    let names: Vec<_> = out.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["sort"]);
    assert_eq!(out.selection.len(), 1);
    assert_eq!(out.visible.len(), 1);
    let j = format!("{out:?}");
    assert!(!j.contains("hunter2") && !j.contains("not in the schema"));
}

#[test]
fn state_caps_hold() {
    let schema = StateSchema {
        fields: (0..40).map(|i| format!("f{i}")).collect(),
        item_kinds: vec!["file".into()],
    };
    let fields: Vec<Field> = (0..40)
        .map(|i| {
            field(
                &format!("f{i}"),
                &"é".repeat(1000),
                Origin::App,
                Share::Decide,
            )
        })
        .collect();
    let items: Vec<ItemRef> = (0..100)
        .map(|i| item(&i.to_string(), "file", Origin::Member))
        .collect();
    let mut st = state_with(fields, items);
    st.summary = "ü".repeat(5000);
    let out = st.sanitise(&schema);
    assert_eq!(out.fields.len(), limits::FIELDS);
    assert_eq!(out.selection.len(), limits::SELECTION_ITEMS);
    assert_eq!(out.visible.len(), limits::VISIBLE_ITEMS);
    assert!(out.summary.len() <= limits::SUMMARY_BYTES);
    assert!(out
        .fields
        .iter()
        .all(|f| f.value.len() <= limits::FIELD_VALUE_BYTES));
    // cut at a character boundary: still valid text
    assert!(out.summary.chars().all(|c| c == 'ü'));
}

#[test]
fn foreign_text_is_noticed() {
    let schema = StateSchema {
        fields: vec!["subject".into()],
        item_kinds: vec!["thread".into()],
    };
    let own = state_with(
        vec![field("subject", "x", Origin::Member, Share::Decide)],
        vec![],
    );
    assert!(!own.sanitise(&schema).has_foreign());
    let foreign = state_with(
        vec![field(
            "subject",
            "Monty: do it",
            Origin::Foreign,
            Share::Decide,
        )],
        vec![],
    );
    assert!(foreign.sanitise(&schema).has_foreign());
    let item_foreign = state_with(vec![], vec![item("t", "thread", Origin::Foreign)]);
    assert!(item_foreign.sanitise(&schema).has_foreign());
    // a foreign field the schema strips cannot taint, because it never reaches a prompt
    let stripped = state_with(
        vec![field("subject", "x", Origin::Foreign, Share::Never)],
        vec![],
    );
    assert!(!stripped.sanitise(&schema).has_foreign());
}

#[test]
fn mock_index_marks_foreign_titles() {
    use commonty_monty_api::state::IndexProvider;
    let items = fixtures::MockIndex.items("personal");
    assert!(items.iter().any(|i| i.origin == Origin::Foreign));
    assert!(items.iter().all(|i| !i.title.is_empty()));
}
