//! The `monty` window command (docs/design/monty.md, Typed requests). The
//! window sends words and button ids; the logic is `commonty-monty`'s
//! `Session`. The person's own box decides and answers (app/ai, boxes.rs), or
//! the model already on this device (local.rs), where their setting for AI
//! allows it; with neither a message answers "no model". Nothing is downloaded
//! for him.
//!
//! A conversation is held for its sitting: a lock ends the answer being
//! written and drops it. Each message, Stop and Close ends the one before.

use commonty_ai::runtime::backend::{Done, Event, Flow, Finish, Job, Level, Limits, Message, Role, Shape};
use commonty_app_ai::boxes;
use commonty_app_ai::by::{self, By};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_monty::actions::Choice;
use commonty_monty::backend::{ask, choice, Generate, GenerateError, GenerateRequest, Generation};
use commonty_monty::decide::{warm, Settings};
use commonty_monty::face::{hat_for, Clock, Ctx as FaceCtx, Face, HATS};
use commonty_monty::extras::NoReference;
use commonty_monty::persist::{join_of, load_corrections, load_memory, save_corrections, save_memory, Join, Store};
use commonty_monty::route::Route;
use commonty_monty::session::{Env, NoRuntime, NoRules, Session};
use commonty_monty::types::{AppState, Guide, Registry};
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// The places, tours and actions of the apps this build has, from every app's
/// own manifest (`commonty-monty-all`), minus the apps the member (or the
/// organisation, in its space) has switched off. The manifests are checked
/// once; a registry that does not validate shows nothing rather than half.
fn live() -> Option<&'static commonty_monty_all::api::Registry> {
    static LIVE: OnceLock<Option<commonty_monty_all::api::Registry>> = OnceLock::new();
    LIVE.get_or_init(|| commonty_monty_all::live().ok()).as_ref()
}

fn live_registry(off: &[String]) -> Registry {
    match live() {
        Some(r) => commonty_monty::adapt::registry(&r.available(&commonty_monty_all::space_without(off))),
        None => Registry::default(),
    }
}

/// The apps' tours, each with its steps; the window plays those it can
/// (monty/tours.js)
fn tours(off: &[String]) -> Vec<serde_json::Value> {
    let Some(r) = live() else { return vec![] };
    let on = r.available(&commonty_monty_all::space_without(off));
    let said = |(_, t): &(_, &commonty_monty_all::api::manifest::Routine)| serde_json::json!({ "id": t.id, "title": t.title, "description": t.description, "steps": t.steps });
    on.routines.iter().filter(|(_, t)| t.params.is_empty()).map(said).collect()
}

struct Inner {
    session: Option<Session>,
    /// false while what is kept could not be read: then nothing of it is used
    /// or written (an unreadable file is not an empty one)
    memory_ok: bool,
    corrections_ok: bool,
}

/// The conversation of one sitting
pub struct Talk {
    /// held while an answer is written
    inner: Mutex<Inner>,
    /// what is written is for this one; a later one ends it
    turn: AtomicU64,
    /// Settings changed what he remembers
    changed: AtomicBool,
    /// which cards were done, for the next answer: `inner` may be held till then
    did: Mutex<Vec<(u64, bool)>>,
}

impl Default for Talk {
    fn default() -> Self {
        Talk { inner: Mutex::new(Inner { session: None, memory_ok: true, corrections_ok: true }), turn: AtomicU64::new(0), changed: AtomicBool::new(false), did: Mutex::default() }
    }
}

const APP: &str = "monty";

#[derive(Default)]
struct Held(Arc<Talk>);
impl OfSitting for Held {
    const APP: &'static str = APP;
}

/// The conversation of this sitting
pub fn talk(s: &Sitting) -> Result<Arc<Talk>, String> {
    s.memory(|h: &mut Held| h.0.clone()).ok_or_else(|| "locked".into())
}

/// The face's counters live on this device only, never synced
pub struct Monty(Mutex<Face>);

impl Default for Monty {
    fn default() -> Self {
        Monty(Mutex::new(Face::new(now() ^ 0xA5A5_5A5A)))
    }
}

/// Who answers as Monty
pub trait Answers: Generate {
    /// it is a small model of this device, asked in its own form
    fn small(&self) -> bool {
        false
    }
    fn who(&self) -> By {
        By::Own { sure: false }
    }
    /// why the one who was asked did not answer, in a line
    fn why(&self) -> Option<String> {
        None
    }
}

/// Who the person chose (app/ai, by.rs)
pub struct Mine<'a> {
    sitting: &'a Sitting,
    /// chosen once: the form of a message is its model's
    by: OnceLock<By>,
    why: Mutex<Option<String>>,
}

