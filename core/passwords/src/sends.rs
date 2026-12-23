//! Sends (passwords.md, Sends): a secret or a file shared by link with anyone.
//! A Send is a Commonty sharing link: its content is sealed under a key that
//! rides only in the link's `#` part, and the public link page opens it. A
//! Send made in a Bitwarden app is turned into one: the app's own key opens
//! what it sent, the record is kept here (`sends/`), and the sealed content
//! is handed to the link service (`Links`), which serves it, counts opens
//! and deletes it at its end. The record keeps what the member needs to list
//! it, copy its link again or delete it; nothing of the content but its
//! name and size

use crate::crypto::{Kdf, SymKey};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine};
use serde_json::{json, Value};

/// The link service: Commonty's public link page and the boxes behind it
/// (the public site and box serving are built by other parts of the project;
/// this is the shape they are held to, and what tests stand in for)
pub trait Links: Send + Sync {
    /// Serves `blob` at the link `access_id`, until `expires` (ms) or `max_opens`
    fn publish(&self, access_id: &str, blob: &[u8], expires: Option<i64>, max_opens: Option<u32>) -> Result<(), String>;
    /// The link's file deleted
    fn withdraw(&self, access_id: &str) -> Result<(), String>;
    /// The address a member shares: the public page, the id, the key after `#`
    fn link(&self, access_id: &str, secret_b64: &str) -> String;
}

/// Most a Send's text may be, and a file
pub const MOST_TEXT: usize = 1 << 20;
pub const MOST_FILE: usize = crate::vault::MOST_ATTACHMENT as usize;

fn secret_of(user: &SymKey, key: &str) -> Result<[u8; 16], String> {
    let plain = user.decrypt_str(key).map_err(|e| e.to_string())?;
    <[u8; 16]>::try_from(plain.as_slice()).map_err(|_| "a Send's key is 16 bytes".to_string())
}

fn text(k: &SymKey, v: &Value) -> Result<Option<String>, String> {
    match v.as_str() {
        None => Ok(None),
        Some(s) => Ok(Some(k.decrypt_text(s).map_err(|e| e.to_string())?.to_string())),
    }
}

/// A new or changed Send from what an app sent: opened with the user key
/// and then the Send's own, as a plain record. `old` is the record being changed
pub fn open(body: &Value, user: &SymKey, old: Option<&Value>) -> Result<Value, String> {
    let secret = secret_of(user, body["key"].as_str().ok_or("a Send has a key")?)?;
    let k = SymKey::send(&secret);
    let kind = body["type"].as_i64().filter(|t| (0..=1).contains(t)).ok_or("a Send is text or a file")?;
    let name = text(&k, &body["name"])?.filter(|n| !n.is_empty() && n.len() <= 1000).ok_or("a Send has a name")?;
    let mut r = json!({
        "id": old.map(|o| o["id"].clone()).unwrap_or_else(|| crate::keys::uuid().into()),
        "accessId": old.map(|o| o["accessId"].clone()).unwrap_or_else(|| B64URL.encode(crate::crypto::random::<16>()).into()),
        "type": kind, "name": name, "notes": text(&k, &body["notes"])?.filter(|n| n.len() <= 100_000),
        "secret": B64URL.encode(secret),
        "maxAccessCount": body["maxAccessCount"].as_u64().filter(|n| *n > 0),
        "accessCount": old.map(|o| o["accessCount"].clone()).unwrap_or(0.into()),
        "expirationDate": body["expirationDate"].as_str().and_then(crate::vault::parse_iso).map(crate::vault::iso),
        "deletionDate": body["deletionDate"].as_str().and_then(crate::vault::parse_iso).map(crate::vault::iso),
        "disabled": body["disabled"].as_bool().unwrap_or(false), "hideEmail": body["hideEmail"].as_bool().unwrap_or(false),
        "hasPassword": body["password"].as_str().map(|p| !p.is_empty()).or_else(|| old.and_then(|o| o["hasPassword"].as_bool())).unwrap_or(false),
    });
    if kind == 0 {
        let t = text(&k, &body["text"]["text"])?.ok_or("a text Send has its text")?;
        if t.len() > MOST_TEXT {
            return Err("a text Send is at most 1 MB".into());
        }
        r["text"] = t.into();
        r["textHidden"] = body["text"]["hidden"].as_bool().unwrap_or(false).into();
    } else {
        r["fileName"] = text(&k, &body["file"]["fileName"])?.filter(|n| !n.is_empty() && n.len() <= 1000).ok_or("a file Send has a file name")?.into();
        if let Some(o) = old {
            r["fileId"] = o["fileId"].clone();
            r["size"] = o["size"].clone();
        }
    }
    if r["deletionDate"].is_null() {
        return Err("a Send has a deletion date".into());
    }
    Ok(r)
}

