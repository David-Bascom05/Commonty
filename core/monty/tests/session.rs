use serde_json::json;
mod common;
use common::*;
use commonty_monty::actions::*;
use commonty_monty::backend::*;
use commonty_monty::codes::CodeTable;
use commonty_monty::decide::Settings;
use commonty_monty::decision::*;
use commonty_monty::extras::NoReference;
use commonty_monty::route::Route;
use commonty_monty::routines::{self, Entry, Script, Step};
use commonty_monty::session::*;
use commonty_monty::types::*;

struct AllowAll;
impl Rules for AllowAll {
    fn check(&self, _: &str, _: &Args) -> Rule {
        Rule::Allow
    }
    fn named_allow_for_risky(&self, _: &str, _: &Args) -> bool {
        false
    }
}
struct DenyAll;
impl Rules for DenyAll {
    fn check(&self, _: &str, _: &Args) -> Rule {
        Rule::Deny
    }
    fn named_allow_for_risky(&self, _: &str, _: &Args) -> bool {
        false
    }
}

fn env<'a>(b: &'a dyn Generate, reg: &'a Registry, st: &'a AppState, sl: &'a [ItemRef], rules: &'a dyn Rules, s: &'a Settings, now: u64) -> Env<'a> {
    Env { backend: b, route: Route::Device, settings: s, registry: reg, guides: &[], state: st, shortlist: sl, rules, reference: &NoReference, allowed_tools: &[], ctx: Default::default(), now, seed: 7, today: 10, roll: 1 }
}

fn gen(text: String) -> Result<Generation, GenerateError> {
    Ok(Generation { text, choices: vec![], prompt_tokens: 0, output_tokens: 0 })
}

fn codes(reg: &Registry, items: &[ItemRef]) -> CodeTable {
    CodeTable::build(&reg.without_forbidden(), items, 7)
}

#[test]
fn a_decided_do_asks_then_only_the_card_runs_it() {
    let reg = registry();
    let st = state();
    let sl = vec![item("d1", "folder", "Taxes 2026", Origin::Member)];
    let mut items = sl.clone();
    items.push(st.selection[0].clone());
    let c = codes(&reg, &items);
    let a = c.actions.iter().find(|(_, v)| *v == "files.move").unwrap().0.clone();
    let ic = |id: &str| c.items.iter().find(|(_, v)| v.id == id).unwrap().0.clone();
    let text = format!("{{\"k\":\"do\",\"a\":\"{a}\",\"x\":{{\"item\":\"{}\",\"to\":\"{}\"}}}}", ic("f1"), ic("d1"));
    let b = Scripted::new(vec![gen(text)]);
    let s = Settings::default();
    let rules = DenyAll;
    let mut sess = Session::new("c1", "files", "files.home", 0);
    // denied by the rules: refused, nothing runs
    let ev = sess.send("move it", &env(&b, &reg, &st, &sl, &rules, &s, 1), &mut |_| true);
    assert!(ev.iter().any(|e| matches!(e, Event::Text(t) if t.contains("rules"))));
    assert!(!ev.iter().any(|e| matches!(e, Event::Execute { .. })));
}

