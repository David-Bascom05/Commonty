//! Commonty Voice, the voice keyboard on a phone (docs/design/dictation.md, Android voice input): what its keys do. The
//! keyboard itself (app/android, VoiceKeyboard.kt) shows what is said here and types what is given; every rule is here: which
//! field and which app may be dictated into, who hears it, what is kept, and that it ends when the keyboard goes.
use super::*;
use commonty_voice::field;

/// The field the keyboard types into, as Android describes it
struct Spot<'a> {
    rule: field::Field,
    app: Option<&'a str>,
    /// what stands before the cursor, a character is enough
    before: &'a str,
}

impl Spot<'_> {
    fn of(v: &Value) -> Spot<'_> {
        // Android's numbers are signed there and bits here
        let bits = |k: &str| v[k].as_i64().unwrap_or(0) as u32;
        Spot { rule: field::of(bits("type"), bits("options")), app: v["app"].as_str().filter(|a| !a.is_empty()), before: v["before"].as_str().unwrap_or("") }
    }

    /// The words as they go into the field: apart from the word before them
    fn placed(&self, words: &str) -> String {
        let apart = self.before.chars().last().is_some_and(|c| !c.is_whitespace() && !"([{\"'“‘«¿¡".contains(c) && !wide(c));
        if apart && words.chars().next().is_some_and(|c| c.is_alphanumeric() && !wide(c)) { format!(" {words}") } else { words.to_string() }
    }
}

/// A script written without spaces
fn wide(c: char) -> bool {
    matches!(c, '\u{0e00}'..='\u{0eff}' | '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}')
}

const NO_PASSWORDS: &str = "Not in a password field";

/// Why nothing can be said into it, and whether opening Commonty helps
type No = (String, bool);

fn may(device: &Device, into: &Spot) -> Result<(), No> {
    if !into.rule.microphone {
        return Err((NO_PASSWORDS.into(), false));
    }
    if device.this_sitting().is_none() {
        return Err(("Commonty is locked".into(), true));
    }
    if !on(device) {
        return Err((OFF.into(), true));
    }
    with_api(device, |api, _| {
        if api.current().0.mode_for(into.app).is_none() {
            return Err("Dictation is off in this app".into());
        }
        Ok(())
    })
    .map_err(|e| (e, false))?;
    someone_hears(device).map_err(|e| (e, true))
}

fn with_api<T>(device: &Device, f: impl FnOnce(&Api, &str) -> Result<T, String>) -> Result<T, String> {
    let id = device_id(device)?;
    let own = Own::new(device);
    f(&Api { files: &own, now: now(), device: &id, mac: false }, &id)
}

/// `{ "do": "look" | "begin" | "level" | "end" | "drop", "field": { type, options, app, before }, "run" }`. What cannot be done
/// comes back as `say`, with `open` when Commonty is where it can be mended. `device`: none before the first unlock.
pub fn keyboard(device: Option<&Device>, action: &Value) -> Value {
    let into = Spot::of(&action["field"]);
    let Some(device) = device else {
        return if into.rule.microphone { json!({ "say": "Commonty is locked", "open": true }) } else { json!({ "say": NO_PASSWORDS, "open": false }) };
    };
    let run = || action["run"].as_u64().ok_or_else(|| ("which recording".to_string(), false));
    // it became a password's while the person spoke: the recording is thrown away, whatever was asked of it
    if !into.rule.microphone && matches!(action["do"].as_str(), Some("level" | "end")) {
        if let (Ok(run), Ok(r)) = (run(), recorder(device)) {
            r.cancel_run(run);
        }
        return json!({ "say": NO_PASSWORDS, "open": false, "dropped": true });
    }
    let answer = (|| match action["do"].as_str() {
        Some("look") => may(device, &into).map(|()| json!({ "ok": true })),
        Some("begin") => {
            may(device, &into)?;
            let run = with_api(device, |api, _| begin_recording(device, api, Kind::Dictation, None)).map_err(|e| (e, false))?;
            // as a message of another app: it is thrown away when the keyboard no longer asks after it
            sitting(device).and_then(|s| s.memory(|l: &mut Live| l.talk = Some((run, std::time::Instant::now()))).ok_or("locked".into())).map_err(|e| (e, true))?;
            Ok(json!({ "run": run }))
        }
        Some("level") => {
            let mut l = level(device, Some(run()?)).map_err(|e| (e, false))?;
            l["heard"] = into.placed(l["heard"].as_str().unwrap_or("")).into();
            Ok(l)
        }
        Some("end") => {
            let run = run()?;
            let take = if into.rule.keep_history { Take::Run(run) } else { Take::Secret(run) };
            let done = with_api(device, |api, id| finish_recording(device, api, id, into.app, false, take)).map_err(|e| (e, false))?;
            // locked or turned off meanwhile: nothing is typed any more
            if device.this_sitting().is_none() || !on(device) {
                return Err(("Commonty is locked".into(), true));
            }
            Ok(json!({ "text": into.placed(done["text"].as_str().unwrap_or("")) }))
        }
        Some("drop") => {
            let run = run()?;
            recorder(device).map_err(|e| (e, false))?.cancel_run(run);
            Ok(json!({ "ok": true }))
        }
        _ => Err(("not something the keyboard does".into(), false)),
    })();
    answer.unwrap_or_else(|(say, open)| json!({ "say": if say == "locked" { "Commonty is locked".into() } else { say }, "open": open }))
}

/// The keyboard's calls, from its own service in the app's process
#[cfg(target_os = "android")]
pub(crate) mod bridge {
    use super::*;
    use jni::objects::{JClass, JString};
    use jni::sys::jstring;
    use jni::JNIEnv;
    use std::sync::OnceLock;

    static DEVICE: OnceLock<Device> = OnceLock::new();

    /// At an unlock. Before the first the keyboard is told that Commonty is locked
    pub fn reachable(device: &Device) {
        let _ = DEVICE.set(device.clone());
    }

    /// `Voice.ask(action: String): String` (Voice.kt), on the keyboard's own thread
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_org_commonty_app_Voice_ask<'a>(mut env: JNIEnv<'a>, _: JClass<'a>, action: JString<'a>) -> jstring {
        let asked: String = env.get_string(&action).map(String::from).unwrap_or_default();
        // a panic never crosses into Java
        let answer = std::panic::catch_unwind(|| keyboard(DEVICE.get(), &serde_json::from_str(&asked).unwrap_or(Value::Null))).unwrap_or_else(|_| json!({ "say": "That did not work", "open": false }));
        env.new_string(answer.to_string()).map_or(std::ptr::null_mut(), |s| s.into_raw())
    }
}
