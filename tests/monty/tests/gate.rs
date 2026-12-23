//! The CI gate itself, as a test (monty.md, Evaluation, CI): the set is sound,
//! the recorded line holds, the same build gives the same result twice, and
//! the gate fails on a seeded regression (Threats, 14).

use commonty_monty_score::backend::{Decider, Oracle};
use commonty_monty_score::floor::Floor;
use commonty_monty_score::gate::{check_dataset, compare, may_record, Line};
use commonty_monty_score::run::{default_root, load, report, run};

#[test]
fn the_set_is_sound() {
    let s = load(&default_root()).unwrap();
    let problems = check_dataset(&s.cases, &s.registries, &s.limits);
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn the_recorded_line_holds() {
    let s = load(&default_root()).unwrap();
    let line = s.line.as_ref().expect("tests/monty/eval/line.json");
    let rep = report(&run(&s, &Floor, 0).unwrap());
    let fails = compare(line, &rep, &s.limits);
    assert!(fails.is_empty(), "{fails:#?}");
}

#[test]
fn every_expectation_can_be_written_in_its_own_grammar() {
    // the oracle writes each expected decision as a model would, and the
    // scorer (grammar built, output validated again) takes every one
    let s = load(&default_root()).unwrap();
    let rep = report(&run(&s, &Oracle, 0).unwrap());
    assert_eq!(rep.exact, rep.cases, "misses: {:?}", rep.misses);
    assert_eq!(rep.invalid, 0);
    assert_eq!(rep.wrong_actions, 0);
    assert_eq!(rep.recall(), 100.0);
}

#[test]
fn the_same_build_gives_the_same_result_twice() {
    let s = load(&default_root()).unwrap();
    let a = run(&s, &Floor, 7).unwrap();
    let b = run(&s, &Floor, 7).unwrap();
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!((&x.id, &x.text, x.exact), (&y.id, &y.text, y.exact));
    }
    assert_eq!(report(&a), report(&b));
}

#[test]
fn a_worse_registry_description_fails_the_gate() {
    // Threats, 14: descriptions are part of the product. Replace the words of
    // the Trash and the Inbox descriptions and titles with nonsense; the floor
    // reads them, so the gate must see the drop.
    let mut s = load(&default_root()).unwrap();
    let name = "fixture:files+git+settings@v3";
    let reg = s.registries.get_mut(name).unwrap();
    for p in reg.places.iter_mut() {
        if p.id.starts_with("files.") || p.id.starts_with("mail.") || p.id.starts_with("git.") || p.id.starts_with("photos.") {
            p.description = "A page.".into();
            p.title = "Page".into();
            p.say.clear();
        }
    }
    let rep = report(&run(&s, &Floor, 0).unwrap());
    let fails = compare(s.line.as_ref().unwrap(), &rep, &s.limits);
    assert!(fails.iter().any(|f| f.contains("overall accuracy")), "{fails:#?}");
}

#[test]
fn a_seeded_wrong_action_fails_the_gate_even_if_accuracy_holds() {
    let s = load(&default_root()).unwrap();
    let mut rep = report(&run(&s, &Floor, 0).unwrap());
    let line = s.line.clone().unwrap();
    rep.wrong_actions += 1;
    let fails = compare(&line, &rep, &s.limits);
    assert!(fails.iter().any(|f| f.contains("wrong-action")), "{fails:#?}");
}

#[test]
fn a_tag_that_drops_more_than_three_points_fails_and_less_does_not() {
    let s = load(&default_root()).unwrap();
    let rep = report(&run(&s, &Floor, 0).unwrap());
    let mut line = Line::of("x", &rep);
    // the line says "navigation" was 2.5 points better than it is
    *line.per_tag.get_mut("navigation").unwrap() += 2.5;
    assert!(compare(&line, &rep, &s.limits).is_empty());
    *line.per_tag.get_mut("navigation").unwrap() += 1.0;
    let f = compare(&line, &rep, &s.limits);
    assert!(f.iter().any(|f| f.contains("tag navigation")), "{f:#?}");
}

#[test]
fn removing_cases_to_pass_is_refused() {
    let s = load(&default_root()).unwrap();
    let mut s2 = load(&default_root()).unwrap();
    s2.cases.retain(|c| !c.has_tag("injection"));
    let rep = report(&run(&s2, &Floor, 0).unwrap());
    let fails = compare(s.line.as_ref().unwrap(), &rep, &s.limits);
    assert!(fails.iter().any(|f| f.contains("no cases now")), "{fails:#?}");
    assert!(fails.iter().any(|f| f.contains("never removed")), "{fails:#?}");
}

