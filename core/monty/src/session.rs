//! One panel session: wires the decision, the gate, the ask book, the
//! routines engine, the chat and memory behind the `monty` window command
//! (monty.md, Typed requests). It returns typed events the window draws; the
//! window sends words and button ids only, never an action, place or path.

use crate::actions::{self, AskBook, Choice, Gate, Mode, Rules};
use crate::backend::Generate;
use crate::chat::{AnswerTo, Chat, MessageId};
use crate::corrections::{Correction, Corrections};
use crate::decide::{self, Input, Outcome, Settings};
use crate::decision::{Args, Decision, Value};
use crate::extras::{Extras, Reference};
use crate::memory::Memory;
use crate::prompt::RoutineLine;
use crate::route::Route;
use crate::routines::{self, Ctx, Effect as RFx, Engine, How, Script};
use crate::truth;
use crate::types::{AppState, Guide, ItemRef, Registry};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// the animated "working" line, from the moment a message is sent
    Working,
    Step(String),
    Text(String),
    Go { place: String, item: Option<String> },
    Point { control: String, text: String },
    /// with what the card draws: the window does what it showed, and nothing else
    Ask { ask_id: u64, text: String, offers_always: bool, action: String, args: Args },
    /// buttons the member may press; nothing behind them has run
    Buttons(Vec<(u64, String)>),
    /// guides that say more, by their ids
    Guides(Vec<(String, String)>),
    /// the shell runs this through the agent edge
    Execute { action: String, args: Args },
    /// done at once by the screen that is open, which saves nothing of it and can take it back
    Now { ask_id: u64, action: String, args: Args },
    /// a hand-off for the router (ai.md's agent loop)
    HandOff { task: String, big: bool, tools: Vec<String> },
    /// no route can meet the budget: the lists that need no model
    NoModel,
    /// a routine's own question: only a press of one of these answers it
    RoutineAsk { ask_id: u64, text: String, buttons: Vec<(String, String)> },
    Done,
}

pub struct Session {
    pub chat: Chat,
    pub engine: Engine,
    pub asks: AskBook,
    pub memory: Memory,
    pub corrections: Corrections,
    /// when what is kept was last read in (0: not yet)
    pub memory_loaded_at: u64,
    pub corrections_loaded_at: u64,
    pub extras: Extras,
    pub scripts: HashMap<String, Script>,
    next_button: u64,
    buttons: HashMap<u64, Decision>,
    /// the decision shown, for saving a correction when another is pressed
    shown: Option<Decision>,
    last_message: String,
    tainted: bool,
    /// who answered last, and from which message on they may be told
    by: String,
    since: usize,
    /// said yes to, until the window tells whether it worked
    asked: HashMap<u64, String>,
    /// what was really done in this conversation
    done: Vec<String>,
}

pub struct Env<'a> {
    pub backend: &'a dyn Generate,
    pub route: Route,
    pub settings: &'a Settings,
    pub registry: &'a Registry,
    pub guides: &'a [Guide],
    pub state: &'a AppState,
    pub shortlist: &'a [ItemRef],
    pub rules: &'a dyn Rules,
    pub reference: &'a dyn Reference,
    pub allowed_tools: &'a [String],
    pub ctx: Ctx,
    pub now: u64,
    pub seed: u64,
    pub today: u32,
    pub roll: u64,
}

impl Session {
    pub fn new(chat_id: &str, app: &str, place: &str, now: u64) -> Session {
        Session {
            chat: Chat::new(chat_id, app, place, now),
            engine: Engine::new(),
            asks: AskBook::default(),
            memory: Memory::default(),
            corrections: Corrections::default(),
            memory_loaded_at: 0,
            corrections_loaded_at: 0,
            extras: Extras::new(),
            scripts: HashMap::new(),
            next_button: 0,
            buttons: HashMap::new(),
            shown: None,
            last_message: String::new(),
            tainted: false,
            by: String::new(),
            since: 0,
            asked: HashMap::new(),
            done: vec![],
        }
    }

