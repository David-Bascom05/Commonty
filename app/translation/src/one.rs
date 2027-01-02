//! The one engine in memory, whoever asks: the Translate app's talk and every
//! app's text. An engine for text alone makes room for one that hears too,
//! which then does both
use crate::lock;
use commonty_translate::{Engine, Error};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, Weak};

/// Work on a thread of the sitting's: whether it began
pub type Begin<'a> = &'a dyn Fn(Box<dyn FnOnce() + Send>) -> bool;
/// Ends what an engine runs outside this process, whatever it is at
pub type End = Arc<dyn Fn() + Send + Sync>;

/// An engine with its models read
pub struct Fresh {
    pub engine: Engine,
    pub end: Option<End>,
}

impl From<Engine> for Fresh {
    fn from(engine: Engine) -> Fresh {
        Fresh { engine, end: None }
    }
}

/// Work behind the window holds the engine too, until `_wanted` goes: that
/// gives the memory back, and whoever lets go of the engine waits for nothing
struct Loaded {
    engine: Arc<Engine>,
    end: Option<End>,
    _wanted: Sender<()>,
}

#[derive(Default)]
pub struct One {
    loaded: Mutex<Option<Loaded>>,
    /// one load at a time. Letting go never waits for it
    loading: Mutex<()>,
}

impl One {
    pub fn engine(&self) -> Option<Arc<Engine>> {
        lock(&self.loaded).as_ref().map(|l| l.engine.clone())
    }

    /// The engine there, or the one `read` gives, which takes seconds, and
    /// kept. `talk`: one that hears is wanted; one for text alone is let go
    /// first, with the piece it is at done, so there are never two
    pub fn load(&self, talk: bool, read: &dyn Fn() -> Result<Fresh, Error>, begin: Begin) -> Result<Arc<Engine>, String> {
        let _one = lock(&self.loading);
        if let Some(engine) = self.engine() {
            if engine.hears() || !talk {
                return Ok(engine);
            }
            engine.unload();
            self.unload();
        }
        let fresh = read().map_err(|e| e.to_string())?;
        let engine = Arc::new(fresh.engine);
        let (wanted, let_go) = std::sync::mpsc::channel::<()>();
        let held = engine.clone();
        if !begin(Box::new(move || {
            let _ = let_go.recv();
            drop(held);
        })) {
            return Err("locked".into());
        }
        *lock(&self.loaded) = Some(Loaded { engine: engine.clone(), end: fresh.end, _wanted: wanted });
        Ok(engine)
    }

    /// The memory given back, without keeping anyone waiting
    pub fn unload(&self) {
        let loaded = lock(&self.loaded).take();
        if let Some(l) = loaded {
            l.engine.abandon();
            if let Some(end) = l.end {
                end();
            }
        }
    }

    /// Engine `of` took its models with it: it is not to be had again
    pub fn lost(&self, of: &Weak<Engine>) {
        lock(&self.loaded).take_if(|l| std::ptr::eq(Arc::as_ptr(&l.engine), of.as_ptr()));
    }
}
