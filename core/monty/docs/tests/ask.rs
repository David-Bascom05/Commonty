use commonty_monty_docs::ask::{answer, clean_question, Generate, Outcome};
use commonty_monty_docs::*;
use std::cell::RefCell;
use std::path::PathBuf;

struct Script {
    replies: RefCell<Vec<Result<String, String>>>,
    tasks: RefCell<Vec<String>>,
}
impl Script {
    fn new(r: Vec<Result<String, String>>) -> Script {
        Script { replies: RefCell::new(r), tasks: RefCell::new(vec![]) }
    }
}
impl Generate for Script {
    fn run(&self, task: &str) -> Result<String, String> {
        self.tasks.borrow_mut().push(task.to_string());
        self.replies.borrow_mut().remove(0)
    }
}

fn index() -> (DocsIndex, HashEmbedder) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/eval/fixtures");
    let b = Bundle::build(&dir, "0.99", 1200).unwrap();
    let e = HashEmbedder::default();
    (DocsIndex::build(b, &e, DocsSettings { min_cosine: 0.5, ..DocsSettings::default() }), e)
}

const Q: &str = "how do I add a device?";

#[test]
fn a_cited_answer_comes_back_with_its_sources_and_show_me() {
    let (idx, e) = index();
    let m = Script::new(vec![Ok("Open Settings, then Devices [[devices#add-a-device]].".into())]);
    let Outcome::Answer { text, cited, show_me } = answer(&idx, &e, &m, Q, 400, 10, 2) else { panic!() };
    assert_eq!(text, "Open Settings, then Devices [1].");
    assert_eq!(cited[0].url, "/docs/devices/#add-a-device");
    assert_eq!(show_me.as_deref(), Some("settings.add-device-tour"));
    assert!(m.tasks.borrow()[0].contains("Question: how do I add a device?"));
}

#[test]
fn nothing_found_runs_no_model_at_all() {
    let (idx, e) = index();
    let m = Script::new(vec![]);
    assert!(matches!(answer(&idx, &e, &m, "what is the capital of France", 400, 10, 2), Outcome::DontKnow(_)));
    assert!(m.tasks.borrow().is_empty());
}

#[test]
fn an_uncited_or_invented_citation_is_asked_again_then_refused() {
    let (idx, e) = index();
    let m = Script::new(vec![Ok("Just do it.".into()), Ok("See [[evil#x]].".into())]);
    assert!(matches!(answer(&idx, &e, &m, Q, 400, 10, 2), Outcome::DontKnow(_)));
    assert_eq!(m.tasks.borrow().len(), 2);
    let m = Script::new(vec![Ok("Nope.".into()), Ok("Fine [[devices#add-a-device]].".into())]);
    assert!(matches!(answer(&idx, &e, &m, Q, 400, 10, 2), Outcome::Answer { .. }));
}

#[test]
fn a_failed_route_is_reported_not_turned_into_an_answer() {
    let (idx, e) = index();
    let m = Script::new(vec![Err("no route".into())]);
    assert_eq!(answer(&idx, &e, &m, Q, 400, 10, 2), Outcome::Failed("no route".into()));
}

#[test]
fn a_short_single_passage_is_said_without_a_model() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("trash.md"), "---\nhelp: true\ntitle: Trash\n---\n# Trash\n## Keep time\nDeleted files stay in Trash for 30 days.\n").unwrap();
    let e = HashEmbedder::default();
    let idx = DocsIndex::build(Bundle::build(dir.path(), "1", 1200).unwrap(), &e, DocsSettings { min_cosine: 0.5, ..DocsSettings::default() });
    let m = Script::new(vec![]);
    let Outcome::Said { text, source } = answer(&idx, &e, &m, "how long do deleted files stay", 400, 200, 2) else { panic!() };
    assert!(text.contains("30 days"));
    assert_eq!(source.chunk_id, "trash#keep-time");
    assert!(m.tasks.borrow().is_empty());
}

#[test]
fn questions_are_trimmed_capped_and_control_characters_refused() {
    assert_eq!(clean_question("  hi  ", 10).as_deref(), Some("hi"));
    assert_eq!(clean_question("ééééé", 5).as_deref(), Some("éé"));
    assert!(clean_question("   ", 10).is_none());
    assert!(clean_question("a\u{0}b", 10).is_none());
    assert_eq!(clean_question("a\nb", 10).as_deref(), Some("a\nb"));
}
