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
}

fn clip(s: &str) -> String {
    s.chars().take(10_000).collect()
}

fn opt(s: &str) -> Value {
    let s = s.trim();
    if s.is_empty() { Value::Null } else { Value::String(clip(s)) }
}

/// A login, as the apps' own layout has it
pub fn login(name: &str, url: &str, user: &str, pass: &str, notes: &str, totp: &str) -> Value {
    let uris: Vec<Value> = url.split_whitespace().filter(|u| !u.is_empty()).take(20).map(|u| json!({ "uri": clip(u), "match": null })).collect();
    json!({
        "type": 1, "name": clip(if name.trim().is_empty() { "--" } else { name.trim() }), "notes": opt(notes), "favorite": false, "reprompt": 0,
        "login": { "username": opt(user), "password": opt(pass), "totp": opt(totp), "uris": uris },
        "fields": [], "folderId": null,
    })
}

pub fn note(name: &str, notes: &str) -> Value {
    json!({ "type": 2, "name": clip(if name.trim().is_empty() { "--" } else { name.trim() }), "notes": opt(notes), "favorite": false, "reprompt": 0, "secureNote": { "type": 0 }, "fields": [], "folderId": null })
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
/// without repeats inside the file; how many were skipped
pub fn without_duplicates(parsed: Parsed, existing: &[Value]) -> (Parsed, usize) {
    let mut seen: std::collections::HashSet<String> = existing.iter().map(fingerprint).collect();
    let mut out = Parsed { format: parsed.format, items: Vec::new(), skipped: parsed.skipped };
    let mut dups = 0;
    for e in parsed.items {
        if seen.insert(fingerprint(&e.record)) {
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
