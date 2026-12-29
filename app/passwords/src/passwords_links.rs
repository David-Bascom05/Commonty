//! What a link to an entry gives the one person who opens it (links.md,
//! Passwords): its name, user name, password and websites, or a secure note's
//! text. The rest stays here: the key to one-time codes and passkeys, which
//! sign in as the member for good, the notes, the hidden fields, the files and
//! the older passwords.
use crate::passwords::PasswordsExt;
use commonty_app_device::device::Device;
use commonty_app_device::links::{From, Want, WHOLE};
use serde_json::{json, Value};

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
    Ok(commonty_passwords::fit::asks(&entry(device, from)?))
}

/// `from`: `item/<id>`, one, while Passwords is open.
pub(crate) fn linked(device: &Device, from: &[String]) -> Result<(String, Vec<Want>), String> {
    let item = &entry(device, from)?;
    let title = item["name"].as_str().unwrap_or_default().to_string();
    let rows = if item["deletedDate"].is_string() { Vec::new() } else { rows(item)? };
    if rows.is_empty() {
        return Ok((title, Vec::new()));
    }
    let drawn = serde_json::to_vec(&rows).map_err(|e| e.to_string())?;
    let text: String = rows.iter().map(|r| format!("{}: {}\n", r["label"].as_str().unwrap_or_default(), r["value"].as_str().unwrap_or_default())).collect();
    let version = blake3::hash(&[&drawn[..], title.as_bytes()].concat()).to_hex().to_string();
    let name = format!("{}.txt", title.replace(['/', '\\'], "_"));
    let size = text.len() as u64;
    let made = move |_: &Device| Ok(vec![(WHOLE.to_string(), text.clone().into_bytes()), (ROWS.to_string(), drawn.clone())]);
    Ok((title, vec![Want { name, version, thing: None, size, about: Value::Null, from: From::Made(Box::new(made)) }]))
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
