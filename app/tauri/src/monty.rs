//! The `monty` window command (docs/design/monty.md, Typed requests). The
//! window sends words and button ids; the logic is `commonty-monty`'s
//! `Session`. No model runtime is wired into the app yet, so a message answers
//! "no model" and the panel offers the lists that need none; the runtime's
//! job replaces `NoRuntime` when it lands.

use commonty_monty::actions::Choice;
use commonty_monty::decide::Settings;
use commonty_monty::face::{hat_for, Clock, Ctx as FaceCtx, Face, HATS};
use commonty_monty::extras::NoReference;
use commonty_monty::persist::{join_of, load_corrections, load_memory, save_corrections, save_memory, Join, Store};
use commonty_monty::route::Route;
use commonty_monty::session::{Env, NoRuntime, NoRules, Session};
use commonty_monty::types::{AppState, Registry};
use serde::Deserialize;
use std::sync::{Mutex, OnceLock};

/// The places, tours and actions of the apps this build has, from every app's
/// own manifest (`commonty-monty-all`), minus the apps the member (or the
/// organisation, in its space) has switched off. The manifests are checked
/// once; a registry that does not validate shows nothing rather than half.
fn live_registry(off: &[String]) -> Registry {
    static LIVE: OnceLock<Option<commonty_monty_all::api::Registry>> = OnceLock::new();
    match LIVE.get_or_init(|| commonty_monty_all::live().ok()) {
        Some(r) => commonty_monty::adapt::registry(&r.available(&commonty_monty_all::space_without(off))),
        None => Registry::default(),
    }
}

pub struct Inner {
    session: Option<Session>,
    /// false while what is kept could not be read: then nothing of it is used
    /// or written (an unreadable file is not an empty one)
    memory_ok: bool,
    corrections_ok: bool,
    /// the face's counters live on this device only, never synced
    face: Face,
}

pub struct Monty(Mutex<Inner>);

