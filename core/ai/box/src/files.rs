//! The box's model: which one suits it, and its download, from the pinned
//! address only and checked against its pinned hash. A download goes on by
//! itself after a lost connection or a restart, until it is stopped.
use crate::model;
use crate::socket::Asker;
use commonty_ai_device::models::Model;
use commonty_ai_runtime::fetch::{Fetch, Stoppable};
use commonty_ai_runtime::store::{Error, Store};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Left free for members' files, beside the model
pub const LEFT: u64 = 20 << 30;

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
enum Wire {
    State,
    Get,
    Stop,
    Remove,
}

#[derive(Default)]
struct Getting {
    stop: Option<Arc<AtomicBool>>,
    error: Option<String>,
}

pub struct Files {
    dir: PathBuf,
    store: Store,
    model: Option<Model>,
    source: Arc<dyn Fetch>,
    again: Duration,
    left: u64,
    now: Mutex<Getting>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Files {
    /// `again`: how long after a failure it is tried again; `left`: the bytes
    /// that stay free on the disk
    pub fn new(dir: &Path, model: Option<Model>, source: Arc<dyn Fetch>, again: Duration, left: u64) -> std::io::Result<Arc<Files>> {
        let f = Arc::new(Files { dir: dir.into(), store: Store::new(dir)?, model, source, again, left, now: Mutex::default() });
        if f.wanted().exists() {
            if let Err(e) = f.get() {
                eprintln!("the model's download: {e}");
            }
        }
        Ok(f)
    }

    /// There while a download is wanted
    fn wanted(&self) -> PathBuf {
        self.dir.join(".wanted")
    }

    fn state(&self) -> Value {
        let g = held(&self.now);
        let model = self.model.as_ref().map(|m| {
            let ready = self.store.path(&m.file).is_some();
            let got = if ready { m.file.size } else { self.store.partial_len(&m.file) };
            json!({ "id": m.id, "name": m.name, "licence": m.licence, "size": m.file.size, "got": got, "ready": ready })
        });
        json!({ "type": "state", "model": model, "getting": g.stop.is_some(), "error": g.error })
    }

    fn get(self: &Arc<Self>) -> Result<(), String> {
        let m = self.model.clone().ok_or("This box has not the memory for a model")?;
        let mut g = held(&self.now);
        if g.stop.is_some() || self.store.path(&m.file).is_some() {
            return Ok(());
        }
        let space = rustix::fs::statvfs(&self.dir).map(|s| s.f_bavail * s.f_frsize).map_err(|e| e.to_string())?;
        if space < (m.file.size - self.store.partial_len(&m.file)).saturating_add(self.left) {
            return Err("The box has not the space for it".into());
        }
        std::fs::write(self.wanted(), b"").map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        *g = Getting { stop: Some(stop.clone()), error: None };
        let me = self.clone();
        std::thread::spawn(move || me.fetch(&m, &stop));
        Ok(())
    }

    fn fetch(&self, m: &Model, stop: &Arc<AtomicBool>) {
        let error = loop {
            let from = self.store.partial_len(&m.file);
            let got = self.source.open(&m.file.url, from).map_err(Error::Io).and_then(|inner| {
                self.store.receive(&m.file, &mut Stoppable { inner, stop: stop.clone() }, &mut |_| ())
            });
            if stop.load(Ordering::SeqCst) {
                break None;
            }
            match got {
                Ok(_) => break None,
                Err(Error::Io(e)) => held(&self.now).error = Some(format!("The download waits: {e}")),
                // not the file: nothing of it is kept
                Err(e) => break Some(e.to_string()),
            }
            let until = std::time::Instant::now() + self.again;
            while std::time::Instant::now() < until && !stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(100).min(self.again));
            }
        };
        let mut g = held(&self.now);
        let _ = std::fs::remove_file(self.wanted());
        *g = Getting { stop: None, error };
    }

    /// Stopped, and what came is kept
    fn stop(&self) {
        let _ = std::fs::remove_file(self.wanted());
        let stop = held(&self.now).stop.clone();
        if let Some(s) = stop {
            s.store(true, Ordering::SeqCst);
            for _ in 0..350 {
                if held(&self.now).stop.is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    pub fn answer(self: &Arc<Self>, ask: &[u8], asker: &Asker) {
        let done = match serde_json::from_slice(ask) {
            Ok(Wire::State) => Ok(()),
            Ok(Wire::Get) => self.get(),
            Ok(Wire::Stop) => {
                self.stop();
                Ok(())
            }
            Ok(Wire::Remove) => {
                self.stop();
                model::all().iter().try_for_each(|m| self.store.remove(&m.file.sha256)).map_err(|e| e.to_string())
            }
            Err(_) => Err("not something a box is asked".into()),
        };
        match done {
            Ok(()) => drop(asker.say(&self.state())),
            Err(e) => asker.failed(&e),
        }
    }
}
