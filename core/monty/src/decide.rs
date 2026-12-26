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
use crate::types::{AppState, ItemRef, Registry, StateCaps};

pub struct Input<'a> {
    pub registry: &'a Registry,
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
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// run it (after the rules, for an action)
    Decided { decision: Decision, tainted: bool },
    /// two buttons or three; nothing runs until one is pressed
    Buttons { options: Vec<Decision>, tainted: bool },
    /// an action fits but the margin is low: ask which, run nothing
    AskWhich { actions: Vec<String> },
    /// the model's output could not be used; the panel offers the lists
    Unclear,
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
) -> Outcome {
    if let Some(a) = extras.fixed_answer(i.message) {
        return Outcome::Decided { decision: Decision::Say { text: a.into() }, tainted: false };
    }
    if let Some(decision) = crate::named::named(i.registry, i.message) {
        return Outcome::Decided { decision, tainted: false };
    }
    if extras.is_topic(i.message) {
        let task = extras.topic_task(i.message, reference);
        return Outcome::Decided {
            decision: Decision::Hand { task, size: Size::Mid, tools: vec![] },
            tainted: false,
        };
    }
    if !route_allowed(route, &s.route) {
        return Outcome::NoRoute;
    }

    let state = i.state.sanitised(&s.caps);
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
    });

    let gen = match backend.generate(&GenerateRequest {
        prompt: built.text,
        grammar,
        max_tokens: s.max_output_tokens,
        seed: 0,
    }) {
        Ok(g) => g,
        Err(GenerateError::Unavailable) => return Outcome::NoRoute,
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
        Verdict::Clear => Outcome::Decided { decision: dec, tainted },
        Verdict::TwoFit { field, second, .. } => two_fit(dec, &field, &second, &codes, tainted),
        Verdict::Unclear { field, top } => unclear(dec, &field, &top, &codes, &reg, tainted),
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
