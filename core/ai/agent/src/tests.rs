use super::*;
use commonty_ai::rules::Resource;

struct Script(Vec<Turn>);
impl Model for Script {
    fn turn(&mut self, _: &[Message], _: &[Tool]) -> Result<Turn, String> {
        if self.0.is_empty() { Err("out of turns".into()) } else { Ok(self.0.remove(0)) }
    }
}

#[derive(Default)]
struct Fake {
    ran: Vec<String>,
}
impl Tools for Fake {
    fn specs(&self) -> Vec<Tool> {
        vec![Tool { name: "Run".into(), description: "run a program".into(), parameters: serde_json::json!({}) }]
    }
    fn request(&self, c: &ToolCall) -> Result<Request, String> {
        if c.arguments == "garbage" {
            return Err("unreadable".into());
        }
        let risky = c.arguments.contains("rm");
        Ok(Request { name: "Run".into(), resources: vec![Resource::Command(c.arguments.clone())], change: true, risky })
    }
    fn in_folder(&self, _: &ToolCall) -> bool { false }
    fn run(&mut self, c: &ToolCall) -> Result<String, String> {
        self.ran.push(c.arguments.clone());
        Ok(format!("ran {}", c.arguments))
    }
}

fn call(id: &str, args: &str) -> ToolCall {
    ToolCall { id: id.into(), name: "Run".into(), arguments: args.into() }
}
fn turn(text: &str, calls: Vec<ToolCall>) -> Turn { Turn { text: text.into(), calls } }
fn start() -> Vec<Message> { vec![say(Role::User, "go")] }
fn rules(json: &str) -> Rules { Rules::parse(json).unwrap().0 }
fn last_result(m: &[Message]) -> String {
    match &m.last().unwrap().parts[0] { Part::Text { text } => text.clone(), _ => String::new() }
}

#[test]
fn an_allowed_call_runs_and_its_result_goes_back_to_the_model() {
    let member = rules(r#"{"allow":["Run(ls)"]}"#);
    let s = Session { mode: Mode::Ask, member: &member, program: None, max_turns: 5 };
    let mut model = Script(vec![turn("", vec![call("1", "ls")]), turn("done", vec![])]);
    let mut tools = Fake::default();
    let mut m = start();
    let o = run(&s, &mut model, &mut tools, &mut m, &mut |_| panic!("no ask for an allowed call"));
    assert_eq!(o, Outcome::Done("done".into()));
    assert_eq!(tools.ran, ["ls"]);
    assert!(m.iter().any(|x| x.tool_call_id.as_deref() == Some("1")));
}

#[test]
fn a_denied_call_never_runs_and_the_model_is_told() {
    let member = rules(r#"{"allow":["Run"],"deny":["Run(rm *)"]}"#);
    let s = Session { mode: Mode::Auto, member: &member, program: None, max_turns: 5 };
    let mut model = Script(vec![turn("", vec![call("1", "rm -rf x")]), turn("ok", vec![])]);
    let mut tools = Fake::default();
    let mut m = start();
    run(&s, &mut model, &mut tools, &mut m, &mut |_| Answer::Yes);
    assert!(tools.ran.is_empty(), "deny beats a yes and beats auto mode");
    assert!(m.iter().any(|x| matches!(&x.parts[0], Part::Text { text } if text.starts_with("refused"))));
}

#[test]
fn an_asked_call_runs_only_on_a_yes() {
    let member = Rules::default();
    let s = Session { mode: Mode::Ask, member: &member, program: None, max_turns: 5 };
    for (answer, ran) in [(Answer::Yes, 1), (Answer::No, 0)] {
        let mut model = Script(vec![turn("", vec![call("1", "make")]), turn("x", vec![])]);
        let mut tools = Fake::default();
        let mut m = start();
        run(&s, &mut model, &mut tools, &mut m, &mut |_| answer);
        assert_eq!(tools.ran.len(), ran);
    }
}

#[test]
fn nobody_there_pauses_and_resuming_settles_the_waiting_call_first() {
    let member = Rules::default();
    let s = Session { mode: Mode::Ask, member: &member, program: None, max_turns: 5 };
    let mut model = Script(vec![turn("", vec![call("1", "make")]), turn("fin", vec![])]);
    let mut tools = Fake::default();
    let mut m = start();
    let o = run(&s, &mut model, &mut tools, &mut m, &mut |_| Answer::Later);
    assert_eq!(o, Outcome::Paused { call: call("1", "make") });
    assert!(tools.ran.is_empty());
    let o = run(&s, &mut model, &mut tools, &mut m, &mut |_| Answer::Yes);
    assert_eq!(o, Outcome::Done("fin".into()));
    assert_eq!(tools.ran, ["make"]);
}

#[test]
fn plan_mode_runs_nothing_that_changes() {
    let member = rules(r#"{"allow":["Run"]}"#);
    let s = Session { mode: Mode::Plan, member: &member, program: None, max_turns: 5 };
    let mut model = Script(vec![turn("", vec![call("1", "make")]), turn("planned", vec![])]);
    let mut tools = Fake::default();
    let mut m = start();
    run(&s, &mut model, &mut tools, &mut m, &mut |_| Answer::Yes);
    assert!(tools.ran.is_empty());
}

#[test]
fn an_unreadable_call_is_refused_and_a_loop_that_never_ends_is_cut() {
    let member = Rules::default();
    let s = Session { mode: Mode::Auto, member: &member, program: None, max_turns: 3 };
    let mut model = Script(vec![turn("", vec![call("1", "garbage")]), turn("", vec![call("2", "garbage")]), turn("", vec![call("3", "garbage")]), turn("late", vec![])]);
    let mut tools = Fake::default();
    let mut m = start();
    let o = run(&s, &mut model, &mut tools, &mut m, &mut |_| Answer::Yes);
    assert_eq!(o, Outcome::TurnLimit);
    assert!(last_result(&m).contains("unreadable"));
    assert!(tools.ran.is_empty());
}
