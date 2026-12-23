//! Which boxes may collect this member's mail: every box of the account,
//! said to the mail service by this device (docs/design/email.md, Which boxes
//! collect). Each box is said with when it was added or removed, so the
//! service joins what different devices know and never brings a removed box
//! back.
use crate::mail::MailExt;
use commonty_app_device::device::Device;
use commonty_app_device::hooks::BoxSeen;
use commonty_mail_box::{Hold, MOST_LIST};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

// an unchanged list is said again this often, in case the service lost it
const AGAIN: u64 = 24 * 60 * 60;

pub fn name(d: &Device, boxes: &[BoxSeen]) {
    // a guest has no mail, and a build may not know the service
    if d.cfg.mail_url.is_none() || boxes.is_empty() || d.bound().is_some_and(|b| b.guest) {
        return;
    }
    if let Err(e) = say(d, boxes) {
        // said again at the next sync
        eprintln!("mail: the boxes that may collect, not said: {e}");
    }
}

fn say(d: &Device, boxes: &[BoxSeen]) -> Result<(), String> {
    let account = hex::encode(d.account_key()?);
    let entries: Vec<_> = boxes.iter().map(|b| json!({ "key": hex::encode(b.key), "at": b.at, "removed": b.removed })).collect();
    let digest = blake3::hash(json!(entries).to_string().as_bytes()).to_hex().to_string();
    let said = d.dir.join(format!("mail-boxes-{account}"));
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|t| t.as_secs()).unwrap_or(0);
    let last = std::fs::read_to_string(&said).unwrap_or_default();
    if last.split_once(' ').is_some_and(|(was, at)| was == digest && at.parse::<u64>().is_ok_and(|at| now < at.saturating_add(AGAIN))) {
        return Ok(());
    }
    let key = d.with_client(|c| Ok(c.device_key()))?;
    let answer = d.mail_hold(key)?.call("fetchers", json!({ "account": account, "boxes": entries }), MOST_LIST)?;
    if let commonty_mail_box::Answer::Json(a) = answer {
        if let Some(left @ 1..) = a["left"].as_u64() {
            eprintln!("mail: {left} box(es) past the most that may collect are not named");
        }
    }
    std::fs::write(&said, format!("{digest} {now}")).map_err(|e| e.to_string())
}
