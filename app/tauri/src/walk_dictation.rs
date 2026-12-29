// The walk's Dictation, made up: a speech model that is downloaded when asked, a
// recorder that hears two words and makes no sound, two things said, a folder
// and three texts (what the real one says: app/dictation/src/lib.rs, `dictation`)
use serde_json::{json, Value};
use std::sync::Mutex;

struct Said {
    /// notes of a meeting that was not saved are there
    left: bool,
    model: bool,
    /// the faster of the two small models was asked for
    faster: bool,
    // the other device the last recording went to, which has a model
    // what is being recorded: "dictate" or "meeting"
    recording: Option<String>,
    // the next stop goes wrong
    stuck: bool,
    /// one that failed waits for another try
    kept: bool,
    history: Vec<Value>,
    texts: Vec<Value>,
    device: Value,
    account: Value,
    vocabulary: Value,
    /// the shortcut of the person's own, on a desktop that lets no app set one
    own: Value,
    /// what the command shortcut took from another app
    taken: Value,
}

static STATE: Mutex<Option<Said>> = Mutex::new(None);

fn text(id: &str, kind: &str, folder: &str, title: &str, words: &str) -> Value {
    json!({ "id": id, "kind": kind, "folder": folder, "title": title, "text": words, "created": 1_790_000_000u64, "edited": 1_790_000_000u64 })
}

fn begin() -> Said {
    Said {
        model: false,
        faster: false,
        left: true,
        recording: None,
        stuck: false,
        kept: false,
        history: vec![
            json!({ "id": "h2", "text": "The ferry leaves at seven, so be there at half past six.", "app": "Thunderbird", "lang": "en", "at": 1_790_000_500u64 }),
            json!({ "id": "h1", "text": "Buy bread and milk.", "app": "Notes", "lang": "en", "at": 1_790_000_100u64 }),
        ],
        texts: vec![
            text("n1", "dictation", "", "Shopping", "Bread, milk and a lamp."),
            text("n2", "dictation", "Travel", "Ferry", "Seven o'clock from the north pier."),
            text("m1", "meeting", "", "Harbour plan", "We begin in May."),
        ],
        device: json!({ "hotkey": "Ctrl+Alt+Space", "command_hotkey": "Ctrl+Alt+C", "languages": [] }),
        account: json!({ "clean_up": true, "clean_up_chinese": false, "history": "month", "subtitles_for_movies": false,
            "modes": [{ "app": "KeePassXC", "mode": "raw", "never": true }, { "app": "Konsole", "mode": "code", "never": false }] }),
        vocabulary: json!({ "words": [{ "text": "Commonty", "edited": 1, "deleted": false }], "corrections": [] }),
        own: Value::Null,
        taken: Value::Null,
    }
}

fn model(role: &str, name: &str, size: u64, ready: bool, required: bool, note: &str) -> Value {
    json!({ "role": role, "name": name, "size": size, "ready": ready, "required": required, "note": note, "from": "huggingface.co", "got": null, "kept": 0, "paused": false })
}

