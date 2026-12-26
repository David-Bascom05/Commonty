//! The inbox (docs/design/email.md, Reading; docs/internal/mail.md, The
//! app). Unlocked, the device takes in what the boxes keep for it
//! (`mail/<id>.<length>` in its storage space, sealed), opens each with the
//! generation it names, keeps the message as a file of its own and an entry
//! in the index (`mail/index.json`, sealed and synced like any file), then
//! deletes the box's copy. Member mail is believed by the sender's device
//! signature, outside mail by the mail Worker's; anything else is unverified.
//! The spam filter (`mail/filter.json`) learns only from the member's marks.
//! Both files are written by every device: each read takes every version of
//! them merged (`commonty_storage::merged`), and one that cannot be read is
//! left as it is, never taken as empty: the screen then shows this device's
//! last good copy of the list (`lists`).
//! Search runs here, on the summaries and on the messages' decoded text.
//! Messages are read here too (`commonty_app_core::message`): the window
//! gets text, HTML cleaned for its sandboxed frame, the links and the
//! attachments listed; saving an attachment and opening a link happen here,
//! after the person asks. Member mail sent from here is kept as a copy
//! sealed to the account's own mail key, taken in like any message, as sent.
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::trust;
use commonty_accounts_core::log::Key;
use commonty_accounts_core::signin::{self as rules, DEVICE};
use commonty_app_core::commands::{Alias, DraftFile, DraftRef, Mail, MailEntry, MailFilter, MailList, MailMessage, MailTurn};
use commonty_app_core::message::{self, Attached};
use commonty_app_core::spam;
use crate::arrived::{self, One};
use crate::lists::{self, filter_of, BEHIND};
use crate::asked::Asked;
use crate::texts::{self, Search};
use crate::words;
use commonty_accounts_worker::service::State;
use commonty_mail::index::{Entry, Filter, Index, ARCHIVED};
use commonty_mail::keys::{mail_public, secret_for};
use commonty_mail::member::seal_for_member_as;
use commonty_mail::open::{open_mail, Me, Opened, Origin};
use commonty_mail::sealed::{Id, Sealed};
use commonty_mail::summary::{Summary, NO_REPLY};
use commonty_mail_box::{signed, Answer, Hold, HttpHold};
use commonty_storage::client::Client;
use commonty_storage::keys::{DeviceKey, KeySigner};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
#[cfg(not(target_os = "android"))]
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const INDEX: &str = commonty_app_device::reads::MAIL_INDEX;
pub const FILTER: &str = commonty_app_device::reads::MAIL_FILTER;
pub use crate::words::WORDS;

pub enum Sent {
    // delivered; why the sender's copy was not kept, if it was not
    Done(Option<String>),
    // an alias: whose the mail service says it is, for the sender to confirm
    AliasOf(String),
}

// where a message is kept: named by its id and the hash of what was opened,
// so nothing reusing an id ever stands in for a message already taken in
pub(crate) fn message_file(e: &Entry) -> String {
    format!("mail/{}.{}.eml", e.id, e.hash)
}

/// what the mail Worker's signed requests are signed with: this device's key
pub struct Signer(Arc<dyn DeviceKey>);

impl KeySigner for Signer {
    fn public(&self) -> Key {
        self.0.public()
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.0.sign(message)
    }
}

// what the spam filter reads of a message
pub(crate) fn spam_text(e: &Entry, raw: &[u8]) -> String {
    format!("{} {} {}", e.from, message::decode_header(&e.subject), message::text_of(raw))
}

// the devices the checked users log lists for an account
fn devices_in(st: Option<&State>, a: &Key) -> Vec<Key> {
    st.and_then(|st| rules::find(&st.signin, a).map(|i| (st, i)))
        .map(|(st, i)| st.signin.accounts[i].ways.iter().filter(|w| w.kind == DEVICE).map(|w| w.key).collect())
        .unwrap_or_default()
}

// The id of a draft's message: from the draft's own random id, which no one
// else learns, and everything the message says
fn send_id(what: &str, draft: &DraftRef, to: &Key, address: &str, subject: &str, body: &str, files: &[Attached]) -> Id {
    let mut h = blake3::Hasher::new_derive_key("commonty mail 2026-12-24 the id of a draft's message");
    let mut part = |p: &[u8]| {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p);
    };
    for p in [what, &draft.id, address, subject, body] {
        part(p.as_bytes());
    }
    part(to);
    for f in files {
        part(f.name.as_bytes());
        part(&f.bytes);
    }
    let mut id = Id::default();
    let n = id.len();
    id.copy_from_slice(&h.finalize().as_bytes()[..n]);
    id
}

// An opened message kept as a file of the account's own with its entry:
// a copy this account sealed to itself of what it sent is kept as sent
fn keep(c: &mut Client, index: &mut Index, filter: &spam::Filter, opened: &Opened, username: Option<&str>, mine: &Key) -> Result<(), String> {
    let entry = entry_of(filter, opened, username, mine);
    c.put(&message_file(&entry), &opened.raw).map_err(|e| e.to_string())?;
    index.add(entry);
    Ok(())
}

fn entry_of(filter: &spam::Filter, opened: &Opened, username: Option<&str>, mine: &Key) -> Entry {
    let mut entry = Entry::new(opened, username);
    if opened.origin == Origin::Member(*mine) && !opened.summary.sent_to.is_empty() {
        entry.sent = true;
        entry.read = true;
        entry.to = opened.summary.sent_to.clone();
    }
    entry.attachments = message::count_attachments(&opened.raw);
    if !entry.member && filter.is_spam(&spam_text(&entry, &opened.raw)) {
        entry.spam = Some(true);
        entry.labels.push("filtered".into());
    }
    entry
}

// a message as taken in, checked against the hash its entry holds
fn raw_of(d: &Device, e: &Entry) -> Result<Vec<u8>, String> {
    if let Some(one) = arrived::one(d, &e.id) {
        return Ok(Arc::unwrap_or_clone(one.raw));
    }
    let raw = d.get_file(&message_file(e)).map_err(|err| {
        eprintln!("mail: a message cannot be read: {err}");
        BEHIND.to_string()
    })?;
    if blake3::hash(&raw).to_hex().as_str() != e.hash {
        return Err("that message was changed since it was taken in".to_string());
    }
    Ok(raw)
}

