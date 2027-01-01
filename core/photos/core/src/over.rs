//! What lies over a photo once its colours are done (photos.md, Filters: the
//! spec): the vignette and the grain, as an edit keeps them. They are drawn by
//! photos-render, over.rs.
use crate::tools::Tool;

pub const VIGNETTE: &str = "vignette";
pub const GRAIN: &str = "grain";

/// The corners made darker (`amount` below 0) or lighter, from -100 to 100.
/// `size` says how far from the middle it begins and `soft` how slowly, each
/// from 0 to 100.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vignette { pub amount: f32, pub size: f32, pub soft: f32 }

/// Grain as of film: how much, and how large its grains are, each from 0 to 100.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grain { pub amount: f32, pub size: f32 }

pub const SIZE: f32 = 50.0;
pub const SOFT: f32 = 50.0;
pub const GRAINS: f32 = 25.0;

pub fn vignette(t: &Tool) -> Vignette { Vignette { amount: t.amount(), size: t.num("size").unwrap_or(SIZE), soft: t.num("soft").unwrap_or(SOFT) } }
pub fn grain(t: &Tool) -> Grain { Grain { amount: t.amount(), size: t.num("size").unwrap_or(GRAINS) } }

// an amount, and those of `more` it may have, each from 0 to 100
fn held(t: &Tool, least: f32, more: &[&str]) -> Result<(), String> {
    let within = |k: &str, least: f32| t.num(k).is_some_and(|v| v.is_finite() && (least..=100.0).contains(&v));
    let known = t.set.keys().all(|k| k == "amount" || (more.contains(&k.as_str()) && within(k, 0.0)));
    if known && within("amount", least) { Ok(()) } else { Err(format!("an amount from {least} to 100, and {} from 0 to 100", more.join(" and "))) }
}
pub fn check_vignette(t: &Tool) -> Result<(), String> { held(t, -100.0, &["size", "soft"]) }
pub fn check_grain(t: &Tool) -> Result<(), String> { held(t, 0.0, &["size"]) }

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_what_can_be_drawn_is_kept() {
        for good in [json!({ "amount": -100 }), json!({ "amount": 30, "size": 0, "soft": 100 })] { check_vignette(&Tool::new(1, good)).unwrap(); }
        for bad in [json!({}), json!({ "amount": -101 }), json!({ "amount": 1, "size": -1 }), json!({ "amount": 1, "soft": "a" }), json!({ "amount": 1, "more": 1 }), json!({ "amount": null })] {
            assert!(check_vignette(&Tool::new(1, bad.clone())).is_err(), "{bad}");
        }
        check_grain(&Tool::new(1, json!({ "amount": 100, "size": 100 }))).unwrap();
        for bad in [json!({ "amount": -1 }), json!({ "amount": 1, "size": 101 }), json!({ "amount": 1, "soft": 1 })] { assert!(check_grain(&Tool::new(1, bad.clone())).is_err(), "{bad}"); }
    }
}
