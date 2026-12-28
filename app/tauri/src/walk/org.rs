//! The walk's organisations: their steps are in walk_org.rs, with their
//! made-up answers.
//! Seconds: 100
use super::*;

#[cfg(not(target_os = "android"))]
pub(super) const PART: Part = Part {
    desktop: &[(1600, || steps(crate::walk_org::DESKTOP))],
    phone: &[(900, || steps(crate::walk_org::PHONE))],
    answers,
    ..Part::NONE
};
// the phone's own walk has no organisations
#[cfg(target_os = "android")]
pub(super) const PART: Part = Part { answers, ..Part::NONE };

#[cfg(not(target_os = "android"))]
fn steps(of: &[(&'static str, &'static str, &'static str)]) -> Vec<Step> {
    of.iter().map(|(n, a, e)| s(n, a, e)).collect()
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    match command {
        "org" => {
            let pin = world().needs_pin;
            crate::walk_org::org(args["action"].clone(), pin)
        }
        _ => Err(NOT_MINE.into()),
    }
}
