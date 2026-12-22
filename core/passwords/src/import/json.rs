//! JSON: Bitwarden's and Vaultwarden's own exports (plain, and password
//! protected, which Bitwarden's scheme opens with the password), and Proton
//! Pass's

use super::{login, note, Entry, Parsed};
use crate::crypto::{EncString, Kdf, SymKey};
use serde_json::{json, Map, Value};

/// What an export holds of an item, and no more: nothing the server owns
const SERVER_ONLY: &[&str] = &["id", "object", "organizationId", "collectionIds", "revisionDate", "creationDate", "deletedDate", "attachments", "folderId", "edit", "viewPassword", "key", "data", "archivedDate"];

fn clean(item: &Value) -> Option<Value> {
    let mut m: Map<String, Value> = item.as_object()?.clone();
    // nothing key-like comes in from a file either (an item key from another account is useless here)
    if crate::vault::Vault::key_fields(&m) {
        return None;
    }
    for k in SERVER_ONLY {
        m.remove(*k);
    }
    // the layout is Bitwarden's: a record needs a type from 1 to 5 and a name
    let t = m.get("type")?.as_i64()?;
    if !crate::cipher::type_ok(t) || !m.get("name")?.is_string() {
        return None;
    }
    m.entry("notes").or_insert(Value::Null);
    m.entry("favorite").or_insert(false.into());
    m.entry("reprompt").or_insert(0.into());
    m.entry("fields").or_insert(Value::Array(vec![]));
    m.insert("folderId".into(), Value::Null);
    Some(Value::Object(m))
}

/// A Bitwarden or Vaultwarden export; `password` opens a protected one
pub fn bitwarden(v: &Value, password: Option<&str>) -> Result<Parsed, String> {
    if v["encrypted"] == true {
        let inner = open_protected(v, password)?;
        let mut p = bitwarden(&inner, None)?;
        p.format = "Bitwarden JSON, password protected";
        return Ok(p);
    }
    let folders: std::collections::HashMap<&str, &str> = v["folders"].as_array().map(|f| f.iter().filter_map(|x| Some((x["id"].as_str()?, x["name"].as_str()?))).collect()).unwrap_or_default();
    let collections: std::collections::HashMap<&str, &str> = v["collections"].as_array().map(|f| f.iter().filter_map(|x| Some((x["id"].as_str()?, x["name"].as_str()?))).collect()).unwrap_or_default();
    let mut out = Parsed { format: "Bitwarden JSON", ..Default::default() };
    let items = v["items"].as_array().ok_or("no items in the file")?;
    for (n, item) in items.iter().enumerate() {
        match clean(item) {
            Some(record) => {
                // an organisation's item goes to the folder named like its first collection
                let folder = item["folderId"].as_str().and_then(|f| folders.get(f)).or_else(|| item["collectionIds"].as_array().and_then(|c| c.first()).and_then(Value::as_str).and_then(|c| collections.get(c))).map(|s| s.to_string());
                let mut e = Entry::new(record, folder);
                e.source = item["id"].as_str().map(str::to_string);
                out.push(e)?;
            }
            None => out.skipped.push(format!("item {}: not one the apps know", n + 1)),
        }
    }
    Ok(out)
}

