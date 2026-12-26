//! The `monty` window command (docs/design/monty.md, Typed requests). The
//! window sends words and button ids; the logic is `commonty-monty`'s
//! `Session`. No model runtime is wired into the app yet, so a message answers
//! "no model"; a page's name opens it, and the panel offers guides and tours,
//! which need none. The runtime's job replaces `NoRuntime` when it lands.

use commonty_monty::actions::Choice;
use commonty_monty::decide::Settings;
use commonty_monty::face::{hat_for, Clock, Ctx as FaceCtx, Face, HATS};
use commonty_monty::extras::NoReference;
use commonty_monty::persist::{load_corrections, load_memory, save_corrections, save_memory, Store};
use commonty_monty::route::Route;
use commonty_monty::session::{Env, NoRuntime, NoRules, Session};
use commonty_monty::types::{AppState, Registry};
use serde::Deserialize;
use std::sync::{Mutex, OnceLock};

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

/// Only the places the window can open
fn openable(mut r: Registry, can: &[String]) -> Registry {
    r.places.retain(|p| can.contains(&p.id));
    r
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
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Req {
    /// `can`: the places the window can open
    Send { text: String, #[serde(default)] state: AppState, #[serde(default)] off: Vec<String>, #[serde(default)] can: Vec<String> },
    /// the panel was opened: the tours of the apps that are on
    Open { #[serde(default)] off: Vec<String> },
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
    Tuck,
    Untuck,
}

/// The member's own sealed files, through the device: nothing else is written.
pub struct DeviceStore<'a>(pub &'a crate::device::Device);

impl Store for DeviceStore<'_> {
    /// Ok(None) only when there is no such file; a read that fails is an error
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        if !self.0.file_exists(name)? {
            return Ok(None);
        }
        self.0.get_file(name).map(Some)
    }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.save_file(name, bytes)
    }
    /// What sync kept beside the file when two devices wrote it at once
    /// ("name (conflict from device).json"); one that cannot be read is an error
    fn conflict_copies(&self, name: &str) -> Result<Vec<Vec<u8>>, String> {
        let listed = self.0.read_copy()?.list();
        let mut out = vec![];
        for l in listed.iter().filter(|l| l.conflict && l.path == name) {
            out.push(self.0.get_file(&l.name)?);
        }
        Ok(out)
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
    if let Req::Open { off } = &req {
        return Ok(serde_json::json!({ "tours": tours(off) }));
    }
    let mut guard = m.0.lock().map_err(|_| "monty is busy".to_string())?;
    let inner = &mut *guard;
    let t = now();
    let settings = Settings::default();
    let registry = match &req {
        Req::Send { off, can, .. } => openable(live_registry(off), can),
        _ => live_registry(&[]),
    };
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
    fn the_windows_places_are_the_registrys() {
        let web = |f: &str| std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web").join(f)).unwrap();
        let mut table: Vec<String> = [web("monty/places.js"), web("screens/monty-w9.js")]
            .iter()
            .flat_map(|js| js.lines().filter_map(|l| Some(l.strip_prefix("  \"")?.split_once("\": [\"")?.0.to_string())).collect::<Vec<_>>())
            .collect();
        table.sort();
        let live = commonty_monty_all::live().unwrap();
        let mut places: Vec<String> = live.available(&commonty_monty_all::space()).places.iter().filter(|(_, p)| p.params.is_empty()).map(|(_, p)| p.id.clone()).collect();
        // published, but no page of their own to open
        let none = ["passwords.trash", "passwords.generator", "music.library", "music.artists", "music.songs", "music.genres", "music.playlists", "music.podcasts", "music.radio", "music.discover", "music.import",
            "music.now-playing", "pages.search", "pages.trash", "pages.published", "pages.import", "pages.export", "projects.shared-with-me", "projects.import", "projects.integrations"];
        for n in none {
            assert!(places.iter().any(|p| p == n), "{n} is not published");
        }
        places.retain(|p| !none.contains(&p.as_str()));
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
    fn a_pages_name_opens_it_and_only_one_the_window_has() {
        let (m, st) = (super::Monty::default(), MemStore::default());
        let r = super::command(&m, &st, &json!({"do":"send","text":"take me to my notes","can":["pages.home"]})).unwrap();
        assert_eq!((&r["events"][1]["t"], &r["events"][1]["place"]), (&json!("go"), &json!("pages.home")));
        for off in [json!({"do":"send","text":"my notes"}), json!({"do":"send","text":"my notes","can":["pages.home"],"off":["pages"]})] {
            assert_eq!(super::command(&m, &st, &off).unwrap()["events"][1]["t"], "no-model");
        }
        assert!(!super::command(&m, &st, &json!({"do":"open"})).unwrap()["tours"].as_array().unwrap().is_empty());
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
