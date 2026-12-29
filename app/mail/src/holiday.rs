//! The holiday notice (docs/design/email.md, Holiday notice). The mail service
//! answers with it, every device of the person's being off: so it has the
//! notice in words, and no mail. What it should say is in a synced file here,
//! and each device tells the service the newest it knows. A member's own app
//! puts the notice they are answered with into their inbox, once it is sure
//! that a device of whoever is away signed it.
use crate::mail::{devices_in, MailExt, Signer};
use crate::{records, send};
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::service::State;
use commonty_app_core::commands::{MailHoliday, People};
use commonty_app_core::message::{self, Called};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_mail::index::Entry;
use commonty_mail_box::{Answer, Hold};
use commonty_storage::keys::KeySigner;
use commonty_storage::merged::Mergeable;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const HOLIDAY: &str = commonty_app_device::reads::MAIL_HOLIDAY;

const LONGEST: usize = 2000;
const YEAR: u64 = 366 * 86400;
/// a notice that ended so long ago is not one somebody is away with
const ENDED: u64 = 86400;

/// What the mail service is given to read: in this order, for it is signed
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Notice {
    text: String,
    from: u64,
    until: u64,
    /// people outside Commonty too
    outside: bool,
}

/// `at`: when it was written or ended, in seconds. The words stay for the next time
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Holiday {
    at: u64,
    on: bool,
    notice: Notice,
}

impl Mergeable for Holiday {
    fn decode(b: &[u8]) -> Option<Holiday> {
        serde_json::from_slice(b).ok()
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    // of two the later, whole: as the mail service takes them
    fn merge(_: Option<&Holiday>, a: &Holiday, b: &Holiday) -> Holiday {
        a.max(b).clone()
    }
}

/// What the mail service was last told in this sitting, and what it can do:
/// `able` once it said so
#[derive(Default)]
struct Told {
    at: u64,
    able: Option<bool>,
    outside: bool,
}

impl OfSitting for Told {
    const APP: &'static str = "mail";
}

fn signed_words(account: &str, notice: &str) -> Vec<u8> {
    format!("commonty mail away v1\n{account}\n{notice}").into_bytes()
}

/// As this device has it, waiting for nothing
pub(crate) fn shown(d: &Device) -> MailHoliday {
    let h = records::here::<Holiday>(d, HOLIDAY);
    let (told, able, outside) = d.this_sitting().and_then(|s| s.memory(|t: &mut Told| (t.at, t.able, t.outside))).unwrap_or_default();
    MailHoliday {
        on: h.on && h.notice.until > records::now(),
        text: h.notice.text.clone(),
        from: h.notice.from,
        until: h.notice.until,
        outside: h.notice.outside,
        told: told == h.at,
        able,
        outside_able: outside,
    }
}

pub(crate) fn save(d: &Device, text: &str, from: u64, until: u64, outside: bool) -> Result<(), String> {
    let text = text.trim().replace("\r\n", "\n");
    if text.is_empty() || text.chars().count() > LONGEST || text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err(format!("a holiday notice is plain text of 1 to {LONGEST} characters"));
    }
    if until <= from.max(records::now()) || until - from > YEAR {
        return Err("a holiday notice ends after it begins, within a year".into());
    }
    change(d, |h| (h.on, h.notice) = (true, Notice { text, from, until, outside }))
}

pub(crate) fn end(d: &Device) -> Result<(), String> {
    change(d, |h| h.on = false)
}

fn change(d: &Device, f: impl FnOnce(&mut Holiday)) -> Result<(), String> {
    records::update_seen(d, HOLIDAY, |was: Option<&Holiday>, read| {
        let mut now = was.cloned().unwrap_or_default();
        f(&mut now);
        // (not read, there are no words here to keep: ended without them)
        if !read && !now.on && now.notice == Notice::default() {
            return Err(records::UNREAD.into());
        }
        now.at = records::now().max(now.at + 1);
        Ok(Some(now))
    })?;
    look(d);
    Ok(())
}

/// Tells the mail service behind the window, if it has not heard the newest
pub(crate) fn look(d: &Device) {
    if d.cfg.mail_url.is_none() || d.bound().is_some_and(|b| b.guest) {
        return;
    }
    let at = records::here::<Holiday>(d, HOLIDAY).at;
    if d.this_sitting().and_then(|s| s.memory(|t: &mut Told| t.at)) == Some(at) {
        return;
    }
    d.behind("mail", |s| {
        if let Err(e) = tell(s.device()) {
            eprintln!("mail: the holiday notice is told later: {e}");
        }
    });
}