/// New messages shown before they are saved, and what is held of them: of a
/// great many at once the rest is shown when it is saved
const AT_ONCE: usize = 20;
const HELD: usize = 8 << 20;

const PENDING: &str = "Mail protection is pending. Incoming queue copies are being kept until the saved mail is recoverable.";

fn aliases_file(d: &Device, account: &Key) -> std::path::PathBuf {
    d.dir.join(format!("mail-aliases-{}.json", hex::encode(account)))
}

// this device's own copy of the account's list (lists.rs)
fn last_list(d: &Device, account: &Key) -> std::path::PathBuf {
    d.dir.join(format!("mail-list-{}.sealed", hex::encode(account)))
}

// the list a filter shows, and whether it is this device's last copy
fn listed(d: &Device, f: &MailFilter) -> Result<(MailList, bool), String> {
    let account = d.account_key()?;
    let (index, behind) = lists::here(d, &last_list(d, &account))?;
    let all = index.all();
    let words = words::here(d);
    let (mut missing, mut deleted, mut found) = (Vec::new(), Vec::new(), std::collections::BTreeMap::new());
    let asked = f.text.as_deref().filter(|t| !t.is_empty()).map(Asked::of);
    let mut search = asked.as_ref().map(|a| Search::of(d, a)).unwrap_or_default();
    let mut read = std::collections::BTreeMap::new();
    let list = d.with_client(|c| {
        let filter = Filter {
            unread: f.unread,
            members_only: f.members_only,
            label: f.label.clone(),
            to: f.to.clone(),
            spam: f.spam,
            sent: f.sent,
            archived: f.archived,
            everywhere: f.text.as_deref().is_some_and(|t| !t.is_empty()) && !(f.sent || f.spam || f.archived),
            text: None,
        };
        // a search shows each message it finds
        let threads = (!f.spam && f.text.as_deref().is_none_or(str::is_empty)).then(|| lists::Threads::new(&all));
        let page = lists::page(c, &all, threads.as_ref(), &filter, asked.as_ref(), &mut search, f.after.as_deref(), f.limit);
        read = page.texts;
        if let Some(words) = &words {
            let not_known = page.entries.iter().take(LOOKED).filter(|e| !words.words.contains_key(&e.id));
            missing = not_known.filter(|e| c.is_here(&message_file(e))).map(|e| (*e).clone()).collect();
            found = words::in_short(read.iter().filter(|(id, _)| !words.words.contains_key(*id)));
            deleted = page.deleted.into_iter().filter(|id| words.words.contains_key(id)).collect();
        }
        let list = MailList {
            protection_warning: None,
            entries: page.entries.into_iter().map(|e| {
                let whole = threads.as_ref().map(|t| t.with(e)).unwrap_or_default();
                MailEntry { read: e.read && whole.iter().all(|m| m.read), conversation: ids_of(whole), start: words.as_ref().and_then(|w| w.words.get(&e.id)).cloned().or_else(|| arrived::one(d, &e.id).map(|o| o.start)).unwrap_or_default(), ..view(e) }
            }).collect(),
            unread: lists::unread(c, &all),
            addresses: Vec::new(),
            labels: lists::labels(c, &all),
            next: page.next,
        };
        Ok((list, behind))
    })?;
    if f.text.as_deref().is_some_and(|t| !t.is_empty()) {
        search.keep(d);
        texts::add(d, &read);
    }
    if words.is_some() {
        words::met(d, missing, deleted, found);
    }
    Ok(list)
}
// the messages of one answer looked at for their first words: a program may
// ask for the whole list
const LOOKED: usize = 100;

// a message of the list, as the person may open it: not one deleted
fn entry_in(d: &Device, list: &[&Entry], id: &str) -> Result<Entry, String> {
    let e = *list.iter().find(|e| e.id == id).ok_or("no such message")?;
    if d.with_client(|c| Ok(lists::gone(c, e)))? {
        return Err("no such message".into());
    }
    Ok(e.clone())
}

fn ids_of(whole: &[&Entry]) -> Vec<String> {
    whole.iter().map(|e| e.id.clone()).collect()
}

// what the window is given of a file at once: its page stands still while it
// takes an answer in
const PIECE: usize = 3 << 20;

/// The attachment being handed to a viewer, between its pieces
#[derive(Default)]
struct Looked(Option<(String, Arc<Vec<u8>>)>);
impl commonty_app_device::sitting::OfSitting for Looked {
    const APP: &'static str = "mail";
}

/// The most of a conversation shown around an open message
const TURNS: usize = 50;

// a message's first words, without those it quotes
fn start_of(raw: &[u8]) -> String {
    let text = message::text_of(raw);
    let words = text.lines().filter(|l| !l.starts_with('>')).flat_map(str::split_whitespace);
    words.take(30).collect::<Vec<_>>().join(" ").chars().take(160).collect()
}

fn view(e: &Entry) -> MailEntry {
    // outside mail: the From header's display name, decoded, and whether it
    // dresses itself as another address
    let (from, spoofed) = if e.member {
        (e.from.clone(), false)
    } else {
        let name = message::display_name(&e.from);
        let spoofed = message::spoofed(&name, &e.from_address);
        (if name.is_empty() { e.from_address.clone() } else { name }, spoofed)
    };
    let label = if e.member {
        String::new()
    } else if !e.unverified && e.checks.dmarc == "pass" {
        "verified".into()
    } else {
        "unverified".into()
    };
    MailEntry {
        id: e.id.clone(),
        from,
        from_address: e.from_address.clone(),
        to: e.to.clone(),
        subject: message::decode_header(&e.subject),
        date: e.date.clone(),
        received: e.received,
        size: e.size,
        member: e.member,
        label,
        read: e.read,
        spam: e.spam == Some(true),
        labels: e.labels.clone(),
        can_reply: e.member,
        sent: e.sent,
        spoofed,
        attachments: e.attachments,
        conversation: Vec::new(),
        start: String::new(),
    }
}

