//! The `monty` window command (docs/design/monty.md, Typed requests). The
//! window sends words and button ids; the logic is `commonty-monty`'s
//! `Session`. No model runtime is wired into the app yet, so a message answers
//! "no model" and the panel offers the lists that need none; the runtime's
//! job replaces `NoRuntime` when it lands.

use commonty_monty::actions::Choice;
use commonty_monty::decide::Settings;
use commonty_monty::face::{hat_for, Clock, Ctx as FaceCtx, Face, HATS};
use commonty_monty::extras::NoReference;
use commonty_monty::persist::{load_corrections, load_memory, save_corrections, save_memory, Store};
use commonty_monty::route::Route;
use commonty_monty::session::{Env, NoRuntime, NoRules, Session};
use commonty_monty::types::{AppState, Registry};
use serde::Deserialize;
use std::sync::Mutex;

pub struct Inner {
    session: Option<Session>,
    /// the face's counters live on this device only, never synced
    face: Face,
}

pub struct Monty(Mutex<Inner>);

impl Default for Monty {
    fn default() -> Self {
        Monty(Mutex::new(Inner { session: None, face: Face::new(now() ^ 0xA5A5_5A5A) }))
    }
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
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Req {
    Send { text: String, #[serde(default)] state: AppState },
    Press { id: u64 },
    Answer { ask_id: u64, choice: String },
    Close,
    /// Settings, Monty: what he remembers, visible and editable
    MemoryList,
    MemoryEdit { id: u64, text: String },
    MemoryDelete { id: u64 },
    MemoryDeleteAll,
    MemorySwitch { on: bool },
    Face(FaceReq),
    Tuck,
    Untuck,
}

/// The member's own sealed files, through the device: nothing else is written.
pub struct DeviceStore<'a>(pub &'a crate::device::Device);

impl Store for DeviceStore<'_> {
    fn get(&self, name: &str) -> Option<Vec<u8>> {
        self.0.get_file(name).ok()
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.save_file(name, bytes)
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn env<'a>(settings: &'a Settings, registry: &'a Registry, state: &'a AppState, t: u64) -> Env<'a> {
    // the registry comes from the apps' manifests once they are wired in
    Env {
        backend: &NoRuntime,
        route: Route::Device,
        settings,
        registry,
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

pub fn command(m: &Monty, store: &dyn Store, action: &serde_json::Value) -> Result<serde_json::Value, String> {
    let req: Req = serde_json::from_value(action.clone()).map_err(|e| format!("not a monty request: {e}"))?;
    let mut guard = m.0.lock().map_err(|_| "monty is busy".to_string())?;
    let inner = &mut *guard;
    let slot = &mut inner.session;
    let t = now();
    let settings = Settings::default();
    let registry = Registry::default();
    if let Req::Face(f) = &req {
        let c = Clock { s: t, day: f.day, month: f.month, dom: f.dom, minute_of_day: f.minute };
        let x = FaceCtx { window_visible: f.visible, idle_s: f.idle_s, panel_open: f.panel_open, point_running: f.point_running, modal_or_ask: f.modal, form_focus: f.form_focus, other_app_front: f.other_app_front, reduced_motion: f.reduced_motion };
        let ev = inner.face.tick(&c, &x);
        return Ok(serde_json::json!({ "face": ev.map(|e| e.to_json()), "hat": hat_for(&HATS, f.month, f.dom), "tucked": inner.face.tucked_at.is_some() }));
    }
    match &req {
        Req::Tuck => {
            inner.face.tuck(&Clock { s: t, day: 0, month: 0, dom: 0, minute_of_day: 0 });
            return Ok(serde_json::json!({ "tucked": true }));
        }
        Req::Untuck => {
            inner.face.untuck();
            return Ok(serde_json::json!({ "tucked": false }));
        }
        _ => {}
    }
    if let Req::MemoryList | Req::MemoryEdit { .. } | Req::MemoryDelete { .. } | Req::MemoryDeleteAll | Req::MemorySwitch { .. } = &req {
        let s = slot.get_or_insert_with(|| open(store, &AppState::default(), t));
        match &req {
            Req::MemoryEdit { id, text } => s.memory.edit(*id, text).map_err(|e| format!("{e:?}"))?,
            Req::MemoryDelete { id } => s.memory.delete(*id),
            Req::MemoryDeleteAll => s.memory.delete_all(),
            Req::MemorySwitch { on } => s.memory.on = *on,
            _ => s.memory.mark_seen(),
        }
        let notes: Vec<_> = s
            .memory
            .notes()
            .iter()
            .map(|n| serde_json::json!({ "id": n.id, "text": n.text, "created": n.created, "new": n.new, "why": n.from.as_ref().map(|f| f.0.clone()) }))
            .collect();
        if !matches!(req, Req::MemoryList) {
            save_memory(store, &s.memory)?;
        }
        return Ok(serde_json::json!({ "on": s.memory.on, "notes": notes }));
    }
    let events = match req {
        Req::Send { text, state } => {
            let s = slot.get_or_insert_with(|| open(store, &state, t));
            s.send(&text, &env(&settings, &registry, &state, t))
        }
        Req::Press { id } => match slot.as_mut() {
            Some(s) => s.press(id, &env(&settings, &registry, &AppState::default(), t)),
            None => vec![],
        },
        Req::Answer { ask_id, choice } => {
            let c = match choice.as_str() {
                "approve" => Choice::Approve,
                "always" => Choice::ApproveAlways,
                _ => Choice::Cancel,
            };
            match slot.as_mut() {
                Some(s) => s.approve(ask_id, c, &env(&settings, &registry, &AppState::default(), t)),
                None => vec![],
            }
        }
        Req::Close => {
            if let Some(s) = slot.as_mut() {
                // the pass needs a model; with none it adds nothing
                s.finish(&NoRuntime, t);
                s.close();
            }
            vec![]
        }
        _ => vec![],
    };
    if let Some(s) = slot.as_ref() {
        // what the member corrected stays on this device, sealed with their files
        save_corrections(store, &s.corrections)?;
        save_memory(store, &s.memory)?;
    }
    Ok(serde_json::json!({ "events": events.iter().map(|e| e.to_json()).collect::<Vec<_>>(), "share": slot.as_ref().is_some_and(|s| s.corrections.offer_share()) }))
}

/// A session from what is kept: memory (on by default) and corrections.
fn open(store: &dyn Store, state: &AppState, t: u64) -> Session {
    let mut s = Session::new("monty", &state.app, &state.place, t);
    s.memory = load_memory(store);
    s.corrections = load_corrections(store);
    s
}

#[cfg(test)]
mod t {
    use commonty_monty::persist::MemStore;
    use serde_json::json;

    #[test]
    fn a_message_without_a_model_and_the_fixed_answer() {
        let m = super::Monty::default();
        let st = MemStore::default();
        let r = super::command(&m, &st, &json!({"do":"send","text":"hi","state":{"app":"files"}})).unwrap();
        assert_eq!(r["events"][1]["t"], "no-model");
        let r = super::command(&m, &st, &json!({"do":"send","text":"what's your favourite programming language"})).unwrap();
        assert!(r.to_string().contains("Python, naturally."));
        assert!(super::command(&m, &st, &json!({"do":"nope"})).is_err());
    }

    #[test]
    fn memory_is_listed_edited_switched_and_kept() {
        use commonty_monty::memory::Kind;
        use commonty_monty::persist::{save_memory, load_memory};
        let st = MemStore::default();
        let mut mem = commonty_monty::memory::Memory::default();
        let id = mem.add("Anna is my sister", Kind::Person, Some(("c1".into(), 1)), true, 1).unwrap();
        save_memory(&st, &mem).unwrap();
        let m = super::Monty::default();
        let r = super::command(&m, &st, &json!({"do":"memory_list"})).unwrap();
        assert_eq!(r["on"], true);
        assert_eq!(r["notes"][0]["text"], "Anna is my sister");
        super::command(&m, &st, &json!({"do":"memory_edit","id":id,"text":"Anna is my cousin"})).unwrap();
        assert_eq!(load_memory(&st).notes()[0].text, "Anna is my cousin");
        super::command(&m, &st, &json!({"do":"memory_switch","on":false})).unwrap();
        assert!(!load_memory(&st).on);
        super::command(&m, &st, &json!({"do":"memory_delete_all"})).unwrap();
        assert!(load_memory(&st).notes().is_empty());
    }

    #[test]
    fn the_face_and_the_tuck() {
        let m = super::Monty::default();
        let st = MemStore::default();
        let r = super::command(&m, &st, &json!({"do":"face","visible":true,"month":12,"dom":25,"minute":600})).unwrap();
        assert_eq!(r["hat"], "santa");
        assert_eq!(super::command(&m, &st, &json!({"do":"tuck"})).unwrap()["tucked"], true);
    }
}
