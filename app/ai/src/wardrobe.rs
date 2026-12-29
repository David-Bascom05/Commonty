//! Monty's wardrobe (core/ai/core/src/wardrobe.rs): the page's calls, and
//! the asking for something new. Who writes is who answers as Monty, and
//! nobody in their place. The page tries each program in the sealed box
//! before it is kept; what is kept is the very text that was answered.
use crate::by::{ask_away, by, By};
use crate::{change, load_path, now};
use commonty_ai::chat::new_id;
use commonty_ai::keep::Loaded;
use commonty_ai::runtime::backend::{Event, Flow, Job, Level, Limits, Message, Role};
use commonty_ai::wardrobe::{asks, asks_again, id_ok, plain, program, Thing, Wardrobe, INSTRUCTIONS, PATH};
use commonty_app_device::device::Device;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;

/// The last program answered and not kept yet, with the time the app was
/// opened for: one that failed is mended at most twice
struct Draft {
    of: (PathBuf, u64),
    code: String,
    said: Vec<Message>,
    mended: u8,
}
static DRAFT: Mutex<Option<Draft>> = Mutex::new(None);
const MENDS: u8 = 2;

fn read(d: &Device) -> Loaded<Wardrobe> {
    load_path(d, PATH, Wardrobe::parse, Wardrobe::merge)
}

fn write(d: &Device, to: impl Fn(&mut Wardrobe)) -> Result<(), String> {
    change(d, PATH, Wardrobe::parse, Wardrobe::merge, serde_json::to_vec, to)
}

fn view(d: &Device) -> Result<Value, String> {
    let w = read(d).for_write(Wardrobe::default())?;
    let who = by(d);
    Ok(json!({ "on": w.on, "wears": w.wears, "things": w.things, "gone": w.gone.keys().collect::<Vec<_>>(), "full": w.full(), "left": w.left(now()), "who": who.view(), "writes": who.away() }))
}

fn mine(d: &Device) -> Result<(PathBuf, u64), String> {
    Ok((d.dir.clone(), d.sitting().ok_or("locked")?))
}

fn draft() -> std::sync::MutexGuard<'static, Option<Draft>> {
    DRAFT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asks for a program; `why`: the last one was not taken, and is to be mended
fn make(d: &Device, why: Option<&str>) -> Result<Value, String> {
    let of = mine(d)?;
    let w = read(d).for_write(Wardrobe::default())?;
    if !w.on {
        return Err("Mania mode is off".into());
    }
    let who = by(d);
    let By::Provider(pin, _) = &who else { return Err("Monty needs a provider or ChatGPT to write something new".into()) };
    let (said, mended) = match why {
        Some(why) => {
            let last = draft().take().filter(|l| l.of == of && l.mended < MENDS).ok_or("there is nothing to mend")?;
            let mut said = last.said;
            said.extend([Message::text(Role::Assistant, format!("```js\n{}\n```", last.code)), Message::text(Role::User, asks_again(why))]);
            (said, last.mended + 1)
        }
        None => {
            if w.full() {
                return Err("The wardrobe is full".into());
            }
            if w.left(now()) == 0 {
                return Err("That was enough for today".into());
            }
            write(d, |w| w.ask(new_id(), now()))?;
            (vec![Message::text(Role::System, INSTRUCTIONS), Message::text(Role::User, asks(&w))], 0)
        }
    };
    let limits = Limits { max_output: 16_000, level: Some(Level::Thorough), ..Default::default() };
    let job = Job::Generate { messages: said.clone(), tools: vec![], limits, slot: None, shape: None, start: false };
    let mut text = String::new();
    ask_away(d, pin, &job, &mut |e| {
        if let Event::Text { text: t } = e {
            text += &t;
        }
        // an answer is longer than any program only when it is none; and a lock ends it
        if text.len() < 64_000 && mine(d).is_ok_and(|m| m == of) { Flow::Go } else { Flow::Stop }
    })?;
    if mine(d)? != of {
        return Err("locked".into());
    }
    let code = program(&text).ok_or("Nothing came of it this time")?;
    *draft() = Some(Draft { of, code: code.clone(), said, mended });
    Ok(json!({ "code": code, "mends": mended < MENDS }))
}

/// The program answered last is kept, with what the box read in it
fn keep(d: &Device, action: &Value) -> Result<(), String> {
    let of = mine(d)?;
    let last = draft().take().filter(|l| l.of == of).ok_or("there is nothing to keep")?;
    let word = |k: &str, most| plain(action[k].as_str().unwrap_or(""), most);
    let (id, at) = (new_id(), now());
    let t = Thing { id, code: last.code, name: Some(word("name", 40)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Something new".into()), reason: word("reason", 200), worn: action["worn"] == true, at };
    write(d, |w| {
        if !w.full() {
            w.things.insert(0, t.clone());
        }
    })
}

/// `what`: one of the page's `wardrobe…` calls; each gives the wardrobe as it is then, but for `wardrobeMake`
pub(crate) fn handle(d: &Device, what: &str, action: &Value) -> Result<Value, String> {
    let id = || action["id"].as_str().filter(|i| id_ok(i)).ok_or("which thing");
    match what {
        "wardrobe" => {}
        "wardrobeOn" => {
            let on = action["on"].as_bool().ok_or("on or off")?;
            write(d, |w| (w.on, w.on_at) = (on, now().max(w.on_at + 1)))?;
        }
        "wardrobeWear" => {
            let id = if action["id"] == "" { "" } else { id()? };
            write(d, |w| (w.wears, w.wears_at) = (id.into(), now().max(w.wears_at + 1)))?;
        }
        "wardrobeDrop" => {
            let id = id()?;
            write(d, |w| w.throw_away(id, now()))?;
        }
        "wardrobeMake" => return make(d, action.get("why").map(|w| w.as_str().unwrap_or(""))),
        "wardrobeKeep" => keep(d, action)?,
        _ => return Err("not an AI action".into()),
    }
    view(d)
}
