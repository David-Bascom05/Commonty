//! Zip exports: Bitwarden's (a `data.json` and `attachments/<item>/<file>`)
//! and 1Password's `.1pux` (an `export.data` and its files)

use super::{json, login, note, zip, Entry, Parsed};
use serde_json::{json as j, Value};

/// Bitwarden's zip export: the JSON, and each attachment to its item
pub fn bitwarden(b: &[u8], password: Option<&str>) -> Result<Parsed, String> {
    let files = zip::entries(b)?;
    let data = files.iter().find(|e| e.name == "data.json").ok_or("no data.json in the zip")?;
    let v: Value = serde_json::from_slice(&data.bytes).map_err(|e| format!("data.json is not JSON: {e}"))?;
    let mut p = json::bitwarden(&v, password)?;
    p.format = "Bitwarden zip with attachments";
    for f in &files {
        let Some(rest) = f.name.strip_prefix("attachments/") else { continue };
        let Some((item, name)) = rest.split_once('/') else { continue };
        let name = name.rsplit('/').next().unwrap_or(name);
        match p.items.iter_mut().find(|e| e.source.as_deref() == Some(item)) {
            Some(e) if !name.is_empty() && f.bytes.len() as u64 <= crate::vault::MOST_ATTACHMENT => {
                e.files.push((name.to_string(), f.bytes.clone()));
            }
            Some(_) => p.skipped.push(format!("an attachment of {} is too big or has no name", item)),
            None => p.skipped.push("an attachment with no item".into()),
        }
    }
    Ok(p)
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// A 1Password field's value, whatever kind it is
fn field_value(v: &Value) -> String {
    for k in ["string", "concealed", "email", "url", "phone", "totp", "gender", "reference", "menu", "creditCardNumber"] {
        if let Some(x) = v[k].as_str() {
            return x.to_string();
        }
    }
    String::new()
}

/// A `.1pux` export
pub fn one_password(b: &[u8]) -> Result<Parsed, String> {
    let files = zip::entries(b)?;
    let data = files.iter().find(|e| e.name == "export.data").ok_or("no export.data in the file")?;
    let v: Value = serde_json::from_slice(&data.bytes).map_err(|e| format!("export.data is not JSON: {e}"))?;
    let mut out = Parsed { format: "1Password 1PUX", ..Default::default() };
    for account in v["accounts"].as_array().ok_or("no accounts in the file")? {
        for vault in account["vaults"].as_array().cloned().unwrap_or_default() {
            let folder = vault["attrs"]["name"].as_str().map(str::to_string);
            for it in vault["items"].as_array().cloned().unwrap_or_default() {
                let (o, d) = (&it["item"]["overview"], &it["item"]["details"]);
                let title = s(&o["title"]);
                let notes = s(&d["notesPlain"]);
                let mut totp = String::new();
                let mut extra: Vec<Value> = Vec::new();
                for sec in d["sections"].as_array().cloned().unwrap_or_default() {
                    for f in sec["fields"].as_array().cloned().unwrap_or_default() {
                        if f["value"]["totp"].is_string() {
                            if totp.is_empty() {
                                totp = field_value(&f["value"]);
                            }
                        } else {
                            let val = field_value(&f["value"]);
                            if !val.is_empty() && !matches!(s(&f["id"]).as_str(), "ccnum" | "cardholder" | "expiry" | "cvv" | "type") {
                                extra.push(j!({ "name": s(&f["title"]), "value": val, "type": if f["value"]["concealed"].is_string() { 1 } else { 0 }, "linkedId": null }));
                            }
                        }
                    }
                }
                let record = match s(&it["item"]["categoryUuid"]).as_str() {
                    "001" | "005" => {
                        let field = |what: &str| d["loginFields"].as_array().and_then(|l| l.iter().find(|x| x["designation"] == what)).map(|x| s(&x["value"])).unwrap_or_default();
                        let mut urls: Vec<String> = o["urls"].as_array().map(|u| u.iter().filter_map(|x| x["url"].as_str()).map(str::to_string).collect()).unwrap_or_default();
                        if urls.is_empty() && !s(&o["url"]).is_empty() {
                            urls.push(s(&o["url"]));
                        }
                        let pass = if field("password").is_empty() { s(&d["password"]) } else { field("password") };
                        login(&title, &urls.join(" "), &field("username"), &pass, &notes, &totp)
                    }
                    "003" => note(&title, &notes),
                    "002" => {
                        let get = |id: &str| d["sections"].as_array().and_then(|ss| ss.iter().flat_map(|sec| sec["fields"].as_array().cloned().unwrap_or_default()).find(|f| f["id"] == id)).map(|f| f["value"].clone()).unwrap_or(Value::Null);
                        let exp = get("expiry")["monthYear"].as_i64().or_else(|| get("expiry")["string"].as_str().and_then(|x| x.replace('/', "").parse().ok())).unwrap_or(0);
                        let (y, m) = (exp / 100, exp % 100);
                        j!({ "type": 3, "name": title, "notes": if notes.is_empty() { Value::Null } else { notes.clone().into() }, "favorite": false, "reprompt": 0, "fields": [], "folderId": null,
                             "card": { "cardholderName": field_value(&get("cardholder")), "brand": null, "number": field_value(&get("ccnum")), "expMonth": if m > 0 { m.to_string() } else { String::new() }, "expYear": if y > 0 { y.to_string() } else { String::new() }, "code": field_value(&get("cvv")) } })
                    }
                    other => {
                        out.skipped.push(format!("{title}: category {other} is not kept"));
                        continue;
                    }
                };
                let mut record = record;
                if !extra.is_empty() {
                    record["fields"] = Value::Array(extra);
                }
                if it["item"]["favIndex"].as_i64().is_some_and(|f| f > 0) {
                    record["favorite"] = true.into();
                }
                out.push(Entry::new(record, folder.clone()))?;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitwarden_zip_with_attachments() {
        let data = j!({ "encrypted": false, "folders": [], "items": [{ "id": "i1", "type": 1, "name": "A", "login": { "password": "p" } }, { "id": "i2", "type": 2, "name": "B", "secureNote": { "type": 0 } }] });
        let z = zip::write(&[("data.json", data.to_string().as_bytes()), ("attachments/i1/report.pdf", b"%PDF"), ("attachments/zzz/lost.txt", b"x"), ("attachments/i2/../../etc/passwd", b"nope")]);
        let p = bitwarden(&z, None).unwrap();
        assert_eq!(p.items[0].files, [("report.pdf".to_string(), b"%PDF".to_vec())]);
        // a path inside a name is only its last part, and a file for no item is said
        assert_eq!(p.items[1].files.len(), 1);
        assert_eq!(p.items[1].files[0].0, "passwd");
        assert_eq!(p.skipped, ["an attachment with no item"]);
        assert!(bitwarden(&zip::write(&[("x", b"y")]), None).is_err());
    }

    #[test]
    fn one_password_export() {
        let data = j!({ "accounts": [{ "vaults": [{ "attrs": { "name": "Personal" }, "items": [
            { "item": { "categoryUuid": "001", "favIndex": 1, "overview": { "title": "Site", "url": "https://s.example", "urls": [{ "url": "https://s.example" }] },
                        "details": { "loginFields": [{ "designation": "username", "value": "ana" }, { "designation": "password", "value": "pw" }], "notesPlain": "n",
                                     "sections": [{ "fields": [{ "id": "totp", "title": "one-time password", "value": { "totp": "otpauth://totp/x?secret=ABC" } }, { "id": "pin", "title": "PIN", "value": { "concealed": "1234" } }] }] } } },
            { "item": { "categoryUuid": "003", "overview": { "title": "N" }, "details": { "notesPlain": "words" } } },
            { "item": { "categoryUuid": "002", "overview": { "title": "C" }, "details": { "sections": [{ "fields": [{ "id": "ccnum", "value": { "creditCardNumber": "4111" } }, { "id": "cardholder", "value": { "string": "Ana" } }, { "id": "expiry", "value": { "monthYear": 202703 } }, { "id": "cvv", "value": { "concealed": "123" } }] }] } } },
            { "item": { "categoryUuid": "004", "overview": { "title": "Identity" }, "details": {} } }
        ] }] }] });
        let p = one_password(&zip::write(&[("export.data", data.to_string().as_bytes()), ("export.attributes", b"{}")])).unwrap();
        assert_eq!(p.items.len(), 3);
        assert_eq!(p.skipped, ["Identity: category 004 is not kept"]);
        let l = &p.items[0];
        assert_eq!((l.folder.as_deref(), l.record["favorite"].as_bool(), l.record["login"]["totp"].as_str(), l.record["fields"][0]["name"].as_str()), (Some("Personal"), Some(true), Some("otpauth://totp/x?secret=ABC"), Some("PIN")));
        assert_eq!((p.items[2].record["card"]["expMonth"].as_str(), p.items[2].record["card"]["expYear"].as_str(), p.items[2].record["card"]["cardholderName"].as_str()), (Some("3"), Some("2027"), Some("Ana")));
        assert_eq!(p.items[2].record["card"]["number"], "4111");
    }
}