    /// The window did what a press on card `ask_id` allowed, or could not
    pub fn did(&mut self, ask_id: u64, ok: bool) {
        if let Some(what) = self.asked.remove(&ask_id).filter(|_| ok) {
            self.done.push(what);
        }
    }

    /// A model's words, with what was done where they say something was
    fn honest(&self, text: &str, card: bool) -> String {
        truth::told(&self.last_message, text, &self.done, card)
    }

    /// Who answers from here on. One away from the member's own is not told
    /// what was said to another before it
    pub fn asks(&mut self, by: &str, away: bool) {
        if self.by != by {
            self.by = by.into();
            self.since = if away { self.chat.msgs.len() } else { 0 };
        }
    }

    fn button(&mut self, d: Decision) -> u64 {
        self.next_button += 1;
        self.buttons.insert(self.next_button, d);
        self.next_button
    }

    /// A member's message. Any message pauses a running routine first.
    pub fn send(&mut self, text: &str, e: &Env, said: &mut dyn FnMut(&str) -> bool) -> Vec<Event> {
        let mid = self.chat.member_says(text, e.now);
        self.last_message = text.to_string();
        let paused = self.engine.interrupt(e.now);
        let line = self.engine.current().map(|(id, _)| RoutineLine { id: id.into(), step_title: self.engine.step_title().unwrap_or_default(), paused });
        let notes: Vec<String> = self.memory.retrieve(text, 5).iter().map(|n| n.text.clone()).collect();
        let history: Vec<crate::prompt::Turn> = self.chat.msgs.iter().skip(self.since).map(|m| crate::prompt::Turn { from_member: m.from_member, text: m.text.clone() }).collect();
        let hist = &history[..history.len().saturating_sub(1)];
        let input = Input {
            registry: e.registry,
            guides: e.guides,
            state: e.state,
            shortlist: e.shortlist,
            memory: &notes,
            history: hist,
            routine: line.as_ref(),
            message: text,
            allowed_tools: e.allowed_tools,
            seed: e.seed,
            today: e.today,
            roll: e.roll,
        };
        let out = decide::decide(e.backend, e.route, e.settings, &mut self.extras, e.reference, &input, said);
        let mut ev = vec![Event::Working];
        ev.extend(self.handle(out, AnswerTo::message(mid), e));
        if paused {
            if let Some(RFx::OfferResume { title, step, .. }) = self.engine.offer() {
                let r = self.button(Decision::Ctl(crate::decision::Ctl::Continue));
                let s = self.button(Decision::Ctl(crate::decision::Ctl::Stop));
                ev.push(Event::Text(format!("Back to {title}, step {step}?")));
                ev.push(Event::Buttons(vec![(r, "Resume".into()), (s, "Stop".into())]));
            }
        }
        ev
    }

    /// A message whose meaning the app's own words settle: no model is asked.
    /// What it does goes the one way all else does
    pub fn heard(&mut self, text: &str, action: &str, args: Args, e: &Env) -> Vec<Event> {
        let mid = self.chat.member_says(text, e.now);
        self.last_message = text.to_string();
        self.engine.interrupt(e.now);
        // the member's words alone
        self.tainted = false;
        self.shown = None;
        let mut ev = vec![Event::Working];
        ev.extend(self.act(action, args, AnswerTo::message(mid), e));
        ev
    }

    fn title_of_place(reg: &Registry, id: &str) -> String {
        reg.place(id).map(|p| p.title.clone()).unwrap_or_else(|| id.to_string())
    }

    fn label(d: &Decision, reg: &Registry) -> String {
        match d {
            Decision::Go { target, .. } => match &target.item {
                Some(i) => format!("{}: {}", Self::title_of_place(reg, &target.place), i.title),
                None => Self::title_of_place(reg, &target.place),
            },
            Decision::Run { routine, .. } => reg.routine(routine).map(|r| r.title.clone()).unwrap_or_else(|| routine.clone()),
            Decision::Do { action, .. } => reg.action(action).map(|a| a.title.clone()).unwrap_or_else(|| action.clone()),
            _ => String::new(),
        }
    }

