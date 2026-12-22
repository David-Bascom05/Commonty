//! Items between Commonty's records and what the Bitwarden apps send and
//! receive (passwords.md, Records in storage). A record holds the plain
//! values in Bitwarden's own field layout (camelCase, as the apps' item
//! view names them), so one walk over the same layout encrypts a record for
//! an app and decrypts what an app sends. Fields this server does not know
//! ride along untouched; nothing in a record is Bitwarden ciphertext

use crate::crypto::{Error, SymKey};
use serde_json::{Map, Value};

/// The encrypted strings of an item, by where they sit. `*` is every key
/// of that object; a list's entries are walked one by one
fn encrypted(path: &[&str], key: &str) -> bool {
    match path {
        [] => matches!(key, "name" | "notes"),
        ["login"] => matches!(key, "username" | "password" | "totp" | "uri"),
        ["login", "uris"] => matches!(key, "uri" | "uriChecksum"),
        ["login", "fido2Credentials"] => key != "creationDate",
        ["card"] | ["identity"] | ["sshKey"] => true,
        ["fields"] => matches!(key, "name" | "value"),
        ["passwordHistory"] => key == "password",
        _ => false,
    }
}

/// Fields the server owns: never taken from an app, never stored from one
const SERVER_FIELDS: &[&str] = &[
    "object", "key", "organizationId", "collectionIds", "edit", "viewPassword", "permissions", "organizationUseTotp",
    "attachments", "attachments2", "lastKnownRevisionDate", "encryptedFor", "encryptedByKeyId", "data", "revisionDate",
    "creationDate", "deletedDate", ATTACHMENTS,
];

/// The record's list of attachments: `[{id, fileName, size}]`, the server's
/// own (an app's copy of it is never taken)
pub const ATTACHMENTS: &str = "commontyAttachments";

/// An item's key, the one the apps see as its `key`: derived from the user
/// key and the item's id, so a request that names an attachment under it (an
/// upload) can be opened here without any key being kept
pub fn item_key(user: &SymKey, id: &str) -> SymKey {
    user.derive(format!("item\0{id}").as_bytes())
}

/// An attachment's key, the same way
pub fn attachment_key(user: &SymKey, item: &str, attachment: &str) -> SymKey {
    user.derive(format!("attachment\0{item}\0{attachment}").as_bytes())
}

fn walk(v: &Value, path: &mut Vec<String>, f: &mut dyn FnMut(&str) -> Result<String, Error>) -> Result<Value, Error> {
    Ok(match v {
        Value::Object(m) => {
            let mut out = Map::new();
            for (k, x) in m {
                let p: Vec<&str> = path.iter().map(String::as_str).collect();
                let y = match x {
                    Value::String(s) if encrypted(&p, k) => Value::String(f(s)?),
                    Value::Object(_) | Value::Array(_) => {
                        path.push(k.clone());
                        let r = walk(x, path, f)?;
                        path.pop();
                        r
                    }
                    _ => x.clone(),
                };
                out.insert(k.clone(), y);
            }
            Value::Object(out)
        }
        // a list's entries share the list's path
        Value::Array(a) => Value::Array(a.iter().map(|x| walk(x, path, f)).collect::<Result<_, _>>()?),
        x => x.clone(),
    })
}

/// Bitwarden's name for a size ("1.2 MB")
pub fn size_name(n: u64) -> String {
    let (v, u) = match n {
        0..=1023 => return format!("{n} Bytes"),
        1024..=1_048_575 => (n as f64 / 1024.0, "KB"),
        1_048_576..=1_073_741_823 => (n as f64 / 1_048_576.0, "MB"),
        _ => (n as f64 / 1_073_741_824.0, "GB"),
    };
    format!("{:.2} {u}", v)
}

/// One attachment as an app lists it: its name and key under the item's key
fn attachment_view(a: &Value, item: &SymKey, key: &SymKey) -> Option<Value> {
    let size = a.get("size")?.as_u64()?;
    Some(serde_json::json!({
        "object": "attachment",
        "id": a.get("id")?.as_str()?,
        "url": null,
        "fileName": item.encrypt_text(a.get("fileName")?.as_str()?),
        "key": item.encrypt_key(key),
        "size": size.to_string(),
        "sizeName": size_name(size),
    }))
}

/// What an app sent, opened: a plain record (without the server's fields).
/// `user` opens the item key the app sent, or the fields themselves when
/// it sent none
pub fn open(sent: &Value, user: &SymKey) -> Result<Value, Error> {
    let item_key = match sent.get("key").and_then(Value::as_str) {
        Some(k) => Some(user.decrypt_key(k)?),
        None => None,
    };
    let key = item_key.as_ref().unwrap_or(user);
    let mut opened = walk(sent, &mut Vec::new(), &mut |s| Ok(key.decrypt_text(s)?.to_string()))?;
    if let Value::Object(m) = &mut opened {
        for f in SERVER_FIELDS {
            m.remove(*f);
        }
    }
    Ok(opened)
}

