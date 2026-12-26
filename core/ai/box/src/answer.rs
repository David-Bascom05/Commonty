//! Answers on the box, one at a time in the order they were asked, by its
//! model in a process of its own (`commonty_ai_device::worker`). The model is
//! loaded when it is asked and let go after `IDLE`, and at once when the
//! box's other services or members' computers need the memory.
//!
//! What it keeps: the last chat stays in that process's memory, so its next
//! message is read on from there, until another chat, `IDLE`, or its end.
//! What it read of an ask's `start` stays in this process, for the model
//! loaded next. Nothing is written anywhere, and what is said here names no words.
use crate::ask;
use crate::model;
use crate::socket::Asker;
use commonty_ai_device::models::Model;
use commonty_ai_device::worker::Worker;
use commonty_ai_runtime::backend::{Event, Finish, Flow};
use commonty_ai_runtime::store::Store;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The model let go when nothing was asked for this long
pub const IDLE: Duration = Duration::from_secs(300);
/// Asked for and waiting at once
const MOST_WAITING: u64 = 8;
/// A sign of life to the device, so each side knows of the other
const ALIVE: Duration = Duration::from_secs(2);
const NO_ROOM: &str = "The box needs its memory for something else now";

/// Bytes the box could give a model now
pub type Room = fn() -> u64;

#[derive(Default)]
struct Line {
    next: u64,
    serving: u64,
    /// when the last answer ended
    ended: Option<Instant>,
}

pub struct Answers {
    worker: Worker,
    store: Store,
    line: Mutex<Line>,
    moved: Condvar,
    room: Room,
    idle: Duration,
    /// let go in the middle of an answer
    taken: AtomicBool,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What /proc/meminfo calls available: the pages of a model's file count as
/// that, as they can be read again
pub fn available() -> u64 {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) * 1024
}

/// Its turn, given on when it is dropped
struct Turn<'a>(&'a Answers);
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut l = held(&self.0.line);
        l.serving += 1;
        l.ended = Some(Instant::now());
        self.0.moved.notify_all();
    }
}

impl Answers {
    pub fn new(worker: Worker, models: &Path, room: Room, idle: Duration) -> std::io::Result<Arc<Answers>> {
        let a = Arc::new(Answers { worker, store: Store::new(models)?, line: Mutex::default(), moved: Condvar::new(), room, idle, taken: AtomicBool::new(false) });
        let b = Arc::downgrade(&a);
        std::thread::spawn(move || {
            while let Some(a) = b.upgrade() {
                a.look();
                drop(a);
                std::thread::sleep(Duration::from_secs(1).min(idle));
            }
        });
        Ok(a)
    }

    pub fn loaded(&self) -> bool {
        self.worker.running()
    }

    /// Lets the model go when no one asks, or something else needs the memory
    fn look(&self) {
        if !self.worker.running() {
            return;
        }
        // held: nobody begins while it is ended for want of use
        let l = held(&self.line);
        if l.next == l.serving {
            if l.ended.is_none_or(|e| e.elapsed() >= self.idle) {
                self.worker.end();
            }
            return;
        }
        drop(l);
        if self.ready().is_some_and(|m| (self.room)() < m.ram / 8) {
            self.taken.store(true, Ordering::SeqCst);
            self.worker.end();
            self.worker.forget_start();
        }
    }

    /// The best model that is here whole
    fn ready(&self) -> Option<Model> {
        model::all().into_iter().find(|m| self.store.path(&m.file).is_some())
    }

    /// `None`: the asker went away, or too many wait
    fn turn(&self, asker: &Asker) -> Option<Turn<'_>> {
        let mut l = held(&self.line);
        if l.next - l.serving >= MOST_WAITING {
            asker.failed("The box is busy");
            return None;
        }
        let mine = l.next;
        l.next += 1;
        // its place is kept to its turn even when the asker is gone, and then passed on
        let mut here = true;
        while l.serving != mine {
            l = self.moved.wait_timeout(l, ALIVE).unwrap_or_else(|e| e.into_inner()).0;
            let before = mine.saturating_sub(l.serving);
            if before > 0 && here {
                drop(l);
                here = asker.say(&json!({ "type": "wait", "before": before })).is_ok();
                l = held(&self.line);
            }
        }
        drop(l);
        let turn = Turn(self);
        here.then_some(turn)
    }

    pub fn answer(&self, ask: &[u8], asker: &Asker) {
        let Some(m) = self.ready() else { return asker.failed("The box has no model yet") };
        let job = match ask::job(ask, m.temperature, m.top_p) {
            Ok(j) => j,
            Err(e) => return asker.failed(e),
        };
        let Some(_turn) = self.turn(asker) else { return };
        self.taken.store(false, Ordering::SeqCst);
        let (gone, over) = (AtomicBool::new(false), Mutex::new(false));
        let done = Condvar::new();
        let result = std::thread::scope(|s| {
            // while the model loads and reads, nothing else is said
            s.spawn(|| {
                let mut o = held(&over);
                while !*o {
                    o = done.wait_timeout(o, ALIVE).unwrap_or_else(|e| e.into_inner()).0;
                    if !*o && asker.say(&json!({ "type": "alive" })).is_err() {
                        gone.store(true, Ordering::SeqCst);
                    }
                }
            });
            let result = (|| {
                let turn = self.worker.turn();
                if !self.worker.running() && (self.room)() < m.ram {
                    return Err(NO_ROOM.to_string());
                }
                let path = self.store.checked(&m.file).map_err(|e| e.to_string())?;
                turn.load(&m.file.sha256, &path, false)?;
                turn.run(&job, &mut |e| {
                    let told = match e {
                        Event::Text { text } if !text.is_empty() => asker.say(&json!({ "type": "text", "text": text })).is_ok(),
                        Event::Choice { options } => asker.say(&json!({ "type": "choice", "options": options })).is_ok(),
                        _ => true,
                    };
                    if told && !gone.load(Ordering::SeqCst) { Flow::Go } else { Flow::Stop }
                })
            })();
            *held(&over) = true;
            done.notify_all();
            result
        });
        match result {
            Ok(d) => drop(asker.say(&json!({
                "type": "done", "prompt": d.usage.prompt, "output": d.usage.output, "whole": d.finish == Finish::Stop,
                "model": { "id": m.id, "quant": m.file.quant, "sha256": m.file.sha256 },
            }))),
            Err(_) if self.taken.load(Ordering::SeqCst) => asker.failed(NO_ROOM),
            Err(e) => {
                eprintln!("an answer failed: {e}");
                asker.failed(&e);
            }
        }
    }
}