fn open_protected(v: &Value, password: Option<&str>) -> Result<Value, String> {
    let password = password.ok_or("this file is protected by a password")?;
    if v["passwordProtected"] != true {
        return Err("this export is encrypted for an account's key, which cannot be opened here: export again with a password, or without protection".into());
    }
    let salt = v["salt"].as_str().ok_or("no salt in the file")?;
    let num = |k: &str| v[k].as_u64().and_then(|n| u32::try_from(n).ok());
    let kdf = match v["kdfType"].as_u64() {
        Some(0) => Kdf::Pbkdf2 { iterations: num("kdfIterations").ok_or("no iterations")? },
        Some(1) => Kdf::Argon2id { iterations: num("kdfIterations").ok_or("no iterations")?, memory_mib: num("kdfMemory").ok_or("no memory")?, parallelism: num("kdfParallelism").ok_or("no parallelism")? },
        _ => return Err("an unknown key derivation".into()),
    };
    let master = kdf.derive(password.as_bytes(), salt.as_bytes()).map_err(|e| e.to_string())?;
    let key = SymKey::stretch(&master);
    let check = v["encKeyValidation_DO_NOT_EDIT"].as_str().ok_or("no check value")?;
    key.decrypt_str(check).map_err(|_| "the password is wrong".to_string())?;
    let data = v["data"].as_str().ok_or("no data")?;
    let plain = key.decrypt_str(data).map_err(|_| "the file is damaged".to_string())?;
    serde_json::from_slice(&plain).map_err(|e| format!("the file's content is not JSON: {e}"))
}

/// An export of the member's items: Bitwarden's layout, trash left out,
/// plain or protected by `password` (PBKDF2, 600,000 rounds)
pub fn export(folders: &[Value], items: &[Value], password: Option<&str>) -> Result<String, String> {
    let list: Vec<Value> = items
        .iter()
        .filter(|r| r["deletedDate"].is_null())
        .map(|r| {
            let mut m = r.as_object().cloned().unwrap_or_default();
            m.remove("commontyAttachments");
            m.remove("revisionDate");
            m.remove("deletedDate");
            m.insert("collectionIds".into(), Value::Null);
            m.insert("organizationId".into(), Value::Null);
            Value::Object(m)
        })
        .collect();
    let folders: Vec<Value> = folders.iter().map(|f| json!({ "id": f["id"], "name": f["name"] })).collect();
    let body = json!({ "encrypted": false, "folders": folders, "items": list });
    let Some(password) = password else { return serde_json::to_string_pretty(&body).map_err(|e| e.to_string()) };
    if password.len() < 8 {
        return Err("a password of at least 8 characters".into());
    }
    let salt = {
        let b: [u8; 16] = crate::crypto::random();
        b.iter().map(|x| format!("{x:02x}")).collect::<String>()
    };
    let kdf = Kdf::Pbkdf2 { iterations: 600_000 };
    let master = kdf.derive(password.as_bytes(), salt.as_bytes()).map_err(|e| e.to_string())?;
    let key = SymKey::stretch(&master);
    let sealed: EncString = key.encrypt(body.to_string().as_bytes());
    Ok(serde_json::to_string_pretty(&json!({
        "encrypted": true, "passwordProtected": true, "salt": salt, "kdfType": 0, "kdfIterations": 600_000,
        "kdfMemory": null, "kdfParallelism": null,
        "encKeyValidation_DO_NOT_EDIT": key.encrypt_text("commonty"),
        "data": sealed.to_string(),
    }))
    .map_err(|e| e.to_string())?)
}

