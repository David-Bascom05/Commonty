//! The inbox (docs/design/email.md, Reading; docs/internal/mail.md, The
//! app). Unlocked, the device takes in what the boxes keep for it
//! (`mail/<id>.<length>` in its storage space, sealed), opens each with the
//! generation it names, keeps the message as a file of its own and an entry
//! in the index (`mail/index.json`, sealed and synced like any file), then
//! deletes the box's copy. Member mail is believed by the sender's device
//! signature, outside mail by the mail Worker's; anything else is unverified.
//! The spam filter (`mail/filter.json`) learns only from the member's marks.
//! Search runs here, on the summaries and on the messages themselves.
use crate::device::Device;
use commonty_accounts_core::log::Key;
use commonty_accounts_core::signin::{self as rules, DEVICE};
use commonty_app_core::commands::{Alias, Mail, MailEntry, MailFilter, MailList, MailMessage};
use commonty_app_core::spam;
use commonty_mail::index::{Entry, Filter, Index};
use commonty_mail::keys::{mail_public, secret_for};
use commonty_mail::member::seal_for_member;
use commonty_mail::open::{open_mail, Me, Origin};
use commonty_mail::sealed::Sealed;
use commonty_mail::summary::{Summary, NO_REPLY};
use commonty_mail_box::{signed, Answer, Hold, HttpHold};
use commonty_storage::client::Client;
use commonty_storage::keys::{DeviceKey, KeySigner};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub const INDEX: &str = "mail/index.json";
pub const FILTER: &str = "mail/filter.json";

// where a message is kept: named by its id and the hash of what was opened,
// so nothing reusing an id ever stands in for a message already taken in
fn message_file(e: &Entry) -> String {
    format!("mail/{}.{}.eml", e.id, e.hash)
}

/// what the mail Worker's signed requests are signed with: this device's key
struct Signer(Arc<dyn DeviceKey>);

impl KeySigner for Signer {
    fn public(&self) -> Key {
        self.0.public()
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.0.sign(message)
    }
}

fn index_of(c: &Client) -> Index {
    c.get(INDEX)
        .ok()
        .and_then(|b| Index::decode(&b))
        .unwrap_or_default()
}

fn filter_of(c: &Client) -> spam::Filter {
    c.get(FILTER).map(|b| spam::Filter::decode(&b)).unwrap_or_default()
}

/// the message's text: what follows its headers
fn body_of(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    match text.find("\r\n\r\n").map(|i| i + 4).or_else(|| text.find("\n\n").map(|i| i + 2)) {
        Some(at) => text[at..].to_string(),
        None => text.into_owned(),
    }
}

fn view(e: &Entry) -> MailEntry {
    let label = if e.member {
        String::new()
    } else if !e.unverified && e.checks.dmarc == "pass" {
        "verified".into()
    } else {
        "unverified".into()
    };
    MailEntry {
        id: e.id.clone(),
        from: e.from.clone(),
        from_address: e.from_address.clone(),
        to: e.to.clone(),
        subject: e.subject.clone(),
        date: e.date.clone(),
        received: e.received,
        size: e.size,
        member: e.member,
        label,
        read: e.read,
        spam: e.spam == Some(true),
        labels: e.labels.clone(),
        can_reply: e.member,
    }
}

impl Device {
    fn mail_hold(&self, key: Arc<dyn DeviceKey>) -> Result<HttpHold, String> {
        let url = self
            .cfg
            .mail_url
            .as_deref()
            .ok_or("this build of the app does not know the mail service")?;
        Ok(HttpHold::new(url, Box::new(Signer(key))))
    }

    fn account_key(&self) -> Result<Key, String> {
        self.bound()
            .filter(|b| !b.joining)
            .and_then(|b| b.key())
            .ok_or_else(|| "this device is not signed in to an account".into())
    }

    /// The account's mail key, published for the mail Worker's names table
    /// when the generation moved (at unlock, after a revoke)
    pub(crate) fn publish_mail_key(&self, c: &Client) {
        let Ok(account) = self.account_key() else {
            return;
        };
        let (gen, keys) = c.ring().current();
        let Ok(public) = mail_public(keys) else {
            return;
        };
        let me = c.device_key();
        let r = self
            .users()
            .and_then(|u| u.publish_mail_key(&account, &crate::signin::Speak(me.as_ref()), gen, &public));
        if let Err(e) = r {
            eprintln!("the mail key, not published: {e}");
        }
    }

