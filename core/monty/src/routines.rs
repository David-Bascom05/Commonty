//! The routines engine (monty.md, Routines): scripted help, instant and
//! interruptible, with no model in it. A state machine over a script's
//! steps; it returns effects for the shell to draw or run, and never draws
//! or clicks anything itself.

use crate::decision::Args;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wait {
    /// the member clicked this published control
    Control(String),
    /// the member reached this place
    Place(String),
    /// a named condition the app provides became true
    Condition(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Say(String),
    Go { place: String },
    Point { control: String, text: String },
    Wait { on: Wait, timeout_s: Option<u64> },
    Ask { text: String, buttons: Vec<(String, String)> },
    Run { action: String, args: Args },
    Branch { cond: String, then: usize, els: usize },
    /// continue at a step (the end of a branch's `then`)
    Jump(usize),
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub step: Step,
    /// the place this step needs the member to be on
    pub needs_place: Option<String>,
}

impl Entry {
    pub fn new(step: Step) -> Entry {
        Entry { step, needs_place: None }
    }
    pub fn at(step: Step, place: &str) -> Entry {
        Entry { step, needs_place: Some(place.into()) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    pub id: String,
    pub title: String,
    pub steps: Vec<Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    /// a `wait` or an `ask` is open
    Waiting,
    Paused,
    Done,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Say(String),
    Go(String),
    Point { control: String, text: String },
    /// buttons are (id, label); only a press of one of these answers it
    Ask { ask_id: u64, text: String, buttons: Vec<(String, String)> },
    /// to be run as a normal action: rules, validation, ask cards
    Run { action: String, args: Args },
    /// the offer after an interruption was answered
    OfferResume { routine: String, step: usize, title: String },
    Done,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Control(String),
    Place(String),
    Button { ask_id: u64, button: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Continue,
    Stop,
    Skip,
    Back,
}

/// What the shell knows when resuming.
#[derive(Clone, Debug, Default)]
pub struct Ctx {
    pub place: String,
    pub conds: HashSet<String>,
}

pub const PAUSE_DROP_S: u64 = 30 * 60;
pub const DEFAULT_WAIT_S: u64 = 10 * 60;

pub struct Run {
    pub script: Script,
    pub idx: usize,
    pub status: Status,
    ask: Option<(u64, Vec<String>)>,
    wait_deadline: Option<u64>,
    paused_at: u64,
    /// if paused while waiting, the wait is re-opened on resume
    was_waiting: bool,
}

#[derive(Default)]
pub struct Engine {
    run: Option<Run>,
    next_ask: u64,
    pub steps_taken: u64,
}

impl Engine {
    pub fn new() -> Engine {
        Engine::default()
    }

    pub fn status(&self) -> Option<Status> {
        self.run.as_ref().map(|r| r.status)
    }
    pub fn current(&self) -> Option<(&str, usize)> {
        self.run.as_ref().map(|r| (r.script.id.as_str(), r.idx))
    }
    pub fn step_title(&self) -> Option<String> {
        let r = self.run.as_ref()?;
        Some(match &r.script.steps.get(r.idx)?.step {
            Step::Say(t) => t.clone(),
            Step::Go { place } => format!("go to {place}"),
            Step::Point { text, .. } => text.clone(),
            Step::Wait { .. } => "waiting for you".into(),
            Step::Ask { text, .. } => text.clone(),
            Step::Run { action, .. } => action.clone(),
            Step::Branch { .. } | Step::Jump(_) => "checking".into(),
            Step::End => "end".into(),
        })
    }

    /// Start a routine. One runs at a time: a running or waiting one is
    /// paused first (the caller says so in a line), and a paused one is
    /// replaced.
    pub fn start(&mut self, script: Script, ctx: &Ctx, now: u64) -> Vec<Effect> {
        self.run = Some(Run { script, idx: 0, status: Status::Running, ask: None, wait_deadline: None, paused_at: now, was_waiting: false });
        self.advance(ctx, now)
    }

    /// Any message the member sends pauses the routine at once, at a step
    /// boundary. Returns true if something was paused.
    pub fn interrupt(&mut self, now: u64) -> bool {
        match &mut self.run {
            Some(r) if matches!(r.status, Status::Running | Status::Waiting) => {
                r.was_waiting = r.status == Status::Waiting;
                r.status = Status::Paused;
                r.paused_at = now;
                r.wait_deadline = None; // the subscription is off while paused
                r.ask = None;
                true
            }
            _ => false,
        }
    }

    /// After the answer to an interruption: the offer, as buttons and a line.
    pub fn offer(&self) -> Option<Effect> {
        let r = self.run.as_ref()?;
        (r.status == Status::Paused).then(|| Effect::OfferResume { routine: r.script.id.clone(), step: r.idx + 1, title: r.script.title.clone() })
    }

    pub fn resume(&mut self, how: How, ctx: &Ctx, now: u64) -> Vec<Effect> {
        let Some(r) = &mut self.run else { return vec![] };
        if r.status != Status::Paused {
            return vec![];
        }
        match how {
            How::Stop => {
                r.status = Status::Stopped;
                return vec![Effect::Stopped];
            }
            How::Skip => {
                r.idx += 1;
                r.was_waiting = false;
            }
            How::Back => {
                r.idx = r.idx.saturating_sub(1);
                r.was_waiting = false;
            }
            How::Continue => {}
        }
        // the precondition of the step: walk back to the nearest `go` to its place
        let mut out = vec![];
        if let Some(Entry { needs_place: Some(need), .. }) = r.script.steps.get(r.idx) {
            if *need != ctx.place {
                let back = (0..=r.idx).rev().find(|j| matches!(&r.script.steps[*j].step, Step::Go { place } if place == need));
                match back {
                    Some(j) => {
                        out.push(Effect::Say(format!("You moved to {}; taking you back to {} first", ctx.place, need)));
                        r.idx = j;
                    }
                    None => {
                        r.status = Status::Stopped;
                        out.push(Effect::Say("I can't pick this up from here.".into()));
                        out.push(Effect::Stopped);
                        return out;
                    }
                }
            }
        }
        r.status = Status::Running;
        out.extend(self.advance(ctx, now));
        out
    }

    /// Timeouts: a wait that never ends, a pause nobody answered.
    pub fn tick(&mut self, now: u64) -> Vec<Effect> {
        let Some(r) = &mut self.run else { return vec![] };
        match r.status {
            Status::Paused if now.saturating_sub(r.paused_at) >= PAUSE_DROP_S => {
                self.run = None;
                vec![]
            }
            Status::Waiting if r.wait_deadline.is_some_and(|d| now >= d) => {
                r.status = Status::Stopped;
                vec![Effect::Say("I'll stop here; ask me again any time.".into()), Effect::Stopped]
            }
            _ => vec![],
        }
    }

    /// The chat closed or the app locked.
    pub fn drop_all(&mut self) {
        self.run = None;
    }

    pub fn event(&mut self, ev: Event, ctx: &Ctx, now: u64) -> Vec<Effect> {
        let Some(r) = &mut self.run else { return vec![] };
        if r.status != Status::Waiting {
            return vec![];
        }
        let Some(entry) = r.script.steps.get(r.idx) else { return vec![] };
        let hit = match (&entry.step, &ev) {
            (Step::Wait { on: Wait::Control(c), .. }, Event::Control(x)) => c == x,
            (Step::Wait { on: Wait::Place(p), .. }, Event::Place(x)) => p == x,
            (Step::Ask { .. }, Event::Button { ask_id, button }) => {
                matches!(&r.ask, Some((id, bs)) if id == ask_id && bs.contains(button))
            }
            _ => false,
        };
        if !hit {
            return vec![]; // doing the wrong thing is not an error
        }
        r.status = Status::Running;
        r.ask = None;
        r.wait_deadline = None;
        r.idx += 1;
        self.advance(ctx, now)
    }

    /// Run steps until one blocks or the script ends. Every step is a table
    /// lookup: no model, well inside 50 ms.
    fn advance(&mut self, ctx: &Ctx, now: u64) -> Vec<Effect> {
        let mut out = vec![];
        let r = self.run.as_mut().expect("run");
        let mut guard = 0;
        loop {
            guard += 1;
            if guard > 10_000 || r.idx >= r.script.steps.len() {
                r.status = Status::Done;
                out.push(Effect::Done);
                return out;
            }
            self.steps_taken += 1;
            match r.script.steps[r.idx].step.clone() {
                Step::Say(t) => out.push(Effect::Say(t)),
                Step::Go { place } => out.push(Effect::Go(place)),
                Step::Point { control, text } => out.push(Effect::Point { control, text }),
                Step::Run { action, args } => out.push(Effect::Run { action, args }),
                Step::End => {
                    r.status = Status::Done;
                    out.push(Effect::Done);
                    return out;
                }
                Step::Jump(to) => {
                    r.idx = to;
                    continue;
                }
                Step::Branch { cond, then, els } => {
                    r.idx = if ctx.conds.contains(&cond) { then } else { els };
                    continue;
                }
                Step::Wait { timeout_s, .. } => {
                    r.status = Status::Waiting;
                    r.wait_deadline = Some(now + timeout_s.unwrap_or(DEFAULT_WAIT_S));
                    return out;
                }
                Step::Ask { text, buttons } => {
                    self.next_ask += 1;
                    r.status = Status::Waiting;
                    r.wait_deadline = Some(now + DEFAULT_WAIT_S);
                    r.ask = Some((self.next_ask, buttons.iter().map(|b| b.0.clone()).collect()));
                    out.push(Effect::Ask { ask_id: self.next_ask, text, buttons });
                    return out;
                }
            }
            r.idx += 1;
        }
    }
}