/// Proton Pass's export: its vaults are the folders
pub fn proton(v: &Value) -> Result<Parsed, String> {
    if v["encrypted"] == true {
        return Err("this Proton Pass export is encrypted: export it again without encryption".into());
    }
    let vaults = v["vaults"].as_object().ok_or("no vaults in the file")?;
    let mut out = Parsed { format: "Proton Pass JSON", ..Default::default() };
    for (_, vault) in vaults {
        let folder = vault["name"].as_str().map(str::to_string);
        for item in vault["items"].as_array().cloned().unwrap_or_default() {
            let d = &item["data"];
            let s = |p: &Value| p.as_str().unwrap_or("").to_string();
            let name = s(&d["metadata"]["name"]);
            let notes = s(&d["metadata"]["note"]);
            let c = &d["content"];
            let mut record = match d["type"].as_str() {
                Some("login") => {
                    let user = if s(&c["itemUsername"]).is_empty() { s(&c["itemEmail"]) } else { s(&c["itemUsername"]) };
                    let urls = c["urls"].as_array().map(|u| u.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default();
                    login(&name, &urls, &user, &s(&c["password"]), &notes, &s(&c["totpUri"]))
                }
                Some("note") => note(&name, &notes),
                Some("creditCard") => {
                    let exp = s(&c["expirationDate"]);
                    let (y, m) = exp.split_once('-').unwrap_or(("", ""));
                    json!({
                        "type": 3, "name": name, "notes": if notes.is_empty() { Value::Null } else { notes.clone().into() }, "favorite": false, "reprompt": 0, "fields": [], "folderId": null,
                        "card": { "cardholderName": s(&c["cardholderName"]), "brand": null, "number": s(&c["number"]), "expMonth": m.trim_start_matches('0'), "expYear": y, "code": s(&c["verificationNumber"]) },
                    })
                }
                other => {
                    out.skipped.push(format!("{}: a kind of item Passwords does not keep", other.unwrap_or("unknown")));
                    continue;
                }
            };
            let extra: Vec<Value> = d["extraFields"].as_array().map(|f| f.iter().filter_map(|x| Some(json!({ "name": x["fieldName"].as_str()?, "value": x["data"]["content"].as_str().unwrap_or(""), "type": 0, "linkedId": null }))).collect()).unwrap_or_default();
            if !extra.is_empty() {
                record["fields"] = Value::Array(extra);
            }
            out.push(Entry::new(record, folder.clone()))?;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn export_json() -> Value {
        json!({
            "encrypted": false,
            "folders": [{ "id": "f1", "name": "Banks" }],
            "items": [
                { "id": "i1", "organizationId": null, "folderId": "f1", "type": 1, "reprompt": 0, "name": "Bank", "notes": "n", "favorite": true,
                  "login": { "uris": [{ "match": null, "uri": "https://b.example" }], "username": "ana", "password": "pw", "totp": "JBSWY3DP",
                             "fido2Credentials": [{ "credentialId": "c", "rpId": "b.example", "counter": "3", "keyValue": "k" }] },
                  "collectionIds": null, "revisionDate": "2026-01-01T00:00:00.000Z", "creationDate": "2026-01-01T00:00:00.000Z", "deletedDate": null },
                { "id": "i2", "folderId": null, "type": 2, "name": "Note", "notes": "secret", "secureNote": { "type": 0 } },
                { "id": "i3", "type": 3, "name": "Card", "card": { "cardholderName": "A", "number": "4111", "code": "123" } },
                { "id": "i4", "type": 99, "name": "Unknown kind" },
                { "id": "i5", "type": 1, "name": "Keys", "key": "2.x|y|z" }
            ]
        })
    }

    #[test]
    fn bitwarden_plain() {
        let p = bitwarden(&export_json(), None).unwrap();
        assert_eq!(p.items.len(), 3);
        assert_eq!(p.skipped.len(), 2, "{:?}", p.skipped);
        let b = &p.items[0];
        assert_eq!(b.folder.as_deref(), Some("Banks"));
        // passkeys and TOTP seeds ride along; the server's fields do not
        assert_eq!(b.record["login"]["fido2Credentials"][0]["counter"], "3");
        assert_eq!(b.record["login"]["totp"], "JBSWY3DP");
        for f in ["id", "revisionDate", "creationDate", "organizationId", "collectionIds"] {
            assert!(b.record.get(f).is_none(), "{f}");
        }
        assert_eq!(b.record["favorite"], true);
        assert_eq!(p.items[2].record["card"]["number"], "4111");
    }

    #[test]
    fn organisation_items_go_to_a_folder_named_for_the_collection() {
        let v = json!({ "collections": [{ "id": "c1", "name": "Team" }], "folders": [], "items": [{ "id": "x", "type": 1, "name": "Shared", "collectionIds": ["c1"], "login": { "password": "p" } }] });
        assert_eq!(bitwarden(&v, None).unwrap().items[0].folder.as_deref(), Some("Team"));
    }

    #[test]
    fn protected_round_trip() {
        let folders = vec![json!({ "id": "f1", "name": "Banks" })];
        let items = vec![json!({ "id": "i1", "type": 1, "name": "Bank", "login": { "password": "pw" }, "revisionDate": "x", "deletedDate": null }), json!({ "id": "i2", "type": 2, "name": "Gone", "deletedDate": "2026-01-01T00:00:00.000Z" })];
        let plain = export(&folders, &items, None).unwrap();
        assert!(!plain.contains("Gone"), "trash is not exported");
        let sealed = export(&folders, &items, Some("correct horse")).unwrap();
        assert!(!sealed.contains("Bank") && !sealed.contains("\"pw\""));
        let v: Value = serde_json::from_str(&sealed).unwrap();
        let p = bitwarden(&v, Some("correct horse")).unwrap();
        assert_eq!((p.items.len(), p.items[0].record["login"]["password"].as_str(), p.format), (1, Some("pw"), "Bitwarden JSON, password protected"));
        assert_eq!(bitwarden(&v, Some("wrong horse")).unwrap_err(), "the password is wrong");
        assert_eq!(bitwarden(&v, None).unwrap_err(), "this file is protected by a password");
        // a file asking for more work than a device should do
        let mut hostile = v.clone();
        hostile["kdfIterations"] = 4_000_000_000u64.into();
        assert!(bitwarden(&hostile, Some("correct horse")).is_err());
        hostile["kdfType"] = 1.into();
        hostile["kdfIterations"] = 3.into();
        hostile["kdfMemory"] = 100_000.into();
        hostile["kdfParallelism"] = 4.into();
        assert!(bitwarden(&hostile, Some("correct horse")).is_err());
        // an export made for an account's key
        let mut acct = v.clone();
        acct["passwordProtected"] = false.into();
        assert!(bitwarden(&acct, Some("x")).unwrap_err().contains("account's key"));
        assert!(export(&folders, &items, Some("short")).is_err());
    }

    #[test]
    fn proton() {
        let v = json!({ "version": "1.0", "encrypted": false, "vaults": { "v1": { "name": "Personal", "items": [
            { "data": { "type": "login", "metadata": { "name": "Site", "note": "n" }, "content": { "itemUsername": "", "itemEmail": "ana@example.org", "password": "pw", "urls": ["https://s.example"], "totpUri": "otpauth://totp/x?secret=ABC" },
                        "extraFields": [{ "fieldName": "PIN", "type": "text", "data": { "content": "1234" } }] } },
            { "data": { "type": "note", "metadata": { "name": "N", "note": "words" }, "content": {} } },
            { "data": { "type": "creditCard", "metadata": { "name": "C", "note": "" }, "content": { "cardholderName": "A", "number": "4111", "verificationNumber": "123", "expirationDate": "2027-03" } } },
            { "data": { "type": "alias", "metadata": { "name": "al", "note": "" }, "content": {} } }
        ] } } });
        let p = super::proton(&v).unwrap();
        assert_eq!(p.items.len(), 3);
        assert_eq!(p.skipped, ["alias: a kind of item Passwords does not keep"]);
        let l = &p.items[0];
        assert_eq!((l.folder.as_deref(), l.record["login"]["username"].as_str(), l.record["login"]["totp"].as_str()), (Some("Personal"), Some("ana@example.org"), Some("otpauth://totp/x?secret=ABC")));
        assert_eq!(l.record["fields"][0]["value"], "1234");
        assert_eq!((p.items[2].record["card"]["expMonth"].as_str(), p.items[2].record["card"]["expYear"].as_str()), (Some("3"), Some("2027")));
        assert!(super::proton(&json!({ "encrypted": true, "vaults": {} })).is_err());
    }
}