impl Default for Monty {
    fn default() -> Self {
        Monty(Mutex::new(Inner { session: None, memory_ok: true, corrections_ok: true, face: Face::new(now() ^ 0xA5A5_5A5A) }))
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
    /// what the window kept of the counters from an earlier run
    kept: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Req {
    Send { text: String, #[serde(default)] state: AppState, #[serde(default)] off: Vec<String> },
    Press { id: u64 },
    Answer { ask_id: u64, choice: String },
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

fn env<'a>(settings: &'a Settings, registry: &'a Registry, state: &'a AppState, t: u64) -> Env<'a> {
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
    let t = now();
    let settings = Settings::default();
    let registry = match &req {
        Req::Send { off, .. } => live_registry(off),
        _ => live_registry(&[]),
    };
    if let Req::Face(f) = &req {
        let c = Clock { s: t, day: f.day, month: f.month, dom: f.dom, minute_of_day: f.minute };
        let x = FaceCtx { window_visible: f.visible, idle_s: f.idle_s, panel_open: f.panel_open, point_running: f.point_running, modal_or_ask: f.modal, form_focus: f.form_focus, other_app_front: f.other_app_front, reduced_motion: f.reduced_motion };
        inner.face.restore(&f.kept, t);
        let ev = inner.face.tick(&c, &x);
        return Ok(serde_json::json!({ "face": ev.map(|e| e.to_json()), "hat": hat_for(&HATS, f.month, f.dom), "tucked": inner.face.tucked_at.is_some(), "kept": inner.face.kept() }));
    }
    match &req {
        Req::Tuck => {
            inner.face.tuck(&Clock { s: t, day: 0, month: 0, dom: 0, minute_of_day: 0 });
            return Ok(serde_json::json!({ "tucked": true }));
        }
        Req::Shown => {
            inner.face.shown();
            return Ok(serde_json::json!({ "kept": inner.face.kept() }));
        }
        Req::Untuck => {
            inner.face.untuck();
            return Ok(serde_json::json!({ "tucked": false }));
        }
        _ => {}
    }
    if let Req::MemoryList | Req::MemoryEdit { .. } | Req::MemoryDelete { .. } | Req::MemoryDeleteAll | Req::MemorySwitch { .. } = &req {
        ensure(inner, store, &AppState::default(), t);
        if !inner.memory_ok {
            return Err("What Monty remembers can't be read right now, so nothing was changed.".into());
        }
        let s = inner.session.as_mut().ok_or("no session")?;
        match &req {
            Req::MemoryEdit { id, text } => s.memory.edit(id.parse().map_err(|_| "not a note")?, text, t).map_err(|e| format!("{e:?}"))?,
            Req::MemoryDelete { id } => s.memory.delete(id.parse().map_err(|_| "not a note")?, t),
            Req::MemoryDeleteAll => s.memory.delete_all(t),
            Req::MemorySwitch { on } => s.memory.set_on(*on, t),
            _ => s.memory.mark_seen(),
        }
        if !matches!(req, Req::MemoryList) {
            s.memory = save_memory(store, &s.memory)?;
        }
        let notes: Vec<_> = s
            .memory
            .notes()
            .iter()
            .map(|n| serde_json::json!({ "id": n.id.to_string(), "text": n.text, "created": n.created, "new": n.new, "why": n.from.as_ref().map(|f| f.0.clone()) }))
            .collect();
        return Ok(serde_json::json!({ "on": s.memory.on, "notes": notes }));
    }
    let events = match req {
        Req::Send { text, state, .. } => {
            ensure(inner, store, &state, t);
            let s = inner.session.as_mut().ok_or("no session")?;
            s.send(&text, &env(&settings, &registry, &state, t))
        }
        Req::Press { id } => match inner.session.as_mut() {
            Some(s) => s.press(id, &env(&settings, &registry, &AppState::default(), t)),
            None => vec![],
        },
        Req::Answer { ask_id, choice } => {
            let c = match choice.as_str() {
                "approve" => Choice::Approve,
                "always" => Choice::ApproveAlways,
                _ => Choice::Cancel,
            };
            match inner.session.as_mut() {
                Some(s) => s.approve(ask_id, c, &env(&settings, &registry, &AppState::default(), t)),
                None => vec![],
            }
        }
        Req::Close => {
            if let Some(s) = inner.session.as_mut() {
                // the pass needs a model; with none it adds nothing
                s.finish(&NoRuntime, t);
                s.close();
            }
            vec![]
        }
        _ => vec![],
    };
    let (memory_ok, corrections_ok) = (inner.memory_ok, inner.corrections_ok);
    if let Some(s) = inner.session.as_mut() {
        // what the member corrected stays on this device, sealed with their files;
        // saving merges with what is there and never writes over what could not be read
        if corrections_ok {
            s.corrections = save_corrections(store, &s.corrections)?;
        }
        if memory_ok {
            s.memory = save_memory(store, &s.memory)?;
        }
    }
    Ok(serde_json::json!({ "events": events.iter().map(|e| e.to_json()).collect::<Vec<_>>(), "share": inner.session.as_ref().is_some_and(|s| s.corrections.offer_share()) }))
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
        use commonty_monty::persist::{load_memory, save_memory};
        let st = MemStore::default();
        let mut mem = commonty_monty::memory::Memory::default();
        let id = mem.add("Anna is my sister", Kind::Person, Some(("c1".into(), 1)), true, 1).unwrap().to_string();
        save_memory(&st, &mem).unwrap();
        let m = super::Monty::default();
        let r = super::command(&m, &st, &json!({"do":"memory_list"})).unwrap();
        assert_eq!(r["on"], true);
        assert_eq!(r["notes"][0]["text"], "Anna is my sister");
        assert_eq!(r["notes"][0]["id"], id, "ids travel as text");
        super::command(&m, &st, &json!({"do":"memory_edit","id":id,"text":"Anna is my cousin"})).unwrap();
        assert_eq!(load_memory(&st).unwrap().notes()[0].text, "Anna is my cousin");
        super::command(&m, &st, &json!({"do":"memory_switch","on":false})).unwrap();
        assert!(!load_memory(&st).unwrap().on);
        super::command(&m, &st, &json!({"do":"memory_delete_all"})).unwrap();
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
        assert!(super::command(&m, &st, &json!({"do":"memory_list"})).is_err());
        assert!(super::command(&m, &st, &json!({"do":"memory_delete_all"})).is_err());
        // chatting still works, and saves nothing over it
        super::command(&m, &st, &json!({"do":"send","text":"hi","state":{"app":"files"}})).unwrap();
        assert_eq!(st.get(MEMORY_FILE).unwrap().unwrap(), b"{damaged");
    }

    #[test]
    fn the_face_and_the_tuck() {
        let m = super::Monty::default();
        let st = MemStore::default();
        let r = super::command(&m, &st, &json!({"do":"face","visible":true,"month":12,"dom":25,"minute":600})).unwrap();
        assert_eq!(r["hat"], "santa");
        assert_eq!(super::command(&m, &st, &json!({"do":"tuck"})).unwrap()["tucked"], true);
        assert_eq!(super::command(&m, &st, &json!({"do":"shown"})).unwrap()["kept"]["looks"], 1);
        // the next run of the app goes on from what the window kept
        let r = super::command(&m, &st, &json!({"do":"face","visible":true,"day":7})).unwrap();
        let r = super::command(&super::Monty::default(), &st, &json!({"do":"face","visible":true,"day":7,"kept":r["kept"]})).unwrap();
        assert_eq!((&r["tucked"], &r["kept"]["day"]), (&json!(true), &json!(7)));
    }
}
