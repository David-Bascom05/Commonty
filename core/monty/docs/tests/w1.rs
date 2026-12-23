use commonty_monty::backend::{GenerateError, Scripted};
use commonty_monty_docs::ask::{answer, Outcome};
use commonty_monty_docs::w1::Handoff;
use commonty_monty_docs::*;
use std::path::PathBuf;

fn index() -> (DocsIndex, HashEmbedder) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/eval/fixtures");
    let e = HashEmbedder::default();
    (DocsIndex::build(Bundle::build(&dir, "0.99", 1200).unwrap(), &e, DocsSettings { min_cosine: 0.5, ..DocsSettings::default() }), e)
}

#[test]
fn the_docs_answer_runs_through_w1s_generate_job_as_free_text() {
    let (idx, e) = index();
    let job = Scripted::text("Open Settings, then Devices [[devices#add-a-device]].");
    let h = Handoff { job: &job, max_tokens: 400, seed: 7 };
    let Outcome::Answer { text, .. } = answer(&idx, &e, &h, "how do I add a device?", 400, 10, 2) else { panic!() };
    assert_eq!(text, "Open Settings, then Devices [1].");
    let seen = job.seen.borrow();
    assert_eq!((seen[0].grammar.as_str(), seen[0].max_tokens, seen[0].seed), ("", 400, 7));
    assert!(seen[0].prompt.contains("<doc id=\"devices#add-a-device\""));
}

#[test]
fn an_unavailable_route_is_a_failed_outcome_not_an_answer() {
    let (idx, e) = index();
    let job = Scripted::new(vec![Err(GenerateError::Unavailable)]);
    let h = Handoff { job: &job, max_tokens: 400, seed: 0 };
    assert!(matches!(answer(&idx, &e, &h, "how do I add a device?", 400, 10, 2), Outcome::Failed(_)));
}