pub fn dictation(action: &Value) -> Result<Value, String> {
    let mut held = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = held.get_or_insert_with(begin);
    let asked = |name: &str| action[name].as_str().unwrap_or_default().to_string();
    let has = |v: &Value, q: &str| ["title", "text"].iter().any(|k| v[*k].as_str().unwrap_or_default().to_lowercase().contains(&q.to_lowercase()));
    match asked("do").as_str() {
        "state" => Ok(json!({ "account": s.account, "device": s.device, "vocabulary": s.vocabulary, "apps": [{ "app": "Slack", "key": "slack", "lines": false, "tone": s.account["tones"]["slack"] }, { "app": "thunderbird", "key": "thunderbird", "lines": true, "tone": null }], "counts": { "history": s.history.len(), "library": s.texts.len() } })),
        "models" => {
            let small = |role: &str, name: &str, size: u64, faster: bool, note: &str| {
                let mut m = model(role, name, size, s.model && s.faster == faster, !faster && !s.model, note);
                m["hears"] = json!(s.model && s.faster == faster);
                m["instead"] = json!(s.model);
                m
            };
            Ok(json!({ "models": [
            small("small", "Whisper small", 190_970_585, false, "speech, in 99 languages. Makes many mistakes in Chinese"),
            small("base", "Whisper base", 60_592_723, true, "faster, with more mistakes, above all when others talk nearby"),
            model("ears", "Qwen3-ASR 0.6B", 1_019_142_080, false, false, "fewer mistakes, in 30 languages. The one to choose for Chinese, with 22 dialects"),
            model("brain", "Qwen3.5 2B", 1_280_835_840, true, false, "tidies what you said"),
            ] }))
        }
        "download" => {
            s.model = true;
            s.faster = asked("role") == "base";
            Ok(json!({ "ok": true }))
        }
        "status" => Ok(json!({ "hotkey": "on", "notice": null, "kept": s.kept, "trigger": null, "said": s.history.len(), "own": s.own, "command": s.own.is_null().then_some("on"), "secretUnknown": true })),
        // what the command shortcut took from another app, and what became of it there
        "walk_take" => {
            s.taken = action["taken"].clone();
            Ok(json!({}))
        }
        "taken" => Ok(s.taken.clone()),
        "armTaken" => {
            s.taken["armed"] = json!(!action["then"].is_null());
            s.taken["then"] = action["then"].clone();
            Ok(json!({}))
        }
        // the key was pressed in the other app
        "walk_pressed" => {
            s.taken["written"] = json!(s.taken["then"] != "back");
            s.taken["armed"] = json!(false);
            Ok(json!({}))
        }
        "leaveTaken" => {
            s.taken = Value::Null;
            Ok(json!({}))
        }
        "writeTaken" if s.taken["app"] == "Gone" => Err("The window the text came from did not come back".into()),
        "writeTaken" | "writeBack" => {
            s.taken["written"] = json!(asked("do") == "writeTaken");
            Ok(json!({ "lines": true }))
        }
        // a GNOME that lets no app set a shortcut, or a KDE that does not know the app, for the settings page
        "gnome" | "setShortcut" | "dropShortcut" => {
            if action["file"] == true || s.own["file"].is_string() {
                let set = asked("do") == "setShortcut";
                s.own = json!({ "file": "~/.local/share/applications/org.commonty.app.desktop", "set": set, "works": set });
                return Ok(json!({ "ok": true }));
            }
            if action["of"] == "command" {
                s.own["command"] = action["key"].clone();
                return Ok(json!({ "key": action["key"] }));
            }
            s.own = json!({ "key": action["key"], "keys": ["F9", "F8", "Scroll_Lock"] });
            Ok(json!({ "key": action["key"] }))
        }
        // one that the engine failed
        "walk_kept" | "dropKept" => {
            s.kept = asked("do") == "walk_kept";
            Ok(json!({ "ok": true }))
        }
        "level" => Ok(json!({ "level": if s.recording.is_some() { 0.2 } else { 0.0 }, "recording": s.recording.as_ref().map(|_| 2), "heard": s.recording.as_ref().map(|_| "good morning"), "run": s.recording.as_ref().map(|_| 1), "talk": s.recording.as_deref() == Some("talk") })),
        // spoken into a message of another app
        "talk" => {
            s.recording = Some("talk".into());
            Ok(json!({ "run": 1 }))
        }
        "talked" => {
            s.recording = None;
            Ok(json!({ "text": "Good morning." }))
        }
        // the shortcut's recording, which the window did not start
        "start" => {
            if !s.model {
                return Err("Dictation needs its speech model first: download it on the Record page".into());
            }
            s.recording = Some(asked("mode"));
            Ok(json!({ "recording": true }))
        }
        "stuck" => {
            s.stuck = true;
            Ok(json!({ "ok": true }))
        }
        "stop" => {
            let mode = s.recording.take().ok_or("Not recording")?;
            if std::mem::take(&mut s.stuck) {
                return Err("The speech engine stopped".into());
            }
            if mode == "meeting" {
                s.texts.push(text("m2", "meeting", "", "Good morning", "Good morning."));
            } else {
                s.history.insert(0, json!({ "id": "h3", "text": "Good morning.", "app": null, "lang": "en", "at": 1_790_000_900u64 }));
            }
            Ok(json!({ "text": "Good morning." }))
        }
        "note" => Ok(json!({ "ok": true })),
        "history" => Ok(json!({ "records": s.history.iter().filter(|r| has(r, &asked("query"))).collect::<Vec<_>>() })),
        "deleteHistory" => {
            s.history.retain(|r| r["id"] != action["id"]);
            Ok(json!({ "ok": true }))
        }
        // what a correction may teach is found by the real rules
        "correct" => {
            let to = asked("text");
            let known: commonty_voice::vocab::Vocabulary = serde_json::from_value(s.vocabulary.clone()).map_err(|e| e.to_string())?;
            let r = s.history.iter_mut().find(|r| r["id"] == action["id"]).ok_or("That dictation is not here any more")?;
            let ask = known.to_ask(r["text"].as_str().unwrap_or(""), &to);
            r["text"] = json!(to);
            Ok(json!({ "record": r, "ask": ask }))
        }
        "learnFrom" => {
            if action["say"].as_str().is_some_and(|w| !commonty_voice::rewrite::learns(w)) {
                return Ok(json!({ "other": true }));
            }
            let known: commonty_voice::vocab::Vocabulary = serde_json::from_value(s.vocabulary.clone()).map_err(|e| e.to_string())?;
            let r = json!({ "id": s.history.first().map(|r| r["id"].clone()), "ask": known.to_ask_of("I use common tea every day.", &asked("text")) });
            Ok(if r["ask"] == json!([]) { json!({ "ask": [], "why": commonty_voice::api::NOTHING_TO_LEARN }) } else { r })
        }
        "learn" => {
            let rule = json!({ "heard": action["heard"], "written": action["written"], "edited": 1_790_001_000u64, "deleted": false, "learnt": true });
            s.vocabulary["corrections"].as_array_mut().ok_or("no corrections")?.push(rule);
            Ok(json!({ "ok": true }))
        }
        "unlearn" => {
            s.vocabulary["corrections"].as_array_mut().ok_or("no corrections")?.retain(|c| c["heard"] != action["heard"]);
            Ok(json!({ "ok": true }))
        }
        "dontLearn" => Ok(json!({ "ok": true })),
        "library" => {
            let (q, folder) = (asked("query"), asked("folder"));
            let kinds = action["kinds"].as_array().cloned().unwrap_or_default();
            let of_kind: Vec<&Value> = s.texts.iter().filter(|t| kinds.contains(&t["kind"])).collect();
            let entries: Vec<&&Value> = of_kind.iter().filter(|t| if q.is_empty() { t["folder"] == folder.as_str() } else { has(t, &q) }).collect();
            let folders: Vec<&str> = of_kind.iter().filter(|_| q.is_empty() && folder.is_empty()).filter_map(|t| t["folder"].as_str()).filter(|f| !f.is_empty()).collect();
            let left = if s.left && kinds.contains(&json!("meeting")) { json!([{ "id": "m0", "at": 1_790_000_300u64 }]) } else { json!([]) };
            Ok(json!({ "entries": entries, "folders": folders, "left": left }))
        }
        "keepNotes" => {
            s.left = false;
            let e = text("m0", "meeting", "", "Meeting 9", "# Meeting 9\n\n## My notes\n\n- [0:12] Ask about the pier\n");
            s.texts.push(e.clone());
            Ok(json!({ "entry": e }))
        }
        "put" => {
            let mut e = action["entry"].clone();
            e["edited"] = json!(1_790_001_000u64);
            match s.texts.iter_mut().find(|t| t["id"] == e["id"]) {
                Some(t) => *t = e.clone(),
                None => s.texts.push(e.clone()),
            }
            Ok(json!({ "entry": e }))
        }
        "remove" => {
            s.texts.retain(|t| t["id"] != action["id"]);
            Ok(json!({ "ok": true }))
        }
        "setAccount" => {
            s.account = action["account"].clone();
            Ok(json!({ "account": s.account }))
        }
        "setDevice" => {
            s.device = action["device"].clone();
            Ok(json!({ "device": s.device }))
        }
        "setVocabulary" => {
            s.vocabulary = action["vocabulary"].clone();
            Ok(json!({ "vocabulary": s.vocabulary }))
        }
        _ => Err("not something Dictation does".into()),
    }
}