// The person's own emoji that a text names, with their pictures. One that
// cannot be read now stays the name it is in the text: no mail waits for it
fn emoji_in(d: &Device, body: &str) -> Vec<message::Picture> {
    if !body.contains(':') {
        return vec![];
    }
    let list = d.own_emoji().unwrap_or_else(|e| {
        eprintln!("own emoji not read, their names are sent: {e}");
        Default::default()
    });
    let (ids, names): (Vec<_>, Vec<_>) = list.emoji.iter().map(|(id, e)| (id.as_str(), e.name.as_str())).unzip();
    let used: std::collections::BTreeSet<_> = message::with_emoji(body, &names).0.iter().filter_map(|p| p.emoji).collect();
    let picture = |id: &str| d.emoji_picture(id).map_err(|e| eprintln!("an own emoji not read, its name is sent: {e}")).ok();
    used.into_iter().filter_map(|i| picture(ids[i])).map(|(name, png)| message::Picture { name, png }).collect()
}

/// What `send_member_mail` is to do: send, a draft's text or any, or say
/// whether it would
pub enum Go<'a> {
    Send(Option<&'a DraftRef>),
    Check,
}

/// What mail.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait MailExt {
    fn mail_hold(&self, key: Arc<dyn DeviceKey>) -> Result<HttpHold, String>;
    #[cfg(target_os = "android")]
    fn leave_push_address(&self, subscription: Option<Value>, notify: Option<String>) -> Result<(), String>;
    fn addresses(&self, account: &Key) -> Vec<String>;
    fn aliases(&self, account: &Key, key: &Arc<dyn DeviceKey>) -> Result<Vec<Alias>, String>;
    fn take_in_mail(&self) -> Result<usize, String>;
    fn mark(&self, ids: &[String], read: Option<bool>, spam: Option<bool>, archived: Option<bool>) -> Result<Vec<String>, String>;
    fn mail(&self, op: &Mail) -> Result<Value, String>;
    fn send_plain(&self, to: &str, subject: &str, body: &str, confirm: Option<&str>) -> Result<Value, String>;
    fn alias_call(&self, key: Arc<dyn DeviceKey>, op: &str, fields: Value) -> Result<Value, String>;
    fn list_mail(&self, f: &MailFilter) -> Result<(Vec<MailEntry>, usize), String>;
    #[allow(clippy::too_many_arguments)]
    fn send_member_mail(
        &self,
        account: &Key,
        key: Arc<dyn DeviceKey>,
        to: &str,
        subject: &str,
        body: &str,
        confirm: Option<&str>,
        files: &[Attached],
        go: Go,
    ) -> Result<Sent, String>;
    #[allow(clippy::too_many_arguments)]
    fn keep_sent(&self, id: Id, account: &Key, signer: &Signer, me: &str, st: &State, copy: Summary, raw: &[u8]) -> Result<(), String>;
    #[cfg(not(target_os = "android"))]
    fn attach(&self, files: &[DraftFile], paths: &[PathBuf]) -> Result<Value, String>;
    fn attach_files(&self, files: &[DraftFile], picked: Vec<(String, Vec<u8>)>) -> Result<Value, String>;
    fn with_message<T>(&self, id: &str, f: impl FnOnce(&[u8]) -> Result<T, String>) -> Result<T, String>;
    #[cfg(not(target_os = "android"))]
    fn attachment_name(&self, id: &str, index: usize) -> Result<String, String>;
    #[cfg(not(target_os = "android"))]
    fn save_attachment(&self, id: &str, index: usize, to: &Path) -> Result<(), String>;
    fn attachment(&self, id: &str, index: usize) -> Result<(String, Vec<u8>), String>;
    fn look(&self, id: &str, index: usize, from: usize) -> Result<Value, String>;
    fn mail_link(&self, id: &str, index: usize) -> Result<String, String>;
    fn load_seen_keys(&self, users: &commonty_app_device::signin::Users) -> Result<(), String>;
    fn save_seen_keys(&self, users: &commonty_app_device::signin::Users) -> Result<(), String>;
}

impl MailExt for Device {
    fn mail_hold(&self, key: Arc<dyn DeviceKey>) -> Result<HttpHold, String> {
        let url = self
            .cfg
            .mail_url
            .as_deref()
            .ok_or("this build of the app does not know the mail service")?;
        Ok(HttpHold::new(url, Box::new(Signer(key))))
    }

