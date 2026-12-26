//! A failing script cut down: steps taken out, in ever smaller runs, while it
//! still fails.
use crate::script::{Config, Script};
use crate::world::run;

pub fn shrink(script: &Script, cfg: &Config) -> Script {
    shrink_while(script, |s| run(s, cfg).failure.is_some())
}

/// Cut down for as long as `fails` says so
pub fn shrink_while(script: &Script, fails: impl Fn(&Script) -> bool) -> Script {
    let mut s = script.clone();
    let mut size = s.steps.len() / 2;
    while size > 0 {
        let mut at = 0;
        let mut cut = false;
        while at < s.steps.len() {
            let mut t = s.clone();
            t.steps.drain(at..(at + size).min(t.steps.len()));
            if fails(&t) {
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
    s
}
