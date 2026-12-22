//! A failing script cut down: steps taken out, in ever smaller runs, while
//! the same kind of failure remains; then told as a story.
use crate::script::{Config, Script};
use crate::world::{run, Kind, Outcome};

fn fails(s: &Script, cfg: &Config, kind: Kind) -> bool {
    run(s, cfg, false).failure.is_some_and(|f| f.kind == kind)
}

pub fn shrink(script: &Script, cfg: &Config) -> Option<(Script, Outcome)> {
    let kind = run(script, cfg, false).failure?.kind;
    let mut s = script.clone();
    let mut size = s.steps.len() / 2;
    while size > 0 {
        let mut at = 0;
        let mut cut = false;
        while at < s.steps.len() {
            let mut t = s.clone();
            t.steps.drain(at..(at + size).min(t.steps.len()));
            if fails(&t, cfg, kind) {
                s = t;
                cut = true;
            } else {
                at += size;
            }
        }
        if !cut {
            size /= 2;
        }
    }
    let outcome = run(&s, cfg, true);
    Some((s, outcome))
}

/// The story with its seed, as a report or a test keeps it
pub fn story(script: &Script, outcome: &Outcome) -> String {
    let user = script.steps.iter().filter(|s| s.is_user_op()).count();
    let mut out = format!("seed {} ({} steps, {user} of them the person's):\n", script.seed, script.steps.len());
    for line in &outcome.story {
        out.push_str("  ");
        out.push_str(line);
        out.push('\n');
    }
    out
}