impl<'a> Mine<'a> {
    pub fn new(sitting: &'a Sitting) -> Self {
        Mine { sitting, by: OnceLock::new(), why: Mutex::default() }
    }
    fn by(&self) -> &By {
        self.by.get_or_init(|| by::by(self.sitting.device()))
    }
    /// Said to the person, who then chooses: nobody else is asked in its place
    fn failed(&self, r: Result<Generation, GenerateError>, line: &str) -> Result<Generation, GenerateError> {
        if let Err(GenerateError::Unavailable | GenerateError::Failed(_)) = r {
            self.why.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| line.into());
        }
        r
    }
}

impl Answers for Mine<'_> {
    fn small(&self) -> bool {
        matches!(self.by(), By::Device(_))
    }
    fn who(&self) -> By {
        self.by().clone()
    }
    fn why(&self) -> Option<String> {
        self.why.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Generate for Mine<'_> {
    fn generate(&self, r: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
        match self.by() {
            By::Device(Some(model)) => self.failed(here(self.sitting, model, r, said), "This device's model can't answer now"),
            By::Device(None) => self.failed(Err(GenerateError::Unavailable), "This device has no model now"),
            By::Own { sure: true } => self.failed(OnBox(self.sitting).generate(r, said), "Your box can't answer now"),
            // none is known: there is nobody to speak of
            By::Own { sure: false } => OnBox(self.sitting).generate(r, said),
            By::Unread => self.failed(Err(GenerateError::Unavailable), by::UNREAD),
            By::Provider(pin, _) => {
                let s = self.sitting;
                written(s, |out| by::ask_away(s.device(), pin, &far(r), out), r, said).or_else(|(e, line)| match line {
                    Some(line) => self.failed(Err(e), &line),
                    None => Err(e),
                })
            }
        }
    }
}

/// A request as a provider is asked it, with the limits of a chat
fn far(r: &GenerateRequest) -> Job {
    match job(r) {
        Job::Generate { messages, tools, slot, .. } => Job::Generate { messages, tools, limits: Limits { max_output: r.max_tokens as u32, level: Some(Level::Quick), ..Default::default() }, slot, shape: None, start: false },
        other => other,
    }
}

/// A request as this device's model is asked it: the likeliest, as on a box
fn job(r: &GenerateRequest) -> Job {
    let (start, rest) = r.prompt.split_at(r.start);
    let mut messages = vec![Message::text(Role::User, rest.trim_start())];
    if !start.is_empty() {
        messages.insert(0, Message::text(Role::System, start.trim_end()));
    }
    let shape = (!r.grammar.is_empty()).then(|| Shape { grammar: r.grammar.clone(), choice: r.open.into() });
    let limits = Limits { max_output: r.max_tokens as u32, temperature: Some(0.0), top_p: Some(1.0), seed: None, level: None };
    Job::Generate { messages, tools: vec![], limits, slot: None, shape, start: !start.is_empty() }
}

fn here(s: &Sitting, model: &str, r: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
    written(s, |out| commonty_app_ai::run_on_this_device(s.device(), model, &job(r), out), r, said).map_err(|(e, _)| e)
}

type Out<'a> = &'a mut dyn FnMut(Event) -> Flow;

/// The words `run` writes, told as they come; or why there are none, and its own line for that
fn written(s: &Sitting, run: impl FnOnce(Out) -> Result<Done, String>, r: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, (GenerateError, Option<String>)> {
    if !said("") {
        return Err((GenerateError::Stopped, None));
    }
    let mut g = Generation { text: String::new(), choices: vec![], prompt_tokens: 0, output_tokens: 0 };
    let done = run(&mut |e| {
        let go = s.now() && match e {
            Event::Text { text } => {
                g.text += &text;
                said(&text)
            }
            Event::Choice { options } => {
                g.choices.push(choice(r.open, options));
                true
            }
            // it is still reading: Stop is heard
            _ => said(""),
        };
        if go { Flow::Go } else { Flow::Stop }
    });
    match done {
        Ok(d) if d.finish == Finish::Stopped => Err((GenerateError::Stopped, None)),
        Ok(_) => Ok(g),
        // removed meanwhile, or it did not load
        Err(e) if g.text.is_empty() && s.now() => Err((GenerateError::Unavailable, Some(e))),
        Err(e) => Err((GenerateError::Failed(e.clone()), Some(e))),
    }
}

/// The person's own box
struct OnBox<'a>(&'a Sitting);

