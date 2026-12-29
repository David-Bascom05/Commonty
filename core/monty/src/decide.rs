//! One message, one outcome: build the digest, the codes, the grammar and the
//! prompt, ask the decision job, parse and validate, read the margin.

use crate::backend::{Generate, GenerateError, GenerateRequest};
use crate::codes::CodeTable;
use crate::decision::{self, Decision, ParseCtx, Size};
use crate::extras::{Extras, Reference};
use crate::grammar::{self, GrammarError, GrammarOpts};
use crate::margin::{self, Thresholds, Verdict};
use crate::prompt::{self, RoutineLine, Turn};
use crate::route::{route_allowed, Route, RouteSettings};
use crate::short;
use crate::truth;
use crate::types::{AppState, Guide, ItemRef, Registry, StateCaps};

pub struct Input<'a> {
    pub registry: &'a Registry,
    /// for a model that can use them (`Settings::away`)
    pub guides: &'a [Guide],
    pub state: &'a AppState,
    /// from the index, at most 12
    pub shortlist: &'a [ItemRef],
    pub memory: &'a [String],
    pub history: &'a [Turn],
    pub routine: Option<&'a RoutineLine>,
    pub message: &'a str,
    /// services a hand-off may use after the member's rules
    pub allowed_tools: &'a [String],
    /// fresh per message, from the OS
    pub seed: u64,
    /// local day count and a fresh random number, for the rare aside
    pub today: u32,
    pub roll: u64,
}

pub struct Settings {
    pub thresholds: Thresholds,
    pub caps: StateCaps,
    pub grammar_max_bytes: usize,
    pub route: RouteSettings,
    /// apps whose places are always in a cut digest
    pub global_apps: Vec<String>,
    pub max_output_tokens: usize,
    /// the model that decides is also the one that answers (a box's): there
    /// is no hand-off, and a longer answer is its `say`
    pub answers: bool,
    /// it is a small one, of this device: its own start, and places by name
    pub small: bool,
    /// it is a company's, away from the member's devices and boxes. It is told
    /// the message, this conversation and the title of the page, and nothing
    /// else there is: not what is on the page, nor what Monty remembers
    pub away: bool,
}