/// A Send as an app lists it: the content under the Send's key, the key under the user's
pub fn response(r: &Value, user: &SymKey) -> Result<Value, String> {
    let secret: Vec<u8> = B64URL.decode(r["secret"].as_str().ok_or("a Send has its key")?).map_err(|_| "the Send's key".to_string())?;
    let secret = <[u8; 16]>::try_from(secret.as_slice()).map_err(|_| "the Send's key".to_string())?;
    let k = SymKey::send(&secret);
    let mut out = json!({
        "object": "send", "id": r["id"], "accessId": r["accessId"], "type": r["type"],
        "name": k.encrypt_text(r["name"].as_str().unwrap_or("")),
        "notes": r["notes"].as_str().map(|n| k.encrypt_text(n)),
        "key": user.encrypt(&secret).to_string(),
        "maxAccessCount": r["maxAccessCount"], "accessCount": r["accessCount"],
        "revisionDate": r["revisionDate"], "expirationDate": r["expirationDate"], "deletionDate": r["deletionDate"],
        // an app asks only whether there is one
        "password": if r["hasPassword"] == true { Value::from("set") } else { Value::Null },
        "disabled": r["disabled"], "hideEmail": r["hideEmail"],
        "text": Value::Null, "file": Value::Null,
    });
    if r["type"] == 0 {
        out["text"] = json!({ "text": k.encrypt_text(r["text"].as_str().unwrap_or("")), "hidden": r["textHidden"] });
    } else {
        let size = r["size"].as_u64().unwrap_or(0);
        out["file"] = json!({ "id": r["fileId"], "fileName": k.encrypt_text(r["fileName"].as_str().unwrap_or("")), "size": size.to_string(), "sizeName": crate::cipher::size_name(size) });
    }
    Ok(out)
}

