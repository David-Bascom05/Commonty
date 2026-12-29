//! Weak and reused passwords (passwords.md, What others have): worked out here,
//! on the device, from the entries as the screen has them. Asks nobody, keeps
//! nothing, and says which entries, never a password. Leaked ones are asked
//! after only where the person turned that on
use commonty_accounts::strength;
use commonty_passwords::{api::Api, leaks};
use commonty_web::{Fetch, Web};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The service that knows the leaked passwords, given five characters of a
/// hash (core leaks.rs). Its answer is padded, so that its length says nothing
/// to whoever watches the line
pub fn leaks_with(prefix: &str) -> Result<String, String> {
    if prefix.len() != 5 || !prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("five characters of a hash, no more".into());
    }
    let max = 1 << 20;
    let r = Web::default().saying("Add-Padding", "true").get(&format!("https://api.pwnedpasswords.com/range/{prefix}"), max)?;
    match r.status {
        200 if r.body.len() <= max => String::from_utf8(r.body).map_err(|e| e.to_string()),
        200 => Err("the service answered too much".into()),
        other => Err(format!("the service answered {other}")),
    }
}

// the logins looked at: their ids and passwords
fn logins(items: &Value) -> Vec<(String, &str, &Value)> {
    // as the screen tells them (draft.js, keyOf): in a shared folder, the folder's id before it
    let own = items["items"].as_array().into_iter().flatten().filter(|r| r["editable"] != false).map(|r| (None, r));
    let shared = items["shared"].as_array().into_iter().flatten().flat_map(|f| f["items"].as_array().into_iter().flatten().map(|r| (f["id"].as_str(), r)));
    own.chain(shared)
        .filter(|(_, r)| r["type"] == 1 && r["deletedDate"].is_null())
        .filter_map(|(folder, r)| {
            let id = r["id"].as_str()?;
            Some((folder.map_or(id.into(), |f| format!("{f}-{id}")), r["login"]["password"].as_str().filter(|p| !p.is_empty())?, r))
        })
        .collect()
}

/// `{ leaked: [id], more, failed }`: those in a known leak, some more of them
/// asked now (core leaks.rs). Only where the person turned it on
pub fn leaked(api: &Api, items: &Value, ask: &(dyn Fn(&str) -> Result<String, String> + Sync)) -> Result<Value, String> {
    let all: Vec<_> = logins(items).into_iter().map(|(id, pw, _)| (id, leaks::hash(pw))).collect();
    let (bad, more, failed) = api.leaked(&all.iter().map(|(_, h)| *h).collect::<Vec<_>>(), ask)?;
    let ids: Vec<&String> = all.iter().filter(|(_, h)| bad.contains(h)).map(|(id, _)| id).collect();
    Ok(json!({ "leaked": ids, "more": more, "failed": failed }))
}

/// `{ weak: [id], reused: [[id]] }` of the answer the screen's `items` gets:
/// logins only, not those in Trash, nor another device's version of one
pub fn of(items: &Value) -> Value {
    let mut by: BTreeMap<&str, Vec<(String, &Value)>> = BTreeMap::new();
    for (id, pw, r) in logins(items) {
        by.entry(pw).or_default().push((id, r));
    }
    let mut weak = Vec::new();
    let mut reused = Vec::new();
    for (pw, those) in &by {
        for (id, r) in those {
            // what the password should not lean on: who and where it is for
            let about: Vec<&str> = [&r["name"], &r["login"]["username"]].into_iter().filter_map(|v| v.as_str()).collect();
            if strength::easy(pw, &about) {
                weak.push(id);
            }
        }
        if those.len() > 1 {
            reused.push(those.iter().map(|(id, _)| id).collect::<Vec<_>>());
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
            // one there has the id of one's own, and a good password
            "shared": [{ "id": "f1", "items": [login("s", strong), login("a", "T4&mN8*vB1^kQs")] }],
        });
        let said = of(&items);
        assert_eq!(said, json!({ "weak": ["e", "a"], "reused": [["b", "c", "f1-s"]] }));
        assert!(!said.to_string().contains(strong));
        assert_eq!(of(&json!({})), json!({ "weak": [], "reused": [] }));
    }
}
