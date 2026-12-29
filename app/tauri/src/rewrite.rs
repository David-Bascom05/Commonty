//! The `rewrite` window command (docs/design/dictation.md, Commands on selected text): a text the person selected, changed as they said by
//! the model that answers as Monty. What is written over is the window's to do, once the person has seen the answer.
use crate::monty::Answers;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_monty::backend::{GenerateError, GenerateRequest};
use commonty_voice::{rewrite, select};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Which question is the last: an earlier one's answer is for nobody
#[derive(Default)]
struct Turn(Arc<AtomicU64>);
impl OfSitting for Turn {
    const APP: &'static str = "dictation";
}

pub fn turn(s: &Sitting) -> Result<Arc<AtomicU64>, String> {
    s.memory(|t: &mut Turn| t.0.clone()).ok_or_else(|| "locked".into())
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum Req {
    /// who would answer
    Who,
    /// `say`: the command, as it was said or as the page names it; `by`: the id of the one the page has named, who alone may be asked
    Change { text: String, say: String, by: String },
    Stop,
}

const NOBODY: &str = "There is no model to ask. Choose who answers as Monty in the settings of AI";

pub fn command(turn: &AtomicU64, by: &dyn Answers, action: &Value) -> Result<Value, String> {
    let req: Req = serde_json::from_value(action.clone()).map_err(|e| format!("not a rewrite request: {e}"))?;
    if let Req::Who = req {
        return Ok(json!({ "who": by.who().view() }));
    }
    let mine = turn.fetch_add(1, Ordering::SeqCst) + 1;
    let Req::Change { text, say, by: named } = req else { return Ok(json!({})) };
    let text = select::text(text).map_err(|e| e.to_string())?;
    let Some(command) = rewrite::command(&say) else {
        return Ok(json!({ "why": format!("\"{}\" is not a command", say.trim().chars().take(80).collect::<String>()) }));
    };
    let Some((told, given)) = rewrite::asked(&text, command) else {
        return Ok(json!({ "why": "Translating selected text is not here yet" }));
    };
    // chosen anew meanwhile, perhaps on another device: a text is sent to nobody whom the person has not read here
    let who = by.who();
    if who.id() != named {
        return Ok(json!({ "who": who.view() }));
    }
    let start = told.len();
    let ask = GenerateRequest { prompt: told + "\n" + &given, start: start + 1, grammar: String::new(), open: "", max_tokens: rewrite::most(&text), seed: 0 };
    let answer = by.generate(&ask, &mut |_| turn.load(Ordering::SeqCst) == mine);
    // stopped, or another was asked since
    if turn.load(Ordering::SeqCst) != mine {
        return Ok(json!({}));
    }
    Ok(match answer {
        Ok(g) => match rewrite::shown(&text, &g.text, command) {
            Ok(t) => json!({ "text": t }),
            Err(e) => json!({ "why": e.to_string() }),
        },
        Err(GenerateError::Stopped) => json!({}),
        Err(_) => json!({ "why": by.why().unwrap_or_else(|| NOBODY.into()) }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_monty::backend::{Generate, Generation};
    use std::cell::RefCell;

    struct Says(Result<&'static str, GenerateError>, RefCell<Vec<GenerateRequest>>);
    impl Generate for Says {
        fn generate(&self, r: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
            self.1.borrow_mut().push(r.clone());
            if !said("") {
                return Err(GenerateError::Stopped);
            }
            self.0.clone().map(|t| Generation { text: t.into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 })
        }
    }
    impl Answers for Says {}

    const BOX: &str = "own";

    fn ask(by: &Says, text: &str, say: &str) -> Value {
        command(&AtomicU64::new(0), by, &json!({ "do": "change", "text": text, "say": say, "by": BOX })).unwrap()
    }

    #[test]
    fn the_model_gets_our_instruction_and_the_text_and_not_what_was_said() {
        let by = Says(Ok("It is late."), RefCell::default());
        assert_eq!(ask(&by, "it are late ", "Please fix the grammar."), json!({ "text": "It is late. " }));
        let r = &by.1.borrow()[0];
        assert_eq!(&r.prompt[r.start..], "<text>it are late</text>");
        assert!(r.prompt[..r.start].contains("Correct the grammar") && !r.prompt.contains("Please fix"));
    }

    #[test]
    fn what_is_no_command_is_asked_of_nobody() {
        let by = Says(Ok("x"), RefCell::default());
        assert_eq!(ask(&by, "it are late", "Send it to Anna.")["why"], "\"Send it to Anna.\" is not a command");
        assert!(ask(&by, "it are late", "translate this")["why"].is_string());
        assert!(command(&AtomicU64::new(0), &by, &json!({ "do": "change", "text": "●●●●", "say": "shorter", "by": BOX })).is_err());
        assert!(by.1.borrow().is_empty());
    }

    #[test]
    fn why_there_is_no_answer_is_said() {
        assert_eq!(ask(&Says(Err(GenerateError::Unavailable), RefCell::default()), "it are late", "grammar")["why"], NOBODY);
        assert_eq!(ask(&Says(Ok("it are late"), RefCell::default()), "it are late", "grammar")["why"], "There is nothing to change");
    }

    #[test]
    fn a_stopped_answer_is_for_nobody() {
        struct Late<'a>(&'a AtomicU64);
        impl Generate for Late<'_> {
            fn generate(&self, _: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
                command(self.0, &Says(Ok(""), RefCell::default()), &json!({ "do": "stop" })).unwrap();
                assert!(!said("It"));
                Ok(Generation { text: "It is late.".into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 })
            }
        }
        impl Answers for Late<'_> {}
        let turn = AtomicU64::new(0);
        assert_eq!(command(&turn, &Late(&turn), &json!({ "do": "change", "text": "it are late", "say": "grammar", "by": BOX })).unwrap(), json!({}));
    }

    #[test]
    fn the_text_goes_to_nobody_but_the_one_the_page_has_named() {
        use commonty_app_ai::by::By;
        struct Now(By, RefCell<u32>);
        impl Generate for Now {
            fn generate(&self, _: &GenerateRequest, _: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
                *self.1.borrow_mut() += 1;
                Ok(Generation { text: "It is late.".into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 })
            }
        }
        impl Answers for Now {
            fn who(&self) -> By {
                self.0.clone()
            }
        }
        let company = |model: &str| By::Provider(serde_json::from_value(json!({ "provider": "k1", "model": model })).unwrap(), "Work key".into());
        let ask = |by: &Now, named: &str| command(&AtomicU64::new(0), by, &json!({ "do": "change", "text": "it are late", "say": "grammar", "by": named })).unwrap();
        // read as this device, chosen elsewhere since: the company, another model of it, nobody named yet
        for (now, named) in [(company("a"), By::Device(Some("m".into())).id()), (company("a"), company("b").id()), (company("a"), String::new()), (By::Unread, BOX.into())] {
            let by = Now(now, RefCell::default());
            assert_eq!(ask(&by, &named), json!({ "who": by.0.view() }));
            assert_eq!(*by.1.borrow(), 0, "{named}");
        }
        let by = Now(company("a"), RefCell::default());
        assert_eq!(ask(&by, &by.0.id()), json!({ "text": "It is late." }));
        assert!(command(&AtomicU64::new(0), &by, &json!({ "do": "change", "text": "it are late", "say": "grammar" })).is_err(), "a page that names nobody");
    }
}