/// Asked of the mail service: what it can do, and it has the newest after it
pub(crate) fn tell(d: &Device) -> Result<(), String> {
    let account = hex::encode(d.account_key()?);
    let key = d.with_client(|c| Ok(c.device_key()))?;
    let h = records::here::<Holiday>(d, HOLIDAY);
    let mut fields = json!({ "account": account });
    if h.at > 0 {
        fields["made"] = json!(h.at);
        fields["notice"] = Value::Null;
        if h.on {
            let notice = serde_json::to_string(&h.notice).map_err(|e| e.to_string())?;
            fields["sig"] = json!(hex::encode(Signer(key.clone()).sign(&signed_words(&account, &notice))));
            fields["notice"] = json!(notice);
        }
    }
    let sitting = d.this_sitting().ok_or("locked")?;
    let hold = d.mail_hold(key)?;
    let (able, outside) = match hold.call("away", fields, 1 << 16) {
        Ok(Answer::Json(v)) => (true, v["outside"] == true),
        Ok(Answer::Bytes(_)) => return Err("the mail service answered something else".into()),
        // a mail service from before this
        Err(e) if !hold.unheard() && e.contains("no such path") => (false, false),
        Err(e) => return Err(e),
    };
    sitting.memory(|t: &mut Told| *t = Told { at: h.at, able: Some(able), outside });
    Ok(())
}

/// What a member's notice came as, beside the mail service's word that it has
/// a mail: into the inbox, as mail from them that answers it. The service only
/// passes it on, so one that no device of theirs signed is dropped
pub(crate) fn came(d: &Device, st: &State, me: &Key, (account, name): (&Key, &str), (subject, after): (&str, &str), away: &Value) -> Result<(), String> {
    let word = |k: &str| away[k].as_str().ok_or("not a notice");
    let (notice, key) = (word("notice")?, commonty_accounts::users::hex32(word("key")?).map_err(|_| "not a key")?);
    let sig: [u8; 64] = hex::decode(word("sig")?).ok().and_then(|s| s.try_into().ok()).ok_or("not a signature")?;
    if !devices_in(Some(st), account).contains(&key) || !commonty_storage::keys::verify(&key, &signed_words(&hex::encode(account), notice), &sig) {
        return Err("no device of theirs signed it".into());
    }
    let n: Notice = serde_json::from_str(notice).map_err(|e| e.to_string())?;
    let now = commonty_app_device::device::now();
    if n.text.chars().count() > LONGEST || n.until + ENDED < now || n.from > now + ENDED {
        return Err("not one of now".into());
    }
    let to = d.bound().map(|b| b.username).unwrap_or_default();
    let subject: String = format!("Away: {subject}").chars().take(200).collect();
    let id = blake3::derive_key("commonty mail 2026-12-29 the id of a holiday notice", format!("{notice}\n{after}").as_bytes());
    let id = hex::encode(&id[..16]);
    let called = Called { id: format!("{id}{}", message::WRITTEN_HERE), after: vec![after.into()], ..Called::default() };
    let people = People { to: vec![send::full(d, &to)], ..People::default() };
    let raw = message::compose(&send::full(d, name), &people, &subject, now, &n.text, &[], &[], &called)?;
    let entry = Entry {
        id,
        received: now,
        from: name.into(),
        from_address: String::new(),
        to,
        subject,
        date: now.to_string(),
        size: raw.len() as u64,
        checks: Default::default(),
        member: true,
        unverified: false,
        read: false,
        spam: None,
        labels: vec![],
        hash: blake3::hash(&raw).to_hex().to_string(),
        sent: false,
        attachments: 0,
    };
    send::file(d, me, entry, &raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_later_of_two_stands_whole() {
        let of = |at, on, text: &str| Holiday { at, on, notice: Notice { text: text.into(), from: 1, until: 9, outside: false } };
        let (a, b) = (of(5, true, "one"), of(6, false, "two"));
        assert_eq!((Holiday::merge(None, &a, &b), Holiday::merge(Some(&a), &b, &a)), (b.clone(), b));
    }
}
