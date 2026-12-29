//! What a link to an entry gives the one person who opens it (links.md,
//! Passwords): its name, user name, password and websites, or a secure note's
//! text. The rest stays here: the key to one-time codes and passkeys, which
//! sign in as the member for good, the notes, the hidden fields, the files and
//! the older passwords. And the links of Sends (passwords.md, Sends), which
//! Passwords looks after itself: `send/<id>`.
use crate::passwords::{send_given, PasswordsExt, PwHost};
use commonty_app_device::device::Device;
use commonty_app_device::links::{From, Want, WHOLE};
use commonty_passwords::sends::{Given, Links, Stands};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const APP: &str = "passwords";
const SEND: &str = "send/";

/// The page's name for the rows it draws, beside `whole`, the same as text.
const ROWS: &str = "rows";

fn entry(device: &Device, from: &[String]) -> Result<Value, String> {
    let [one] = from else { return Err("say which entry".into()) };
    let id = one.strip_prefix("item/").ok_or("say which entry")?;
    let all = device.passwords(&json!({ "do": "items" }))?;
    // an entry someone else shared is theirs to give on
    Ok(all["items"].as_array().into_iter().flatten().find(|r| r["id"] == id && r["editable"] == true).ok_or("this entry is not here")?.clone())
}

/// One that is filled outside the app only after the PIN is given outside it
/// by a link only so, too.
pub(crate) fn asks(device: &Device, from: &[String]) -> Result<bool, String> {
    if from.iter().any(|f| f.starts_with(SEND)) {
        return Err("a Send has its link already".into());
    }
    Ok(commonty_passwords::fit::asks(&entry(device, from)?))
}

/// `from`: `item/<id>` or `send/<id>`, one, while Passwords is open.
pub(crate) fn linked(device: &Device, from: &[String]) -> Result<(String, Vec<Want>), String> {
    if let [one] = from {
        if let Some(id) = one.strip_prefix(SEND) {
            return sent(device, id);
        }
    }
    let item = &entry(device, from)?;
    let title = item["name"].as_str().unwrap_or_default().to_string();
    let rows = if item["deletedDate"].is_string() { Vec::new() } else { rows(item)? };
    if rows.is_empty() {
        return Ok((title, Vec::new()));
    }
    let drawn = serde_json::to_vec(&rows).map_err(|e| e.to_string())?;
    let text: String = rows.iter().map(|r| format!("{}: {}\n", r["label"].as_str().unwrap_or_default(), r["value"].as_str().unwrap_or_default())).collect();
    let version = blake3::hash(&[&drawn[..], title.as_bytes()].concat()).to_hex().to_string();
    let one = words(&title, version, text, drawn);
    Ok((title, vec![one]))
}

/// Rows, and the same as a text file.
fn words(title: &str, version: String, text: String, drawn: Vec<u8>) -> Want {
    let name = format!("{}.txt", title.replace(['/', '\\'], "_"));
    let size = text.len() as u64;
    let made = move |_: &Device| Ok(vec![(WHOLE.to_string(), text.clone().into_bytes()), (ROWS.to_string(), drawn.clone())]);
    Want { name, version, thing: None, size, about: Value::Null, from: From::Made(Box::new(made)) }
}

/// A Send: its text or its file under its name, and never its notes.
fn sent(device: &Device, id: &str) -> Result<(String, Vec<Want>), String> {
    let Some((title, given)) = send_given(&device.dir, id)? else { return Ok((String::new(), Vec::new())) };
    let version = |what: &[u8]| blake3::hash(&[SEND.as_bytes(), id.as_bytes(), b"\0", title.as_bytes(), b"\0", what].concat()).to_hex().to_string();
    let one = match given {
        Given::Text(text, hidden) => {
            let drawn = serde_json::to_vec(&json!([{ "label": "Text", "value": text, "secret": hidden }])).map_err(|e| e.to_string())?;
            words(&title, version(&drawn), text, drawn)
        }
        Given::File(name, bytes) => {
            let id = id.to_string();
            // read again as it is sent: a file is not held in memory till then
            let made = move |d: &Device| match send_given(&d.dir, &id)? {
                Some((_, Given::File(_, bytes))) => Ok(vec![(WHOLE.to_string(), bytes.to_vec())]),
                _ => Err("it is not there any more".into()),
            };
            Want { version: version(blake3::hash(&bytes).as_bytes()), name, thing: None, size: bytes.len() as u64, about: Value::Null, from: From::Made(Box::new(made)) }
        }
    };
    Ok((title, vec![one]))
}

/// The Sends whose link still opens, also while the link page is not there.
pub(crate) fn sends_open(d: &Device) -> Result<BTreeSet<String>, String> {
    Ok(d.links_kept(APP)?.into_iter().filter_map(|k| k.from.strip_prefix(SEND).map(str::to_string)).collect())
}

/// The Sends' links, for the Passwords server.
pub(crate) struct Sends(pub(crate) PwHost);

impl Sends {
    fn on<R>(&self, f: impl FnOnce(&Device) -> Result<R, String>) -> Result<R, String> {
        self.0.with(f).ok_or("Commonty is closed")?
    }
}

impl Links for Sends {
    fn put(&self, send: &str, until: i64, opens: Option<u32>, password: Option<&str>) -> Result<(), String> {
        let until = u64::try_from(until / 1000).map_err(|e| e.to_string())?;
        self.on(|d| d.link_keep(APP, &format!("{SEND}{send}"), until, opens.unwrap_or(0), password))
    }
    fn end(&self, send: &str) -> Result<(), String> {
        self.on(|d| d.link_let_go(APP, &format!("{SEND}{send}")))
    }
    fn all(&self) -> Result<BTreeMap<String, Stands>, String> {
        let all = self.on(|d| d.links_kept(APP))?;
        Ok(all.into_iter().filter_map(|k| Some((k.from.strip_prefix(SEND)?.to_string(), Stands { link: k.id, address: k.address, until: i64::try_from(k.until).ok()? * 1000, password: k.password }))).collect())
    }
    fn made(&self, send: &str) {
        self.0.send_made(send);
    }
}

fn rows(item: &Value) -> Result<Vec<Value>, String> {
    let row = |label: &str, value: &Value, secret: bool| value.as_str().filter(|v| !v.is_empty()).map(|v| json!({ "label": label, "value": v, "secret": secret }));
    let login = &item["login"];
    match item["type"].as_u64() {
        Some(1) => {
            let sites = login["uris"].as_array().into_iter().flatten().filter_map(|u| row("Website", &u["uri"], false));
            Ok([row("Username", &login["username"], false), row("Password", &login["password"], true)].into_iter().flatten().chain(sites).collect())
        }
        Some(2) => Ok(row("Note", &item["notes"], false).into_iter().collect()),
        _ => Err("Only logins and secure notes can be sent".into()),
    }
}
