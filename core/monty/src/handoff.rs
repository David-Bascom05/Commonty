//! Hand-off bookkeeping (monty.md, Hand-off): what the bigger model gets,
//! the tool-call cap, the big-model ask, and the watchdog that keeps the
//! panel from ever looking hung. The agent loop itself is ai.md's.

use crate::decision::Size;
use crate::types::{AppState, Origin, Share};

/// The context: the task, the screen's `share: handoff` fields (only if the
/// route's ticks allow screen data), memory only on routes its row ticks.
pub struct Context {
    pub task: String,
    pub fields: Vec<(String, String, Origin)>,
    pub memory: Vec<String>,
}

pub fn context(task: &str, state: &AppState, memory: &[String], route_takes_screen: bool, route_takes_memory: bool) -> Context {
    let fields = if route_takes_screen {
        state.fields.iter().filter(|f| f.share == Share::Handoff).map(|f| (f.name.clone(), f.value.clone(), f.origin)).collect()
    } else {
        vec![]
    };
    Context { task: task.to_string(), fields, memory: if route_takes_memory { memory.to_vec() } else { vec![] } }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BigAsk {
    No,
    /// "The biggest model: this may take several minutes. [Go ahead] [Use the quicker one]"
    Card { expected_s: u64 },
}

/// The big model is honoured only when the expected wait is under the setting
/// or the member said go ahead on a card showing the estimate.
pub fn big_model(size: Size, expected_wait_s: u64, big_ask_s: u64, confirmed: bool) -> (Size, BigAsk) {
    match size {
        Size::Mid => (Size::Mid, BigAsk::No),
        Size::Big if expected_wait_s < big_ask_s || confirmed => (Size::Big, BigAsk::No),
        Size::Big => (Size::Mid, BigAsk::Card { expected_s: expected_wait_s }),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Step(String),
    Waiting(String),
    Stopped,
    CapReached,
}

/// Nothing is ever silent for more than `max_quiet_s` (2): `tick` returns a
/// "still working" line when the last visible one is older than that.
pub struct Watchdog {
    pub max_quiet_s: f64,
    last: f64,
    pub calls: usize,
    pub max_calls: usize,
    pub stopped: bool,
}

impl Watchdog {
    pub fn new(now: f64, max_calls: usize) -> Watchdog {
        Watchdog { max_quiet_s: 2.0, last: now, calls: 0, max_calls, stopped: false }
    }
    pub fn said(&mut self, now: f64) {
        self.last = now;
    }
    pub fn tick(&mut self, now: f64, waiting_for: &str) -> Option<Line> {
        if self.stopped {
            return None;
        }
        if now - self.last >= self.max_quiet_s {
            self.last = now;
            return Some(Line::Waiting(waiting_for.to_string()));
        }
        None
    }
    /// Stop stops the next step at once.
    pub fn stop(&mut self) -> Line {
        self.stopped = true;
        Line::Stopped
    }
    /// A tool call: refused when stopped or past the cap, with a line.
    pub fn tool_call(&mut self) -> Result<(), Line> {
        if self.stopped {
            return Err(Line::Stopped);
        }
        if self.calls >= self.max_calls {
            self.stopped = true;
            return Err(Line::CapReached);
        }
        self.calls += 1;
        Ok(())
    }
}
