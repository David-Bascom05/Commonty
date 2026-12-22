//! Dictation in the app (docs/design/dictation.md, The app): the window's
//! `dictation` command. Settings, the vocabulary, history, and the library
//! of meetings and notes are sealed files in the member's own storage
//! (`.commonty/dictation/`, `dictation/`); the rules and every check on what
//! the window sends are `commonty_voice::api`, which the tests run.
use commonty_ai_runtime::fetch::Https;
use commonty_ai_runtime::store::Store;
use commonty_app_device::device::{now, Device};
use commonty_voice::api::{Api, Files};
use commonty_voice::models::{self, Role};
use commonty_voice_run::{Context, Finished, Kind, Microphone, Recorder};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

struct Own<'a>(&'a Device);

impl Files for Own<'_> {
    fn get(&self, path: &str) -> Option<Vec<u8>> {
        self.0.with_client(|c| c.get(path).map_err(|e| e.to_string())).ok()
    }

    fn put(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.with_client_lent(|c| {
            c.put(path, bytes).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }

    fn remove(&self, path: &str) -> Result<(), String> {
        self.0.with_client_lent(|c| {
            c.delete(path).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }

    fn list(&self, prefix: &str) -> Vec<String> {
        self.0
            .with_client(|c| Ok(c.list().into_iter().filter(|l| l.path.starts_with(prefix) && !l.conflict).map(|l| l.path.clone()).collect()))
            .unwrap_or_default()
    }
}

/// What this crate adds to the device
pub mod prelude {
    pub use crate::DictationExt;
}

pub trait DictationExt {
    fn dictation(&self, action: &Value) -> Result<Value, String>;
}

static RECORDER: OnceLock<Recorder> = OnceLock::new();
static COUNTER: AtomicU64 = AtomicU64::new(0);
/// The model being downloaded, and how far: (role, bytes so far, bytes in all)
static DOWNLOAD: Mutex<Option<(Role, u64, u64)>> = Mutex::new(None);

fn recorder() -> &'static Recorder {
    RECORDER.get_or_init(|| Recorder::new(Arc::new(Microphone)))
}

fn role_name(r: Role) -> &'static str {
    match r {
        Role::Ears => "ears",
        Role::Brain => "brain",
        Role::Voice => "voice",
    }
}

fn role_of(s: &str) -> Option<Role> {
    [Role::Ears, Role::Brain, Role::Voice].into_iter().find(|r| role_name(*r) == s)
}

fn new_id(device: &str) -> String {
    format!("{:x}-{}-{:x}", now(), device.chars().take(6).collect::<String>(), COUNTER.fetch_add(1, Ordering::Relaxed))
}

trait Helpers {
    fn models_dir(&self) -> PathBuf;
    fn model_state(&self) -> Result<Value, String>;
    fn model_download(&self, role: Role) -> Result<Value, String>;
    fn stop_recording(&self, api: &Api, id: &str) -> Result<Value, String>;
}

impl Helpers for Device {
    fn models_dir(&self) -> PathBuf {
        self.dir.join("dictation-models")
    }

    fn model_state(&self) -> Result<Value, String> {
        let store = Store::new(&self.models_dir()).map_err(|e| e.to_string())?;
        let busy = *DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner());
        Ok(json!({ "models": models::built_in().iter().map(|w| json!({
            "role": role_name(w.role), "name": w.name, "licence": w.licence, "size": w.file.size,
            "ready": store.path(&w.file).is_some(),
            "got": busy.filter(|b| b.0 == w.role).map(|b| b.1),
        })).collect::<Vec<_>>() }))
    }

    /// Starts a model's download on a thread of its own; the store hashes every byte.
    fn model_download(&self, role: Role) -> Result<Value, String> {
        let mut busy = DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner());
        if busy.is_some() {
            return Err("A model is already downloading".into());
        }
        let dir = self.models_dir();
        let size = models::wanted(role).file.size;
        *busy = Some((role, 0, size));
        std::thread::spawn(move || {
            let result = Store::new(&dir).map_err(|e| e.to_string()).and_then(|store| {
                models::get(&store, role, &Https::default(), &mut |n| {
                    if let Some(b) = DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                        b.1 = n;
                    }
                })
                .map(|_| ())
                .map_err(|e| e.to_string())
            });
            if let Err(e) = result {
                eprintln!("dictation model download: {e}");
            }
            *DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner()) = None;
        });
        Ok(json!({ "started": true }))
    }

    fn stop_recording(&self, api: &Api, id: &str) -> Result<Value, String> {
        let (account, device, vocab) = api.current();
        let title = format!("Meeting {}", commonty_voice::history::year_month(now()).1);
        let notes = NOTES.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect::<Vec<_>>();
        let ctx = Context { account: &account, device: &device, vocab: &vocab, device_name: id, app: None, id: &new_id(id), title: &title, now: now(), notes: &notes };
        match recorder().stop(&self.models_dir(), &ctx)? {
            Finished::Dictation(d) => {
                if let Some(r) = &d.record {
                    api.keep_dictation(r)?;
                }
                Ok(json!({ "text": d.outcome.text, "raw": d.outcome.raw, "lang": d.lang }))
            }
            Finished::Meeting(m) => {
                let e = api.keep_meeting(&m)?;
                Ok(json!({ "text": e.text, "entry": e.id }))
            }
        }
    }
}

/// The person's own notes during a meeting: (seconds in, text)
static NOTES: Mutex<Vec<(f32, String)>> = Mutex::new(Vec::new());

impl DictationExt for Device {
    /// The window's `dictation` command
    fn dictation(&self, action: &Value) -> Result<Value, String> {
        let id = self
            .with_client(|c| Ok(c.device_key().public()))
            .map(|k| hex::encode(k).chars().take(16).collect::<String>())
            .map_err(|_| "locked".to_string())?;
        let api = Api { files: &Own(self), now: now(), device: &id, phone: cfg!(target_os = "android"), mac: cfg!(target_os = "macos") };
        match action["do"].as_str() {
            Some("models") => self.model_state(),
            Some("download") => self.model_download(action["role"].as_str().and_then(role_of).ok_or("which model")?),
            Some("start") => {
                let kind = if action["mode"] == "meeting" { Kind::Meeting } else { Kind::Dictation };
                NOTES.lock().unwrap_or_else(|e| e.into_inner()).clear();
                let mic = api.current().1.microphone;
                recorder().start(kind, mic.as_deref())?;
                Ok(json!({ "recording": true }))
            }
            Some("stop") => self.stop_recording(&api, &id),
            Some("cancel") => {
                recorder().cancel();
                Ok(json!({ "ok": true }))
            }
            Some("note") => {
                let text = action["text"].as_str().unwrap_or("").trim().chars().take(2000).collect::<String>();
                let at = recorder().recording().map(|r| r.1).ok_or("Not recording")?;
                if !text.is_empty() {
                    NOTES.lock().unwrap_or_else(|e| e.into_inner()).push((at, text));
                }
                Ok(json!({ "ok": true }))
            }
            Some("level") => Ok(json!({ "level": recorder().level(), "recording": recorder().recording().map(|r| r.1) })),
            _ => api.run(action),
        }
    }
}