    fn handle(&mut self, out: Outcome, to: AnswerTo, e: &Env) -> Vec<Event> {
        match out {
            Outcome::NoRoute => vec![Event::NoModel],
            Outcome::Stopped { said } => {
                let said = self.honest(&said, false);
                if !said.is_empty() {
                    self.chat.answer(to, &said);
                }
                vec![Event::Done]
            }
            Outcome::Unclear => {
                self.chat.answer(to, "I couldn't work that out.");
                vec![Event::Text("I couldn't work that out.".into()), Event::NoModel]
            }
            Outcome::AskWhich { actions } => {
                let names: Vec<String> = actions.iter().map(|a| e.registry.action(a).map(|x| x.title.clone()).unwrap_or_default()).collect();
                let t = format!("Which did you mean: {}?", names.join(" or "));
                self.chat.answer(to, &t);
                vec![Event::Text(t)]
            }
            Outcome::Buttons { options, tainted } => {
                self.tainted = tainted;
                self.shown = options.first().cloned();
                let b: Vec<(u64, String)> = options.into_iter().map(|d| (self.button(d.clone()), Self::label(&d, e.registry))).collect();
                vec![Event::Buttons(b)]
            }
            Outcome::Answered { text, places, guides, tainted } => {
                self.tainted = tainted;
                self.shown = None;
                let text = self.honest(&text, places.iter().any(|d| matches!(d, Decision::Do { .. })));
                let mut ev = vec![];
                if !text.is_empty() {
                    self.chat.answer(to, &text);
                    ev.push(Event::Text(text));
                }
                // what it would do is a card of its own, places a button each
                let (does, places): (Vec<_>, Vec<_>) = places.into_iter().partition(|d| matches!(d, Decision::Do { .. }));
                for d in does {
                    ev.extend(self.dispatch(d, to, e));
                }
                if !places.is_empty() {
                    ev.push(Event::Buttons(places.into_iter().map(|d| (self.button(d.clone()), Self::label(&d, e.registry))).collect()));
                }
                let guides: Vec<_> = guides.iter().filter_map(|id| e.guides.iter().find(|g| g.id == *id)).map(|g| (g.id.clone(), g.title.clone())).collect();
                if !guides.is_empty() {
                    ev.push(Event::Guides(guides));
                }
                ev
            }
            Outcome::Decided { decision, tainted } => {
                self.tainted = tainted;
                self.shown = Some(decision.clone());
                self.dispatch(decision, to, e)
            }
        }
    }

    fn dispatch(&mut self, d: Decision, to: AnswerTo, e: &Env) -> Vec<Event> {
        match d {
            Decision::Say { text } => {
                let text = self.honest(&text, false);
                self.chat.answer(to, &text);
                vec![Event::Text(text)]
            }
            Decision::Go { target, .. } => {
                self.chat.answer(to, &format!("Opening {}", Self::title_of_place(e.registry, &target.place)));
                vec![Event::Go { place: target.place, item: target.item.map(|i| i.id) }]
            }
            Decision::Run { routine, .. } => match self.scripts.get(&routine).cloned() {
                Some(s) => {
                    let fx = self.engine.start(s, &e.ctx, e.now);
                    self.routine_events(fx, to, e)
                }
                None => {
                    self.chat.answer(to, "That routine isn't available.");
                    vec![Event::Text("That routine isn't available.".into())]
                }
            },
            Decision::Do { action, args, .. } => self.act(&action, args, to, e),
            Decision::Hand { task, size, tools } => {
                self.chat.answer(to, "Working on it.");
                vec![Event::HandOff { task, big: size == crate::decision::Size::Big, tools }]
            }
            Decision::Ctl(c) => {
                let how = match c {
                    crate::decision::Ctl::Continue => How::Continue,
                    crate::decision::Ctl::Stop => How::Stop,
                    crate::decision::Ctl::Skip => How::Skip,
                    crate::decision::Ctl::Back => How::Back,
                };
                let fx = self.engine.resume(how, &e.ctx, e.now);
                self.routine_events(fx, to, e)
            }
        }
    }