    /// This device's push address (or none) left with the mail service, signed
    /// by the device key, when it differs from what was left last; the
    /// service then wakes the device when mail comes ("you have mail"; with
    /// the notify key, who wrote and the subject, sealed to it). Kept in
    /// `push.json`: what was left, for which account
    #[cfg(target_os = "android")]
    fn leave_push_address(&self, subscription: Option<Value>, notify: Option<String>) -> Result<(), String> {
        let account = self.account_key()?;
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let has = subscription.is_some();
        let mut want = json!({ "account": hex::encode(account), "subscription": subscription });
        // the notify-only key, when Mail's previews are on (notify.rs)
        if let (Some(n), true) = (notify, has) {
            want["notify"] = json!(n);
        }
        let file = self.dir.join("push.json");
        if std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).as_ref() == Some(&want) {
            return Ok(());
        }
        match self.mail_hold(key)?.call("push", want.clone(), 1 << 12)? {
            Answer::Json(_) => {}
            Answer::Bytes(_) => return Err("the mail service answered something else".into()),
        }
        std::fs::write(&file, serde_json::to_vec(&want).unwrap_or_default()).map_err(|e| e.to_string())
    }

    fn addresses(&self, account: &Key) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(st) = self.seen.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if let Some(i) = commonty_accounts_core::log::account_of(&st.names.accounts, account) {
                let a = &st.names.accounts[i];
                out.push(String::from_utf8_lossy(a.name.bytes()).into_owned());
                out.extend(a.old.iter().map(|n| String::from_utf8_lossy(n.bytes()).into_owned()));
            }
        }
        // the aliases as last read (`TakeIn`): no list waits for the service
        let aliases: Vec<String> = std::fs::read(aliases_file(self, account))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        out.extend(aliases);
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
    fn take_in_mail(&self) -> Result<usize, String> {
        let account = self.account_key()?;
        let st = self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let key = self.with_client(|c| Ok(c.device_key()))?;
        // the aliases as they are now, kept for the lists (which wait for nothing)
        match self.aliases(&account, &key) {
            Ok(aliases) => {
                let names: Vec<&str> = aliases.iter().map(|a| a.name.as_str()).collect();
                let kept = serde_json::to_vec(&names).map_err(|e| e.to_string())?;
                if let Err(e) = std::fs::write(aliases_file(self, &account), kept) {
                    eprintln!("mail: the addresses not kept: {e}");
                }
            }
            Err(e) => eprintln!("mail: the addresses not read: {e}"),
        }
        let addresses = self.addresses(&account);
        let hold_keys = self.cfg.mail_keys.clone();
        let devices_of = |a: &Key| devices_in(st.as_ref(), a);
        let username_of = |a: &Key| st.as_ref().and_then(|st| st.username(a));
        let marker = self.dir.join(format!("mail-repaired-1-{}", hex::encode(account)));
        let me = self.bound().map(|b| b.username).unwrap_or_default();
        let domain = self.cfg.domain.clone();
        let last = last_list(self, &account);
        let sitting = self.this_sitting().ok_or("locked")?;
        let mut read_texts = std::collections::BTreeMap::new();
        let open = |c: &Client, sealed: &Sealed| {
            let (secret, gk) = (secret_for(c.ring(), sealed.head.gen)?, c.ring().gen(sealed.head.gen).ok()?);
            let me = Me { public: mail_public(gk), addresses: &addresses, hold_keys: &hold_keys };
            let opened = open_mail(&secret, sealed, &me, devices_of).ok()?;
            let username = match opened.origin {
                Origin::Member(a) => username_of(&a),
                _ => None,
            };
            Some((opened, username))
        };
        // what waits on the boxes, asked first, and shown before any of it is
        // saved: the list is written whole, and synced
        let known = lists::here(self, &last).ok();
        let known = known.as_ref().map(|k| k.0.all());
        let filter = lists::filter_here(self);
        let (waiting, mut fetched, first) = self.with_client(|c| {
            let mut waiting = Vec::new();
            for b in c.cat.boxes.clone() {
                let Some(store) = c.store(b.place).cloned() else { continue };
                let Ok(names) = store.list("mail/") else { continue };
                waiting.extend(names.into_iter().map(|n| (store.clone(), n)));
            }
            let (mut fetched, mut first, mut held) = (std::collections::HashMap::new(), Vec::<One>::new(), 0);
            if let Some(known) = &known {
                for (n, (store, name)) in waiting.iter().enumerate() {
                    if first.len() >= AT_ONCE || held >= HELD {
                        break;
                    }
                    let Ok(bytes) = store.get(name) else { continue };
                    if let Ok(sealed) = Sealed::decode(&bytes) {
                        let id = commonty_mail::member::hex(&sealed.head.id);
                        let new = !known.iter().any(|e| e.id == id) && !first.iter().any(|o| o.entry.id == id);
                        if let Some((opened, username)) = new.then(|| open(c, &sealed)).flatten() {
                            let start = words::of_text(&message::text_of(&opened.raw));
                            first.push(One { entry: entry_of(&filter, &opened, username.as_deref(), &account), raw: Arc::new(opened.raw), start });
                        }
                    }
                    held += bytes.len();
                    fetched.insert(n, bytes);
                }
            }
            Ok((waiting, fetched, first))
        })?;
        let shown: Vec<String> = first.iter().map(|o| o.entry.id.clone()).collect();
        arrived::show(self, first);
        // lent, not held: the boxes and the mail service are asked over the
        // network, and nothing that only reads waits for that
        let done = self.by("mail").with_client_lent(|c| {
            // nothing waits and the list is as it was last seen through:
            // nothing of it is read, however long it is
            if waiting.is_empty() && sitting.memory(|s: &mut lists::SeenThrough| s.is(c)) == Some(true) {
                return Ok(0);
            }
            // a list not readable yet is left alone: what comes in meanwhile
            // is held on this device and its box copy kept
            let written = lists::settle(c).and_then(|()| {
                let (index, read) = lists::caught_up(c, &last)?;
                if lists::repair_when_due(c, &marker, &format!("{me}@{domain}"), index.entries.len()) {
                    return lists::read_index(c);
                }
                Ok((index, read))
            });
            let (mut index, read) = match written {
                Ok((index, read)) => (index, Some(read)),
                Err(_) => (lists::shown(c, &last).0, None),
            };
            // by id, so that taking in costs no walk of the list each
            let had: std::collections::HashSet<String> = index.entries.iter().map(|e| e.id.clone()).collect();
            let mut listed = had.clone();
            // an unreadable filter is left alone; mail comes in unfiltered
            let filter = filter_of(c).unwrap_or_default();
            let mut taken = Vec::new();
            let mut new = 0;
            let mut said = std::collections::BTreeMap::new();
            for (n, (store, name)) in waiting.into_iter().enumerate() {
                let Some(bytes) = fetched.remove(&n).or_else(|| store.get(&name).ok()) else { continue };
                let Ok(sealed) = Sealed::decode(&bytes) else { continue };
                // an id already taken in: the box's copy is a duplicate
                // (or an attempt to replace it) and is dropped unread
                let id = commonty_mail::member::hex(&sealed.head.id);
                if listed.contains(&id) {
                    taken.push((store, name));
                    continue;
                }
                let Some((opened, username)) = open(c, &sealed) else { continue };
                keep(c, &mut index, &filter, &opened, username.as_deref(), &account)?;
                said.insert(id.clone(), message::text_of(&opened.raw));
                listed.insert(id);
                new += 1;
                taken.push((store, name));
            }
            if taken.is_empty() {
                if read.is_some() {
                    sitting.memory(|s: &mut lists::SeenThrough| s.note(c, &last, &marker, index.entries.len()));
                }
                return Ok(0);
            }
            let Some(read) = read else {
                let new: Vec<Entry> = index.entries.iter().filter(|e| !had.contains(&e.id)).cloned().collect();
                let count = new.len();
                c.save().map_err(|e| e.to_string())?;
                // in no list: nothing new to show, and nothing acknowledged, so
                // it is taken in again at the next look
                return Ok(if lists::hold_here(self, c, &last, new) { count } else { 0 });
            };
            lists::write_index(c, &read, &index)?;
            words::add(c, words::in_short(said.iter()));
            read_texts = std::mem::take(&mut said);
            c.save().map_err(|e| e.to_string())?;
            // The message is kept and shown from here on. What happens to the
            // copies waiting for it (the mail service's and the boxes' queue)
            // is another matter: acknowledging lets the service drop its own,
            // so it waits until the boxes hold the message and the inbox as
            // safely as the account's other files (holds_safely). Until then
            // they are kept and this is tried again at the next look
            let published = match c.sync() {
                Ok(r) => r.published > 0 && !r.more,
                Err(e) => { eprintln!("mail taken in, not yet on the boxes: {e}"); false }
            };
            if let Err(e) = c.commit_recovery() { eprintln!("mail taken in, protection pending: {e}"); }
            if !published || !c.holds_safely() {
                return Ok(new);
            }
            // a message that is not on the boxes keeps its other copies; not
            // known which those are: all do, until the next look
            let not_there = match c.files_not_on_boxes_read() {
                Ok(names) => names,
                Err(e) => { eprintln!("mail taken in, its other copies kept: {e}"); return Ok(new); }
            };
            taken.retain(|(_, name)| name.rsplit('/').next().and_then(|n| n.split_once('.')).is_none_or(|(id, _)| {
                !not_there.iter().any(|f| f.strip_prefix("mail/").is_some_and(|f| f.split_once('.').is_some_and(|(of, _)| of == id)))
            }));
            let hold=self.mail_hold(c.device_key())?;
            let mut acknowledged=std::collections::BTreeSet::new();
            for (store, name) in &taken {
                if let Some(id)=name.rsplit('/').next().and_then(|n|n.split_once('.').map(|p|p.0)) {
                    if acknowledged.insert(id.to_string()) {
                        // Failure keeps the source copy; no destructive fallback.
                        if let Err(e)=hold.call("ack",json!({"account":hex::encode(account),"id":id}),1<<12) {
                            eprintln!("mail queue acknowledgement pending: {e}");
                        }
                    }
                }
                let _ = store.delete(name);
            }
            Ok(new)
        });
        // in the list now; what could not be saved is taken in again
        arrived::done(self, &shown);
        texts::add(self, &read_texts);
        done
    }

    /// What the person marks of messages, as one change of the list. One of
    /// several that is gone meanwhile, or is not for this mark, is passed over.
    /// Answers those it changed
    fn mark(&self, ids: &[String], read: Option<bool>, spam: Option<bool>, archived: Option<bool>) -> Result<Vec<String>, String> {
        arrived::settled(self, ids);
        let mut changed = Vec::new();
        // the messages' words for the filter, read before the mark
        let mut raws = std::collections::HashMap::new();
        if spam.is_some() {
            let account = self.account_key()?;
            let (index, _) = lists::here(self, &last_list(self, &account))?;
            for e in index.all().into_iter().filter(|e| ids.contains(&e.id)) {
                raws.insert(e.id.clone(), raw_of(self, e).unwrap_or_default());
            }
        }
        let one = |index: &mut Index, id: &String, changed: &mut Vec<String>| {
            let e = index.get_mut(id).ok_or("no such message")?;
            let before = e.clone();
            // the filter would learn from the member's own words
            if e.sent && spam.is_some() && (spam == Some(true) || e.spam != Some(true)) {
                return Err("a message you sent is no spam".to_string());
            }
            if let Some(r) = read {
                e.read = r;
            }
            if let Some(a) = archived.filter(|_| !e.sent) {
                e.labels.retain(|l| l != ARCHIVED);
                if a {
                    e.labels.push(ARCHIVED.into());
                }
            }
            // the filter's own guess is not the member's mark
            let was = e.spam.filter(|_| !e.labels.iter().any(|l| l == "filtered"));
            let guessed = e.spam;
            if let Some(s) = spam {
                e.spam = Some(s);
                e.labels.retain(|l| l != "filtered");
            }
            if *e != before {
                changed.push(id.clone());
            }
            Ok((was, guessed, spam_text(e, raws.get(id).map_or(&[][..], Vec::as_slice))))
        };
        let mut all = |index: &mut Index| {
            changed.clear();
            let (done, not): (Vec<_>, Vec<_>) = ids.iter().map(|id| one(index, id, &mut changed)).partition(Result::is_ok);
            match not.into_iter().find_map(Result::err) {
                Some(why) if done.is_empty() => Err(why),
                _ => Ok(done.into_iter().flatten().collect::<Vec<_>>()),
            }
        };
        let Some(s) = spam else {
            lists::change(self, all)?;
            return Ok(changed);
        };
        // a mark the member made before is moved, not counted twice
        let learn = |f: &mut spam::Filter, marked: &[(Option<bool>, Option<bool>, String)]| {
            for (was, guessed, text) in marked {
                match (was, guessed) {
                    (Some(was), _) if *was != s => f.retrain(text, s),
                    (_, Some(guessed)) if *guessed == s => {}
                    _ => f.train(text, s),
                }
            }
        };
        // as one, so that a mark that failed and is given again counts once
        if lists::change_and_train(self, |index, f| all(index).map(|marked| learn(f, &marked)))? {
            return Ok(changed);
        }
        let marked = lists::change(self, all)?;
        if let Err(e) = lists::train(self, |f| learn(f, &marked)) {
            eprintln!("mail: the spam filter is left as it is: {e}");
        }
        Ok(changed)
    }

    fn mail(&self, op: &Mail) -> Result<Value, String> {
        // saving works locked: nothing above this needs the key
        match op {
            Mail::DraftSave { id, text, on, now } => return crate::drafts::save(self, id, text, on.as_deref(), *now),
            Mail::DraftKeepOpen { open } => return crate::drafts::keep_open(&self.dir, open.as_ref()).map(|()| json!({ "ok": true })),
            _ => {}
        }
        let account = self.account_key()?;
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let v = match op {
            // nothing here waits for the network or the recovery step
            Mail::List { filter } => {
                let (mut list, behind) = listed(self, filter)?;
                // the status is a walk of every file: asked for only when it
                // is said
                list.protection_warning = if behind {
                    Some("Showing your mail as this device last had it.".into())
                } else if !commonty_storage::protection::ON {
                    None
                } else {
                    let protection = self.with_client(|c| Ok(c.protection_status()))?;
                    if protection.established && !protection.current_protected {
                        Some(PENDING.into())
                    } else if !protection.established {
                        Some("Best effort: mail does not yet have protection against losing an entire home.".into())
                    } else {
                        None
                    }
                };
                list.addresses = self.addresses(&account);
                json!(list)
            }
            Mail::TakeIn => {
                let before = self.addresses(&account);
                let taken = self.take_in_mail();
                if let Err(e) = &taken {
                    eprintln!("mail protection pending: {e}");
                }
                let changed = *taken.as_ref().unwrap_or(&0) > 0 || before != self.addresses(&account);
                json!({ "changed": changed, "warning": taken.is_err().then_some(PENDING) })
            }
            Mail::Open { id, quietly } => {
                // a message opens from this device's copy when the list
                // cannot be written; it is marked read once it can
                let (index, behind) = lists::here(self, &last_list(self, &account))?;
                let all = index.all();
                let mut e = entry_in(self, &all, id)?;
                let raw = raw_of(self, &e)?;
                let mut said = std::collections::BTreeMap::from([(e.id.clone(), message::text_of(&raw))]);
                if !quietly && !e.read && !behind {
                    arrived::settled(self, std::slice::from_ref(id));
                    let read = lists::change(self, |index| index.get_mut(id).map(|e| e.read = true).ok_or_else(|| "no such message".into()));
                    if let Err(e) = read {
                        eprintln!("mail: a message opened, not marked read: {e}");
                    }
                }
                e.read |= !quietly;
                let threads = lists::Threads::new(&all);
                let whole = threads.with(&e);
                let entry = MailEntry { conversation: ids_of(whole), ..view(&e) };
                let others: Vec<&Entry> = whole.iter().copied().filter(|m| m.id != e.id).collect();
                let conversation = others[others.len().saturating_sub(TURNS)..].iter().map(|m| MailTurn {
                    entry: view(m),
                    // (one not readable here says who and when)
                    start: raw_of(self, m).map(|raw| {
                        said.insert(m.id.clone(), message::text_of(&raw));
                        start_of(&raw)
                    }).unwrap_or_default(),
                }).collect();
                words::seen(self, said);
                let shown = message::show(&raw);
                let m = MailMessage {
                    no_reply: (!entry.can_reply).then(|| NO_REPLY.to_string()),
                    entry,
                    conversation,
                    text: shown.text,
                    html: shown.html,
                    links: shown.links,
                    parts: shown.parts,
                    emoji: shown.emoji,
                    attachments: shown.attachments,
                    blocked: shown.blocked,
                    note: shown.note,
                };
                json!(m)
            }
            Mail::Mark { id, read, spam } => {
                self.mark(std::slice::from_ref(id), *read, *spam, None)?;
                json!({ "ok": true })
            }
            Mail::MarkAll { ids, read, spam, archived } => {
                let changed = self.mark(ids, *read, *spam, *archived)?;
                json!({ "ok": true, "ids": changed })
            }
            Mail::Label { ids, label, on } => {
                let label = label.trim();
                if label.is_empty() || label.len() > 40 || label.chars().any(char::is_control) {
                    return Err("a label is 1 to 40 characters".into());
                }
                arrived::settled(self, ids);
                lists::change(self, |index| {
                    let mut any = false;
                    // one of several that is gone meanwhile is passed over
                    for id in ids {
                        let Some(e) = index.get_mut(id) else { continue };
                        any = true;
                        e.labels.retain(|l| l != label);
                        if *on {
                            e.labels.push(label.to_string());
                        }
                    }
                    any.then_some(()).ok_or_else(|| "no such message".into())
                })?;
                json!({ "ok": true })
            }
            Mail::Send { to, subject, body, confirm, files, .. } | Mail::CheckSend { to, subject, body, confirm, files } => {
                let go = match op {
                    Mail::Send { draft, .. } => Go::Send(draft.as_ref()),
                    _ => Go::Check,
                };
                let attached = crate::drafts::attached(self, files)?;
                let sent = self.send_member_mail(&account, key, to, subject, body, confirm.as_deref(), &attached, go)?;
                match sent {
                    Sent::Done(None) => json!({ "ok": true }),
                    Sent::Done(Some(why)) => json!({ "ok": true, "notKept": why }),
                    Sent::AliasOf(who) => json!({ "ok": false, "aliasOf": who }),
                }
            }
            Mail::Drafts => json!(crate::drafts::list(self)?),
            Mail::DraftOpen { id } => crate::drafts::open(self, id)?,
            Mail::DraftRemove { draft } => {
                crate::drafts::remove(self, &draft.id, &draft.stamp)?;
                json!({ "ok": true })
            }
            Mail::DraftLastOpen => crate::drafts::last_open(&self.dir)?,
            Mail::DraftSave { .. } | Mail::DraftKeepOpen { .. } => return Err("kept above".into()),
            Mail::Look { id, index, from } => self.look(id, *index, *from)?,
            Mail::Attach { .. } | Mail::AttachDropped { .. } | Mail::Save { .. } | Mail::OpenLink { .. } => {
                return Err("this is asked through the app's own dialogs".into())
            }
            Mail::People => {
                let (list, _) = lists::here(self, &last_list(self, &account))?;
                json!(lists::people(&list.all()))
            }
            Mail::Aliases => json!(self.aliases(&account, &key)?),
            Mail::MakeAlias { name } => self.alias_call(key, "alias-make", json!({ "account": hex::encode(account), "name": name }))?,
            Mail::SwitchAlias { name, on } => {
                self.alias_call(key, "alias-switch", json!({ "account": hex::encode(account), "name": name, "on": on }))?
            }
        };
        Ok(v)
    }

    /// Member mail from a program on this computer (docs/design/agent.md):
    /// the text alone, never the window's drafts or their files
    fn send_plain(&self, to: &str, subject: &str, body: &str, confirm: Option<&str>) -> Result<Value, String> {
        let account = self.account_key()?;
        let key = self.with_client(|c| Ok(c.device_key()))?;
        Ok(match self.send_member_mail(&account, key, to, subject, body, confirm, &[], Go::Send(None))? {
            Sent::Done(None) => json!({ "ok": true }),
            Sent::Done(Some(why)) => json!({ "ok": true, "notKept": why }),
            Sent::AliasOf(who) => json!({ "ok": false, "aliasOf": who }),
        })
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
        listed(self, f).map(|(list, _)| (list.entries, list.unread))
    }

    // Mail to a member: their mail key looked up, the message sealed to it
    // here and signed by this device, handed to their hold
    #[allow(clippy::too_many_arguments)]
    fn send_member_mail(
        &self,
        account: &Key,
        key: Arc<dyn DeviceKey>,
        to: &str,
        subject: &str,
        body: &str,
        confirm: Option<&str>,
        files: &[Attached],
        go: Go,
    ) -> Result<Sent, String> {
        let (check, draft) = match go {
            Go::Send(draft) => (false, draft),
            Go::Check => (true, None),
        };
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
            routed.filter(|a| commonty_accounts_core::log::is_member(&st.names, a))
        } else {
            let named = st.member_named(&address);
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
                return Ok(Sent::AliasOf(who));
            }
        }
        self.load_seen_keys(&users)?;
        let verified = users.verified_mail_key(&st, &to_account);
        self.save_seen_keys(&users)?;
        let (gen, recipient) = verified?;
        if !found["mail"].is_null() && found["mail"]["key"].as_str() != Some(hex::encode(recipient).as_str()) {
            return Err("the mail service holds another key for that member: not sent".into());
        }
        let me = self
            .bound()
            .map(|b| b.username)
            .unwrap_or_default();
        let date = commonty_app_device::device::now();
        // the same draft with the same words to the same member: the same
        // message, however often it is sent (docs/design/email.md, Sending).
        // Without a draft each send is its own
        let mut random = [0u8; 16];
        getrandom::getrandom(&mut random).map_err(|e| e.to_string())?;
        let of = |what: &str| match draft {
            Some(draft) => send_id(what, draft, &to_account, &address, subject, body, files),
            None => random,
        };
        let id = of("message-id");
        let raw = message::compose(
            &format!("{me}{domain}"),
            &format!("{address}{domain}"),
            subject,
            date,
            body,
            files,
            &emoji_in(self, body),
            &hex::encode(id),
        )?;
        if check {
            return Ok(Sent::Done(None));
        }
        let summary = Summary {
            to: address.clone(),
            subject: subject.to_string(),
            date: date.to_string(),
            received: date,
            ..Summary::default()
        };
        let signer = Signer(key.clone());
        let sealed = seal_for_member_as(of("message"), &recipient, gen, account, &signer, summary.clone(), &raw)
            .map_err(|e| format!("{e:?}"))?;
        let bytes = sealed.encode();
        let request = signed(
            &signer,
            "deliver",
            json!({ "to": address, "sha256": hex::encode(Sha256::digest(&bytes)) }),
        )?;
        let url = self.cfg.mail_url.as_deref().unwrap_or_default();
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        if let Some(draft) = draft {
            crate::drafts::sending(self, draft)?;
        }
        let mut a = agent
            .post(&format!("{}/mail/deliver", url.trim_end_matches('/')))
            .header("x-commonty-signed", &request)
            .header("content-type", "application/octet-stream")
            .send(&bytes[..])
            .map_err(|e| format!("the mail service: {e}"))?;
        let status = a.status().as_u16();
        let answer = if status == 200 { String::new() } else { a.body_mut().read_to_string().unwrap_or_default() };
        // the hold has this very message: an earlier try arrived
        let taken = status == 200 || (draft.is_some() && status == 409 && answer == "already here");
        if !taken {
            // refused: it did not arrive. A server's own failure may be
            // after it took the message
            if let Some(draft) = draft.filter(|_| a.status().is_client_error()) {
                crate::drafts::not_sent(self, &draft.id);
            }
            return Err(format!("the mail service refused it: {answer}"));
        }
        // the sender's copy: sent is sent, so a copy not kept is told, not an error
        let copy_id = of("copy");
        let copy = Summary { to: me.clone(), sent_to: address, ..summary };
        // Before the draft is let go: a stop in between leaves the draft, and
        // sending it again adds nothing and keeps the copy
        let kept = self.keep_sent(copy_id, account, &signer, &me, &st, copy, &raw).err();
        if let Some(e) = &kept {
            eprintln!("sent mail, the copy not kept: {e}");
        }
        if let Some(draft) = draft {
            crate::drafts::delivered(self, draft);
        }
        Ok(Sent::Done(kept))
    }

    // A copy of member mail this device sent: sealed to the account's own
    // mail key of its current generation, signed by this device as the
    // recipient's copy is, then opened and kept as any message is, as sent.
    // Kept in the account's own files, so every device of it has it
    #[allow(clippy::too_many_arguments)]
    fn keep_sent(&self, id: Id, account: &Key, signer: &Signer, me: &str, st: &State, copy: Summary, raw: &[u8]) -> Result<(), String> {
        let devices_of = |a: &Key| devices_in(Some(st), a);
        let opened = self.with_client(|c| {
            let (gen, keys) = c.ring().current();
            let public = mail_public(keys);
            let secret = secret_for(c.ring(), gen).ok_or("no mail key")?;
            let sealed = seal_for_member_as(id, &public, gen, account, signer, copy, raw).map_err(|e| format!("{e:?}"))?;
            let addresses = [me.to_string()];
            let mine = Me { public, addresses: &addresses, hold_keys: &[] };
            let opened = open_mail(&secret, &sealed, &mine, devices_of).map_err(|e| format!("{e:?}"))?;
            if opened.origin != Origin::Member(*account) {
                return Err("the copy did not open as this account's own".into());
            }
            Ok(opened)
        })?;
        let mut entry = entry_of(&spam::Filter::default(), &opened, Some(me), account);
        let said = [(entry.id.clone(), message::text_of(&opened.raw))].into();
        // a send tried again: the copy is there
        if lists::here(self, &last_list(self, account)).is_ok_and(|(index, _)| index.all().iter().any(|e| e.id == entry.id)) {
            return Ok(());
        }
        // or it is there and the app stopped before it was listed: under this
        // message's own id, the same but for its date, so that one is listed
        let of = format!("mail/{}.", entry.id);
        let there = self.with_client(|c| Ok(c.list().into_iter().find_map(|l| Some(l.name.strip_prefix(&of)?.strip_suffix(".eml")?.to_string()))))?;
        match there {
            Some(hash) => entry.hash = hash,
            None => self.by("mail").with_client_mut(|c| c.put(&message_file(&entry), &opened.raw).map(drop).map_err(|e| e.to_string()))?,
        }
        words::seen(self, said);
        lists::change(self, |index| {
            index.add(entry.clone());
            Ok(())
        }).or_else(|e| {
            // the list cannot be read yet: held here until it can
            eprintln!("mail: the sent message is listed later: {e}");
            match self.with_client(|c| Ok(lists::hold_here(self, c, &last_list(self, account), [entry])))? {
                true => Ok(()),
                false => Err("this device could not list it under Sent".into()),
            }
        })
    }

    /// A draft's files and those the person picked, each kept on this device
    #[cfg(not(target_os = "android"))]
    fn attach(&self, files: &[DraftFile], paths: &[PathBuf]) -> Result<Value, String> {
        self.account_key()?;
        let mut picked = Vec::new();
        for p in paths {
            let size = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?.len() as usize;
            if size > message::MOST {
                return Err("too large: a message is at most 25 MB, files included, once encoded".into());
            }
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            picked.push((name, std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?));
        }
        self.attach_files(files, picked)
    }

    /// Files to attach as (name, bytes), however they were picked
    fn attach_files(&self, files: &[DraftFile], picked: Vec<(String, Vec<u8>)>) -> Result<Value, String> {
        self.account_key()?;
        let mut all = crate::drafts::attached(self, files)?;
        let mut kept = files.to_vec();
        for (name, bytes) in picked {
            if bytes.len() > message::MOST {
                return Err("too large: a message is at most 25 MB, files included, once encoded".into());
            }
            let name = message::safe_file_name(&name);
            all.push(Attached { mime: message::mime_for(&name).into(), name: name.clone(), bytes });
            if !message::fits(&all, "") {
                return Err("too large: a message is at most 25 MB, files included, once encoded".into());
            }
            kept.push(crate::drafts::keep_file(self, &name, &all[all.len() - 1].bytes)?);
        }
        Ok(json!(kept))
    }

    fn with_message<T>(&self, id: &str, f: impl FnOnce(&[u8]) -> Result<T, String>) -> Result<T, String> {
        let account = self.account_key()?;
        let index = lists::here(self, &last_list(self, &account))?.0;
        f(&raw_of(self, &entry_in(self, &index.all(), id)?)?)
    }

    /// The name an attachment is offered to be saved under
    #[cfg(not(target_os = "android"))]
    fn attachment_name(&self, id: &str, index: usize) -> Result<String, String> {
        self.with_message(id, |raw| message::attachment(raw, index).map(|a| a.0).ok_or_else(|| "no such attachment".into()))
    }

    /// One attachment, written where the person picked: never opened
    #[cfg(not(target_os = "android"))]
    fn save_attachment(&self, id: &str, index: usize, to: &Path) -> Result<(), String> {
        let (_, bytes) = self.attachment(id, index)?;
        commonty_app_core::files::replace_file(to, |f| std::io::Write::write_all(f, &bytes).map_err(|e| format!("{}: {e}", to.display())))
    }

    /// One attachment's name and bytes, for a save dialog that takes them
    fn attachment(&self, id: &str, index: usize) -> Result<(String, Vec<u8>), String> {
        self.with_message(id, |raw| message::attachment(raw, index).map(|a| (a.0, a.2)).ok_or_else(|| "no such attachment".into()))
    }

    /// A piece of one attachment for the page's viewer. The message is opened
    /// once for all of them, and the file held no longer than its last one
    fn look(&self, id: &str, index: usize, from: usize) -> Result<Value, String> {
        use base64::Engine;
        let sitting = self.this_sitting().ok_or("locked")?;
        let which = format!("{id} {index}");
        let held = sitting.memory(|l: &mut Looked| l.0.take()).flatten().filter(|(w, _)| *w == which);
        let bytes = match held.filter(|_| from > 0) {
            Some((_, b)) => b,
            None => Arc::new(self.attachment(id, index)?.1),
        };
        let at = from.min(bytes.len());
        let end = bytes.len().min(at + PIECE);
        if end < bytes.len() {
            sitting.memory(|l: &mut Looked| l.0 = Some((which.clone(), bytes.clone())));
        }
        Ok(json!({ "size": bytes.len(), "id": which, "data": base64::engine::general_purpose::STANDARD.encode(&bytes[at..end]) }))
    }

    /// A link of a message, as listed with it, for the system browser
    fn mail_link(&self, id: &str, index: usize) -> Result<String, String> {
        self.with_message(id, |raw| message::link(raw, index))
    }

    // the newest member mail keys seen, kept in the app's data folder
    fn load_seen_keys(&self, users: &commonty_app_device::signin::Users) -> Result<(), String> {
        let row = |(k, s, g): (String, u64, u64)| Some((commonty_accounts::users::hex32(&k).ok()?, s, g));
        users.remember_mail_keys(&trust::read(&self.dir, trust::MAIL_KEYS, row)?);
        Ok(())
    }

    fn save_seen_keys(&self, users: &commonty_app_device::signin::Users) -> Result<(), String> {
        let v: Vec<(String, u64, u64)> = users
            .mail_keys_seen()
            .into_iter()
            .map(|(k, s, g)| (hex::encode(k), s, g))
            .collect();
        trust::write(&self.dir, trust::MAIL_KEYS, &v)
    }
}
