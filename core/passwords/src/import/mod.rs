//! Import (passwords.md, Import): our own parsers for what members bring
//! from other managers and browsers, writing ordinary records. Every parser
//! makes the same thing, a `Parsed` with the plain items and folders, shown
//! to the member before anything is written; exact duplicates of what is
//! already there are skipped; passkeys and TOTP seeds ride along

pub mod csv;
pub mod csvs;
pub mod kdbx;
pub mod json;
pub mod zip;
pub mod zips;

use serde_json::{json, Value};

/// Limits (passwords.md, Import)
pub const MOST_FILE: usize = 50 * 1024 * 1024;
pub const MOST_ITEMS: usize = 100_000;
/// characters of a name, a username, a password; of the notes
pub const MOST_LINE: usize = 10_000;
pub const MOST_NOTES: usize = 1_000_000;

/// One item to add: a plain record, its folder by name, its attachments
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub record: Value,
    pub folder: Option<String>,
    /// (name, plain bytes)
    pub files: Vec<(String, Vec<u8>)>,
    /// the id the file gave it, to match its attachments
    pub source: Option<String>,
}

impl Entry {
    pub fn new(record: Value, folder: Option<String>) -> Entry {
        Entry { record, folder, files: Vec::new(), source: None }
    }
}

/// What a file holds
#[derive(Debug, Default, PartialEq)]
pub struct Parsed {
    /// the format, in words
    pub format: &'static str,
    pub items: Vec<Entry>,
    /// what could not be read, with why (a row, an item), never the secret
    pub skipped: Vec<String>,
}

impl Parsed {
    pub fn folders(&self) -> Vec<String> {
        let mut f: Vec<String> = Vec::new();
        for e in &self.items {
            if let Some(n) = &e.folder {
                if !f.contains(n) {
                    f.push(n.clone());
                }
            }
        }
        f
    }

    pub fn push(&mut self, e: Entry) -> Result<(), String> {
        if self.items.len() >= MOST_ITEMS {
            return Err(format!("more than {MOST_ITEMS} items"));
        }
        self.items.push(e);
        Ok(())
    }

    /// What the member is shown before anything is written
    pub fn summary(&self, duplicates: usize) -> Value {
        let kinds = |t: i64| self.items.iter().filter(|e| e.record["type"] == t).count();
        json!({
            "format": self.format, "count": self.items.len(), "duplicates": duplicates,
            "logins": kinds(1), "notes": kinds(2), "cards": kinds(3), "identities": kinds(4),
            "files": self.items.iter().map(|e| e.files.len()).sum::<usize>(),
            "passkeys": self.items.iter().map(|e| e.record["login"]["fido2Credentials"].as_array().map_or(0, Vec::len)).sum::<usize>(),
            "folders": self.folders(), "skipped": self.skipped.iter().take(20).collect::<Vec<_>>(), "skippedCount": self.skipped.len(),
            "names": self.items.iter().take(8).map(|e| e.record["name"].clone()).collect::<Vec<_>>(),
        })
    }
}

fn opt(s: &str) -> Value {
    let s = s.trim();
    if s.is_empty() { Value::Null } else { Value::String(s.to_string()) }
}

/// A login, as the apps' own layout has it
pub fn login(name: &str, url: &str, user: &str, pass: &str, notes: &str, totp: &str) -> Value {
    let uris: Vec<Value> = url.split_whitespace().map(|u| json!({ "uri": u, "match": null })).collect();
    json!({
        "type": 1, "name": if name.trim().is_empty() { "--" } else { name.trim() }, "notes": opt(notes), "favorite": false, "reprompt": 0,
        "login": { "username": opt(user), "password": opt(pass), "totp": opt(totp), "uris": uris },
        "fields": [], "folderId": null,
    })
}

pub fn note(name: &str, notes: &str) -> Value {
    json!({ "type": 2, "name": if name.trim().is_empty() { "--" } else { name.trim() }, "notes": opt(notes), "favorite": false, "reprompt": 0, "secureNote": { "type": 0 }, "fields": [], "folderId": null })
}

/// A value without its empty parts, so a record an app saved (with its
/// extra nulls) and one an importer made compare the same
fn plain(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.iter().filter_map(|(k, x)| {
            let x = plain(x);
            (!matches!(&x, Value::Null) && x != json!("") && x != json!([]) && x != json!({})).then(|| (k.clone(), x))
        }).collect()),
        Value::Array(a) => Value::Array(a.iter().map(plain).collect()),
        x => x.clone(),
    }
}