impl Generate for OnBox<'_> {
    fn generate(&self, r: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
        if !said("") {
            return Err(GenerateError::Stopped);
        }
        let on = boxes::own(self.0).ok_or(GenerateError::Unavailable)?;
        let mut g = Generation { text: String::new(), choices: vec![], prompt_tokens: 0, output_tokens: 0 };
        let done = boxes::ask_own(self.0, &on, &ask(r), &mut |v| {
            if v["type"] == "choice" {
                g.choices.push(choice(r.open, serde_json::from_value::<Vec<(String, f64)>>(v["options"].clone()).unwrap_or_default()));
            }
            // its signs of life carry no words
            let words = if v["type"] == "text" { v["text"].as_str().unwrap_or("") } else { "" };
            g.text += words;
            if said(words) { Flow::Go } else { Flow::Stop }
        });
        match done {
            Ok(d) if d["type"] == "stopped" => Err(GenerateError::Stopped),
            Ok(_) => Ok(g),
            // away, busy or out of memory: as if there were none
            Err(_) if g.text.is_empty() => Err(GenerateError::Unavailable),
            Err(e) => Err(GenerateError::Failed(e)),
        }
    }
}

/// The panel was opened: the box, or this device's model, is made ready
/// behind the window
pub fn open(s: &Sitting, can: &[String], off: &[String]) {
    let registry = openable(live_registry(off), can);
    s.device().behind(APP, move |s| {
        let by = Mine::new(s);
        // nothing goes to a company before the person has asked something
        if by.who().away() {
            return;
        }
        let _ = by.generate(&warm(&registry, &settings_of(&by)), &mut |_| s.now());
    });
}

fn settings_of(by: &dyn Answers) -> Settings {
    if by.who().away() { Settings::at_a_provider() } else if by.small() { Settings::on_a_device() } else { Settings::on_a_box() }
}

