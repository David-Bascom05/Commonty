//! A failing script cut down: steps taken out, in ever smaller runs, while it
//! still fails.
use crate::script::{Config, Script};
use crate::world::run;

pub fn shrink(script: &Script, cfg: &Config) -> Script {
    let mut s = script.clone();
    let mut size = s.steps.len() / 2;
    while size > 0 {
        let mut at = 0;
        let mut cut = false;
        while at < s.steps.len() {
            let mut t = s.clone();
            t.steps.drain(at..(at + size).min(t.steps.len()));
            if run(&t, cfg).failure.is_some() {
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
