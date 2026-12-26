//! Mail to people outside Commonty (docs/design/email.md, Sending to outside
//! addresses): the mail service gives it to a relay. Here: whether that can be
//! done, and how each stands
use crate::mail::{last_list, raw_of, MailExt};
use crate::{lists, send};
use commonty_accounts_core::log::Key;
use commonty_app_core::commands::{Outside, OutsideMail, Role};
use commonty_app_core::message;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_mail_box::{Answer, Hold, HttpHold};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The largest message a relay is given (workers/mail/outside.js)
pub(crate) const MOST: usize = 20 * 1024 * 1024;
/// Until the mail service says how many
const MOST_TO: usize = 5;
/// How long the mail service knows a mail that went
const KNOWN_FOR: u64 = 31 * 24 * 3600;
pub(crate) const STOPPED: &str = "Your mail to people outside is stopped, because too much of it came back or was reported. An admin can let it on again.";

// which of the account's sent messages the mail service knows under which ids:
// read once from each
#[derive(Default)]
struct Found(BTreeMap<String, Vec<(String, String)>>);

impl OfSitting for Found {
    const APP: &'static str = "mail";
}

// a mail service from before this knows no such question
fn asked(d: &Device, hold: &HttpHold) -> Result<Option<Value>, String> {
    let account = hex::encode(d.account_key()?);
    match hold.call("outside-state", json!({ "account": account }), 1 << 20) {
        Ok(Answer::Json(v)) => Ok(Some(v)),
        Ok(Answer::Bytes(_)) => Err("the mail service answered something else".into()),
        Err(e) if hold.unheard() => {
            eprintln!("mail: outside mail, no answer: {e}");
            Ok(None)
        }
        Err(e) => {
            eprintln!("mail: outside mail: {e}");
            Ok(Some(json!({ "on": false })))
        }
    }
}

/// An address as mail programs write it, no more than the mail service takes
pub(crate) fn address_ok(a: &str) -> bool {
    let Some((local, domain)) = a.rsplit_once('@') else { return false };
    let name = |l: &str| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let labels: Vec<&str> = domain.split('.').collect();
    a.len() <= 254
        && (1..=64).contains(&local.len())
        && !local.starts_with('.') && !local.ends_with('.') && !local.contains("..")
        && local.bytes().all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b))
        && labels.len() > 1 && labels.iter().all(|l| name(l))
        && labels.last().is_some_and(|l| l.len() > 1 && l.as_bytes()[0].is_ascii_lowercase())
}

/// Whether a mail can go to these addresses: why not, or false when the mail
/// service gives no answer now
pub(crate) fn may(d: &Device, hold: &HttpHold, out: &[(String, Role)]) -> Result<bool, String> {
    if let Some((wrong, _)) = out.iter().find(|(a, _)| !address_ok(a)) {
        return Err(format!("{wrong} is not an address"));
    }
    let Some(v) = asked(d, hold)? else { return Ok(false) };
    if v["on"] != true {
        let names = out.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
        return Err(format!("Mail can be sent to members only: {names} {} outside.", if out.len() > 1 { "are" } else { "is" }));
    }
    if !v["stopped"].is_null() {
        return Err(STOPPED.into());
    }
    let most = v["most"].as_u64().map_or(MOST_TO, |n| n as usize);
    if out.len() > most {
        return Err(format!("a mail goes to at most {most} people outside"));
    }
    Ok(true)
}

/// How mail to people outside stands, the newest first
pub(crate) fn standing(d: &Device, account: &Key) -> Result<Outside, String> {
    let key = d.with_client(|c| Ok(c.device_key()))?;
    let hold = d.mail_hold(key)?;
    let v = asked(d, &hold)?.ok_or("the mail service did not answer")?;
    let (index, _) = lists::here(d, &last_list(d, account))?;
    let all = index.all();
    let mut sent: Vec<_> = all.iter().filter(|e| e.sent && send::names(&e.to).any(send::is_outside)).collect();
    sent.sort_by_key(|e| std::cmp::Reverse(e.received));
    let known = !sent.is_empty();
    let states: BTreeMap<&str, &Value> = v["mails"].as_array().into_iter().flatten().filter_map(|m| Some((m["id"].as_str()?, m))).collect();
    let since = commonty_app_device::device::now().saturating_sub(KNOWN_FOR);
    let sitting = d.this_sitting().ok_or("locked")?;
    let mut mails = Vec::new();
    for e in sent.into_iter().filter(|e| e.received >= since && !states.is_empty()) {
        let ids = match sitting.memory(|f: &mut Found| f.0.get(&e.id).cloned()).ok_or("locked")? {
            Some(ids) => ids,
            None => match raw_of(d, e) {
                Ok(raw) => {
                    let ids = message::outside(&raw);
                    sitting.memory(|f: &mut Found| f.0.insert(e.id.clone(), ids.clone()));
                    ids
                }
                Err(why) => {
                    eprintln!("mail: how one stands is not known, it cannot be read: {why}");
                    continue;
                }
            },
        };
        for (id, to) in ids {
            // each went alone: its one address
            let Some(m) = states.get(id.as_str()) else { continue };
            let waits = matches!(m["state"].as_str(), Some("waiting" | "unsure"));
            mails.push(OutsideMail {
                entry: e.id.clone(),
                at: e.received,
                to,
                state: if waits { "waiting".into() } else { m["to"][0]["s"].as_str().unwrap_or("sent").into() },
                why: m["to"][0]["why"].as_str().map(message::plain),
                when: m["when"].as_u64().filter(|_| waits),
            });
        }
    }
    Ok(Outside { on: v["on"] == true, stopped: v["stopped"].as_str().map(String::from), most: v["most"].as_u64().map_or(MOST_TO, |n| n as usize), known, mails })
}

/// What an answer to a message names; none where it cannot be read now: the
/// answer goes all the same
pub(crate) fn after(d: &Device, id: &str) -> Vec<String> {
    let read = || -> Result<Vec<u8>, String> {
        let (index, _) = lists::here(d, &last_list(d, &d.account_key()?))?;
        let all = index.all();
        raw_of(d, all.iter().find(|e| e.id == id).ok_or("no such message")?)
    };
    read().map(|raw| message::after(&raw)).unwrap_or_else(|e| {
        eprintln!("mail: what an answer answers is not read: {e}");
        vec![]
    })
}

#[cfg(test)]
mod tests {
    use super::address_ok;

    #[test]
    fn addresses_as_the_mail_service_takes_them() {
        for a in ["dan@example.net", "o.b+tag@mail.example.co.uk", "a'b@x-y.org"] {
            assert!(address_ok(a), "{a}");
        }
        for a in ["dan", "@example.net", "dan@example", ".a@example.net", "a..b@example.net", "a b@example.net", "a@exa_mple.net", "a@example.net.", "a>@example.net", "dan@-x.net", "dan@x.1a", "caf\u{e9}@example.net"] {
            assert!(!address_ok(a), "{a}");
        }
    }
}
