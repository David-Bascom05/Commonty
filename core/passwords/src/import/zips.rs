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
            Some(e) if !name.is_empty() && f.bytes.len() as u64 <= crate::vault::MOST_HELD => {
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

/// A 1Password field's value in words, whatever kind it is, and whether it is
/// one to cover. A kind not known here is kept as it stands in the file:
/// nothing is left out without a word
fn value_of(v: &Value) -> (String, bool) {
    let Some((kind, x)) = v.as_object().and_then(|m| m.iter().next()) else {
        return (v.as_str().unwrap_or_default().to_string(), false);
    };
    let words = match (kind.as_str(), x) {
        (_, Value::Null) => String::new(),
        ("date", Value::Number(n)) => n.as_i64().and_then(|s| s.checked_mul(1000)).map(|ms| crate::vault::iso(ms).split('T').next().unwrap_or_default().to_string()).unwrap_or_default(),
        ("monthYear", Value::Number(n)) => n.as_i64().filter(|n| *n > 0).map(|n| format!("{:04}-{:02}", n / 100, n % 100)).unwrap_or_default(),
        ("email", Value::Object(m)) => s(&m.get("email_address").cloned().unwrap_or_default()),
        ("sshKey", Value::Object(m)) => s(&m.get("privateKey").cloned().unwrap_or_default()),
        ("address", Value::Object(m)) => ["street", "zip", "city", "state", "country"].iter().filter_map(|k| m.get(*k)?.as_str()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", "),
        (_, Value::String(x)) => x.clone(),
        (_, Value::Object(m)) if m.is_empty() => String::new(),
        (_, x) => x.to_string(),
    };
    (words, matches!(kind.as_str(), "concealed" | "totp" | "sshKey" | "creditCardNumber"))
}

fn custom(name: &str, value: String, covered: bool) -> Value {
    j!({ "name": name, "value": value, "type": i32::from(covered), "linkedId": null })
}

/// The parts of an identity, by the ids 1Password gives them, as ours are named
const IDENTITY: &[(&str, &str)] = &[("firstname", "firstName"), ("initial", "middleName"), ("lastname", "lastName"), ("company", "company"), ("defphone", "phone"), ("email", "email"), ("username", "username")];

/// One item: its record, and the ids of the files it names. `titles`: every
/// item's, by its id, as one can point at another
fn one_item(it: &Value, titles: &std::collections::HashMap<String, String>) -> (Value, Vec<String>) {
    let (o, d) = (&it["overview"], &it["details"]);
    let (title, notes) = (s(&o["title"]), s(&d["notesPlain"]));
    let category = s(&it["categoryUuid"]);
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut files: Vec<String> = d["documentAttributes"]["documentId"].as_str().map(str::to_string).into_iter().collect();
    let mut fields: Vec<(String, String, Value)> = Vec::new(); // its id, its name, its value
    for sec in list(&d["sections"]) {
        for f in list(&sec["fields"]) {
            if let Some(id) = f["value"]["file"]["documentId"].as_str() {
                files.push(id.to_string());
                continue;
            }
            let (id, own) = (s(&f["id"]), s(&f["title"]));
            let own = [own, id.clone(), "Field".into()].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
            // two fields of one name are told apart by their sections
            let part = s(&sec["title"]);
            let name = if !part.is_empty() && fields.iter().any(|(_, n, _)| *n == own) { format!("{part}: {own}") } else { own };
            let mut v = f["value"].clone();
            if let Some(t) = v["reference"].as_str().and_then(|r| titles.get(r)) {
                v = j!({ "string": t });
            }
            let public = v["sshKey"]["metadata"]["publicKey"].as_str().filter(|k| !k.is_empty()).map(str::to_string);
            fields.push((id, name, v));
            if let Some(k) = public {
                fields.push((String::new(), "public key".into(), j!({ "string": k })));
            }
        }
    }
    let mut take = |id: &str| fields.iter().position(|(i, _, v)| i == id && !value_of(v).0.is_empty()).map(|n| fields.remove(n).2);
    let words = |v: Option<Value>| v.map(|v| Value::from(value_of(&v).0)).unwrap_or(Value::Null);
    let designated = |what: &str| list(&d["loginFields"]).iter().find(|x| x["designation"] == what).map(|x| s(&x["value"])).unwrap_or_default();
    let (user, mut pass) = (designated("username"), designated("password"));
    if pass.is_empty() {
        pass = s(&d["password"]);
    }
    let mut urls: Vec<String> = list(&o["urls"]).iter().filter_map(|x| x["url"].as_str()).map(str::to_string).collect();
    if urls.is_empty() && !s(&o["url"]).is_empty() {
        urls.push(s(&o["url"]));
    }
    let person: serde_json::Map<String, Value> = if category == "004" { IDENTITY.iter().filter_map(|(id, ours)| Some((ours.to_string(), words(Some(take(id)?))))).collect() } else { Default::default() };
    let mut record = if category == "002" {
        let exp = take("expiry");
        let n = exp.as_ref().and_then(|e| e["monthYear"].as_i64().or_else(|| e["string"].as_str()?.replace('/', "").parse().ok())).unwrap_or(0);
        let part = |n: i64| if n > 0 { Value::from(n.to_string()) } else { Value::Null };
        let mut r = note(&title, &notes);
        r["type"] = 3.into();
        r["card"] = j!({ "cardholderName": words(take("cardholder")), "brand": words(take("type")), "number": words(take("ccnum")), "expMonth": part(n % 100), "expYear": part(n / 100), "code": words(take("cvv")) });
        r
    } else if category == "004" {
        let mut r = note(&title, &notes);
        r["type"] = 4.into();
        r["identity"] = person.into();
        // an address in parts goes to its own; what is over stays a field
        if let Some(n) = fields.iter().position(|(_, _, v)| v["address"].is_object()) {
            let a = fields.remove(n).2["address"].clone();
            for (theirs, ours) in [("street", "address1"), ("city", "city"), ("state", "state"), ("zip", "postalCode"), ("country", "country")] {
                if let Some(x) = a[theirs].as_str().filter(|x| !x.is_empty()) {
                    r["identity"][ours] = x.into();
                }
            }
        }
        r
    } else if matches!(category.as_str(), "001" | "005") || !user.is_empty() || !pass.is_empty() {
        let totp = fields.iter().position(|(_, _, v)| v["totp"].as_str().is_some_and(|x| !x.is_empty())).map(|n| value_of(&fields.remove(n).2).0).unwrap_or_default();
        login(&title, &std::mem::take(&mut urls).join(" "), &user, &pass, &notes, &totp)
    } else {
        // a note, and every other kind of theirs: all it holds, as fields
        note(&title, &notes)
    };
    if let Some(m) = record.as_object_mut() {
        if m.get("type") == Some(&3.into()) || m.get("type") == Some(&4.into()) {
            m.remove("secureNote");
        }
    }
    let mut extra: Vec<Value> = fields.iter().filter_map(|(_, name, v)| {
        let (words, covered) = value_of(v);
        (!words.is_empty()).then(|| custom(name, words, covered))
    }).collect();
    // what else was typed in the site's form; not its buttons and ticks
    for f in list(&d["loginFields"]) {
        let (kind, v) = (s(&f["fieldType"]), s(&f["value"]));
        if s(&f["designation"]).is_empty() && !v.is_empty() && !matches!(kind.as_str(), "C" | "B" | "I" | "R") {
            let name = [s(&f["name"]), s(&f["id"]), "Field".into()].into_iter().find(|n| !n.is_empty()).unwrap_or_default();
            extra.push(custom(&name, v, kind == "P"));
        }
    }
    extra.extend(urls.into_iter().map(|u| custom("Website", u, false)));
    let tags: Vec<String> = list(&o["tags"]).iter().filter_map(|x| x.as_str()).map(str::to_string).collect();
    if !tags.is_empty() {
        extra.push(custom("Tags", tags.join(", "), false));
    }
    record["fields"] = extra.into();
    let mut older: Vec<(i64, String)> = list(&d["passwordHistory"]).iter().filter_map(|x| Some((x["time"].as_i64().unwrap_or(0), x["value"].as_str().filter(|v| !v.is_empty())?.to_string()))).collect();
    if !older.is_empty() {
        older.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        record["passwordHistory"] = older.into_iter().map(|(at, p)| j!({ "password": p, "lastUsedDate": crate::vault::iso(at.saturating_mul(1000)) })).collect::<Vec<_>>().into();
    }
    if it["favIndex"].as_i64().is_some_and(|f| f > 0) {
        record["favorite"] = true.into();
    }
    (record, files)
}

/// A `.1pux` export. 1Password does not say what its category codes mean but
/// for a login's, so no item is passed over for its code
pub fn one_password(b: &[u8]) -> Result<Parsed, String> {
    let files = zip::entries(b)?;
    let data = files.iter().find(|e| e.name == "export.data").ok_or("no export.data in the file")?;
    let v: Value = serde_json::from_slice(&data.bytes).map_err(|e| format!("export.data is not JSON: {e}"))?;
    let mut out = Parsed { format: "1Password 1PUX", ..Default::default() };
    let mut used = std::collections::HashSet::new();
    // a file's name starts with the id its item names it by; by that id, or a
    // file of many would be looked through for each
    let held: std::collections::HashMap<&str, (&str, &zip::Entry)> = files.iter().filter_map(|e| {
        let rest = e.name.strip_prefix("files/")?;
        let (id, name) = rest.split_once("__").unwrap_or((rest, rest));
        Some((id, (name.rsplit('/').next().unwrap_or(name), e)))
    }).collect();
    let accounts = v["accounts"].as_array().ok_or("no accounts in the file")?;
    // an item stands under "item", or by itself
    let whole = |it: &Value| if it["item"].is_object() { it["item"].clone() } else { it.clone() };
    let mut titles = std::collections::HashMap::new();
    for it in accounts.iter().flat_map(|a| a["vaults"].as_array().into_iter().flatten()).flat_map(|v| v["items"].as_array().into_iter().flatten()) {
        let it = whole(it);
        titles.insert(s(&it["uuid"]), s(&it["overview"]["title"]));
    }
    for account in accounts {
        for vault in account["vaults"].as_array().cloned().unwrap_or_default() {
            let folder = vault["attrs"]["name"].as_str().map(str::to_string);
            for it in vault["items"].as_array().cloned().unwrap_or_default() {
                let it = whole(&it);
                let (record, named) = one_item(&it, &titles);
                let title = record["name"].as_str().unwrap_or("--").to_string();
                // a part of an item this does not know, as one made later: said, never left out in silence
                for (part, v) in it["details"].as_object().into_iter().flatten() {
                    let empty = v.is_null() || v == "" || v == &j!([]) || v == &j!({});
                    if !empty && !["loginFields", "notesPlain", "sections", "passwordHistory", "documentAttributes", "password"].contains(&part.as_str()) {
                        out.skipped.push(format!("{title}: its {part} could not be read"));
                    }
                }
                let mut e = Entry::new(record, folder.clone());
                for id in named {
                    match held.get(id.as_str()) {
                        Some((name, f)) if !name.is_empty() && f.bytes.len() as u64 <= crate::vault::MOST_HELD => {
                            used.insert(id);
                            e.files.push((name.to_string(), f.bytes.clone()));
                        }
                        Some(_) => {
                            used.insert(id);
                            out.skipped.push(format!("{title}: a file is too big or has no name"));
                        }
                        None => out.skipped.push(format!("{title}: a file it names is not in the export")),
                    }
                }
                out.push(e)?;
            }
        }
    }
    let lost = held.keys().filter(|id| !id.is_empty() && !used.contains(**id)).count();
    if lost > 0 {
        out.skipped.push(format!("{lost} files belong to no item"));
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
        assert_eq!(p.items.len(), 4);
        assert!(p.skipped.is_empty(), "{:?}", p.skipped);
        let l = &p.items[0];
        assert_eq!((l.folder.as_deref(), l.record["favorite"].as_bool(), l.record["login"]["totp"].as_str(), l.record["fields"][0]["name"].as_str()), (Some("Personal"), Some(true), Some("otpauth://totp/x?secret=ABC"), Some("PIN")));
        assert_eq!((p.items[2].record["card"]["expMonth"].as_str(), p.items[2].record["card"]["expYear"].as_str(), p.items[2].record["card"]["cardholderName"].as_str()), (Some("3"), Some("2027"), Some("Ana")));
        assert_eq!(p.items[2].record["card"]["number"], "4111");
    }

    // somebody who switches loses nothing without being told: every kind of
    // theirs, every kind of field, the older passwords, tags and files. All of
    // it is made up
    #[test]
    fn one_password_loses_nothing() {
        let item = |category: &str, title: &str, overview: Value, details: Value| {
            let mut o = overview;
            o["title"] = title.into();
            j!({ "uuid": title, "favIndex": 0, "createdAt": 1, "updatedAt": 1, "state": "active", "categoryUuid": category, "overview": o, "details": details })
        };
        let sec = |title: &str, fields: Value| j!({ "title": title, "name": "", "fields": fields });
        let f = |id: &str, title: &str, value: Value| j!({ "id": id, "title": title, "value": value });
        let items = j!([
            item("001", "Shop", j!({ "url": "https://shop.example", "tags": ["home", "two words"] }), j!({
                "loginFields": [{ "designation": "username", "value": "ana", "name": "u", "fieldType": "E" }, { "designation": "password", "value": "made-up-1", "name": "p", "fieldType": "P" }, { "designation": "", "value": "4471", "name": "branch", "fieldType": "T" }, { "designation": "", "value": "\u{2713}", "name": "stay", "fieldType": "C" }],
                "passwordHistory": [{ "value": "made-up-old", "time": 1_600_000_000 }, { "value": "made-up-newer", "time": 1_700_000_000 }],
                "sections": [sec("", j!([f("a", "code", j!({ "totp": "ABC" })), f("b", "second code", j!({ "totp": "DEF" })), f("c", "since", j!({ "date": 86_400 })), f("d", "type", j!({ "string": "gold" })), f("e", "scan", j!({ "file": { "fileName": "scan.pdf", "documentId": "doc1", "decryptedSize": 4 } }))])), sec("Work", j!([f("d2", "type", j!({ "menu": "silver" })), f("x", "odd", j!({ "somethingNew": { "a": 1 } }))]))]
            })),
            item("004", "Me", j!({}), j!({ "sections": [sec("Name", j!([f("firstname", "first name", j!({ "string": "Ana" })), f("lastname", "last name", j!({ "string": "Moreno" })), f("birthdate", "birth date", j!({ "date": 0 })), f("email", "email", j!({ "email": { "email_address": "ana@moreno.test", "provider": null } })), f("address", "address", j!({ "address": { "street": "1 Lake Road", "city": "Zug", "country": "ch", "zip": "6300", "state": "" } }))]))] })),
            item("006", "Deed", j!({}), j!({ "documentAttributes": { "fileName": "deed.txt", "documentId": "doc2", "decryptedSize": 3 } })),
            item("777", "A kind made later", j!({}), j!({ "notesPlain": "words", "newPart": { "a": 1 }, "emptyPart": {}, "sections": [sec("", j!([f("k", "private key", j!({ "sshKey": { "privateKey": "made-up-key" } })), f("n", "", j!({ "string": "named by its id" })), f("z", "nothing", j!({ "string": "" }))]))] })),
            item("002", "Blue", j!({}), j!({ "sections": [sec("", j!([f("ccnum", "number", j!({ "creditCardNumber": "4111" })), f("type", "type", j!({ "creditCardType": "visa" })), f("expiry", "expiry", j!({ "monthYear": 202_703 })), f("pin", "PIN", j!({ "concealed": "0000" })), f("validFrom", "valid from", j!({ "monthYear": 202_403 }))]))] })),
            item("001", "Lost", j!({}), j!({ "sections": [sec("", j!([f("e", "scan", j!({ "file": { "fileName": "x", "documentId": "gone" } }))]))] })),
        ]);
        let data = j!({ "accounts": [{ "vaults": [{ "attrs": { "name": "Personal" }, "items": items }] }] });
        let p = one_password(&zip::write(&[("export.data", data.to_string().as_bytes()), ("files/doc1__scan.pdf", b"%PDF"), ("files/doc2__deed.txt", b"abc"), ("files/doc3__nobody.txt", b"x")])).unwrap();
        assert_eq!(p.skipped, ["A kind made later: its newPart could not be read", "Lost: a file it names is not in the export", "1 files belong to no item"]);
        let fields = |i: usize| p.items[i].record["fields"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap(), f["value"].as_str().unwrap(), f["type"].as_i64().unwrap())).collect::<Vec<_>>();
        let shop = &p.items[0];
        assert_eq!((shop.record["login"]["username"].as_str(), shop.record["login"]["totp"].as_str()), (Some("ana"), Some("ABC")));
        assert_eq!(fields(0), [("second code", "DEF", 1), ("since", "1970-01-02", 0), ("type", "gold", 0), ("Work: type", "silver", 0), ("odd", "{\"a\":1}", 0), ("branch", "4471", 0), ("Tags", "home, two words", 0)]);
        assert_eq!(shop.record["passwordHistory"], j!([{ "password": "made-up-newer", "lastUsedDate": "2023-11-14T22:13:20.000Z" }, { "password": "made-up-old", "lastUsedDate": "2020-09-13T12:26:40.000Z" }]));
        assert_eq!(shop.files, [("scan.pdf".to_string(), b"%PDF".to_vec())]);
        let me = &p.items[1].record;
        assert_eq!((me["type"].as_i64(), &me["identity"]), (Some(4), &j!({ "firstName": "Ana", "lastName": "Moreno", "email": "ana@moreno.test", "address1": "1 Lake Road", "city": "Zug", "postalCode": "6300", "country": "ch" })));
        assert_eq!(fields(1), [("birth date", "1970-01-01", 0)]);
        assert_eq!((p.items[2].record["type"].as_i64(), &p.items[2].files), (Some(2), &vec![("deed.txt".to_string(), b"abc".to_vec())]));
        assert_eq!((p.items[3].record["type"].as_i64(), p.items[3].record["notes"].as_str()), (Some(2), Some("words")));
        assert_eq!(fields(3), [("private key", "made-up-key", 1), ("n", "named by its id", 0)]);
        assert_eq!((p.items[4].record["card"]["brand"].as_str(), p.items[4].record.get("secureNote")), (Some("visa"), None));
        assert_eq!(fields(4), [("PIN", "0000", 1), ("valid from", "2024-03", 0)]);
        for e in &p.items {
            assert!(!crate::vault::Vault::key_fields(e.record.as_object().unwrap()), "one the vault takes");
        }
    }
}