/// What the link serves: the Send under its own key (so the app's own link opens
/// it), with a file's sealed bytes; with a password, the whole of it sealed again
/// under a key made from the password on the opener's side (Argon2id)
pub fn public_blob(r: &Value, sealed_file: Option<&[u8]>, password: Option<&str>) -> Result<Vec<u8>, String> {
    let secret = B64URL.decode(r["secret"].as_str().unwrap_or("")).map_err(|_| "the Send's key".to_string())?;
    let k = SymKey::send(&<[u8; 16]>::try_from(secret.as_slice()).map_err(|_| "the Send's key".to_string())?);
    let mut v = json!({
        "v": 1, "type": r["type"], "name": k.encrypt_text(r["name"].as_str().unwrap_or("")),
        "notes": r["notes"].as_str().map(|n| k.encrypt_text(n)),
        "expirationDate": r["expirationDate"], "maxAccessCount": r["maxAccessCount"],
    });
    if r["type"] == 0 {
        v["text"] = json!({ "text": k.encrypt_text(r["text"].as_str().unwrap_or("")), "hidden": r["textHidden"] });
    } else {
        v["file"] = json!({ "fileName": k.encrypt_text(r["fileName"].as_str().unwrap_or("")), "size": r["size"] });
        if let Some(f) = sealed_file {
            v["file"]["data"] = B64URL.encode(f).into();
        }
    }
    let plain = serde_json::to_vec(&v).map_err(|e| e.to_string())?;
    let Some(p) = password else { return Ok(plain) };
    let salt = crate::crypto::random::<16>();
    let kdf = Kdf::Argon2id { iterations: 3, memory_mib: 64, parallelism: 4 };
    let key = SymKey::stretch(&*kdf.derive(p.as_bytes(), &salt).map_err(|e| e.to_string())?);
    serde_json::to_vec(&json!({ "v": 1, "passwordProtected": true, "salt": B64URL.encode(salt), "kdf": { "type": "argon2id", "iterations": 3, "memoryMiB": 64, "parallelism": 4 }, "sealed": key.encrypt(&plain).to_string() })).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(user: &SymKey, secret: &[u8; 16], kind: i64) -> Value {
        let k = SymKey::send(secret);
        let mut b = json!({ "type": kind, "key": user.encrypt(secret).to_string(), "name": k.encrypt_text("Wifi"), "notes": k.encrypt_text("for guests"),
            "maxAccessCount": 3, "deletionDate": "2027-01-01T00:00:00.000Z", "expirationDate": null, "disabled": false, "hideEmail": false });
        if kind == 0 {
            b["text"] = json!({ "text": k.encrypt_text("hunter2"), "hidden": true });
        } else {
            b["file"] = json!({ "fileName": k.encrypt_text("map.pdf") });
        }
        b
    }

    #[test]
    fn an_apps_send_is_opened_and_answered_under_its_own_key() {
        let user = SymKey::new();
        let secret = [7u8; 16];
        let r = open(&sent(&user, &secret, 0), &user, None).unwrap();
        assert_eq!((r["name"].as_str(), r["text"].as_str(), r["maxAccessCount"].as_u64()), (Some("Wifi"), Some("hunter2"), Some(3)));
        assert!(!r.to_string().contains("\"2."), "plain in the record");
        let back = response(&r, &user).unwrap();
        // the app's own link opens what we answer: its key (under the user key) opens it
        let k = SymKey::send(&secret);
        assert_eq!(k.decrypt_text(back["text"]["text"].as_str().unwrap()).unwrap().as_str(), "hunter2");
        assert_eq!(user.decrypt_str(back["key"].as_str().unwrap()).unwrap().as_slice(), &secret);
        // what the public page serves opens under the same key and never holds it
        let blob = public_blob(&r, None, None).unwrap();
        let v: Value = serde_json::from_slice(&blob).unwrap();
        assert_eq!(k.decrypt_text(v["text"]["text"].as_str().unwrap()).unwrap().as_str(), "hunter2");
        assert!(!String::from_utf8_lossy(&blob).contains(&B64URL.encode(secret)));
        let f = open(&sent(&user, &secret, 1), &user, None).unwrap();
        assert_eq!(f["fileName"], "map.pdf");
    }

    #[test]
    fn refusals() {
        let user = SymKey::new();
        let secret = [1u8; 16];
        let mut b = sent(&user, &secret, 0);
        // a key of the wrong size, a key under another account, no deletion date, a name under the wrong key
        let mut bad = b.clone();
        bad["key"] = user.encrypt(&[1u8; 15]).to_string().into();
        assert!(open(&bad, &user, None).is_err());
        assert!(open(&b, &SymKey::new(), None).is_err());
        b["deletionDate"] = Value::Null;
        assert!(open(&b, &user, None).unwrap_err().contains("deletion date"));
        let mut bad = sent(&user, &secret, 0);
        bad["name"] = SymKey::new().encrypt_text("x").into();
        assert!(open(&bad, &user, None).is_err());
        let mut bad = sent(&user, &secret, 0);
        bad["type"] = 5.into();
        assert!(open(&bad, &user, None).is_err());
        let mut bad = sent(&user, &secret, 0);
        bad["text"]["text"] = SymKey::send(&secret).encrypt_text(&"x".repeat(MOST_TEXT + 1)).into();
        assert!(open(&bad, &user, None).unwrap_err().contains("1 MB"));
    }

    #[test]
    fn a_password_seals_the_link_again() {
        let user = SymKey::new();
        let secret = [3u8; 16];
        let r = open(&sent(&user, &secret, 0), &user, None).unwrap();
        let blob = public_blob(&r, None, Some("open sesame")).unwrap();
        let v: Value = serde_json::from_slice(&blob).unwrap();
        assert_eq!(v["passwordProtected"], true);
        assert!(!String::from_utf8_lossy(&blob).contains("hunter2") && v.get("text").is_none());
        // the opener's side: the password and the salt make the key
        let salt = B64URL.decode(v["salt"].as_str().unwrap()).unwrap();
        let key = SymKey::stretch(&Kdf::Argon2id { iterations: 3, memory_mib: 64, parallelism: 4 }.derive(b"open sesame", &salt).unwrap());
        let inner: Value = serde_json::from_slice(&key.decrypt_str(v["sealed"].as_str().unwrap()).unwrap()).unwrap();
        assert_eq!(inner["type"], 0);
        let wrong = SymKey::stretch(&Kdf::Argon2id { iterations: 3, memory_mib: 64, parallelism: 4 }.derive(b"wrong", &salt).unwrap());
        assert!(wrong.decrypt_str(v["sealed"].as_str().unwrap()).is_err());
    }
}
