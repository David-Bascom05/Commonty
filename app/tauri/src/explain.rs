//! An error made ready to be copied (docs/design/app.md, Errors): its text in
//! our own words, where our sources say it, and what app this is
use commonty_app_core::phrases::Phrases;
use serde_json::{json, Value};
use std::sync::OnceLock;

static OURS: OnceLock<Phrases> = OnceLock::new();

pub fn answer(text: &str) -> Value {
    let (version, commit, system) = commonty_app_device::crash::about();
    let ours = OURS.get_or_init(|| Phrases::read(include_str!(concat!(env!("OUT_DIR"), "/phrases.txt"))));
    let mut v = ours.explain(text).map_or_else(|| json!({}), |x| json!(x));
    v["app"] = json!({ "version": version, "commit": commit, "system": system });
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_words_come_back_and_a_name_does_not() {
        let v = answer("the device PIN must be exactly 6 digits");
        assert_eq!(v["plain"], "the device PIN must be exactly 6 digits");
        assert!(v["where"].as_str().unwrap().starts_with("app/device/src/devkey.rs:"), "{v}");
        let v = answer("no app is named Zanzibar");
        assert!(v["plain"].as_str().unwrap().starts_with("no app is named …") && !v.to_string().contains("Zanzibar"), "{v}");
        assert!(answer("Zanzibar").get("plain").is_none());
    }
}
