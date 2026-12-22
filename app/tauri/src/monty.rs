//! The `monty` window command (docs/design/monty.md, Typed requests). The
//! window sends words and button ids; the logic is `commonty-monty`'s
//! `Session`. No model runtime is wired into the app yet, so a message answers
//! "no model" and the panel offers the lists that need none; the runtime's
//! job replaces `NoRuntime` when it lands.

use commonty_monty::actions::Choice;
use commonty_monty::decide::Settings;
use commonty_monty::face::{hat_for, Clock, Ctx as FaceCtx, Face, HATS};
use commonty_monty::extras::NoReference;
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
    Face(FaceReq),
    Tuck,
    Untuck,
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

pub fn command(m: &Monty, action: &serde_json::Value) -> Result<serde_json::Value, String> {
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
    let events = match req {
        Req::Send { text, state } => {
            let s = slot.get_or_insert_with(|| Session::new("monty", &state.app, &state.place, t));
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
        Req::Face(_) | Req::Tuck | Req::Untuck => vec![],
        Req::Close => {
            if let Some(s) = slot.as_mut() {
                s.close();
            }
            vec![]
        }
    };
    Ok(serde_json::json!({ "events": events.iter().map(|e| e.to_json()).collect::<Vec<_>>() }))
}

#[cfg(test)]
mod t {
    #[test]
    fn works() {
        let m = super::Monty::default();
        let r = super::command(&m, &serde_json::json!({"do":"send","text":"hi","state":{"app":"files"}})).unwrap();
        assert_eq!(r["events"][1]["t"], "no-model");
        let r = super::command(&m, &serde_json::json!({"do":"send","text":"what's your favourite programming language"})).unwrap();
        assert!(r.to_string().contains("Python, naturally."));
        assert!(super::command(&m, &serde_json::json!({"do":"nope"})).is_err());
    }
}

#[cfg(test)]
mod t2 {
    #[test]
    fn face() {
        let m = super::Monty::default();
        let r = super::command(&m, &serde_json::json!({"do":"face","visible":true,"month":12,"dom":25,"minute":600})).unwrap();
        assert_eq!(r["hat"], "santa");
        assert_eq!(super::command(&m, &serde_json::json!({"do":"tuck"})).unwrap()["tucked"], true);
    }
}