/// The part of a record that makes it the same item as another, for
/// skipping duplicates: its kind and every value the member typed
pub fn fingerprint(r: &Value) -> String {
    use sha2::Digest;
    let mut login = plain(&r["login"]);
    if let Some(m) = login.as_object_mut() {
        // only the addresses of the websites, not how they are matched
        let uris: Vec<Value> = r["login"]["uris"].as_array().map(|u| u.iter().filter_map(|x| x["uri"].as_str()).map(Value::from).collect()).unwrap_or_default();
        m.remove("uris");
        m.remove("fido2Credentials");
        m.remove("passwordRevisionDate");
        m.remove("autofillOnPageLoad");
        if !uris.is_empty() {
            m.insert("uris".into(), uris.into());
        }
    }
    let pick = plain(&json!({ "t": r["type"], "n": r["name"], "o": r["notes"], "l": login, "c": r["card"], "i": r["identity"], "f": r["fields"] }));
    let h = sha2::Sha256::digest(pick.to_string().as_bytes());
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// `parsed` without what `existing` (the records already stored) holds, and
/// without repeats inside the file; how many were skipped. Two that read the
/// same but bring other files are two: a scan is all that tells some apart
pub fn without_duplicates(parsed: Parsed, existing: &[Value]) -> (Parsed, usize) {
    use sha2::Digest;
    // what is stored has these files, by name and size
    let mut stored: std::collections::HashMap<String, Vec<Vec<(String, u64)>>> = Default::default();
    for r in existing {
        let files = r["commontyAttachments"].as_array().map(|a| a.iter().map(|f| (f["fileName"].as_str().unwrap_or_default().to_string(), f["size"].as_u64().unwrap_or(0))).collect()).unwrap_or_default();
        stored.entry(fingerprint(r)).or_default().push(files);
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Parsed { format: parsed.format, items: Vec::new(), skipped: parsed.skipped };
    let mut dups = 0;
    for e in parsed.items {
        let print = fingerprint(&e.record);
        let there = stored.get(&print).is_some_and(|all| all.iter().any(|has| e.files.iter().all(|(n, b)| has.iter().any(|(m, s)| m == n && *s == b.len() as u64))));
        let mut files: Vec<_> = e.files.iter().map(|(n, b)| (n.clone(), sha2::Sha256::digest(b).to_vec())).collect();
        files.sort();
        if !there && seen.insert((print, files)) {
            out.items.push(e);
        } else {
            dups += 1;
        }
    }
    (out, dups)
}

/// Whatever file it is, by its first bytes: KeePass, a zip (1Password's or
/// Bitwarden's), JSON (Bitwarden's, Vaultwarden's or Proton Pass's), or CSV
pub fn parse_any(bytes: &[u8], password: Option<&str>, keyfile: Option<&[u8]>, mapping: Option<&csvs::Mapping>) -> Result<Parsed, String> {
    let mut p = parse_whole(bytes, password, keyfile, mapping)?;
    cut(&mut p);
    Ok(p)
}

/// A hostile file's endless values are not stored; what is cut is said
fn cut(p: &mut Parsed) {
    for e in &mut p.items {
        let title: String = e.record["name"].as_str().unwrap_or("--").chars().take(100).collect();
        for (at, what, most) in [("/name", "name", MOST_LINE), ("/login/username", "username", MOST_LINE), ("/login/password", "password", MOST_LINE), ("/login/totp", "one-time code", MOST_LINE), ("/notes", "notes", MOST_NOTES)] {
            if let Some(Value::String(s)) = e.record.pointer_mut(at) {
                if let Some((end, _)) = s.char_indices().nth(most) {
                    s.truncate(end);
                    p.skipped.push(format!("{title}: its {what} is longer than {most} characters, the rest is left out"));
                }
            }
        }
    }
}

fn parse_whole(bytes: &[u8], password: Option<&str>, keyfile: Option<&[u8]>, mapping: Option<&csvs::Mapping>) -> Result<Parsed, String> {
    if bytes.len() > MOST_FILE {
        return Err(format!("a file is at most {} MB", MOST_FILE / 1_048_576));
    }
    if bytes.starts_with(&[0x03, 0xd9, 0xa2, 0x9a]) {
        return kdbx::parse(bytes, password.unwrap_or(""), keyfile);
    }
    if zip::is_zip(bytes) {
        let names: Vec<String> = zip::entries(bytes)?.into_iter().map(|e| e.name).collect();
        return if names.iter().any(|n| n == "export.data") {
            zips::one_password(bytes)
        } else if names.iter().any(|n| n == "data.json") {
            zips::bitwarden(bytes, password)
        } else {
            Err("a zip that is neither 1Password's export nor Bitwarden's".into())
        };
    }
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with('{') {
        let v: Value = serde_json::from_str(trimmed).map_err(|e| format!("not JSON: {e}"))?;
        return if v["vaults"].is_object() { json::proton(&v) } else { json::bitwarden(&v, password) };
    }
    csvs::parse(&text, mapping)
}