    /// Every change goes through the one path: rules, then ask.
    fn act(&mut self, action: &str, args: Args, to: AnswerTo, e: &Env) -> Vec<Event> {
        let Some(a) = e.registry.action(action) else { return vec![Event::Text("That isn't available.".into())] };
        match actions::gate(a, &args, e.rules, self.tainted, Mode::Default) {
            Gate::Refuse => {
                self.chat.answer(to, "Your rules don't allow that.");
                vec![Event::Text("Your rules don't allow that.".into())]
            }
            Gate::Run => vec![Event::Execute { action: action.into(), args }],
            Gate::Now => {
                // the chat says what he was asked to do; that it was done, the window tells (`did`)
                self.chat.answer(to, &a.title);
                let ask_id = self.asks.number();
                self.asked.extend(crate::does::did(action, &args).map(|d| (ask_id, d)));
                vec![Event::Now { ask_id, action: action.into(), args }]
            }
            Gate::Ask { why } => {
                let c = self.asks.open(a, args.clone(), why);
                self.chat.answer(to, &c.text);
                vec![Event::Ask { ask_id: c.ask_id, text: c.text, offers_always: c.offers_always, action: action.into(), args }]
            }
        }
    }

    fn routine_events(&mut self, fx: Vec<RFx>, to: AnswerTo, e: &Env) -> Vec<Event> {
        let mut out = vec![];
        for f in fx {
            match f {
                RFx::Say(t) => {
                    self.chat.answer(to, &t);
                    out.push(Event::Text(t));
                }
                RFx::Go(p) => out.push(Event::Go { place: p, item: None }),
                RFx::Point { control, text } => out.push(Event::Point { control, text }),
                RFx::Ask { ask_id, text, buttons } => out.push(Event::RoutineAsk { ask_id, text, buttons }),
                RFx::Run { action, args } => out.extend(self.act(&action, args, to, e)),
                RFx::OfferResume { .. } => {}
                RFx::Done | RFx::Stopped => out.push(Event::Done),
            }
        }
        out
    }

    /// The member pressed a button Monty drew. Another choice than the one
    /// first shown is saved as a correction.
    pub fn press(&mut self, button_id: u64, e: &Env) -> Vec<Event> {
        let Some(d) = self.buttons.remove(&button_id) else { return vec![] };
        let to = AnswerTo::button(self.chat.button_pressed(e.now));
        if let Some(shown) = &self.shown {
            if !matches!(d, Decision::Ctl(_)) && *shown != d {
                self.corrections.add(Correction { id: crate::memory::random_id(), message: self.last_message.clone(), state_digest: e.state.summary.clone(), shown: shown.clone(), wanted: d.clone() });
            }
        }
        self.buttons.clear();
        self.dispatch(d, to, e)
    }

    /// The approval card's own buttons; typed words never reach here.
    pub fn approve(&mut self, ask_id: u64, choice: Choice, e: &Env) -> Vec<Event> {
        let to = AnswerTo::button(self.chat.button_pressed(e.now));
        match self.asks.answer(ask_id, choice) {
            Some((action, args, _)) => {
                self.chat.answer(to, "They said yes.");
                self.asked.extend(crate::does::did(&action, &args).map(|d| (ask_id, d)));
                vec![Event::Execute { action, args }]
            }
            None => {
                self.chat.answer(to, "Okay, not doing that.");
                vec![Event::Text("Okay, not doing that.".into())]
            }
        }
    }

    /// The shell saw the member click a control or reach a place, or press a
    /// routine's own button.
    pub fn routine_event(&mut self, ev: routines::Event, e: &Env) -> Vec<Event> {
        let to = AnswerTo::button(self.chat.button_pressed(e.now));
        let fx = self.engine.event(ev, &e.ctx, e.now);
        self.routine_events(fx, to, e)
    }

