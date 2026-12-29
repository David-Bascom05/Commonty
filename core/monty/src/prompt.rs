//! The decision prompt, in the fixed order of monty.md (What it reads): the
//! start is the same for many messages so the engine can keep it computed.
//! Text of foreign origin is only ever inside an escaped, tagged data block.

use crate::codes::CodeTable;
use crate::persona::{FORMAT, PERSONA};
use crate::types::{AppState, ItemRef, Origin, Registry, Share};
use std::fmt::Write;

#[derive(Clone, Debug)]
pub struct Turn {
    pub from_member: bool,
    pub text: String,
}

/// How the page open now is told
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// a small model takes it for the answer
    Untold,
    Told,
    /// for a message about it only (`about_here`)
    Aside,
}

/// Words that point at what is open. A language left out costs little: he does not know which page is meant
const HERE: &[&str] = &[
    "this", "these", "here", "page", "screen", "hier", "dies", "diese", "dieser", "dieses", "diesem", "diesen", "seite", "bildschirm", "ici", "ce", "cet", "cette", "ces", "écran", "aquí", "aqui", "esta", "este",
    "esto", "página", "pantalla", "tela", "isto", "isso", "qui", "questa", "questo", "pagina", "schermo", "deze", "dit", "scherm",
];

fn about_here(message: &str) -> bool {
    message.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| HERE.contains(&w))
}

#[derive(Clone, Debug)]
pub struct RoutineLine {
    pub id: String,
    pub step_title: String,
    pub paused: bool,
}

pub struct PromptInput<'a> {
    pub registry: &'a Registry,
    pub codes: &'a CodeTable,
    pub state: &'a AppState,
    pub memory: &'a [String],
    pub history: &'a [Turn],
    pub routine: Option<&'a RoutineLine>,
    /// an extra line for this answer only (see extras)
    pub hint: Option<&'a str>,
    pub message: &'a str,
    /// the short form's start (short.rs) in place of the decision's
    pub short: Option<String>,
    pub page: Page,
    /// the most turns told of, and the most of each
    pub most: (usize, usize),
}

#[derive(Debug)]
pub struct Built {
    pub text: String,
    /// bytes of the start that does not change between messages in a space
    pub cached_prefix: usize,
    /// foreign text is in this prompt: a change or risky action must ask
    pub tainted: bool,
}

/// Every `&`, `<` and `>` escaped, and control characters flattened, so
/// nothing inside a block can close it or open another.
pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            c if c.is_control() => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

fn origin_name(o: Origin) -> &'static str {
    match o {
        Origin::App => "app",
        Origin::Member => "member",
        Origin::Foreign => "foreign",
    }
}

fn clip(s: &str, chars: usize) -> String {
    s.chars().take(chars).collect()
}

/// turns, and characters of each: about 200 tokens
pub const HISTORY: (usize, usize) = (3, 800);
const MEMORY_NOTES: usize = 5;
const MEMORY_CHARS: usize = 1200; // about 300 tokens

/// The decision's start: who he is, the form, and all there is to choose from
fn lists(p: &mut String, i: &PromptInput) {
    p.push_str(PERSONA);
    p.push_str("\n\n");
    p.push_str(FORMAT);
    p.push_str("\n\nPLACES, ROUTINES AND ACTIONS\n");
    for (c, ix) in &i.codes.place_order {
        let x = &i.registry.places[*ix];
        let _ = writeln!(p, "{c} {}: {}", escape(&x.title), escape(&x.description));
    }
    for (c, ix) in &i.codes.routine_order {
        let x = &i.registry.routines[*ix];
        let _ = writeln!(p, "{c} {}: {}", escape(&x.title), escape(&x.description));
    }
    for (c, ix) in &i.codes.action_order {
        let x = &i.registry.actions[*ix];
        let _ = writeln!(p, "{c} {}: {}", escape(&x.title), escape(&x.description));
    }
}

