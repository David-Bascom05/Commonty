//! Sends (passwords.md, Sends): a secret or a file shared by link with anyone.
//! A Send is a link for people without Commonty (links.md), made here or in a
//! Bitwarden app. The app's own key opens what it sent, and the record is kept
//! here (`sends/`). The links service (`Links`) seals what `given` says under a
//! key of the link's own, serves it, counts openings and ends it. So the link
//! the app itself shows, with the Send's key, opens nothing: the screen shows
//! the one that does

use crate::crypto::{EncString, SymKey};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

/// The member's links for people without Commonty (app/device/src/links.rs)
pub trait Links: Send + Sync {
    /// The Send's link made, or changed to what the Send is now: the service
    /// asks for that afterwards (`Api::send_given`). `until`: ms. `password`:
    /// None leaves it as it is, "" takes it off
    fn put(&self, send: &str, until: i64, opens: Option<u32>, password: Option<&str>) -> Result<(), String>;
    /// The Send's link ended for everyone
    fn end(&self, send: &str) -> Result<(), String>;
    /// How the Sends' links stand, by Send: one that ended is not there
    fn all(&self) -> Result<BTreeMap<String, Stands>, String>;
    /// A Bitwarden app made one: the person is shown the link that opens it
    fn made(&self, send: &str);
}

/// A Send's link that still opens
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stands {
    /// The links service's name for it
    pub link: String,
    pub address: String,
    /// ms
    pub until: i64,
    pub password: bool,
}

/// What whoever opens the link is given, and no more: never the notes, which
/// are the member's own
pub enum Given {
    /// The text, and whether it is hidden until it is asked for
    Text(String, bool),
    /// The file's name, and what it holds
    File(String, Zeroizing<Vec<u8>>),
}

/// What an app asked of a Send that a link here does not do: refused, never
/// left out, for the person would believe it is so
pub fn refused(body: &Value) -> Option<&'static str> {
    let said = |k: &str| body[k].as_str().is_some_and(|s| !s.is_empty());
    if said("password") {
        // the app gives only a hash of it, which whoever opens the link does not type
        return Some("Make this Send without a password. Commonty then shows its link, where you can set one.");
    }
    if said("emails") || body["emails"].as_array().is_some_and(|e| !e.is_empty()) || body["authType"] == 0 {
        return Some("Commonty can't limit a Send to e-mail addresses. Choose that anyone with the link can view it.");
    }
    if body["maxAccessCount"].as_u64().is_some_and(|n| n > u64::from(MOST_OPENS)) {
        return Some("Commonty counts up to 10 views of a Send. Choose 10 or fewer, or no limit.");
    }
    None
}

/// Openings a link counts (`commonty_links::opens::MOST_OPENS`)
pub const MOST_OPENS: u32 = 10;

/// Most a Send's text may be, and a file
pub const MOST_TEXT: usize = 1 << 20;
pub const MOST_FILE: usize = crate::vault::MOST_HELD as usize;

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

/// The Send's own key, which its app made
fn key_of(r: &Value) -> Result<([u8; 16], SymKey), String> {
    let secret: Vec<u8> = B64URL.decode(r["secret"].as_str().ok_or("a Send has its key")?).map_err(|_| "the Send's key".to_string())?;
    let secret = <[u8; 16]>::try_from(secret.as_slice()).map_err(|_| "the Send's key".to_string())?;
    Ok((secret, SymKey::send(&secret)))
}

/// A Send as an app lists it: the content under the Send's key, the key under the user's.
/// `password`: whether its link asks for one
pub fn response(r: &Value, user: &SymKey, password: bool) -> Result<Value, String> {
    let (secret, k) = key_of(r)?;
    let mut out = json!({
        "object": "send", "id": r["id"], "accessId": r["accessId"], "type": r["type"],
        "name": k.encrypt_text(r["name"].as_str().unwrap_or("")),
        "notes": r["notes"].as_str().map(|n| k.encrypt_text(n)),
        "key": user.encrypt(&secret).to_string(),
        "maxAccessCount": r["maxAccessCount"], "accessCount": r["accessCount"],
        "revisionDate": r["revisionDate"], "expirationDate": r["expirationDate"], "deletionDate": r["deletionDate"],
        // an app asks only whether there is one
        "password": if password { Value::from("set") } else { Value::Null },
        // its kinds: 1 a password, 2 anyone with the link
        "authType": if password { 1 } else { 2 },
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

/// What the Send's link shows. `sealed_file`: a file as its app sealed it
pub fn given(r: &Value, sealed_file: Option<&[u8]>) -> Result<Given, String> {
    if r["type"] == 0 {
        return Ok(Given::Text(r["text"].as_str().unwrap_or_default().into(), r["textHidden"] == true));
    }
    let sealed = EncString::from_buffer(sealed_file.ok_or("the Send's file is not here")?).map_err(|e| e.to_string())?;
    let plain = key_of(r)?.1.decrypt(&sealed).map_err(|e| e.to_string())?;
    Ok(Given::File(r["fileName"].as_str().unwrap_or_default().into(), plain))
}

/// The day it goes, in ms: the earlier of the two an app sets
pub fn until(r: &Value) -> i64 {
    [&r["expirationDate"], &r["deletionDate"]].into_iter().filter_map(|d| d.as_str().and_then(crate::vault::parse_iso)).min().unwrap_or(0)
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
        let back = response(&r, &user, false).unwrap();
        // the app's own link opens what we answer: its key (under the user key) opens it
        let k = SymKey::send(&secret);
        assert_eq!(k.decrypt_text(back["text"]["text"].as_str().unwrap()).unwrap().as_str(), "hunter2");
        assert_eq!(user.decrypt_str(back["key"].as_str().unwrap()).unwrap().as_slice(), &secret);
        assert!(back["password"].is_null() && back["authType"] == 2);
        let locked = response(&r, &user, true).unwrap();
        assert!(locked["password"] == "set" && locked["authType"] == 1);
        // whoever opens the link is given the text and none of the notes
        assert!(matches!(given(&r, None).unwrap(), Given::Text(t, true) if t == "hunter2"));
        let f = open(&sent(&user, &secret, 1), &user, None).unwrap();
        assert_eq!(f["fileName"], "map.pdf");
        let sealed = k.encrypt(b"%PDF").to_buffer().unwrap();
        assert!(matches!(given(&f, Some(&sealed)).unwrap(), Given::File(n, b) if n == "map.pdf" && *b == b"%PDF"));
        assert!(given(&f, None).is_err() && given(&f, Some(&SymKey::new().encrypt(b"x").to_buffer().unwrap())).is_err());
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

    // an app says these of who may open it: left out, a Send would open to more than the person chose
    #[test]
    fn what_a_link_does_not_do_is_refused_and_not_left_out() {
        for no in [json!({ "password": "aGFzaA==" }), json!({ "emails": "bo@example.org" }), json!({ "emails": ["bo@example.org"] }), json!({ "authType": 0 }), json!({ "maxAccessCount": 11 })] {
            assert!(refused(&no).is_some(), "{no}");
        }
        for yes in [json!({}), json!({ "password": null, "emails": null, "authType": 2, "maxAccessCount": 10 }), json!({ "password": "", "emails": "" })] {
            assert_eq!(refused(&yes), None, "{yes}");
        }
    }
}