    pub fn tick(&mut self, e: &Env) -> Vec<Event> {
        let to = AnswerTo::button(self.chat.button_pressed(e.now));
        let fx = self.engine.tick(e.now);
        self.routine_events(fx, to, e)
    }

    /// The chat closed or the app locked.
    pub fn close(&mut self) {
        self.engine.drop_all();
        self.buttons.clear();
    }

    /// The end-of-conversation pass over the member's own messages only.
    pub fn finish(&mut self, backend: &dyn Generate, now: u64) -> usize {
        let msgs = crate::memory_pass::MemberMessages::new(self.chat.msgs.iter().filter(|m| m.from_member).map(|m| m.text.clone()));
        crate::memory_pass::run(backend, &mut self.memory, &msgs, &self.chat.id, now)
    }

    pub fn last_message_id(&self) -> Option<MessageId> {
        self.chat.msgs.last().map(|m| MessageId(m.id))
    }
}

/// Arguments as the window reads them: an item by its id
fn plain(args: &Args) -> serde_json::Map<String, serde_json::Value> {
    let one = |v: &Value| match v {
        Value::Str(s) => s.as_str().into(),
        Value::Int(n) => (*n).into(),
        Value::Bool(b) => (*b).into(),
        Value::Item(i) => i.id.as_str().into(),
    };
    args.iter().map(|(k, v)| (k.clone(), one(v))).collect()
}

/// No model runtime is wired into this build yet: every decision says so and
/// the panel offers the lists that need no model (monty.md, Where the decision
/// model runs). The runtime's job replaces this when it lands.
pub struct NoRuntime;
impl Generate for NoRuntime {
    fn generate(&self, _: &crate::backend::GenerateRequest, _: &mut dyn FnMut(&str) -> bool) -> Result<crate::backend::Generation, crate::backend::GenerateError> {
        Err(crate::backend::GenerateError::Unavailable)
    }
}

/// Monty's default mode with no member rule matching: reads run, changes ask.
pub struct NoRules;
impl Rules for NoRules {
    fn check(&self, _: &str, _: &Args) -> actions::Rule {
        actions::Rule::Unmatched
    }
    fn named_allow_for_risky(&self, _: &str, _: &Args) -> bool {
        false
    }
}

impl Event {
    /// The typed record the window draws (`step`, `text`, `go`, `ask`,
    /// `buttons`, `done`, ...). Plain data: no markup.
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            Event::Working => json!({"t":"working"}),
            Event::Step(s) => json!({"t":"step","text":s}),
            Event::Text(s) => json!({"t":"text","text":s}),
            Event::Go { place, item } => json!({"t":"go","place":place,"item":item}),
            Event::Point { control, text } => json!({"t":"point","control":control,"text":text}),
            Event::Ask { ask_id, text, offers_always, action, args } => json!({"t":"ask","id":ask_id,"text":text,"always":offers_always,"action":action,"args":plain(args)}),
            Event::Buttons(b) => json!({"t":"buttons","buttons":b.iter().map(|(i,l)| json!({"id":i,"label":l})).collect::<Vec<_>>()}),
            Event::Guides(g) => json!({"t":"guides","guides":g.iter().map(|(i,t)| json!({"id":i,"title":t})).collect::<Vec<_>>()}),
            Event::Execute { action, .. } => json!({"t":"execute","action":action}),
            Event::Now { ask_id, action, args } => json!({"t":"now","id":ask_id,"action":action,"args":plain(args)}),
            Event::HandOff { big, tools, .. } => json!({"t":"hand","big":big,"tools":tools}),
            Event::RoutineAsk { ask_id, text, buttons } => {
                json!({"t":"routine-ask","id":ask_id,"text":text,"buttons":buttons.iter().map(|(i,l)| json!({"id":i,"label":l})).collect::<Vec<_>>()})
            }
            Event::NoModel => json!({"t":"no-model"}),
            Event::Done => json!({"t":"done"}),
        }
    }
}
