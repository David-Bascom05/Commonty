//! Actions through the rules (monty.md, Actions; Threats 3 and 4). Monty has
//! no private way to change anything: a decided `do`, a routine's `run` and a
//! hand-off's tool call all come here, then go on to the agent edge (ai.md's
//! rules crate, a stand-in trait until it lands).
//!
//! Approvals are buttons the shell draws from the structured request. Typed
//! words never approve: `AskBook::answer` takes only an id this book issued.

use crate::decision::{Args, Value};
use crate::types::{Action, Effect};
use std::collections::HashMap;

/// What the member's rules say (deny, then ask, then allow).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Deny,
    Ask,
    Allow,
    /// nothing matched: the mode decides
    Unmatched,
}

/// ai.md's rules, as the edge answers them. The model never sees them.
pub trait Rules {
    fn check(&self, action: &str, args: &Args) -> Rule;
    /// a named allow rule exists that lets a risky action run
    fn named_allow_for_risky(&self, action: &str, args: &Args) -> bool;
    /// The screen that is open does it, saves nothing of it, and Undo there
    /// takes it back: no card is needed, unless the turn read foreign words
    fn at_hand(&self, _action: &str) -> bool { false }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Monty's default: ask for changes, allow reads
    Default,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate {
    Run,
    Now,
    Ask { why: AskWhy },
    Refuse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskWhy {
    ByRule,
    ByMode,
    Risky,
    /// "Asking because this came from content you didn't write"
    Foreign,
}

pub fn gate(a: &Action, args: &Args, rules: &dyn Rules, tainted: bool, _mode: Mode) -> Gate {
    match rules.check(&a.id, args) {
        Rule::Deny => return Gate::Refuse,
        Rule::Ask => return Gate::Ask { why: AskWhy::ByRule },
        _ => {}
    }
    if rules.at_hand(&a.id) && !tainted && a.effect != Effect::Risky {
        return Gate::Now;
    }
    let rule = rules.check(&a.id, args);
    match a.effect {
        // reads and navigation are not affected by taint
        Effect::Read => Gate::Run,
        Effect::Change | Effect::Risky if tainted => Gate::Ask { why: AskWhy::Foreign },
        Effect::Risky => {
            if rule == Rule::Allow && rules.named_allow_for_risky(&a.id, args) {
                Gate::Run
            } else {
                Gate::Ask { why: AskWhy::Risky }
            }
        }
        Effect::Change => {
            if rule == Rule::Allow {
                Gate::Run
            } else {
                Gate::Ask { why: AskWhy::ByMode }
            }
        }
    }
}

/// The card's plain words, from the structured request only.
pub fn card_text(a: &Action, args: &Args, why: AskWhy) -> String {
    let mut s = a.title.to_string();
    let parts: Vec<String> = args
        .iter()
        .map(|(k, v)| match v {
            Value::Str(t) => format!("{k}: {t}"),
            Value::Int(n) => format!("{k}: {n}"),
            Value::Bool(b) => format!("{k}: {}", if *b { "yes" } else { "no" }),
            Value::Item(i) => format!("{k}: {}", i.title),
        })
        .collect();
    if !parts.is_empty() {
        s.push_str(" (");
        s.push_str(&parts.join(", "));
        s.push(')');
    }
    s.push('?');
    if why == AskWhy::Foreign {
        s.push_str(" Asking because this came from content you didn't write.");
    }
    s
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub ask_id: u64,
    pub text: String,
    /// "Always allow this for this folder" appears only as an extra, explicit press
    pub offers_always: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Approve,
    Cancel,
    /// the extra press that writes an allow rule
    ApproveAlways,
}

#[derive(Default)]
pub struct AskBook {
    next: u64,
    pending: HashMap<u64, (String, Args)>,
}

impl AskBook {
    pub fn open(&mut self, a: &Action, args: Args, why: AskWhy) -> Card {
        self.next += 1;
        let card = Card { ask_id: self.next, text: card_text(a, &args, why), offers_always: why != AskWhy::Foreign && a.effect != Effect::Risky };
        self.pending.insert(self.next, (a.id.clone(), args));
        card
    }
    /// A number for what runs without a card
    pub fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
    /// Only from the app's own button. Returns what to run, once.
    pub fn answer(&mut self, ask_id: u64, choice: Choice) -> Option<(String, Args, Choice)> {
        let (a, args) = self.pending.remove(&ask_id)?;
        match choice {
            Choice::Cancel => None,
            c => Some((a, args, c)),
        }
    }
    pub fn open_count(&self) -> usize {
        self.pending.len()
    }
}

/// Actions per minute (a fleet setting) and a hand-off's tool calls.
pub struct RateLimit {
    pub per_minute: usize,
    seen: Vec<u64>,
}

impl RateLimit {
    pub fn new(per_minute: usize) -> RateLimit {
        RateLimit { per_minute, seen: vec![] }
    }
    pub fn allow(&mut self, now: u64) -> bool {
        self.seen.retain(|t| now.saturating_sub(*t) < 60);
        if self.seen.len() >= self.per_minute {
            return false;
        }
        self.seen.push(now);
        true
    }
}
