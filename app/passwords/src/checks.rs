//! Weak and reused passwords (passwords.md, What others have): worked out here,
//! on the device, from the entries as the screen has them. Asks nobody, keeps
//! nothing, and says which entries, never a password
use commonty_accounts::strength;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// `{ weak: [id], reused: [[id]] }` of the answer the screen's `items` gets:
/// logins only, not those in Trash, nor another device's version of one
pub fn of(items: &Value) -> Value {
    let own = items["items"].as_array().into_iter().flatten().filter(|r| r["editable"] != false);
    let shared = items["shared"].as_array().into_iter().flatten().flat_map(|f| f["items"].as_array().into_iter().flatten());
    let mut by: BTreeMap<&str, Vec<(&str, &Value)>> = BTreeMap::new();
    for r in own.chain(shared).filter(|r| r["type"] == 1 && r["deletedDate"].is_null()) {
        if let (Some(id), Some(pw)) = (r["id"].as_str(), r["login"]["password"].as_str().filter(|p| !p.is_empty())) {
            by.entry(pw).or_default().push((id, r));
        }
    }
    let mut weak = Vec::new();
    let mut reused = Vec::new();
    for (pw, those) in &by {
        for (id, r) in those {
            // what the password should not lean on: who and where it is for
            let about: Vec<&str> = [&r["name"], &r["login"]["username"]].into_iter().filter_map(|v| v.as_str()).collect();
            if strength::easy(pw, &about) {
                weak.push(*id);
            }
        }
        if those.len() > 1 {
            reused.push(those.iter().map(|(id, _)| *id).collect::<Vec<_>>());
        }
    }
    json!({ "weak": weak, "reused": reused })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weak_and_reused_ones_are_named_and_no_password_is() {
        let login = |id: &str, pw: &str| json!({ "id": id, "type": 1, "name": "Shop", "login": { "username": "ana.example", "password": pw } });
        let with = |mut r: Value, key: &str, v: Value| {
            r[key] = v;
            r
        };
        let strong = "q7#Vw!z2Lp9@xR";
        let items = json!({
            "items": [
                login("a", "made-up-1"), login("b", strong), login("c", strong), login("d", "K9$wq2!Zr#t7Lm"), login("e", "ana.example"), login("f", ""),
                with(login("gone", strong), "deletedDate", "2026-01-01T00:00:00Z".into()),
                with(login("copy", strong), "editable", false.into()),
                { "id": "note", "type": 2, "name": "x" },
            ],
            "shared": [{ "items": [login("s", strong)] }],
        });
        let said = of(&items);
        assert_eq!(said, json!({ "weak": ["e", "a"], "reused": [["b", "c", "s"]] }));
        assert!(!said.to_string().contains(strong));
        assert_eq!(of(&json!({})), json!({ "weak": [], "reused": [] }));
    }
}