/// A record as an app receives it: under the item's key, itself under
/// `user`, with the server's fields
pub fn seal(record: &Value, user: &SymKey) -> Result<Value, Error> {
    let id = record.get("id").and_then(Value::as_str).unwrap_or_default();
    let item_key = item_key(user, id);
    let mut fields = record.clone();
    if let Value::Object(m) = &mut fields {
        for f in SERVER_FIELDS {
            m.remove(*f);
        }
    }
    let mut out = walk(&fields, &mut Vec::new(), &mut |s| Ok(item_key.encrypt_text(s)))?;
    let m = out.as_object_mut().ok_or(Error::Format("a record is an object"))?;
    m.insert("object".into(), "cipherDetails".into());
    m.insert("key".into(), user.encrypt_key(&item_key).into());
    m.insert("organizationId".into(), Value::Null);
    m.insert("collectionIds".into(), Value::Array(vec![]));
    m.insert("edit".into(), true.into());
    m.insert("viewPassword".into(), true.into());
    m.insert("organizationUseTotp".into(), false.into());
    m.insert("permissions".into(), serde_json::json!({ "delete": true, "restore": true }));
    let list: Vec<Value> = record
        .get(ATTACHMENTS)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| attachment_view(x, &item_key, &attachment_key(user, id, x["id"].as_str()?))).collect())
        .unwrap_or_default();
    m.insert("attachments".into(), if list.is_empty() { Value::Null } else { Value::Array(list) });
    for d in ["revisionDate", "creationDate", "deletedDate"] {
        m.insert(d.into(), record.get(d).cloned().unwrap_or(Value::Null));
    }
    m.entry("favorite").or_insert(false.into());
    m.entry("reprompt").or_insert(0.into());
    m.entry("folderId").or_insert(Value::Null);
    m.entry("fields").or_insert(Value::Null);
    m.entry("passwordHistory").or_insert(Value::Null);
    Ok(out)
}

/// The item types the apps know
pub fn type_ok(t: i64) -> bool {
    (1..=5).contains(&t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plain() -> Value {
        json!({
            "id": "11111111-1111-4111-8111-111111111111",
            "type": 1,
            "name": "Bank",
            "notes": "a note",
            "favorite": true,
            "folderId": null,
            "reprompt": 0,
            "login": {
                "username": "ana",
                "password": "hunter2",
                "totp": "otpauth://totp/x?secret=ABC",
                "uris": [{ "uri": "https://bank.example", "match": null }],
                "fido2Credentials": [{ "credentialId": "c1", "rpId": "bank.example", "counter": "3", "creationDate": "2026-12-20T00:00:00.000Z" }],
                "autofillOnPageLoad": null
            },
            "fields": [{ "name": "PIN", "value": "1234", "type": 1, "linkedId": null }],
            "passwordHistory": [{ "password": "old", "lastUsedDate": "2026-01-01T00:00:00.000Z" }],
            "futureThing": { "kept": true },
            "creationDate": "2026-12-20T00:00:00.000Z",
            "revisionDate": "2026-12-20T00:00:00.000Z",
            "deletedDate": null
        })
    }

    #[test]
    fn seal_then_open() {
        let user = SymKey::new();
        let sealed = seal(&plain(), &user).unwrap();
        // every secret is ciphertext; what the apps need plain stays plain
        for s in [&sealed["name"], &sealed["login"]["password"], &sealed["login"]["uris"][0]["uri"], &sealed["fields"][0]["value"], &sealed["passwordHistory"][0]["password"], &sealed["login"]["fido2Credentials"][0]["rpId"]] {
            assert!(s.as_str().unwrap().starts_with("2."), "{s}");
        }
        assert_eq!(sealed["login"]["fido2Credentials"][0]["creationDate"], "2026-12-20T00:00:00.000Z");
        assert_eq!(sealed["fields"][0]["type"], 1);
        assert_eq!(sealed["object"], "cipherDetails");
        assert!(!sealed.to_string().contains("hunter2"));
        let mut back = open(&sealed, &user).unwrap();
        let mut want = plain();
        for f in ["creationDate", "revisionDate", "deletedDate"] {
            back.as_object_mut().unwrap().remove(f);
            want.as_object_mut().unwrap().remove(f);
        }
        for f in ["attachments", "permissions"] {
            assert!(back.get(f).is_none());
        }
        assert_eq!(back, want, "unknown fields ride along, nothing is lost");
        // another account's key opens nothing
        assert!(open(&sealed, &SymKey::new()).is_err());
    }

    // an app that sends fields under the user key itself (no item key)
    #[test]
    fn without_item_key() {
        let user = SymKey::new();
        let sent = json!({ "type": 2, "name": user.encrypt_text("Note"), "secureNote": { "type": 0 }, "notes": user.encrypt_text("body") });
        let r = open(&sent, &user).unwrap();
        assert_eq!((r["name"].as_str(), r["notes"].as_str(), r["secureNote"]["type"].as_i64()), (Some("Note"), Some("body"), Some(0)));
        // a plain string where a secret belongs is refused, not stored
        assert!(open(&json!({ "type": 1, "name": "plain" }), &user).is_err());
    }
}