pub fn build(i: &PromptInput) -> Built {
    let mut p = i.short.clone().unwrap_or_default();
    if i.short.is_none() {
        lists(&mut p, i);
    }
    let cached_prefix = p.len();
    let mut tainted = false;

    if !i.memory.is_empty() {
        p.push_str("\nTHINGS THE MEMBER TOLD YOU EARLIER\n<data origin=\"memory\">\n");
        let mut left = MEMORY_CHARS;
        for n in i.memory.iter().take(MEMORY_NOTES) {
            let t = clip(n, left);
            left = left.saturating_sub(t.chars().count());
            let _ = writeln!(p, "- {}", escape(&t));
            if left == 0 {
                break;
            }
        }
        p.push_str("</data>\n");
    }

    if i.short.is_some() {
        // each word is read before the first is written
        let on = if i.state.summary.is_empty() { &i.state.title } else { &i.state.summary };
        let told = match i.page {
            Page::Untold => false,
            Page::Told => true,
            // named by itself, it is taken for the answer to a plain question
            Page::Aside => about_here(i.message),
        };
        if told && !on.is_empty() {
            let _ = match i.page {
                Page::Aside => writeln!(p, "(If the message says \"this page\" or \"here\", it means {}. Else leave it out.)", escape(on)),
                _ => writeln!(p, "(The page open now: {})", escape(on)),
            };
        }
    } else {
        p.push_str("\nSCREEN\n");
        let _ = writeln!(p, "app {} / place {} / {}", escape(&i.state.app), escape(&i.state.place), escape(&i.state.title));
        let _ = writeln!(p, "{}", escape(&i.state.summary));
    }
    let mut data = String::new();
    let put = |data: &mut String, label: &str, it: &ItemRef| {
        let _ = writeln!(data, "{label} {} [{}] {}", escape(&it.id), escape(&it.kind), escape(&it.title));
        it.origin == Origin::Foreign
    };
    for it in &i.state.selection {
        tainted |= put(&mut data, "selected", it);
    }
    for it in &i.state.visible {
        tainted |= put(&mut data, "visible", it);
    }
    for f in &i.state.fields {
        if f.share == Share::Never {
            continue; // the caller sanitises; this is the second lock
        }
        let _ = writeln!(data, "{}={} ({})", escape(&f.name), escape(&f.value), origin_name(f.origin));
        tainted |= f.origin == Origin::Foreign;
    }
    if !data.is_empty() {
        let _ = write!(p, "<data origin=\"screen\">\n{data}</data>\n");
    }

    if !i.codes.item_order.is_empty() {
        p.push_str("\nITEMS YOU MAY CHOOSE\n<data origin=\"items\">\n");
        for (c, ix) in &i.codes.item_order {
            let it = &i.codes.items[c];
            let _ = ix;
            let _ = writeln!(p, "{c} [{}] {} ({})", escape(&it.kind), escape(&it.title), origin_name(it.origin));
            tainted |= it.origin == Origin::Foreign;
        }
        p.push_str("</data>\n");
    }

    let start = i.history.len().saturating_sub(i.most.0);
    if !i.history[start..].is_empty() {
        p.push_str("\nEARLIER\n<data origin=\"history\">\n");
        for t in &i.history[start..] {
            let who = if t.from_member { "member" } else { "monty" };
            let _ = writeln!(p, "{who}: {}", escape(&clip(&t.text, i.most.1)));
        }
        p.push_str("</data>\n");
    }

    if let Some(r) = i.routine {
        let _ = writeln!(
            p,
            "\nROUTINE IN PROGRESS {} step \"{}\" {}",
            escape(&r.id),
            escape(&r.step_title),
            if r.paused { "paused" } else { "running" }
        );
    }
    if let Some(h) = i.hint {
        let _ = writeln!(p, "\n{h}");
    }
    if i.short.is_some() {
        let _ = write!(p, "{}", escape(i.message));
    } else {
        let _ = write!(p, "\nMESSAGE\n{}\n", escape(i.message));
    }
    Built { text: p, cached_prefix, tainted }
}
