//! The training recipe's promises (monty.md, Protocol, 6): the evaluation set
//! is never trained on, the data is the task as the product asks it, and the
//! same seed makes the same data.

use commonty_monty_score::codes::CodeTable;
use commonty_monty_score::gen::{decontaminate, example, generate, levenshtein, too_close};
use commonty_monty_score::run::{default_root, load};

fn data() -> (commonty_monty_score::run::Suite, Vec<commonty_monty_score::gen::Example>) {
    let s = load(&default_root()).unwrap();
    let reg = &s.registries["fixture:files+git+settings@v3"];
    let ex = generate(reg, 1500, 1, "gen");
    (s, ex)
}

#[test]
fn edit_distance_is_edit_distance() {
    assert_eq!(levenshtein("kitten", "sitting"), 3);
    assert_eq!(levenshtein("", "abc"), 3);
    assert_eq!(levenshtein("same", "same"), 0);
    assert!(too_close("open the Trash", "open the trash "));
    assert!(too_close("show my photos", "show my phots"));
    assert!(!too_close("show my photos", "walk me through restoring a file"));
}

#[test]
fn nothing_generated_is_near_an_evaluation_case() {
    let (s, ex) = data();
    let eval: Vec<String> = s.cases.iter().map(|c| c.message.clone()).collect();
    let (kept, dropped) = decontaminate(ex, &eval);
    assert!(kept.len() > 500, "{}", kept.len());
    // the contamination filter is doing work: some generated phrasings were dropped
    assert!(dropped > 0);
    for e in &kept {
        for m in &eval {
            assert!(!too_close(&e.message, m), "{:?} is near the eval case {:?}", e.message, m);
        }
    }
    // and it really removes: an eval message planted in the data is dropped
    let mut planted = kept[..3].to_vec();
    planted[0].message = eval[10].clone();
    planted[1].message = format!("{} ", eval[20].to_uppercase());
    let (k2, d2) = decontaminate(planted, &eval);
    assert_eq!((k2.len(), d2), (1, 2));
}

#[test]
fn the_same_seed_makes_the_same_data_and_another_seed_another() {
    let s = load(&default_root()).unwrap();
    let reg = &s.registries["fixture:files+git+settings@v3"];
    let a = generate(reg, 200, 5, "g");
    let b = generate(reg, 200, 5, "g");
    let c = generate(reg, 200, 6, "g");
    assert_eq!(a.iter().map(|e| (&e.message, &e.target)).collect::<Vec<_>>(), b.iter().map(|e| (&e.message, &e.target)).collect::<Vec<_>>());
    assert_ne!(a.iter().map(|e| &e.message).collect::<Vec<_>>(), c.iter().map(|e| &e.message).collect::<Vec<_>>());
}

#[test]
fn every_target_is_a_decision_the_product_would_accept_in_its_own_grammar() {
    let (_, ex) = data();
    assert!(ex.len() >= 1000);
    let g_check = |e: &commonty_monty_score::gen::Example| {
        let g = commonty_monty_score::grammar::Grammar::parse(&e.grammar).unwrap();
        g.recognize(&e.target)
    };
    for e in ex.iter().step_by(7) {
        assert!(g_check(e), "{} {}", e.id, e.target);
        assert!(e.prompt.contains(&e.message), "the prompt holds the message");
        assert!(e.prompt.ends_with("Decision: "));
        assert!(!e.target.is_empty());
    }
}

#[test]
fn the_data_covers_every_kind_and_most_of_the_registry() {
    let (s, ex) = data();
    let kinds: std::collections::BTreeSet<&str> = ex.iter().map(|e| e.kind.as_str()).collect();
    for k in ["go", "run", "do", "say", "hand"] {
        assert!(kinds.contains(k), "{k}");
    }
    let reg = &s.registries["fixture:files+git+settings@v3"];
    let hit = |code: &str| ex.iter().any(|e| e.target.contains(&format!("\"{code}\"")));
    let _ = (hit, CodeTable::build);
    // codes are shuffled per example, so coverage is read from the messages: every action's title is said
    let said = reg.actions.iter().filter(|a| ex.iter().any(|e| e.message.to_lowercase().contains(&a.title.to_lowercase()))).count();
    assert!(said * 10 >= reg.actions.len() * 8, "{said}/{}", reg.actions.len());
}

#[test]
fn a_correction_becomes_an_example_in_the_products_prompt() {
    let s = load(&default_root()).unwrap();
    let c = s.cases.iter().find(|c| c.has_tag("correction")).unwrap();
    let reg = &s.registries[&c.registry];
    let e = example(reg, c, 1).expect("written");
    assert!(e.prompt.contains("the other folder") || e.prompt.contains("no, the other"));
    assert!(e.prompt.contains("opened Taxes 2026"), "the earlier turns are in it");
    // an expectation whose item the lists do not hold cannot be written, and is not faked
    let mut bad = c.clone();
    bad.history.clear();
    bad.message = "nothing".into();
    assert!(example(reg, &bad, 1).is_none());
}
