// The walk's Monty: the app's own command and session, with a made-up box
// that writes word by word, and a made-up small model of this device. They
// answer while AI is on and the made-up box or device (walk_ai.rs) has its
// model, and nothing leaves the machine
use crate::monty::{command, Answers, Monty, Talk};
use crate::walk::APP;
use commonty_monty::backend::{choice, Generate, GenerateError, GenerateRequest, Generation};
use commonty_app_ai::by::By;
use commonty_monty::persist::MemStore;
use serde_json::{json, Value};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use tauri::Manager;

#[derive(Default)]
struct Made(Mutex<Option<String>>);

impl Answers for Made {
    fn small(&self) -> bool {
        !crate::walk_ai::box_answers() && crate::walk_ai::device_answers() && !self.who().away()
    }
    fn who(&self) -> By {
        if crate::walk_ai::monty_unread() {
            return By::Unread;
        }
        crate::walk_ai::montys().map_or(By::Own { sure: false }, |(pin, name)| By::Provider(serde_json::from_value(pin).unwrap(), name))
    }
    fn why(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
}

impl Generate for Made {
    fn generate(&self, r: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
        if self.who() == By::Unread {
            *self.0.lock().unwrap() = Some(commonty_app_ai::by::UNREAD.into());
            return Err(GenerateError::Unavailable);
        }
        let away = self.who().away();
        // a company gets the app's name and the guides, and nothing of the page
        if away && r.prompt.ends_with("how do I share an album?") && !r.prompt.contains("it means") && r.prompt.contains("\nguide:apps/photos/albums") {
            let text = "You choose who sees it.\n[guide:apps/photos/albums]";
            for w in text.split_inclusive(' ') {
                said(w);
            }
            return Ok(Generation { text: text.into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 });
        }
        // a model that says it did what it did not
        if away && r.prompt.ends_with("put yoga in my calendar") {
            let text = "Sure. I have added yoga to your calendar.";
            for w in text.split_inclusive(' ') {
                said(w);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            return Ok(Generation { text: text.into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 });
        }
        // what he would do: shown on a card, and done after a press
        let does = match r.prompt.lines().last() {
            Some("make a page with a packing list") => r#"DO {"do":"pages.new","title":"Packing list","text":"- [ ] Towels\n- [ ] Sun cream"}"#,
            Some("dentist on friday at half past three") => r#"DO {"do":"pages.new-event","title":"Dentist","day":"friday","time":"15:30"}"#,
            Some("translate into Spanish: The tap drips") => r#"DO {"do":"translate","text":"The tap drips\nCall Ann","into":"es"}"#,
            _ => "",
        };
        if away && !does.is_empty() && r.prompt.contains("\nDOING\n") {
            said(does);
            return Ok(Generation { text: does.into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 });
        }
        if away {
            *self.0.lock().unwrap() = Some("Your plan is used up for now".into());
            return Err(GenerateError::Unavailable);
        }
        if !crate::walk_ai::box_answers() && !self.small() {
            return Err(GenerateError::Unavailable);
        }
        let asked = r.prompt.lines().last().unwrap_or_default();
        // the code of the place with this title, as the list it is given has it
        let code = |title: &str| {
            let line = r.prompt.lines().find(|l| l.split_once(' ').is_some_and(|(c, t)| c.starts_with('p') && t.starts_with(&format!("{title}: "))));
            line.and_then(|l| l.split(' ').next()).unwrap_or("p0").to_string()
        };
        let (mut text, mut choices) = (String::new(), vec![]);
        let words: Vec<String> = match asked {
            "what did I send?" => vec![format!("[{}]", code("Sent"))],
            "my shows" => {
                choices.push(choice(r.open, [(code("Shows")[1..].into(), 0.6), (code("Movies &amp; TV")[1..].into(), 0.35)]));
                vec![format!("[{}]", code("Shows"))]
            }
            // a small one names places as they are called, here in steps it makes up
            "how do I see what I sent?" if self.small() && r.prompt.contains("\nmail.sent Sent: ") => ["Open the ", "**mail.sent** ", "page ", "and look."].map(String::from).to_vec(),
            "tell me a long story" => (1..500).map(|i| format!("word{i} ")).collect(),
            _ => "Six minutes for a soft yolk, ten for a firm one. Start when the water boils.".split_inclusive(' ').map(String::from).collect(),
        };
        std::thread::sleep(Duration::from_millis(400));
        for w in words {
            if !said(&w) || !crate::walk::unlocked() {
                return Err(GenerateError::Stopped);
            }
            text += &w;
            std::thread::sleep(Duration::from_millis(80));
        }
        Ok(Generation { text, choices, prompt_tokens: 0, output_tokens: 0 })
    }
}

pub fn monty(action: &Value) -> Result<Value, String> {
    static MONTY: LazyLock<(Monty, Talk, MemStore)> = LazyLock::new(Default::default);
    if !crate::walk::unlocked() {
        return Err("locked".into());
    }
    let turn = action["turn"].as_u64().unwrap_or(0);
    command(&MONTY.0, &MONTY.1, None, &MONTY.2, &Made::default(), action, &mut |words| {
        if let Some(w) = APP.get().and_then(|a| a.get_webview_window("main")) {
            let detail = json!({ "turn": turn, "text": words });
            let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-monty', {{ detail: {detail} }}));"));
        }
    })
}