    fn addresses(&self, account: &Key, key: &Arc<dyn DeviceKey>) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(st) = self.seen.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if let Some(i) = commonty_accounts_core::log::account_of(&st.names.accounts, account) {
                let a = &st.names.accounts[i];
                out.push(String::from_utf8_lossy(a.name.bytes()).into_owned());
                out.extend(a.old.iter().map(|n| String::from_utf8_lossy(n.bytes()).into_owned()));
            }
        }
        if let Ok(aliases) = self.aliases(account, key) {
            out.extend(aliases.into_iter().map(|a| a.name));
        }
        out
    }

    fn aliases(&self, account: &Key, key: &Arc<dyn DeviceKey>) -> Result<Vec<Alias>, String> {
        let hold = self.mail_hold(key.clone())?;
        match hold.call("aliases", json!({ "account": hex::encode(account) }), 1 << 20)? {
            Answer::Json(v) => Ok(v
                .as_array()
                .or_else(|| v["aliases"].as_array())
                .map(|a| a.iter().filter_map(|x| serde_json::from_value(x.clone()).ok()).collect())
                .unwrap_or_default()),
            Answer::Bytes(_) => Err("the mail service answered something else".into()),
        }
    }

    /// what the boxes keep for this account, taken in; how many
    pub(crate) fn take_in_mail(&self) -> Result<usize, String> {
        let account = self.account_key()?;
        let st = self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let addresses = self.addresses(&account, &key);
        let hold_keys = self.cfg.mail_keys.clone();
        let devices_of = |a: &Key| -> Vec<Key> {
            st.as_ref()
                .and_then(|st| rules::find(&st.signin, a).map(|i| (st, i)))
                .map(|(st, i)| {
                    st.signin.accounts[i]
                        .ways
                        .iter()
                        .filter(|w| w.kind == DEVICE)
                        .map(|w| w.key)
                        .collect()
                })
                .unwrap_or_default()
        };
        let username_of = |a: &Key| st.as_ref().and_then(|st| st.username(a));
        self.with_client_mut(|c| {
            let mut index = index_of(c);
            let filter = filter_of(c);
            let mut taken = Vec::new();
            for b in c.cat.boxes.clone() {
                let Some(store) = c.store(b.place).cloned() else {
                    continue;
                };
                let Ok(names) = store.list("mail/") else {
                    continue;
                };
                for name in names {
                    let Ok(bytes) = store.get(&name) else { continue };
                    let Ok(sealed) = Sealed::decode(&bytes) else { continue };
                    let gen = sealed.head.gen;
                    let (Some(secret), Ok(gk)) = (secret_for(c.ring(), gen), c.ring().gen(gen)) else {
                        continue;
                    };
                    let Ok(public) = mail_public(gk) else { continue };
                    let me = Me {
                        public,
                        addresses: &addresses,
                        hold_keys: &hold_keys,
                    };
                    // an id already taken in: the box's copy is a duplicate
                    // (or an attempt to replace it) and is dropped unread
                    let id = commonty_mail::member::hex(&sealed.head.id);
                    if index.entries.iter().any(|e| e.id == id) {
                        taken.push((store.clone(), name));
                        continue;
                    }
                    let Ok(opened) = open_mail(&secret, &sealed, &me, devices_of) else {
                        continue;
                    };
                    let username = match opened.origin {
                        Origin::Member(a) => username_of(&a),
                        _ => None,
                    };
                    let mut entry = Entry::new(&opened, username.as_deref());
                    let text = format!("{} {} {}", entry.from, entry.subject, body_of(&opened.raw));
                    if !entry.member && filter.is_spam(&text) {
                        entry.spam = Some(true);
                        entry.labels.push("filtered".into());
                    }
                    c.put(&message_file(&entry), &opened.raw).map_err(|e| e.to_string())?;
                    index.add(entry);
                    taken.push((store.clone(), name));
                }
            }
            if taken.is_empty() {
                return Ok(0);
            }
            c.put(INDEX, &index.encode()).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())?;
            // kept here first, then the box's copy goes
            for (store, name) in &taken {
                let _ = store.delete(name);
            }
            Ok(taken.len())
        })
    }

    pub fn mail(&self, op: &Mail) -> Result<Value, String> {
        let account = self.account_key()?;
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let v = match op {
            Mail::List { filter } => {
                if let Err(e) = self.take_in_mail() {
                    eprintln!("mail, not taken in: {e}");
                }
                let list = self.list_mail(filter)?;
                let addresses = self.addresses(&account, &key);
                json!(MailList {
                    unread: list.1,
                    entries: list.0,
                    addresses,
                })
            }
            Mail::Open { id } => {
                let m = self.with_client_mut(|c| {
                    let mut index = index_of(c);
                    let e = index.get_mut(id).ok_or("no such message")?;
                    let raw = c.get(&message_file(e)).map_err(|e| e.to_string())?;
                    if blake3::hash(&raw).to_hex().as_str() != e.hash {
                        return Err("that message was changed since it was taken in".to_string());
                    }
                    let first = !e.read;
                    e.read = true;
                    let entry = view(e);
                    if first {
                        c.put(INDEX, &index.encode()).map_err(|e| e.to_string())?;
                        c.save().map_err(|e| e.to_string())?;
                    }
                    Ok(MailMessage {
                        no_reply: (!entry.can_reply).then(|| NO_REPLY.to_string()),
                        entry,
                        text: body_of(&raw),
                    })
                })?;
                json!(m)
            }
            Mail::Mark { id, read, spam } => {
                self.with_client_mut(|c| {
                    let mut index = index_of(c);
                    let mut filter = filter_of(c);
                    let file = index.entries.iter().find(|e| &e.id == id).map(message_file);
                    let raw = file.and_then(|f| c.get(&f).ok()).unwrap_or_default();
                    let e = index.get_mut(id).ok_or("no such message")?;
                    if let Some(r) = read {
                        e.read = *r;
                    }
                    if let Some(s) = spam {
                        let text = format!("{} {} {}", e.from, e.subject, body_of(&raw));
                        // a mark the member made before is moved, not counted twice
                        match e.spam {
                            Some(was) if was != *s && !e.labels.iter().any(|l| l == "filtered") => {
                                filter.retrain(&text, *s)
                            }
                            Some(was) if was == *s => {}
                            _ => filter.train(&text, *s),
                        }
                        e.spam = Some(*s);
                        e.labels.retain(|l| l != "filtered");
                        c.put(FILTER, &filter.encode()).map_err(|e| e.to_string())?;
                    }
                    c.put(INDEX, &index.encode()).map_err(|e| e.to_string())?;
                    c.save().map_err(|e| e.to_string())
                })?;
                json!({ "ok": true })
            }
            Mail::Label { id, label, on } => {
                let label = label.trim();
                if label.is_empty() || label.len() > 40 || label.chars().any(char::is_control) {
                    return Err("a label is 1 to 40 characters".into());
                }
                self.with_client_mut(|c| {
                    let mut index = index_of(c);
                    let e = index.get_mut(id).ok_or("no such message")?;
                    e.labels.retain(|l| l != label);
                    if *on {
                        e.labels.push(label.to_string());
                    }
                    c.put(INDEX, &index.encode()).map_err(|e| e.to_string())?;
                    c.save().map_err(|e| e.to_string())
                })?;
                json!({ "ok": true })
            }
            Mail::Send { to, subject, body, confirm } => {
                match self.send_member_mail(&account, key, to, subject, body, confirm.as_deref())? {
                    None => json!({ "ok": true }),
                    Some(who) => json!({ "ok": false, "aliasOf": who }),
                }
            }
            Mail::Aliases => json!(self.aliases(&account, &key)?),
            Mail::MakeAlias { name } => self.alias_call(key, "alias-make", json!({ "account": hex::encode(account), "name": name }))?,
            Mail::SwitchAlias { name, on } => {
                self.alias_call(key, "alias-switch", json!({ "account": hex::encode(account), "name": name, "on": on }))?
            }
        };
        Ok(v)
    }

    fn alias_call(&self, key: Arc<dyn DeviceKey>, op: &str, fields: Value) -> Result<Value, String> {
        match self.mail_hold(key)?.call(op, fields, 1 << 16) {
            Ok(Answer::Json(v)) => Ok(v),
            Ok(Answer::Bytes(_)) => Err("the mail service answered something else".into()),
            // the rule's name, as the mail service refused it
            Err(e) => Err(e
                .rsplit(": ")
                .next()
                .map(|r| match r {
                    "TooManyToday" => "at most 10 new aliases a day".to_string(),
                    "TooMany" => "at most 100 aliases".to_string(),
                    "Taken" => "that alias is taken".to_string(),
                    "NotAnAlias" => "an alias holds a dot, as shop.x7f2".to_string(),
                    other => other.to_string(),
                })
                .unwrap_or(e)),
        }
    }

    fn list_mail(&self, f: &MailFilter) -> Result<(Vec<MailEntry>, usize), String> {
        self.with_client(|c| {
            let index = index_of(c);
            let filter = Filter {
                unread: f.unread,
                members_only: f.members_only,
                label: f.label.clone(),
                to: f.to.clone(),
                spam: f.spam,
                text: None,
            };
            let text = f.text.as_ref().map(|t| t.to_lowercase()).filter(|t| !t.is_empty());
            let entries = index
                .list(&filter)
                .into_iter()
                .filter(|e| match &text {
                    None => true,
                    Some(t) => {
                        e.subject.to_lowercase().contains(t)
                            || e.from.to_lowercase().contains(t)
                            || e.from_address.to_lowercase().contains(t)
                            || c.get(&message_file(e))
                                .map(|raw| body_of(&raw).to_lowercase().contains(t))
                                .unwrap_or(false)
                    }
                })
                .map(view)
                .collect();
            Ok((entries, index.unread()))
        })
    }

    // Mail to a member: their mail key looked up, the message sealed to it
    // here and signed by this device, handed to their hold
    fn send_member_mail(
        &self,
        account: &Key,
        key: Arc<dyn DeviceKey>,
        to: &str,
        subject: &str,
        body: &str,
        confirm: Option<&str>,
    ) -> Result<Option<String>, String> {
        let to = to.trim().to_lowercase();
        let domain = format!("@{}", self.cfg.domain);
        let address = to.strip_suffix(&domain).unwrap_or(&to).to_string();
        if subject.chars().any(char::is_control) || subject.len() > 300 {
            return Err("the subject is one line".into());
        }
        // The recipient's account from this device's own checked users log
        // (an alias, which only the mail Worker knows, must name an account
        // the log has), and its mail key as one of its devices signed it.
        // The mail Worker's lookup only routes; it never picks the key.
        let hold = self.mail_hold(key.clone())?;
        let found = match hold.call("lookup", json!({ "address": address }), 1 << 16)? {
            Answer::Json(v) => v,
            Answer::Bytes(_) => return Err("the mail service answered something else".into()),
        };
        let users = self.users()?;
        let st = self.fresh_state()?;
        let routed = commonty_accounts::users::hex32(found["account"].as_str().unwrap_or_default()).ok();
        let to_account = if address.contains('.') {
            routed.filter(|a| commonty_accounts_core::log::account_of(&st.names.accounts, a).is_some())
        } else {
            let named = st.account_named(&address);
            if routed.is_some() && routed != named {
                return Err("the mail service routes that name to another account: not sent".into());
            }
            named
        }
        .ok_or_else(|| format!("{to} is not a member"))?;
        // An alias's owner only the mail service knows: the person confirms
        // the username it reaches before anything is sealed
        if address.contains('.') {
            let who = st.username(&to_account).unwrap_or_default();
            if confirm != Some(who.as_str()) {
                return Ok(Some(who));
            }
        }
        self.load_seen_keys(&users);
        let verified = users.verified_mail_key(&st, &to_account);
        self.save_seen_keys(&users);
        let (gen, recipient) = verified?;
        if !found["mail"].is_null() && found["mail"]["key"].as_str() != Some(hex::encode(recipient).as_str()) {
            return Err("the mail service holds another key for that member: not sent".into());
        }
        let me = self
            .bound()
            .map(|b| b.username)
            .unwrap_or_default();
        let date = crate::device::now();
        let raw = format!(
            "From: {me}{domain}\r\nTo: {address}{domain}\r\nSubject: {subject}\r\nDate: {date}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}"
        );
        let summary = Summary {
            to: address.clone(),
            subject: subject.to_string(),
            date: date.to_string(),
            received: date,
            ..Summary::default()
        };
        let signer = Signer(key.clone());
        let sealed = seal_for_member(&recipient, gen, account, &signer, summary, raw.as_bytes())
            .map_err(|e| format!("{e:?}"))?;
        let bytes = sealed.encode();
        let request = signed(
            &signer,
            "deliver",
            json!({ "to": address, "sha256": hex::encode(Sha256::digest(&bytes)) }),
        )?;
        let url = self.cfg.mail_url.as_deref().unwrap_or_default();
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let mut a = agent
            .post(&format!("{}/mail/deliver", url.trim_end_matches('/')))
            .header("x-commonty-signed", &request)
            .header("content-type", "application/octet-stream")
            .send(&bytes[..])
            .map_err(|e| format!("the mail service: {e}"))?;
        if a.status().as_u16() != 200 {
            return Err(format!(
                "the mail service refused it: {}",
                a.body_mut().read_to_string().unwrap_or_default()
            ));
        }
        Ok(None)
    }

    // the newest member mail keys seen, kept in the app's data folder
    fn load_seen_keys(&self, users: &crate::signin::Users) {
        let Ok(b) = std::fs::read(self.dir.join("mail-keys-seen.json")) else {
            return;
        };
        let v: Vec<(String, u64, u64)> = serde_json::from_slice(&b).unwrap_or_default();
        let seen: Vec<(Key, u64, u64)> = v
            .into_iter()
            .filter_map(|(k, s, g)| commonty_accounts::users::hex32(&k).ok().map(|k| (k, s, g)))
            .collect();
        users.remember_mail_keys(&seen);
    }

    fn save_seen_keys(&self, users: &crate::signin::Users) {
        let v: Vec<(String, u64, u64)> = users
            .mail_keys_seen()
            .into_iter()
            .map(|(k, s, g)| (hex::encode(k), s, g))
            .collect();
        let _ = std::fs::write(self.dir.join("mail-keys-seen.json"), serde_json::to_vec(&v).unwrap_or_default());
    }
}
