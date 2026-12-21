//! The debug command's text (the shell's `monty.debug`, and the
//! `monty-debug` tool): what is registered, and exactly what Monty would see.

use crate::registry::{Registry, SpaceView};
use crate::state::{AppState, Audience};
use std::fmt::Write;

/// One line per place, action and routine on offer in a space.
pub fn registry(r: &Registry, space: &SpaceView) -> String {
    let a = r.available(space);
    let mut s = String::new();
    for (_, p) in &a.places {
        let _ = writeln!(s, "place    {:<26} {}: {}", p.id, p.title, p.description);
    }
    for (_, x) in &a.actions {
        let _ = writeln!(
            s,
            "action   {:<26} {:?} via {}: {}",
            x.id, x.effect, x.request, x.title
        );
    }
    for (_, x) in &a.routines {
        let _ = writeln!(s, "routine  {:<26} {}", x.id, x.title);
    }
    let _ = writeln!(
        s,
        "{} places, {} actions, {} routines",
        a.places.len(),
        a.actions.len(),
        a.routines.len()
    );
    s
}

/// The chip, "Monty can see: Files, Taxes 2026, 3 selected", then the exact
/// state sent in this message's form.
pub fn chip(s: &AppState, who: Audience) -> String {
    let v = s.view(who);
    let mut out = format!("Monty can see: {}\n", v.title);
    let _ = writeln!(out, "  summary: {}", v.summary);
    for i in v.selection.iter() {
        let _ = writeln!(out, "  selected: {} ({}, {:?})", i.title, i.kind, i.origin);
    }
    for f in &v.fields {
        let _ = writeln!(out, "  {} = {} ({:?})", f.name, f.value, f.origin);
    }
    out
}