/// Only the places the window can open
fn openable(mut r: Registry, can: &[String]) -> Registry {
    r.places.retain(|p| can.contains(&p.id));
    r
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FaceReq {
    visible: bool,
    idle_s: u64,
    panel_open: bool,
    point_running: bool,
    modal: bool,
    form_focus: bool,
    other_app_front: bool,
    reduced_motion: bool,
    minute: u16,
    month: u8,
    dom: u8,
    day: u32,
    /// what the window kept of the counters from an earlier run
    kept: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Req {
    /// `can`: the places the window can open; `does`: what of does.rs it can do
    /// `page`: the name of the app that is open, which is all a company is
    /// told of it; `guides`: those of Docs
    Send { text: String, #[serde(default)] state: Box<AppState>, #[serde(default)] page: String, #[serde(default)] guides: Vec<Guide>, #[serde(default)] off: Vec<String>, #[serde(default)] can: Vec<String>, #[serde(default)] does: Vec<String> },
    /// who answers now
    Who,
    /// the panel was opened
    Open { #[serde(default)] off: Vec<String>, #[serde(default)] can: Vec<String> },
    /// the answer being written ends where it is
    Stop,
    Press { id: u64 },
    Answer { ask_id: u64, choice: String },
    /// the window did what a card said after its press, or could not
    Did { ask_id: u64, ok: bool },
    Close,
    /// Settings, Monty: what he remembers, visible and editable
    MemoryList,
    /// ids are 64-bit and travel as text: the window's numbers lose their low bits
    MemoryEdit { id: String, text: String },
    MemoryDelete { id: String },
    MemoryDeleteAll,
    MemorySwitch { on: bool },
    Face(FaceReq),
    /// a look the face gave was really shown
    Shown,
    Tuck,
    Untuck,
}

// all it holds of a sitting ends with the panel's own (`forget` at a lock)
struct Service;
impl commonty_app_device::hooks::Service for Service {
    fn forget(&self, _: &crate::device::Device, _: u64) {}
}
pub fn register() {
    commonty_app_device::hooks::register("monty", &Service);
}

/// The member's own sealed files, through the device: nothing else is written.
pub struct DeviceStore<'a>(pub &'a crate::device::Device);

impl Store for DeviceStore<'_> {
    /// Ok(None) only when there is no such file; a read that fails is an error
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        // what sync kept beside it joined in; no name but the two has a join
        let join = join_of(name).ok_or_else(|| format!("{name} is not Monty's"))?;
        self.0.saves("monty").update_joined(name, join, &mut |_| Ok(None))
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.saves("monty").write(name, bytes)
    }
    /// No box is asked (saves.rs)
    fn join_in(&self, name: &str, join: Join, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let made = self.0.saves("monty").update_here(name, join, &mut |now| match now {
            Some(now) => join(None, now, bytes).map(Some).ok_or_else(|| format!("{name} does not read, so it is left as it is")),
            None => Ok(Some(bytes.to_vec())),
        })?;
        made.ok_or_else(|| format!("{name} was not kept"))
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn env<'a>(backend: &'a dyn Answers, settings: &'a Settings, registry: &'a Registry, guides: &'a [Guide], state: &'a AppState, t: u64) -> Env<'a> {
    Env {
        backend,
        route: if settings.away { Route::Provider } else if settings.small { Route::Device } else { Route::OwnBox },
        settings,
        registry,
        guides,
        state,
        shortlist: &[],
        rules: &NoRules,
        reference: &NoReference,
        allowed_tools: &[],
        ctx: Default::default(),
        now: t,
        seed: t ^ 0x9E37_79B9,
        today: (t / 86_400) as u32,
        roll: t.wrapping_mul(6364136223846793005),
    }
}

/// What the panel asks. `said` is told an answer's words as they are written
pub fn command(m: &Monty, talk: &Talk, sitting: Option<&Sitting>, store: &dyn Store, backend: &dyn Answers, action: &serde_json::Value, said: &mut dyn FnMut(&str)) -> Result<serde_json::Value, String> {
    let req: Req = serde_json::from_value(action.clone()).map_err(|e| format!("not a monty request: {e}"))?;
    let t = now();
    match &req {
        Req::Face(_) | Req::Shown | Req::Tuck | Req::Untuck => return face(m, &req, t),
        Req::MemoryList | Req::MemoryEdit { .. } | Req::MemoryDelete { .. } | Req::MemoryDeleteAll | Req::MemorySwitch { .. } => return memory(talk, store, &req, t),
        Req::Open { off, can } => {
            if let Some(s) = sitting {
                open(s, can, off);
            }
            return Ok(serde_json::json!({ "tours": tours(off), "who": backend.who().view() }));
        }
        // (no answer being written ends for it)
        Req::Did { ask_id, ok } => {
            talk.did.lock().unwrap_or_else(|e| e.into_inner()).push((*ask_id, *ok));
            return Ok(serde_json::json!({}));
        }
        Req::Who => return Ok(serde_json::json!({ "who": backend.who().view() })),
        _ => {}
    }
    // whatever is being written is for nobody from here on
    let mine = talk.turn.fetch_add(1, Ordering::SeqCst) + 1;
    if let Req::Stop = req {
        return Ok(serde_json::json!({}));
    }
    // (a message alone is asked of a model)
    let settings = if let Req::Send { .. } = req { settings_of(backend) } else { Settings::on_a_box() };
    let registry = match &req {
        Req::Send { off, can, does, .. } => {
            let mut r = openable(live_registry(off), can);
            if settings.away {
                r.actions = commonty_monty::does::offered(does);
            }
            r
        }
        _ => live_registry(&[]),
    };
    let mut guard = talk.inner.lock().map_err(|_| "monty is busy".to_string())?;
    let inner = &mut *guard;
    let mut kept = false;
    let mut events = match req {
        Req::Send { text, mut state, page, mut guides, .. } => {
            let by = backend.who();
            if by.away() {
                // the core holds the rest back too (decide.rs, `away`)
                let secret = state.app.starts_with("passwords") || page == "Passwords";
                *state = AppState { title: if secret { String::new() } else { page.chars().take(40).collect() }, ..Default::default() };
            } else {
                guides.clear();
            }
            guides.truncate(300);
            if talk.changed.swap(false, Ordering::SeqCst) {
                if let Some(s) = inner.session.as_mut() {
                    s.memory_loaded_at = 0;
                }
            }
            ensure(inner, store, &state, t);
            let s = inner.session.as_mut().ok_or("no session")?;
            for (id, ok) in std::mem::take(&mut *talk.did.lock().unwrap_or_else(|e| e.into_inner())) {
                s.did(id, ok);
            }
            s.asks(&by.id(), by.away());
            s.send(&text, &env(backend, &settings, &registry, &guides, &state, t), &mut |words| {
                let go = talk.turn.load(Ordering::SeqCst) == mine;
                if go && !words.is_empty() {
                    said(words);
                }
                go
            })
        }
        Req::Press { id } => match inner.session.as_mut() {
            Some(s) => {
                kept = true;
                s.press(id, &env(backend, &settings, &registry, &[], &AppState::default(), t))
            }
            None => vec![],
        },
        Req::Answer { ask_id, choice } => {
            let c = match choice.as_str() {
                "approve" => Choice::Approve,
                "always" => Choice::ApproveAlways,
                _ => Choice::Cancel,
            };
            match inner.session.as_mut() {
                Some(s) => s.approve(ask_id, c, &env(backend, &settings, &registry, &[], &AppState::default(), t)),
                None => vec![],
            }
        }
        Req::Close => {
            if let Some(s) = inner.session.as_mut() {
                // no box has the pass over the conversation yet: it adds nothing
                if s.finish(&NoRuntime, t) > 0 && inner.memory_ok {
                    s.memory = save_memory(store, &s.memory)?;
                }
                s.close();
            }
            vec![]
        }
        _ => vec![],
    };
    if let Some(s) = inner.session.as_mut().filter(|_| kept && inner.corrections_ok) {
        // what the member corrected stays on this device, sealed with their files;
        // saving merges with what is there and never writes over what could not be read
        s.corrections = save_corrections(store, &s.corrections)?;
    }
    let why = backend.why();
    if why.is_some() {
        // its line says it better
        events = vec![commonty_monty::session::Event::Done];
    }
    Ok(serde_json::json!({ "why": why, "events": events.iter().map(|e| e.to_json()).collect::<Vec<_>>(), "share": inner.session.as_ref().is_some_and(|s| s.corrections.offer_share()) }))
}

fn face(m: &Monty, req: &Req, t: u64) -> Result<serde_json::Value, String> {
    let mut face = m.0.lock().map_err(|_| "monty is busy".to_string())?;
    match req {
        Req::Face(f) => {
            let c = Clock { s: t, day: f.day, month: f.month, dom: f.dom, minute_of_day: f.minute };
            let x = FaceCtx { window_visible: f.visible, idle_s: f.idle_s, panel_open: f.panel_open, point_running: f.point_running, modal_or_ask: f.modal, form_focus: f.form_focus, other_app_front: f.other_app_front, reduced_motion: f.reduced_motion };
            face.restore(&f.kept, t);
            let ev = face.tick(&c, &x);
            return Ok(serde_json::json!({ "face": ev.map(|e| e.to_json()), "hat": hat_for(&HATS, f.month, f.dom), "tucked": face.tucked_at.is_some(), "kept": face.kept() }));
        }
        Req::Shown => {
            face.shown();
            return Ok(serde_json::json!({ "kept": face.kept() }));
        }
        Req::Tuck => face.tuck(&Clock { s: t, day: 0, month: 0, dom: 0, minute_of_day: 0 }),
        _ => face.untuck(),
    }
    Ok(serde_json::json!({ "tucked": face.tucked_at.is_some() }))
}

/// What he remembers, read, changed and saved: never waits for an answer
/// being written, and the next message reads it again
fn memory(talk: &Talk, store: &dyn Store, req: &Req, t: u64) -> Result<serde_json::Value, String> {
    let mut m = load_memory(store).map_err(|_| "What Monty remembers can't be read right now, so nothing was changed.".to_string())?;
    match req {
        Req::MemoryEdit { id, text } => m.edit(id.parse().map_err(|_| "not a note")?, text, t).map_err(|e| format!("{e:?}"))?,
        Req::MemoryDelete { id } => m.delete(id.parse().map_err(|_| "not a note")?, t),
        Req::MemoryDeleteAll => m.delete_all(t),
        Req::MemorySwitch { on } => m.set_on(*on, t),
        _ => {}
    }
    if !matches!(req, Req::MemoryList) {
        m = save_memory(store, &m)?;
        talk.changed.store(true, Ordering::SeqCst);
    }
    let notes: Vec<_> = m
        .notes()
        .iter()
        .map(|n| serde_json::json!({ "id": n.id.to_string(), "text": n.text, "created": n.created, "new": n.new, "why": n.from.as_ref().map(|f| f.0.clone()) }))
        .collect();
    Ok(serde_json::json!({ "on": m.on, "notes": notes }))
}

/// The session, made on first use, and what is kept read in. A file that
/// cannot be read leaves that part off for now (nothing used, nothing
/// written) and is tried again on the next request; it is never treated as
/// empty.
fn ensure(inner: &mut Inner, store: &dyn Store, state: &AppState, t: u64) {
    let s = inner.session.get_or_insert_with(|| Session::new("monty", &state.app, &state.place, t));
    if !inner.memory_ok || s.memory_loaded_at == 0 {
        match load_memory(store) {
            Ok(m) => {
                s.memory = m;
                inner.memory_ok = true;
                s.memory_loaded_at = t.max(1);
            }
            Err(_) => {
                s.memory.on = false;
                inner.memory_ok = false;
            }
        }
    }
    if !inner.corrections_ok || s.corrections_loaded_at == 0 {
        match load_corrections(store) {
            Ok(c) => {
                s.corrections = c;
                inner.corrections_ok = true;
                s.corrections_loaded_at = t.max(1);
            }
            Err(_) => inner.corrections_ok = false,
        }
    }
}

#[cfg(test)]
mod t {
    use commonty_monty::persist::MemStore;
    use commonty_monty::backend::{Generate, GenerateError, GenerateRequest, Generation, Scripted};
    use serde_json::{json, Value};

    fn command(m: &super::Monty, st: &dyn commonty_monty::persist::Store, action: &Value) -> Result<Value, String> {
        with(&TALK.with(|t| t.clone()), m, st, &Scripted::new(vec![]), action, &mut |_| ())
    }
    fn with(talk: &super::Talk, m: &super::Monty, st: &dyn commonty_monty::persist::Store, b: &dyn super::Answers, action: &Value, said: &mut dyn FnMut(&str)) -> Result<Value, String> {
        super::command(m, talk, None, st, b, action, said)
    }
    impl super::Answers for Scripted {}
    // each test is a thread of its own, and so a conversation of its own
    thread_local!(static TALK: std::sync::Arc<super::Talk> = Default::default());

    /// Every line of the window's table is a place there is, and the window
    /// opens all of them that need nothing named first, but those with no page
    #[test]
    fn the_windows_places_are_the_registrys() {
        let web = |f: &str| std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web").join(f)).unwrap();
        let mut table: Vec<String> = [web("monty/places.js"), web("screens/monty-w9.js")]
            .iter()
            .flat_map(|js| js.lines().filter_map(|l| Some(l.strip_prefix("  \"")?.split_once("\": [\"")?.0.to_string())).collect::<Vec<_>>())
            .collect();
        table.sort();
        let live = commonty_monty_all::live().unwrap();
        let mut places: Vec<String> = live.available(&commonty_monty_all::space()).places.iter().filter(|(_, p)| p.params.is_empty()).map(|(_, p)| p.id.clone()).collect();
        places.retain(|p| !["passwords.trash", "passwords.generator"].contains(&p.as_str()));
        places.sort();
        assert_eq!(table, places);
        assert_eq!(super::openable(super::live_registry(&["mail".into()]), &table).places.iter().filter(|p| p.id.starts_with("mail.")).count(), 0);
        assert!(super::openable(super::live_registry(&[]), &["mail.sent".into()]).places.len() == 1);
    }

    #[test]
    fn the_window_gets_the_tours_of_the_apps_that_are_on() {
        let ids = |off: &[&str]| -> Vec<String> { super::tours(&off.iter().map(|s| s.to_string()).collect::<Vec<_>>()).iter().map(|t| t["id"].as_str().unwrap().to_string()).collect() };
        for id in ["files.tour", "photos.tour", "movies.tour", "settings.connect-box", "settings.add-device"] {
            assert!(ids(&[]).iter().any(|i| i == id), "{id}");
        }
        assert!(!ids(&["movies"]).iter().any(|i| i.starts_with("movies.")));
        // as monty/tours.js reads them
        let all = super::tours(&[]);
        let steps = &all.iter().find(|t| t["id"] == "photos.where-import").unwrap()["steps"];
        assert_eq!((&steps[0]["step"], &steps[0]["place"]), (&json!("go"), &json!("photos.timeline")));
        assert_eq!((&steps[2]["event"]["on"], &steps[2]["event"]["control"]), (&json!("clicked"), &json!("photos.import-tab")));
    }

    #[test]
    fn a_boxs_words_are_told_as_they_come() {
        let (m, st, talk) = (super::Monty::default(), MemStore::default(), super::Talk::default());
        let b = Scripted::text("Six minutes.");
        let mut told = String::new();
        let r = with(&talk, &m, &st, &b, &json!({"do":"send","text":"how long does an egg take?","can":["mail.sent"],"turn":4}), &mut |w| told += w).unwrap();
        assert_eq!((told.as_str(), &r["events"][1]["text"]), ("Six minutes.", &json!("Six minutes.")));
        let asked = &b.seen.borrow()[0].prompt;
        assert!(asked.contains("Mail this account sent") && !asked.contains("Your albums"), "only what the window can open is offered");
    }

    /// A model that writes until it is told to stop
    struct Endless(std::sync::mpsc::Sender<()>);
    impl super::Answers for Endless {}
    impl Generate for Endless {
        fn generate(&self, _: &GenerateRequest, said: &mut dyn FnMut(&str) -> bool) -> Result<Generation, GenerateError> {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while said("word ") {
                let _ = self.0.send(());
                assert!(std::time::Instant::now() < until, "never stopped");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            Err(GenerateError::Stopped)
        }
    }

    #[test]
    fn stop_another_message_and_closing_end_an_answer_and_nothing_else_waits_for_it() {
        let st = MemStore::default();
        let (m, talk) = (super::Monty::default(), super::Talk::default());
        for then in [json!({"do":"stop"}), json!({"do":"close"}), json!({"do":"send","text":"another"})] {
            let (tx, writes) = std::sync::mpsc::channel();
            std::thread::scope(|s| {
                let first = s.spawn(|| with(&talk, &m, &st, &Endless(tx), &json!({"do":"send","text":"tell me all"}), &mut |_| ()).unwrap());
                writes.recv().unwrap();
                // Settings, and his face, while he writes
                assert_eq!(with(&talk, &m, &st, &Scripted::new(vec![]), &json!({"do":"memory_list"}), &mut |_| ()).unwrap()["on"], true);
                with(&talk, &m, &st, &Scripted::new(vec![]), &json!({"do":"face"}), &mut |_| ()).unwrap();
                assert!(!first.is_finished());
                with(&talk, &m, &st, &Scripted::new(vec![]), &then, &mut |_| ()).unwrap();
                assert_eq!(first.join().unwrap()["events"], json!([{"t":"working"},{"t":"done"}]));
            });
        }
    }

    #[test]
    fn a_message_without_a_model_and_the_fixed_answer() {
        let m = super::Monty::default();
        let st = MemStore::default();
        let r = command(&m, &st, &json!({"do":"send","text":"hi","state":{"app":"files"}})).unwrap();
        assert_eq!(r["events"][1]["t"], "no-model");
        let r = command(&m, &st, &json!({"do":"send","text":"what's your favourite programming language"})).unwrap();
        assert!(r.to_string().contains("Python, naturally."));
        assert!(command(&m, &st, &json!({"do":"nope"})).is_err());
    }

    #[test]
    fn memory_is_listed_edited_switched_and_kept() {
        use commonty_monty::memory::Kind;
        use commonty_monty::persist::{load_memory, save_memory};
        let st = MemStore::default();
        let mut mem = commonty_monty::memory::Memory::default();
        let id = mem.add("Anna is my sister", Kind::Person, Some(("c1".into(), 1)), true, 1).unwrap().to_string();
        save_memory(&st, &mem).unwrap();
        let m = super::Monty::default();
        let r = command(&m, &st, &json!({"do":"memory_list"})).unwrap();
        assert_eq!(r["on"], true);
        assert_eq!(r["notes"][0]["text"], "Anna is my sister");
        assert_eq!(r["notes"][0]["id"], id, "ids travel as text");
        command(&m, &st, &json!({"do":"memory_edit","id":id,"text":"Anna is my cousin"})).unwrap();
        assert_eq!(load_memory(&st).unwrap().notes()[0].text, "Anna is my cousin");
        command(&m, &st, &json!({"do":"memory_switch","on":false})).unwrap();
        assert!(!load_memory(&st).unwrap().on);
        command(&m, &st, &json!({"do":"memory_delete_all"})).unwrap();
        assert!(load_memory(&st).unwrap().notes().is_empty());
    }

    // the release and this version were told something in turn in one folder
    #[cfg(unix)]
    #[test]
    fn a_folder_two_versions_worked_in_has_all_it_was_told() {
        super::register();
        commonty_app_device::testing::between(|d| {
            let mut all: Vec<String> = commonty_monty::persist::load_memory(&super::DeviceStore(d)).unwrap().notes().iter().map(|n| n.text.clone()).collect();
            all.sort();
            assert_eq!(all, ["Anna is my sister", "Bob is my brother", "Cem is my cousin"]);
        });
    }

    // told something by a person whose app ends at every step, also while a
    // sync has the storage
    #[cfg(unix)]
    #[test]
    fn what_it_is_told_is_there_whichever_step_the_app_ends_at() {
        use commonty_app_device::device::Device;
        use commonty_app_device::testing::{ended_at_every_step, hold_client};
        use commonty_monty::memory::Kind;
        use commonty_monty::persist::{load_memory, save_memory};
        super::register();
        let before = |d: &Device| {
            let mut mem = commonty_monty::memory::Memory::default();
            mem.add("Anna is my sister", Kind::Person, Some(("c1".into(), 1)), true, 1).unwrap();
            save_memory(&super::DeviceStore(d), &mem).unwrap();
        };
        let shows = |d: &Device| {
            let mem = load_memory(&super::DeviceStore(d)).unwrap();
            format!("{} {:?}", mem.on, mem.notes().iter().map(|n| n.text.clone()).collect::<Vec<_>>())
        };
        let told = |d: &Device| {
            let id = load_memory(&super::DeviceStore(d)).unwrap().notes()[0].id.to_string();
            super::command(&super::Monty::default(), &super::DeviceStore(d), &json!({ "do": "memory_edit", "id": id, "text": "Anna is my cousin" })).map(drop)
        };
        ended_at_every_step(&before, &told, &shows);
        ended_at_every_step(
            &before,
            &|d| {
                let _sync = hold_client(d);
                told(d)
            },
            &shows,
        );
    }

    // another device was told something since, known here and not on this
    // device, the box saying nothing: an edit made on the open list is kept at
    // once, with the storage free and while a sync has it, and joined after
    #[cfg(unix)]
    #[test]
    fn an_edit_asks_no_box() {
        use commonty_app_device::testing::{hold_client, let_go, second, until_whole, with_slow_box};
        use commonty_monty::memory::{Kind, Memory};
        use commonty_monty::persist::{load_memory, save_memory, MEMORY_FILE};
        super::register();
        for held in [false, true] {
            let (tmp, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let (d, slow) = with_slow_box(tmp.path());
            let mut mem = Memory::default();
            let id = mem.add("Anna is my sister", Kind::Person, None, true, 1).unwrap().to_string();
            save_memory(&super::DeviceStore(&d), &mem).unwrap();
            until_whole(&d);
            let mut phone = second(&d, &other.path().join("phone"), &slow);
            // the panel is open, its list read
            let m = super::Monty::default();
            super::command(&m, &super::DeviceStore(&d), &json!({ "do": "memory_list" })).unwrap();
            let mut there: Memory = serde_json::from_slice(&phone.get(MEMORY_FILE).unwrap()).unwrap();
            there.add("Bob is my brother", Kind::Person, None, true, 2).unwrap();
            phone.put(MEMORY_FILE, &serde_json::to_vec(&there).unwrap()).unwrap();
            phone.sync().unwrap();
            d.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
            let_go(&d.dir);
            slow.hold();
            let sync = held.then(|| hold_client(&d));
            let began = std::time::Instant::now();
            let said = super::command(&m, &super::DeviceStore(&d), &json!({ "do": "memory_edit", "id": id, "text": "Anna is my cousin" })).unwrap();
            let took = began.elapsed();
            drop(sync);
            slow.release();
            assert_eq!(said["notes"][0]["text"], "Anna is my cousin");
            assert!(took.as_secs() < 5, "held {held}: it waited {took:?}");
            d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            let mut all: Vec<String> = load_memory(&super::DeviceStore(&d)).unwrap().notes().iter().map(|n| n.text.clone()).collect();
            all.sort();
            assert_eq!(all, ["Anna is my cousin", "Bob is my brother"], "held {held}");
        }
    }

    // kept at once during a sync, read back, and joined with another device's
    #[cfg(unix)]
    #[test]
    fn what_it_is_told_waits_for_no_sync() {
        use commonty_app_device::testing::{alone, with_a_sync_out, PIN};
        use commonty_monty::persist::{load_memory, MEMORY_FILE};
        super::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let on = |yes: bool| super::command(&super::Monty::default(), &super::DeviceStore(&d), &json!({ "do": "memory_switch", "on": yes })).unwrap();
        // a file an older version wrote
        on(true);
        d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        with_a_sync_out(&d, || {
            on(false);
            assert!(!load_memory(&super::DeviceStore(&d)).unwrap().on);
        });
        d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        assert_eq!(d.with_client(|c| Ok(c.heads_of(MEMORY_FILE).len())).unwrap(), 1);
        assert!(!load_memory(&super::DeviceStore(&d)).unwrap().on);
    }

    #[test]
    fn a_memory_file_that_cannot_be_read_is_not_overwritten() {
        use commonty_monty::persist::{Store, MEMORY_FILE};
        let st = MemStore::default();
        st.put(MEMORY_FILE, b"{damaged").unwrap();
        let m = super::Monty::default();
        assert!(command(&m, &st, &json!({"do":"memory_list"})).is_err());
        assert!(command(&m, &st, &json!({"do":"memory_delete_all"})).is_err());
        // chatting still works, and saves nothing over it
        command(&m, &st, &json!({"do":"send","text":"hi","state":{"app":"files"}})).unwrap();
        assert_eq!(st.get(MEMORY_FILE).unwrap().unwrap(), b"{damaged");
    }

    #[test]
    fn the_face_and_the_tuck() {
        let m = super::Monty::default();
        let st = MemStore::default();
        let r = command(&m, &st, &json!({"do":"face","visible":true,"month":12,"dom":25,"minute":600})).unwrap();
        assert_eq!(r["hat"], "santa");
        assert_eq!(command(&m, &st, &json!({"do":"tuck"})).unwrap()["tucked"], true);
        assert_eq!(command(&m, &st, &json!({"do":"shown"})).unwrap()["kept"]["looks"], 1);
        // the next run of the app goes on from what the window kept
        let r = command(&m, &st, &json!({"do":"face","visible":true,"day":7})).unwrap();
        let r = command(&super::Monty::default(), &st, &json!({"do":"face","visible":true,"day":7,"kept":r["kept"]})).unwrap();
        assert_eq!((&r["tucked"], &r["kept"]["day"]), (&json!(true), &json!(7)));
    }
}