impl Settings {
    /// A box's model decides and answers in one go
    pub fn on_a_box() -> Settings {
        Settings { answers: true, max_output_tokens: 700, ..Settings::default() }
    }
    /// As a box's, for the small model of a device
    pub fn on_a_device() -> Settings {
        Settings { small: true, ..Settings::on_a_box() }
    }
    /// As a box's, for a provider's model
    pub fn at_a_provider() -> Settings {
        Settings { away: true, max_output_tokens: 4000, ..Settings::on_a_box() }
    }
    fn form(&self) -> short::Form {
        if self.away { short::Form::Free } else if self.small { short::Form::Names } else { short::Form::Codes }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            thresholds: Thresholds::default(),
            caps: StateCaps::default(),
            grammar_max_bytes: 64 * 1024,
            route: RouteSettings::default(),
            global_apps: vec!["settings".into(), "home".into(), "help".into()],
            max_output_tokens: 160,
            answers: false,
            small: false,
            away: false,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// run it (after the rules, for an action)
    Decided { decision: Decision, tainted: bool },
    /// words of a model held to no form, with the places and guides it named, and what it would do
    Answered { text: String, places: Vec<Decision>, guides: Vec<String>, tainted: bool },
    /// two buttons or three; nothing runs until one is pressed
    Buttons { options: Vec<Decision>, tainted: bool },
    /// an action fits but the margin is low: ask which, run nothing
    AskWhich { actions: Vec<String> },
    /// the model's output could not be used; the panel offers the lists
    Unclear,
    /// the member said stop
    Stopped { said: String },
    /// no route can meet the budget: the panel offers what needs no model
    NoRoute,
}

const MAX_ITEMS: usize = 12 + 20 + 20;

/// Items the decision may choose: the shortlist plus what is on screen.
fn items_of(i: &Input, state: &AppState) -> Vec<ItemRef> {
    let mut v: Vec<ItemRef> = vec![];
    for it in i.shortlist.iter().chain(&state.selection).chain(&state.visible) {
        if v.len() < MAX_ITEMS && !v.iter().any(|x| x.id == it.id) {
            v.push(it.clone());
        }
    }
    v
}

pub fn decide(
    backend: &dyn Generate,
    route: Route,
    s: &Settings,
    extras: &mut Extras,
    reference: &dyn Reference,
    i: &Input,
    said: &mut dyn FnMut(&str) -> bool,
) -> Outcome {
    if let Some(a) = extras.fixed_answer(i.message) {
        return Outcome::Decided { decision: Decision::Say { text: a.into() }, tainted: false };
    }
    if extras.is_topic(i.message) {
        let task = extras.topic_task(i.message, reference);
        if !s.answers {
            return Outcome::Decided { decision: Decision::Hand { task, size: Size::Mid, tools: vec![] }, tainted: false };
        }
    }
    // one the member named themself, and only in the form that holds everything else back
    if !route_allowed(route, &s.route) && !(route == Route::Provider && s.away) {
        return Outcome::NoRoute;
    }

    let state = i.state.sanitised(&s.caps);
    if s.answers {
        return in_short(backend, s, extras, &state, i, said);
    }
    let items = items_of(i, &state);
    let full = i.registry.without_forbidden();
    let paused = i.routine.is_some_and(|r| r.paused);
    let gopts = GrammarOpts {
        routine_paused: paused,
        tools: i.allowed_tools.to_vec(),
        max_bytes: s.grammar_max_bytes,
        ..GrammarOpts::default()
    };

    // a registry too large for the engine is cut to this app and the global ones
    let mut reg = full.clone();
    let (reg, codes, grammar) = loop {
        let codes = CodeTable::build(&reg, &items, i.seed);
        match grammar::build(&reg, &codes, &gopts) {
            Ok(g) => break (reg, codes, g),
            Err(GrammarError::TooLarge { .. }) => {
                let globals: Vec<&str> = s.global_apps.iter().map(|x| x.as_str()).collect();
                let cut = full.scoped(&state.app, &globals);
                if cut == reg {
                    return Outcome::Unclear;
                }
                reg = cut;
            }
        }
    };

    let hint = extras.aside_hint(i.today, i.roll);
    let built = prompt::build(&prompt::PromptInput {
        registry: &reg,
        codes: &codes,
        state: &state,
        memory: i.memory,
        history: i.history,
        routine: i.routine,
        hint,
        message: i.message,
        short: None,
        page: prompt::Page::Told,
        most: prompt::HISTORY,
    });

    let gen = match backend.generate(&GenerateRequest {
        prompt: built.text,
        start: built.cached_prefix,
        grammar,
        open: "[p",
        max_tokens: s.max_output_tokens,
        seed: 0,
    }, &mut |_| said("")) {
        Ok(g) => g,
        Err(GenerateError::Unavailable) => return Outcome::NoRoute,
        Err(GenerateError::Stopped) => return Outcome::Stopped { said: String::new() },
        Err(GenerateError::Failed(_)) => return Outcome::Unclear,
    };

    let ctx = ParseCtx {
        registry: &reg,
        codes: &codes,
        routine_paused: paused,
        allowed_tools: i.allowed_tools,
        say_max: gopts.say_max,
        hand_max: gopts.hand_max,
    };
    let Ok(dec) = decision::parse(&gen.text, &ctx) else { return Outcome::Unclear };
    let tainted = built.tainted;
    if hint.is_some() && matches!(dec, Decision::Say { .. }) {
        extras.aside_used(i.today);
    }

    match margin::check(&gen.choices, &s.thresholds) {
        // the model itself says two things fit
        Verdict::Clear if matches!(&dec, Decision::Go { alt: Some(_), .. }) => two_fit(dec, "", "", &codes, tainted),
        Verdict::Clear => Outcome::Decided { decision: dec, tainted },
        Verdict::TwoFit { field, second, .. } => two_fit(dec, &field, &second, &codes, tainted),
        Verdict::Unclear { field, top } => unclear(dec, &field, &top, &codes, &reg, tainted),
    }
}

/// What a box is asked as the panel opens, so that it holds its model and has
/// read the start when the first message comes. Nothing of the member is in it
pub fn warm(reg: &Registry, s: &Settings) -> GenerateRequest {
    let start = s.form().start(reg, &s.form().codes(reg), &[]);
    GenerateRequest { start: start.len(), prompt: start + "hi", grammar: String::new(), open: "[p", max_tokens: 1, seed: 0 }
}

/// Decided and answered in one go, in the short form
fn in_short(backend: &dyn Generate, s: &Settings, extras: &mut Extras, state: &AppState, i: &Input, said: &mut dyn FnMut(&str) -> bool) -> Outcome {
    let form = s.form();
    let codes = form.codes(i.registry);
    // whatever the caller gave: this is where it is held back
    let named = AppState { title: state.title.clone(), ..AppState::default() };
    let state = if s.away { &named } else { state };
    let hint = extras.aside_hint(i.today, i.roll);
    let built = prompt::build(&prompt::PromptInput {
        registry: i.registry,
        codes: &codes,
        state,
        memory: if s.away { &[] } else { i.memory },
        history: i.history,
        routine: if s.away { None } else { i.routine },
        hint,
        message: i.message,
        short: Some(form.start(i.registry, &codes, i.guides)),
        page: match form {
            short::Form::Names => prompt::Page::Untold,
            short::Form::Free => prompt::Page::Aside,
            short::Form::Codes => prompt::Page::Told,
        },
        most: if s.away { (20, 4000) } else { prompt::HISTORY },
    });
    let (mut raw, tainted) = (String::new(), built.tainted);
    let mut shown = String::new();
    let mut words = |piece: &str| {
        raw.push_str(piece);
        if form == short::Form::Names && !raw.starts_with('[') && short::named(&raw, &codes, false).is_some() {
            return false;
        }
        // names are not told as words, and nothing that was not done as done
        let sofar = match form {
            short::Form::Free => short::free(&raw, i.registry, &codes, i.guides, false).words,
            _ if raw.starts_with('[') => String::new(),
            _ => raw.clone(),
        };
        let new = truth::sayable(i.message, &sofar).strip_prefix(shown.as_str()).unwrap_or("").to_string();
        shown.push_str(&new);
        said(&new)
    };
    let request = GenerateRequest { prompt: built.text, start: built.cached_prefix, grammar: form.grammar(&codes), open: form.open(), max_tokens: s.max_output_tokens, seed: 0 };
    let done = backend.generate(&request, &mut words);
    if form == short::Form::Names && !raw.starts_with('[') {
        if let Some(place) = short::named(&raw, &codes, done.is_ok()) {
            return Outcome::Decided { decision: Decision::Go { target: crate::decision::Target { place, item: None }, alt: None }, tainted };
        }
    }
    if form == short::Form::Free {
        let whole = done.is_ok();
        let f = short::free(&raw, i.registry, &codes, i.guides, true);
        if whole && hint.is_some() && !f.words.is_empty() {
            extras.aside_used(i.today);
        }
        let mut places: Vec<Decision> = f.places.into_iter().map(|place| Decision::Go { target: crate::decision::Target { place, item: None }, alt: None }).collect();
        return match done {
            Err(GenerateError::Unavailable) => Outcome::NoRoute,
            Err(GenerateError::Stopped) => Outcome::Stopped { said: f.words },
            Err(GenerateError::Failed(_)) => Outcome::Unclear,
            Ok(_) if f.does.is_some() => {
                places.extend(f.does.map(|(action, args)| Decision::Do { action, args, alt: None }));
                Outcome::Answered { text: f.words, places, guides: f.guides, tainted }
            }
            Ok(_) if f.words.is_empty() && f.guides.is_empty() => match places.len() {
                0 => Outcome::Unclear,
                1 => Outcome::Decided { decision: places.remove(0), tainted },
                _ => Outcome::Buttons { options: places, tainted },
            },
            Ok(_) => Outcome::Answered { text: f.words, places, guides: f.guides, tainted },
        };
    }
    match done {
        Ok(g) => match short::parse(&g.text, &codes, &g.choices, &s.thresholds) {
            short::Written::Words(text) if text.is_empty() => Outcome::Unclear,
            short::Written::Words(text) => {
                if hint.is_some() {
                    extras.aside_used(i.today);
                }
                Outcome::Decided { decision: Decision::Say { text }, tainted }
            }
            short::Written::Places(mut all) => match all.len() {
                0 => Outcome::Unclear,
                1 => Outcome::Decided { decision: all.remove(0), tainted },
                _ => Outcome::Buttons { options: all, tainted },
            },
        },
        Err(GenerateError::Unavailable) => Outcome::NoRoute,
        Err(GenerateError::Stopped) => Outcome::Stopped { said: if raw.starts_with('[') { String::new() } else { raw } },
        Err(GenerateError::Failed(_)) => Outcome::Unclear,
    }
}

fn swap_go(d: &Decision, field: &str, code: &str, codes: &CodeTable, reg: &Registry) -> Option<Decision> {
    let Decision::Go { target, .. } = d else { return None };
    let mut t = target.clone();
    match field {
        "p" => t.place = reg.place(codes.places.get(code)?)?.id.clone(),
        "i" => t.item = Some(codes.items.get(code)?.clone()),
        _ => return None,
    }
    Some(Decision::Go { target: t, alt: None })
}

fn two_fit(dec: Decision, field: &str, second: &str, codes: &CodeTable, tainted: bool) -> Outcome {
    match dec {
        Decision::Go { target, alt } => {
            let main = Decision::Go { target: target.clone(), alt: None };
            let other = alt.map(|t| Decision::Go { target: t, alt: None }).or_else(|| {
                // the model's own runner-up is the alt; otherwise swap in the second code
                let mut t = target.clone();
                match field {
                    "p" => t.place = codes.places.get(second)?.clone(),
                    "i" => t.item = Some(codes.items.get(second)?.clone()),
                    _ => return None,
                }
                Some(Decision::Go { target: t, alt: None })
            });
            match other {
                Some(o) => Outcome::Buttons { options: vec![main, o], tainted },
                None => Outcome::Buttons { options: vec![main], tainted },
            }
        }
        Decision::Do { action, args, alt: Some((a2, x2)) } => Outcome::Buttons {
            options: vec![
                Decision::Do { action, args, alt: None },
                Decision::Do { action: a2, args: x2, alt: None },
            ],
            tainted,
        },
        Decision::Do { action, .. } => {
            let mut v = vec![action];
            if let Some(a) = codes.actions.get(second) {
                if !v.contains(a) {
                    v.push(a.clone());
                }
            }
            Outcome::AskWhich { actions: v }
        }
        Decision::Run { routine, args } => {
            let mut opts = vec![Decision::Run { routine, args }];
            if let Some(r) = codes.routines.get(second) {
                opts.push(Decision::Run { routine: r.clone(), args: None });
            }
            Outcome::Buttons { options: opts, tainted }
        }
        other => Outcome::Decided { decision: other, tainted },
    }
}

fn unclear(dec: Decision, field: &str, top: &[String], codes: &CodeTable, reg: &Registry, tainted: bool) -> Outcome {
    match dec {
        Decision::Do { action, .. } => {
            let mut v = vec![action];
            for c in top {
                if let Some(a) = codes.actions.get(c) {
                    if !v.contains(a) {
                        v.push(a.clone());
                    }
                }
            }
            Outcome::AskWhich { actions: v }
        }
        d @ Decision::Go { .. } => {
            let mut opts: Vec<Decision> = top.iter().filter_map(|c| swap_go(&d, field, c, codes, reg)).collect();
            opts.truncate(3);
            if opts.is_empty() {
                Outcome::Unclear
            } else {
                Outcome::Buttons { options: opts, tainted }
            }
        }
        Decision::Run { .. } => {
            let opts: Vec<Decision> = top
                .iter()
                .filter_map(|c| codes.routines.get(c))
                .take(3)
                .map(|r| Decision::Run { routine: r.clone(), args: None })
                .collect();
            if opts.is_empty() { Outcome::Unclear } else { Outcome::Buttons { options: opts, tainted } }
        }
        other => Outcome::Decided { decision: other, tainted },
    }
}
