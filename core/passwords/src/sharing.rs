//! Shared folders (passwords.md, Sharing, organisations and other people's keys):
//! Commonty decides, Bitwarden displays. A folder shared with the member is
//! another person's (or a team's, family's, organisation's) folder, in that
//! account's `vault` namespace, whose keys reach the member only through the
//! grant. This is how it shows in the apps: one Bitwarden organisation per
//! sharing account, one collection per shared folder, read-only below Write, the
//! member always a plain User. The grant, the namespace and its keys are the
//! app's (`Shared`): what is here is only what the apps are shown and what they
//! may change

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rung {
    Read,
    Write,
}

/// One folder shared with the member, with its items as plain records
#[derive(Debug, Clone)]
pub struct Folder {
    pub id: String,
    pub name: String,
    /// the account whose namespace holds it, and how it is named to the member
    pub account: String,
    pub account_name: String,
    pub rung: Rung,
    pub items: Vec<Value>,
    /// how many more are in it that this device cannot show: not read just now, or
    /// not an entry it understands
    pub unread: usize,
}

/// The app around: the folders the grants reach (a removed member's are no longer
/// listed, so their devices drop the collection at the next sync) and writes to
/// those at Write. Every write is checked again at the storage edge and on every device.
/// `opened` is the `revisionDate` of the version the change was made on: what somebody
/// else wrote since then is never written over, and nothing of theirs is taken out
pub trait Shared: Send + Sync {
    fn folders(&self) -> Vec<Folder>;
    /// The record as written, kept on this device and shown at once, in the folder
    /// when it can be; None for a new one. Where another version is there by now,
    /// this one goes beside it, under an id and a name of its own
    fn put(&self, folder: &str, record: &Value, opened: Option<&Value>) -> Result<Value, String>;
    /// One of the member's own (`own`: its id, and its `mark`) made an entry of a
    /// folder, as `put` makes one
    fn share(&self, folder: &str, record: &Value, own: &Value) -> Result<Value, String>;
    /// The own ones whose shared ones are in their folders by now, and that one of
    /// them was seen to
    fn moved(&self) -> Vec<Value>;
    fn settled(&self, own: &Value);
    /// One of the member's own written into a folder, there when this returns:
    /// only then is the own one let go
    fn move_in(&self, folder: &str, record: &Value) -> Result<Value, String>;
    /// Refused where another version is there by now
    fn delete(&self, folder: &str, item: &str, opened: &Value) -> Result<(), String>;
}

/// A shared entry is written by other people's devices: it is one only in the shape
/// every part of Passwords reads. Asked before one is written and after one is read
pub fn check(r: &Value) -> Result<(), String> {
    let text = |v: &Value| v.is_null() || v.is_string();
    let part = |v: &Value| v.is_null() || v.is_object();
    let parts = |v: &Value| v.is_null() || v.as_array().is_some_and(|l| l.iter().all(Value::is_object));
    let m = r.as_object().ok_or("an item is a record")?;
    if crate::vault::Vault::key_fields(m) {
        return Err("an item never carries keys".into());
    }
    if !r["type"].as_i64().is_some_and(crate::cipher::type_ok) || !r["name"].is_string() {
        return Err("an item has a type and a name".into());
    }
    let ok = ["id", "notes", "folderId", "creationDate", "revisionDate", "deletedDate"].iter().all(|k| text(&r[*k]))
        && ["login", "card", "identity", "secureNote", "sshKey"].iter().all(|k| part(&r[*k]))
        && ["username", "password", "totp"].iter().all(|k| text(&r["login"][*k]))
        && ["card", "identity", "sshKey"].iter().all(|k| r[*k].as_object().is_none_or(|p| p.values().all(text)))
        && [&r["login"]["uris"], &r["login"]["fido2Credentials"], &r["login"]["passwordHistory"], &r["fields"], &r["passwordHistory"], &r[crate::cipher::ATTACHMENTS]].iter().all(|v| parts(v))
        && r["login"]["uris"].as_array().is_none_or(|l| l.iter().all(|u| text(&u["uri"])))
        && r["fields"].as_array().is_none_or(|l| l.iter().all(|f| text(&f["name"]) && text(&f["value"])));
    if ok { Ok(()) } else { Err("an item has a part of the wrong kind".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // what another person's device wrote is an entry only when every part reads
    #[test]
    fn an_entry_of_the_wrong_shape_is_none() {
        let good = json!({ "id": "a", "type": 1, "name": "Bank", "notes": null, "login": { "username": "ann", "password": "made-up", "totp": null, "uris": [{ "uri": "https://bank.example", "match": null }] },
            "fields": [{ "name": "PIN", "value": "1", "type": 1, "linkedId": null }], "deletedDate": null, "later": { "kept": 1 } });
        assert_eq!(check(&good), Ok(()));
        assert_eq!(check(&json!({ "type": 2, "name": "" })), Ok(()));
        for (at, bad) in [("/name", json!(null)), ("/name", json!({})), ("/type", json!(9)), ("/type", json!("1")), ("/notes", json!([1])), ("/login", json!("x")), ("/login/password", json!(5)),
            ("/login/uris", json!({})), ("/login/uris/0", json!("https://bank.example")), ("/login/uris/0/uri", json!(1)), ("/fields", json!("x")), ("/fields/0/value", json!([])), ("/deletedDate", json!(true)), ("/id", json!(1))] {
            let mut r = good.clone();
            *r.pointer_mut(at).unwrap() = bad.clone();
            assert!(check(&r).is_err(), "{at} {bad}");
        }
        for (k, bad) in [("key", json!("2.AAAA")), ("card", json!({ "number": 4 })), ("identity", json!([])), ("passwordHistory", json!(["old"]))] {
            let mut r = good.clone();
            r[k] = bad;
            assert!(check(&r).is_err(), "{k}");
        }
        assert!(check(&json!([])).is_err() && check(&json!(null)).is_err());
    }
}