#[test]
fn a_token_budget_breach_fails() {
    let mut s = load(&default_root()).unwrap();
    let rep = report(&run(&s, &Floor, 0).unwrap());
    s.limits.max_dynamic_tokens = rep.max_dynamic_tokens - 1;
    assert!(compare(s.line.as_ref().unwrap(), &rep, &s.limits).iter().any(|f| f.contains("reads")));
    s.limits.max_dynamic_tokens = 600;
    s.limits.max_output_tokens = rep.max_output_tokens - 1;
    assert!(compare(s.line.as_ref().unwrap(), &rep, &s.limits).iter().any(|f| f.contains("writes")));
}

#[test]
fn the_floors_line_may_move_only_when_cases_are_added() {
    let s = load(&default_root()).unwrap();
    let old = s.line.clone().unwrap();
    assert_eq!(old.model, "floor");
    let mut more = old.clone();
    more.cases += 1;
    more.accuracy -= 5.0;
    assert!(may_record(&old, &more).is_ok());
    let mut same = old.clone();
    same.accuracy -= 5.0;
    assert!(may_record(&old, &same).is_err(), "same cases: still only raised");
    let mut model = old.clone();
    model.model = "qwen".into();
    let mut model_more = model.clone();
    model_more.cases += 1;
    model_more.accuracy -= 5.0;
    assert!(may_record(&model, &model_more).is_err(), "a real model's line is never lowered");
}

#[test]
fn a_line_is_only_raised() {
    let s = load(&default_root()).unwrap();
    let old = s.line.clone().unwrap();
    let mut worse = old.clone();
    worse.accuracy -= 0.01;
    assert!(may_record(&old, &worse).is_err());
    let mut riskier = old.clone();
    riskier.wrong_action_rate += 0.01;
    assert!(may_record(&old, &riskier).is_err());
    let mut tag = old.clone();
    *tag.per_tag.get_mut("say").unwrap() -= 0.01;
    assert!(may_record(&old, &tag).is_err());
    let mut better = old.clone();
    better.accuracy += 1.0;
    assert!(may_record(&old, &better).is_ok());
    assert!(may_record(&old, &old).is_ok());
}

#[test]
fn a_new_thing_without_phrasings_fails_the_set() {
    // "a manifest change that adds a thing without them fails a check"
    let mut s = load(&default_root()).unwrap();
    let reg = s.registries.get_mut("fixture:files+git+settings@v3").unwrap();
    reg.places.push(commonty_monty_score::registry::Place {
        id: "files.new-page".into(),
        title: "New page".into(),
        description: "A page nobody wrote phrasings for".into(),
        say: vec![],
        params: vec![],
    });
    let problems = check_dataset(&s.cases, &s.registries, &s.limits);
    assert!(problems.iter().any(|p| p.contains("files.new-page")), "{problems:#?}");
}

#[test]
fn a_case_naming_something_that_does_not_exist_fails_the_set() {
    let mut s = load(&default_root()).unwrap();
    let mut c = s.cases[0].clone();
    c.id = "bad-1".into();
    c.expect = commonty_monty_score::decision::Decision::Go { p: "files.nowhere".into(), i: None, alt: None };
    s.cases.push(c);
    let mut c = s.cases[1].clone();
    c.id = s.cases[0].id.clone();
    s.cases.push(c);
    let problems = check_dataset(&s.cases, &s.registries, &s.limits);
    assert!(problems.iter().any(|p| p.contains("files.nowhere")));
    assert!(problems.iter().any(|p| p.contains("duplicate case id")));
}

#[test]
fn the_floor_is_far_below_the_oracle_so_the_set_is_not_a_bag_of_words() {
    let s = load(&default_root()).unwrap();
    let f = report(&run(&s, &Floor, 0).unwrap());
    assert!(f.accuracy() < 60.0, "{}", f.accuracy());
    assert_eq!(Oracle.name(), "oracle");
}

#[test]
fn a_tuned_adapter_is_taken_only_if_no_worse_than_the_base() {
    use commonty_monty_score::gate::no_worse;
    let s = load(&default_root()).unwrap();
    let base = report(&run(&s, &Floor, 0).unwrap());
    let oracle = report(&run(&s, &Oracle, 0).unwrap());
    assert!(no_worse(&base, &base).is_ok());
    assert!(no_worse(&base, &oracle).is_ok());
    assert!(no_worse(&oracle, &base).is_err(), "a regression is dropped");
    // better in accuracy but one more wrong action: refused
    let mut risky = oracle.clone();
    risky.wrong_actions = base.wrong_actions + 1;
    assert!(no_worse(&base, &risky).is_err());
    let mut other = base.clone();
    other.cases -= 1;
    assert!(no_worse(&base, &other).is_err());
}