#[test]
fn unmatched_changes_ask_and_typed_yes_approves_nothing() {
    struct Mode0;
    impl Rules for Mode0 {
        fn check(&self, _: &str, _: &Args) -> Rule {
            Rule::Unmatched
        }
        fn named_allow_for_risky(&self, _: &str, _: &Args) -> bool {
            false
        }
    }
    let reg = registry();
    let st = state();
    let sl = vec![item("d1", "folder", "Taxes 2026", Origin::Member)];
    let mut items = sl.clone();
    items.push(st.selection[0].clone());
    let c = codes(&reg, &items);
    let a = c.actions.iter().find(|(_, v)| *v == "files.move").unwrap().0.clone();
    let ic = |id: &str| c.items.iter().find(|(_, v)| v.id == id).unwrap().0.clone();
    let mv = format!("{{\"k\":\"do\",\"a\":\"{a}\",\"x\":{{\"item\":\"{}\",\"to\":\"{}\"}}}}", ic("f1"), ic("d1"));
    let b = Scripted::new(vec![gen(mv), gen(r#"{"k":"say","t":"Okay."}"#.into())]);
    let s = Settings::default();
    let mut sess = Session::new("c1", "files", "files.home", 0);
    let rules = Mode0;
    let ev = sess.send("move invoice to taxes", &env(&b, &reg, &st, &sl, &rules, &s, 1), &mut |_| true);
    let ask = ev.iter().find_map(|e| if let Event::Ask { ask_id, text, .. } = e { Some((*ask_id, text.clone())) } else { None }).expect("an ask card");
    assert!(ask.1.contains("Taxes 2026"));
    // typing "yes" is a message like any other: no Execute
    let ev = sess.send("yes", &env(&b, &reg, &st, &sl, &rules, &s, 2), &mut |_| true);
    assert!(!ev.iter().any(|e| matches!(e, Event::Execute { .. })));
    assert_eq!(sess.asks.open_count(), 1);
    // the card's own button does
    let ev = sess.approve(ask.0, Choice::Approve, &env(&b, &reg, &st, &sl, &rules, &s, 3));
    assert!(matches!(&ev[0], Event::Execute { action, .. } if action == "files.move"));
}

#[test]
fn a_routine_is_interrupted_by_a_message_and_offered_back() {
    let reg = registry();
    let st = state();
    let c = codes(&reg, &[]);
    let r = c.routines.iter().find(|(_, v)| *v == "files.tour").unwrap().0.clone();
    let go = format!("{{\"k\":\"run\",\"r\":\"{r}\"}}");
    let b = Scripted::new(vec![gen(go), gen(r#"{"k":"say","t":"It is 3 pm."}"#.into())]);
    let s = Settings::default();
    let mut sess = Session::new("c1", "files", "files.home", 0);
    sess.scripts.insert(
        "files.tour".into(),
        Script {
            id: "files.tour".into(),
            title: "Files tour".into(),
            steps: vec![Entry::new(Step::Say("Welcome".into())), Entry::new(Step::Wait { on: routines::Wait::Control("files.share-button".into()), timeout_s: None }), Entry::new(Step::End)],
        },
    );
    let rules = AllowAll;
    let ev = sess.send("tour", &env(&b, &reg, &st, &[], &rules, &s, 1), &mut |_| true);
    assert!(ev.contains(&Event::Text("Welcome".into())));
    let ev = sess.send("what time is it", &env(&b, &reg, &st, &[], &rules, &s, 2), &mut |_| true);
    assert!(ev.contains(&Event::Text("It is 3 pm.".into())));
    let resume = ev.iter().find_map(|e| if let Event::Buttons(b) = e { Some(b.clone()) } else { None }).expect("resume offer");
    assert_eq!(resume[0].1, "Resume");
    // the prompt told the model a routine was paused: `ctl` was in the grammar
    assert!(b.seen.borrow()[1].grammar.contains("ctl ::="));
    let ev = sess.press(resume[0].0, &env(&b, &reg, &st, &[], &rules, &s, 3));
    assert!(!ev.contains(&Event::Done), "back on the wait, not finished");
    assert_eq!(sess.engine.status(), Some(routines::Status::Waiting));
}

#[test]
fn pressing_the_other_button_is_saved_as_a_correction() {
    let reg = registry();
    let st = state();
    let sl = vec![item("d1", "folder", "Taxes 2026", Origin::Member), item("d2", "folder", "Taxes 2025", Origin::Member)];
    let mut items = sl.clone();
    items.push(st.selection[0].clone());
    let c = codes(&reg, &items);
    let ic = |id: &str| c.items.iter().find(|(_, v)| v.id == id).unwrap().0.clone();
    let p = c.places.iter().find(|(_, v)| *v == "files.sharing").unwrap().0.clone();
    let text = format!("{{\"k\":\"go\",\"p\":\"{p}\",\"i\":\"{}\"}}", ic("d1"));
    let ch = ChoicePoint { field: "i".into(), options: vec![(ic("d1"), 0.5), (ic("d2"), 0.45)] };
    let b = Scripted::new(vec![Ok(Generation { text, choices: vec![ch], prompt_tokens: 0, output_tokens: 0 })]);
    let s = Settings::default();
    let rules = AllowAll;
    let mut sess = Session::new("c1", "files", "files.home", 0);
    let ev = sess.send("who has taxes shared", &env(&b, &reg, &st, &sl, &rules, &s, 1), &mut |_| true);
    let bs = ev.iter().find_map(|e| if let Event::Buttons(b) = e { Some(b.clone()) } else { None }).unwrap();
    assert_eq!(bs.len(), 2);
    assert!(!ev.iter().any(|e| matches!(e, Event::Go { .. })), "nothing opened yet");
    let ev = sess.press(bs[1].0, &env(&b, &reg, &st, &sl, &rules, &s, 2));
    assert!(matches!(&ev[0], Event::Go { item: Some(i), .. } if i == "d2"));
    assert_eq!(sess.corrections.all().len(), 1);
}

#[test]
fn no_model_offers_the_lists_and_every_monty_line_answers_something() {
    let reg = registry();
    let st = state();
    let b = Scripted::new(vec![Err(GenerateError::Unavailable)]);
    let s = Settings::default();
    let rules = AllowAll;
    let mut sess = Session::new("c1", "files", "files.home", 0);
    let ev = sess.send("hi", &env(&b, &reg, &st, &[], &rules, &s, 1), &mut |_| true);
    assert!(ev.contains(&Event::NoModel));
    assert!(sess.chat.msgs.iter().filter(|m| !m.from_member).all(|m| m.answers.is_some()));
}

#[test]
fn voice_goes_through_the_same_send() {
    // voice mode transcribes, then sends the text like typing: same path, same rules
    let reg = registry();
    let st = state();
    let b = Scripted::new(vec![]);
    let s = Settings::default();
    let rules = AllowAll;
    let mut sess = Session::new("c1", "files", "files.home", 0);
    let ev = sess.send("what's your favourite programming language", &env(&b, &reg, &st, &[], &rules, &s, 1), &mut |_| true);
    assert!(ev.contains(&Event::Text("Python, naturally.".into())));
}

#[test]
fn events_are_plain_typed_records() {
    let j = Event::Ask { ask_id: 3, text: "<b>x</b>".into(), offers_always: false, action: "a.b".into(), args: vec![("title".into(), Value::Str("t".into()))] }.to_json();
    assert_eq!(j["t"], "ask");
    assert_eq!((&j["action"], &j["args"]["title"]), (&json!("a.b"), &json!("t")));
    assert_eq!(j["text"], "<b>x</b>", "data, drawn as text by the window");
    // an Execute never carries the arguments to the window
    let j = Event::Execute { action: "files.move".into(), args: vec![("x".into(), Value::Int(1))] }.to_json();
    assert!(j.get("args").is_none());
}

#[test]
fn finishing_a_chat_runs_the_pass_over_the_members_words() {
    let reg = registry();
    let st = state();
    let b = Scripted::new(vec![]);
    let s = Settings::default();
    let rules = AllowAll;
    let mut sess = Session::new("c1", "files", "files.home", 0);
    sess.send("what's your favourite programming language", &env(&b, &reg, &st, &[], &rules, &s, 1), &mut |_| true);
    let b2 = Scripted::text(r#"["Asks about languages"]"#);
    assert_eq!(sess.finish(&b2, 9), 1);
    let p = &b2.seen.borrow()[0].prompt;
    assert!(p.contains("favourite programming language") && !p.contains("Python, naturally"), "Monty's own words are not in it");
    assert!(sess.memory.notes()[0].new);
}

/// What the open screen does and can take back needs no card; after words
/// somebody else wrote it does, and a risky thing always
#[test]
fn what_is_at_hand_is_done_at_once_unless_foreign_words_were_read() {
    use commonty_monty::actions::{gate, AskWhy, Gate, Mode, Rule, Rules};
    use commonty_monty::types::{Action, Effect};
    struct Hand(Rule);
    impl Rules for Hand {
        fn check(&self, _: &str, _: &commonty_monty::decision::Args) -> Rule { self.0 }
        fn named_allow_for_risky(&self, _: &str, _: &commonty_monty::decision::Args) -> bool { false }
        fn at_hand(&self, id: &str) -> bool { id == "a.near" }
    }
    let of = |id: &str, effect| Action { id: id.into(), title: "x".into(), description: String::new(), params: vec![], effect };
    let g = |id: &str, effect, rule, tainted| gate(&of(id, effect), &vec![], &Hand(rule), tainted, Mode::Default);
    assert_eq!(g("a.near", Effect::Change, Rule::Unmatched, false), Gate::Now);
    assert_eq!(g("a.near", Effect::Change, Rule::Unmatched, true), Gate::Ask { why: AskWhy::Foreign });
    assert_eq!(g("a.near", Effect::Change, Rule::Deny, false), Gate::Refuse);
    assert_eq!(g("a.near", Effect::Change, Rule::Ask, false), Gate::Ask { why: AskWhy::ByRule });
    assert_eq!(g("a.near", Effect::Risky, Rule::Unmatched, false), Gate::Ask { why: AskWhy::Risky });
    assert_eq!(g("a.far", Effect::Change, Rule::Unmatched, false), Gate::Ask { why: AskWhy::ByMode });
}