/// The real command (rewrite.rs), and a made-up model that knows one sentence: this device's, or a company's once `walk_company` says so
pub fn rewrite(action: &Value) -> Result<Value, String> {
    use commonty_monty::backend::{Generate, GenerateError, GenerateRequest, Generation};
    static COMPANY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if action["do"] == "walk_company" {
        COMPANY.store(action["on"] == true, std::sync::atomic::Ordering::SeqCst);
        return Ok(json!({}));
    }
    struct Made;
    impl crate::monty::Answers for Made {
        fn who(&self) -> commonty_app_ai::by::By {
            use commonty_app_ai::by::By;
            match COMPANY.load(std::sync::atomic::Ordering::SeqCst) {
                true => By::Provider(serde_json::from_value(json!({ "provider": "k1", "model": "m" })).unwrap_or_default(), "Work key".into()),
                false => By::Device(None),
            }
        }
    }
    impl Generate for Made {
        fn generate(&self, r: &GenerateRequest, _: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
            let text = if r.prompt.ends_with("<text>it are late.</text>") { "It is late." } else { "" };
            Ok(Generation { text: text.into(), choices: vec![], prompt_tokens: 0, output_tokens: 0 })
        }
    }
    static TURN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    crate::rewrite::command(&TURN, &Made, action)
}
