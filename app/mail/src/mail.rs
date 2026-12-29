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
use commonty_shared_take::picked::Picked;
use commonty_app_device::trust;
use base64::Engine as _;
use commonty_accounts_core::log::Key;
use commonty_accounts_core::signin::{self as rules, DEVICE};
use commonty_app_device::played::Played;
use commonty_app_core::commands::{Alias, DraftFile, Mail, MailEntry, MailFilter, MailList, MailMessage, MailTurn, PhotoSize};
use commonty_app_core::message::{self, Attached};
use commonty_app_core::spam;
use crate::arrived::{self, One};
use crate::lists::{self, filter_of};
use crate::asked::Asked;
use crate::groups::{self, Groups, GROUPS};
use crate::labels::{self, Labels, LABELS};
use crate::later::{self, Later, LATER};
use crate::signature::{self, Signature, SIGNATURE};
use crate::{old, opened, records};
use crate::texts::{self, Search};
use crate::send::{self, Letter, Sent};
use crate::words;
use commonty_accounts_worker::service::State;
use commonty_mail::index::{REMOVED_DEVICE, Entry, Filter, Index, ARCHIVED, TRASHED};
use commonty_mail::keys::{mail_public, secret_for};
use commonty_mail::open::{open_mail, Me, Opened, Origin};
use commonty_mail::sealed::Sealed;
use commonty_mail::summary::NO_REPLY;
use commonty_mail_box::{Answer, Hold, HttpHold};
use commonty_storage::client::Client;
use commonty_storage::keys::{DeviceKey, KeySigner};
use serde_json::{json, Value};
#[cfg(not(target_os = "android"))]
use std::path::Path;
use std::sync::Arc;

pub const INDEX: &str = commonty_app_device::reads::MAIL_INDEX;
pub const FILTER: &str = commonty_app_device::reads::MAIL_FILTER;
pub use crate::words::WORDS;

// where a message is kept: named by its id and the hash of what was opened,
// so nothing reusing an id ever stands in for a message already taken in
pub(crate) fn message_file(e: &Entry) -> String {
    format!("mail/{}.{}.eml", e.id, e.hash)
}

/// what the mail Worker's signed requests are signed with: this device's key
pub struct Signer(pub(crate) Arc<dyn DeviceKey>);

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
    spam_words(e, &message::text_of(raw))
}

pub(crate) fn spam_words(e: &Entry, text: &str) -> String {
    format!("{} {} {}", e.from, message::decode_header(&e.subject), text)
}

// the devices the checked users log lists for an account
pub(crate) fn devices_in(st: Option<&State>, a: &Key) -> Vec<Key> {
    st.and_then(|st| rules::find(&st.signin, a).map(|i| (st, i)))
        .map(|(st, i)| st.signin.accounts[i].ways.iter().filter(|w| w.kind == DEVICE).map(|w| w.key).collect())
        .unwrap_or_default()
}

// Mail signed by a device that was removed from its member's account: theirs,
// and marked, since who holds that device now can sign as it still
fn mark_removed(st: Option<&State>, o: &mut Opened) {
    let Some((a, device)) = &o.claimed else { return };
    let removed = st.and_then(|st| rules::find(&st.signin, a).map(|i| &st.signin.accounts[i].removed));
    if removed.is_some_and(|r| r.contains(device)) {
        o.summary.checks.dmarc = REMOVED_DEVICE.into();
    }
}

// whether a newer member list may still say who sent it
fn to_check(o: &Opened) -> bool {
    o.claimed.is_some() && o.summary.checks.dmarc != REMOVED_DEVICE
}

// An opened message kept as a file of the account's own with its entry:
// a copy this account sealed to itself of what it sent is kept as sent.
// `marks`: what the person did with it while its sender was not checked
fn keep(c: &mut Client, index: &mut Index, (filter, rules): (&spam::Filter, &crate::rules::Now), opened: &Opened, username: Option<&str>, mine: &Key, marks: Option<Entry>) -> Result<(), String> {
    let mut entry = entry_of(filter, opened, username, mine);
    rules.act(&mut entry, &opened.raw);
    if let Some(m) = marks {
        entry.read |= m.read;
        if m.spam.is_some() {
            entry.spam = m.spam;
            entry.labels.retain(|l| l != "filtered");
        }
        entry.labels.extend(m.labels);
        entry.labels.sort();
        entry.labels.dedup();
    }
    c.put(&message_file(&entry), &opened.raw).map_err(|e| e.to_string())?;
    index.add(entry);
    Ok(())
}

pub(crate) fn entry_of(filter: &spam::Filter, opened: &Opened, username: Option<&str>, mine: &Key) -> Entry {
    let mut entry = Entry::new(opened, username);
    // nobody says when it came: it came now
    if entry.received == 0 {
        entry.received = commonty_app_device::device::now();
    }
    let removed = entry.from_removed_device().then_some(opened.claimed).flatten().map(|(a, _)| a);
    if removed.is_some() {
        entry.from = username.unwrap_or_default().to_string();
    }
    if (opened.origin == Origin::Member(*mine) || removed == Some(*mine)) && !opened.summary.sent_to.is_empty() {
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
pub(crate) fn raw_of(d: &Device, e: &Entry) -> Result<Vec<u8>, String> {
    if let Some(one) = arrived::one(d, &e.id) {
        return Ok(Arc::unwrap_or_clone(one.raw));
    }
    let file = message_file(e);
    // not on this device any more, and not deleted: as it was opened here
    if d.read_copy().is_ok_and(|c| !c.is_here(&file) && !lists::gone(&c, e)) {
        if let Some(raw) = opened::get(d, e) {
            return Ok(raw);
        }
    }
    let read = crate::drafts::saves(d).read(&file);
    let raw = read.and_then(|t| t.ok_or_else(|| "not found".into())).map_err(|err| {
        eprintln!("mail: a message cannot be read: {err}");
        NOT_HERE.to_string()
    })?.bytes;
    if blake3::hash(&raw).to_hex().as_str() != e.hash {
        return Err("that message was changed since it was taken in".to_string());
    }
    Ok(raw)
}

/// New messages shown before they are saved, and what is held of them: of a
/// great many at once the rest is shown when it is saved
const AT_ONCE: usize = 20;
const HELD: usize = 8 << 20;

const NOT_HERE: &str = "This email is not on this device and cannot be fetched now.";

const NOT_CHECKED: &str = "Sender not checked yet";

// mail that names a member whose device the list last seen does not know, as
// it is shown until the list can be read again. A copy of this account's own
// mail is not: it is one of the sent once it is judged
fn unchecked(opened: Opened, mine: &Key) -> Option<One> {
    if opened.claimed.is_some_and(|(a, _)| a == *mine) {
        return None;
    }
    let mut entry = Entry::new(&opened, None);
    if entry.received == 0 {
        entry.received = commonty_app_device::device::now();
    }
    entry.attachments = message::count_attachments(&opened.raw);
    Some(One { entry, start: words::of_text(&message::text_of(&opened.raw)), raw: Arc::new(opened.raw), unchecked: true })
}

/// Mail on the boxes that does not open here, a line each with nothing of
/// what is in it: it stays there and is looked at again
#[derive(Default)]
struct NotOpened(Vec<String>);
impl commonty_app_device::sitting::OfSitting for NotOpened {
    const APP: &'static str = "mail";
}

fn not_opened(d: &Device, now: Vec<String>) {
    let Some(s) = d.this_sitting() else { return };
    let changed = s.memory(|n: &mut NotOpened| std::mem::replace(&mut n.0, now.clone()) != now);
    if changed == Some(true) {
        d.tell_page("mail");
    }
}

const PENDING: &str = "Mail protection is pending. Incoming queue copies are being kept until the saved mail is recoverable.";

fn aliases_file(d: &Device, account: &Key) -> std::path::PathBuf {
    d.dir.join(format!("mail-aliases-{}.json", hex::encode(account)))
}

// this device's own copy of the account's list (lists.rs)
pub(crate) fn last_list(d: &Device, account: &Key) -> std::path::PathBuf {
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
    let folders = crate::folders::here(d).names();
    let looks = records::here::<Labels>(d, LABELS);
    let (late, now) = (records::here::<Later>(d, LATER), records::now());
    let elsewhere = f.spam || f.sent || f.archived || f.trash || f.folder.is_some();
    let searched = f.text.as_deref().is_some_and(|t| !t.is_empty());
    // the inbox itself: a label, an address and a search have what is put off too
    let inbox = !(elsewhere || searched || f.snoozed || f.label.is_some() || f.to.is_some());
    let awake: Vec<&Entry> = all.iter().copied().filter(|e| late.asleep(e, now).is_none()).collect();
    // where each stands: one that came back by when it did; of those put off
    // the soonest first
    let at = |e: &Entry| if f.snoozed { late.asleep(e, now).map_or(0, |u| u64::MAX - u) } else if inbox { late.back(e, now).map_or(e.received, |u| u.max(e.received)) } else { e.received };
    let mut shown: Vec<&Entry> = if inbox { awake.clone() } else if f.snoozed { all.iter().copied().filter(|e| late.asleep(e, now).is_some()).collect() } else { all.clone() };
    if (inbox || f.snoozed) && shown.iter().any(|e| at(e) != e.received) {
        shown.sort_by(|a, b| (at(b), &b.id).cmp(&(at(a), &a.id)));
    }
    let list = d.with_client(|c| {
        let filter = Filter {
            unread: f.unread,
            members_only: f.members_only,
            label: f.label.clone(),
            to: f.to.clone(),
            spam: f.spam,
            sent: f.sent,
            archived: f.archived,
            trash: f.trash,
            everywhere: searched && !elsewhere,
            folder: f.folder.clone(),
            folders: folders.clone(),
            text: None,
        };
        // a search shows each message it finds
        let threads = (!f.spam && f.text.as_deref().is_none_or(str::is_empty)).then(|| lists::Threads::new(&all, f.trash));
        let page = lists::page(c, &shown, &at, threads.as_ref(), &filter, asked.as_ref(), &mut search, f.after.as_deref(), f.limit);
        read = page.texts;
        if let Some(words) = &words {
            let not_known = page.entries.iter().take(LOOKED).filter(|e| !words.words.contains_key(&e.id));
            missing = not_known.filter(|e| c.is_here(&message_file(e))).map(|e| (*e).clone()).collect();
            found = words::in_short(read.iter().filter(|(id, _)| !words.words.contains_key(*id)));
            deleted = page.deleted.into_iter().filter(|id| words.words.contains_key(id)).collect();
        }
        let labels = looks.ordered(lists::labels(c, &all).into_iter().filter(|l| !folders.contains(l)).collect());
        let list = MailList {
            protection_warning: None,
            entries: page.entries.into_iter().map(|e| {
                let whole = threads.as_ref().map(|t| t.with(e)).unwrap_or_default();
                MailEntry { read: e.read && whole.iter().all(|m| m.read), starred: labels::starred(e, whole), conversation: ids_of(whole), start: words.as_ref().and_then(|w| w.words.get(&e.id)).cloned().or_else(|| arrived::one(d, &e.id).map(|o| o.start)).unwrap_or_default(), snoozed: late.asleep(e, now), back: late.back(e, now), ..seen(d, e) }
            }).collect(),
            unread: lists::unread(c, &awake),
            addresses: Vec::new(),
            colours: looks.colours(&labels),
            labels,
            folders: crate::folders::shown(&folders, &all),
            not_opened: d.this_sitting().and_then(|s| s.memory(|n: &mut NotOpened| n.0.clone())).unwrap_or_default(),
            wakes: late.next(&all, now),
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
pub(crate) fn entry_in(d: &Device, list: &[&Entry], id: &str) -> Result<Entry, String> {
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

/// The attachment being handed to the file viewer, between its parts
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

pub(crate) fn view(e: &Entry) -> MailEntry {
    // outside mail: the From header's display name, decoded, and whether it
    // dresses itself as another address
    let removed = e.from_removed_device();
    let (from, spoofed) = if e.member || removed {
        (e.from.clone(), false)
    } else {
        let name = message::display_name(&e.from);
        let spoofed = message::spoofed(&name, &e.from_address);
        (if name.is_empty() { e.from_address.clone() } else { name }, spoofed)
    };
    let label = if e.member {
        String::new()
    } else if removed {
        "removed".into()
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
        can_reply: e.member || removed,
        sent: e.sent,
        spoofed,
        attachments: e.attachments,
        conversation: Vec::new(),
        start: String::new(),
        snoozed: None,
        back: None,
        starred: e.starred(),
    }
}

// the same, and whether its sender is still to be checked
fn seen(d: &Device, e: &Entry) -> MailEntry {
    let v = view(e);
    MailEntry { label: if e.unverified && arrived::waits(d, &e.id) { "unchecked".into() } else { v.label }, ..v }
}

/// What the person marks of messages; none: left as it is
#[derive(Default)]
pub struct Marks {
    pub read: Option<bool>,
    pub spam: Option<bool>,
    pub archived: Option<bool>,
    pub trashed: Option<bool>,
}

/// What mail.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait MailExt {
    fn mail_hold(&self, key: Arc<dyn DeviceKey>) -> Result<HttpHold, String>;
    #[cfg(target_os = "android")]
    fn leave_push_address(&self, subscription: Option<Value>, notify: Option<String>) -> Result<(), String>;
    fn addresses(&self, account: &Key) -> Vec<String>;
    /// Old mail from these files (old.rs), behind the window: how far it is
    fn bring_old(&self, files: Vec<std::path::PathBuf>) -> Result<Value, String>;
    fn aliases(&self, account: &Key, key: &Arc<dyn DeviceKey>) -> Result<Vec<Alias>, String>;
    fn take_in_mail(&self) -> Result<usize, String>;
    fn mark(&self, ids: &[String], marks: &Marks) -> Result<Vec<String>, String>;
    fn mail(&self, op: &Mail) -> Result<Value, String>;
    fn send_plain(&self, to: &str, subject: &str, body: &str, confirm: Option<&str>) -> Result<Value, String>;
    fn alias_call(&self, key: Arc<dyn DeviceKey>, op: &str, fields: Value) -> Result<Value, String>;
    fn list_mail(&self, f: &MailFilter) -> Result<(Vec<MailEntry>, usize), String>;
    fn to_say(&self) -> Option<(u64, Value)>;
    fn attach_picked(&self, files: &[DraftFile], picked: &[Picked], size: PhotoSize) -> Result<Value, String>;
    #[cfg(any(test, target_os = "android"))]
    fn attach_taken(&self, files: &[DraftFile], taken: Vec<(String, Vec<u8>)>, size: PhotoSize) -> Result<Value, String>;
    fn attach_files(&self, files: &[DraftFile], picked: Vec<(String, Vec<u8>)>) -> Result<Value, String>;
    fn with_message<T>(&self, id: &str, f: impl FnOnce(&[u8]) -> Result<T, String>) -> Result<T, String>;
    #[cfg(not(target_os = "android"))]
    fn attachment_name(&self, id: &str, index: usize) -> Result<String, String>;
    #[cfg(not(target_os = "android"))]
    fn save_attachment(&self, id: &str, index: usize, to: &Path) -> Result<(), String>;
    #[cfg(not(target_os = "android"))]
    fn save_attachments(&self, id: &str, into: &Path) -> Result<usize, String>;
    #[cfg(any(test, target_os = "android"))]
    fn zipped_attachments(&self, id: &str) -> Result<(String, Vec<u8>, usize), String>;
    fn attachment(&self, id: &str, index: usize) -> Result<(String, Vec<u8>), String>;
    fn attachment_part(&self, id: &str, index: usize, start: u64, len: u64) -> Result<Played, String>;
    fn mail_link(&self, id: &str, index: usize) -> Result<String, String>;
    fn mail_page(&self, id: &str, when: &str, pictures: bool) -> Result<String, String>;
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

    fn bring_old(&self, files: Vec<std::path::PathBuf>) -> Result<Value, String> {
        old::start(self, files).map(|s| json!(s))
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
        let marker = self.dir.join(format!("mail-repaired-1-{}", hex::encode(account)));
        let me = self.bound().map(|b| b.username).unwrap_or_default();
        let domain = self.cfg.domain.clone();
        let last = last_list(self, &account);
        let sitting = self.this_sitting().ok_or("locked")?;
        let mut read_texts = std::collections::BTreeMap::new();
        let open = |c: &Client, sealed: &Sealed, st: Option<&State>| {
            let gen = sealed.head.gen;
            let (Some(secret), Ok(gk)) = (secret_for(c.ring(), gen), c.ring().gen(gen)) else {
                return Err(format!("this device does not have key {gen}"));
            };
            let me = Me { public: mail_public(gk), addresses: &addresses, hold_keys: &hold_keys };
            let mut opened = open_mail(&secret, sealed, &me, |a| devices_in(st, a)).map_err(|e| format!("{e:?}"))?;
            mark_removed(st, &mut opened);
            let from = match opened.origin {
                Origin::Member(a) => Some(a),
                _ => opened.claimed.map(|(a, _)| a),
            };
            let username = from.and_then(|a| st.and_then(|st| st.username(&a)));
            Ok((opened, username))
        };
        // the member list read again, once a look, for mail whose sender the
        // one last seen does not know, and whether the users service answered:
        // without it this is what was known before, or a copy of it, and who
        // is not in it is judged later
        let newer = std::cell::OnceCell::new();
        let read_again = || {
            let before = self.users_answered();
            let st = self.fresh_state().ok();
            (st, self.users_answered() > before)
        };
        let (mut waits, mut judged, mut saved) = (Vec::new(), Vec::new(), false);
        // what waits on the boxes, asked first, and shown before any of it is
        // saved: the list is written whole, and synced
        let known = lists::here(self, &last).ok();
        if let Some((known, _)) = &known {
            arrived::listed(self, |id| known.saved(id));
        }
        let known = known.as_ref().map(|k| k.0.all());
        let filter = lists::filter_here(self);
        let rules = crate::rules::now(self);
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
                        let new = !known.iter().any(|e| e.id == id) && !first.iter().any(|o| o.entry.id == id) && !arrived::waits(self, &id);
                        match new.then(|| open(c, &sealed, st.as_ref())) {
                            Some(Ok((opened, _))) if to_check(&opened) => first.extend(unchecked(opened, &account)),
                            Some(Ok((opened, username))) => {
                                let start = words::of_text(&message::text_of(&opened.raw));
                                let mut entry = entry_of(&filter, &opened, username.as_deref(), &account);
                                rules.act(&mut entry, &opened.raw);
                                first.push(One { entry, raw: Arc::new(opened.raw), start, unchecked: false });
                            }
                            _ => {}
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
        // asked before the client is lent, so that no change waits for the
        // users service
        if !waiting.is_empty() && arrived::any_waits(self) {
            let _ = newer.set(read_again());
        }
        // lent, not held: the boxes and the mail service are asked over the
        // network, and nothing that only reads waits for that
        let done = self.by("mail").with_client_lent(|c| {
            // nothing waits and the list is as it was last seen through:
            // nothing of it is read, however long it is
            if waiting.is_empty() {
                not_opened(self, Vec::new());
            }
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
            // by message: a box each may have it
            let mut closed = std::collections::BTreeMap::new();
            for (n, (store, name)) in waiting.into_iter().enumerate() {
                let Some(bytes) = fetched.remove(&n).or_else(|| store.get(&name).ok()) else { continue };
                let short = name.rsplit('/').next().unwrap_or_default();
                let short = short.split('.').next().unwrap_or_default().to_string();
                let sealed = match Sealed::decode(&bytes) {
                    Ok(sealed) => sealed,
                    Err(e) => {
                        closed.insert(short, format!("{} bytes: {e:?}", bytes.len()));
                        continue;
                    }
                };
                // an id already taken in: the box's copy is a duplicate
                // (or an attempt to replace it) and is dropped unread
                let id = commonty_mail::member::hex(&sealed.head.id);
                if listed.contains(&id) {
                    taken.push((store, name));
                    continue;
                }
                let mut got = open(c, &sealed, st.as_ref());
                if got.as_ref().is_ok_and(|(o, _)| to_check(o)) {
                    let (st, answered) = newer.get_or_init(read_again);
                    if let Some(st) = st {
                        got = open(c, &sealed, Some(st));
                    }
                    if !answered && got.as_ref().is_ok_and(|(o, _)| to_check(o)) {
                        if let (Ok((o, _)), false) = (got, waits.contains(&id)) {
                            arrived::wait(self, unchecked(o, &account), HELD);
                            waits.push(id);
                        }
                        continue;
                    }
                }
                let (opened, username) = match got {
                    Ok(got) => got,
                    Err(why) => {
                        closed.insert(id, format!("{} bytes, key {}: {why}", bytes.len(), sealed.head.gen));
                        continue;
                    }
                };
                let marks = arrived::judged(self, &id);
                if marks.is_some() {
                    judged.push(id.clone());
                }
                keep(c, &mut index, (&filter, &rules), &opened, username.as_deref(), &account, marks)?;
                said.insert(id.clone(), message::searched(&opened.raw));
                listed.insert(id);
                new += 1;
                taken.push((store, name));
            }
            closed.retain(|id, _| !listed.contains(id));
            not_opened(self, closed.into_iter().map(|(id, why)| format!("{id}: {why}")).collect());
            if taken.is_empty() {
                if read.is_some() && waits.is_empty() {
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
            saved = true;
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
        // (one whose sender was checked just now with what was marked of it)
        if saved {
            arrived::done(self, &judged);
        } else {
            arrived::not_saved(self, &judged);
        }
        let shown: Vec<String> = shown.into_iter().filter(|id| !waits.contains(id) && !judged.contains(id)).collect();
        arrived::done(self, &shown);
        texts::add(self, &read_texts);
        done
    }

    /// What the person marks of messages, as one change of the list. One of
    /// several that is gone meanwhile, or is not for this mark, is passed over.
    /// Answers those it changed
    fn mark(&self, ids: &[String], &Marks { read, spam, archived, trashed }: &Marks) -> Result<Vec<String>, String> {
        arrived::settled(self, ids);
        let mut changed = Vec::new();
        // the messages' words for the filter, read before the mark
        let mut raws = std::collections::HashMap::new();
        if spam.is_some() {
            let account = self.account_key()?;
            let (index, _) = lists::here(self, &last_list(self, &account))?;
            let ids: std::collections::HashSet<&String> = ids.iter().collect();
            for e in index.all().into_iter().filter(|e| ids.contains(&e.id)) {
                raws.insert(e.id.clone(), raw_of(self, e).unwrap_or_default());
            }
        }
        let one = |e: &mut Entry, changed: &mut Vec<String>| {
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
            if let Some(t) = trashed {
                e.labels.retain(|l| l != TRASHED);
                if t {
                    e.labels.push(TRASHED.into());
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
                changed.push(e.id.clone());
            }
            Ok((was, guessed, spam_text(e, raws.get(&e.id).map_or(&[][..], Vec::as_slice))))
        };
        let mut all = |index: &mut Index| {
            changed.clear();
            let (done, not): (Vec<_>, Vec<_>) = lists::those(index, ids).map(|e| one(e, &mut changed)).partition(Result::is_ok);
            match not.into_iter().find_map(Result::err) {
                why if done.is_empty() && !ids.is_empty() => Err(why.unwrap_or_else(|| "no such message".into())),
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
            Mail::DraftSave { id, text, on } => {
                let kept = crate::drafts::save(self, id, text, on.as_deref())?;
                crate::photos::saved(self);
                return Ok(kept);
            }
            Mail::DraftKeepOpen { open } => return crate::drafts::keep_open(&self.dir, open.as_ref()).map(|()| json!({ "ok": true })),
            _ => {}
        }
        let account = self.account_key()?;
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let v = match op {
            // nothing here waits for the network or the recovery step
            Mail::List { filter } => {
                let (mut list, _) = listed(self, filter)?;
                // the status is a walk of every file: asked for only when it
                // is said
                list.protection_warning = if !commonty_storage::protection::ON {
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
                let filed = crate::folders::settle(self).unwrap_or_else(|e| {
                    eprintln!("mail: the folders are looked at later: {e}");
                    false
                });
                let looks = records::settled::<Labels>(self, LABELS);
                let signed = records::settled::<Signature>(self, SIGNATURE) | records::settled::<Groups>(self, GROUPS) | records::settled::<Later>(self, LATER);
                let changed = filed || looks || signed || *taken.as_ref().unwrap_or(&0) > 0 || before != self.addresses(&account);
                json!({ "changed": changed })
            }
            Mail::Open { id, quietly } => {
                // a message opens from this device's copy when the list
                // cannot be written; it is marked read once it can
                let (index, behind) = lists::here(self, &last_list(self, &account))?;
                let all = index.all();
                let mut e = entry_in(self, &all, id)?;
                let raw = raw_of(self, &e)?;
                let mut said = std::collections::BTreeMap::from([(e.id.clone(), message::searched(&raw))]);
                if !quietly && !e.read && !behind {
                    arrived::settled(self, std::slice::from_ref(id));
                    let read = lists::change(self, |index| index.get_mut(id).map(|e| e.read = true).ok_or_else(|| "no such message".into()));
                    if let Err(e) = read {
                        eprintln!("mail: a message opened, not marked read: {e}");
                    }
                }
                e.read |= !quietly;
                let threads = lists::Threads::new(&all, e.trashed());
                let whole = threads.with(&e);
                let (late, now) = (records::here::<Later>(self, LATER), records::now());
                let entry = MailEntry { starred: labels::starred(&e, whole), conversation: ids_of(whole), snoozed: late.asleep(&e, now), back: late.back(&e, now), ..seen(self, &e) };
                let waits = entry.label == "unchecked";
                let others: Vec<&Entry> = whole.iter().copied().filter(|m| m.id != e.id).collect();
                let conversation = others[others.len().saturating_sub(TURNS)..].iter().map(|m| MailTurn {
                    entry: view(m),
                    // (one not readable here says who and when)
                    start: raw_of(self, m).map(|raw| {
                        said.insert(m.id.clone(), message::searched(&raw));
                        start_of(&raw)
                    }).unwrap_or_default(),
                }).collect();
                words::seen(self, said);
                let shown = message::show(&raw);
                let (people, answer, answer_all) = send::people_of(self, &account, &entry, &raw);
                let m = MailMessage {
                    no_reply: (!entry.can_reply).then(|| if waits { NOT_CHECKED } else { NO_REPLY }.to_string()),
                    entry,
                    conversation,
                    text: shown.text,
                    html: shown.html,
                    links: shown.links,
                    unsubscribe: shown.unsubscribe,
                    parts: shown.parts,
                    emoji: shown.emoji,
                    attachments: shown.attachments,
                    token: self.files_token()?,
                    blocked: shown.blocked,
                    pictures: if e.spam == Some(true) { 0 } else { shown.remote.len() },
                    note: shown.note,
                    people,
                    answer,
                    answer_all,
                };
                if !waits {
                    opened::keep(self, &e, raw);
                }
                json!(m)
            }
            Mail::Mark { id, read, spam } => {
                self.mark(std::slice::from_ref(id), &Marks { read: *read, spam: *spam, ..Marks::default() })?;
                opened::marked(self, *spam);
                json!({ "ok": true })
            }
            Mail::MarkAll { ids, read, spam, archived, trashed } => {
                let changed = self.mark(ids, &Marks { read: *read, spam: *spam, archived: *archived, trashed: *trashed })?;
                opened::marked(self, *spam);
                json!({ "ok": true, "ids": changed })
            }
            Mail::Label { ids, label, on } => {
                let label = label.trim();
                if label.is_empty() || label.len() > 40 || label.chars().any(char::is_control) {
                    return Err("a label is 1 to 40 characters".into());
                }
                if *on {
                    crate::folders::labelled(self, label)?;
                }
                arrived::settled(self, ids);
                lists::change(self, |index| {
                    let mut any = false;
                    // one of several that is gone meanwhile is passed over
                    for e in lists::those(index, ids) {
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
            Mail::Star { ids, on } => {
                labels::star(self, ids, *on)?;
                json!({ "ok": true })
            }
            Mail::Snooze { emails } => json!({ "was": later::snooze(self, emails)? }),
            Mail::Signature => json!(signature::shown(self)),
            Mail::SignatureSave { text } => {
                signature::save(self, text)?;
                json!({ "ok": true })
            }
            Mail::SignatureDrop { text } => {
                signature::drop_copy(self, text)?;
                json!({ "ok": true })
            }
            Mail::Groups => json!(groups::all(self)),
            Mail::GroupSave { id, name, people } => {
                groups::save(self, id.as_deref(), name, people)?;
                json!({ "ok": true })
            }
            Mail::GroupDelete { id } => {
                groups::let_go(self, id)?;
                json!({ "ok": true })
            }
            Mail::LabelColour { label, colour } => {
                labels::colour(self, label, colour.as_deref())?;
                json!({ "ok": true })
            }
            Mail::LabelPut { label, before } => {
                labels::put(self, label, before.as_deref())?;
                json!({ "ok": true })
            }
            Mail::Send { to, cc, bcc, subject, body, confirm, files, draft } | Mail::CheckSend { to, cc, bcc, subject, body, confirm, files, draft } => {
                let attached = crate::drafts::attached(self, files)?;
                let letter = Letter { to, cc, bcc, subject, body, confirm, files: &attached };
                match send::send(self, &letter, draft.as_ref(), matches!(op, Mail::CheckSend { .. }))? {
                    Sent::Done(None) => json!({ "ok": true }),
                    Sent::Done(Some(why)) => json!({ "ok": true, "notKept": why }),
                    Sent::Aliases(whose) => json!({ "ok": false, "aliases": whose }),
                    Sent::Later | Sent::Full => json!({ "ok": true, "waits": true }),
                    Sent::Stopped => return Err("This was changed meanwhile: not sent".into()),
                }
            }
            Mail::Forward { id } => {
                let files = self.with_message(id, |raw| {
                    Ok(message::show(raw).attachments.iter().filter_map(|p| message::attachment(raw, p.index)).map(|(name, _, bytes)| (name, bytes)).collect::<Vec<_>>())
                })?;
                self.attach_files(&[], files)?
            }
            Mail::OpenedSize => json!({ "size": opened::size(self)? }),
            Mail::ClearOpened => {
                opened::clear(self)?;
                json!({ "ok": true })
            }
            Mail::BringOld => return Err("choosing files is not built on this system".into()),
            Mail::BringFrom { address, password, server } => json!(old::start_from(self, crate::server::mailbox(address, password, server.as_deref())?)?),
            Mail::OldState => json!(old::state(self)),
            Mail::StopOld => {
                old::stop(self);
                json!({ "ok": true })
            }
            Mail::SendLater { id, when, confirm } => {
                crate::drafts::send_at(self, id, *when, confirm)?;
                json!({ "ok": true })
            }
            Mail::SendSoon { id, confirm } => {
                crate::drafts::pressed(self, id, confirm.as_ref())?;
                json!({ "ok": true })
            }
            Mail::SendWaiting { but } => send::send_waiting(self, but)?,
            Mail::Move { moves } => json!({ "was": crate::folders::put(self, moves)? }),
            Mail::FolderMake { name, within } => json!({ "folder": crate::folders::make(self, name, within.as_deref())? }),
            Mail::FolderRename { folder, name } => json!({ "folder": crate::folders::rename(self, folder, name)? }),
            Mail::Rules => json!(crate::rules::all(self)?),
            Mail::RuleSave { id, rule } => json!({ "id": crate::rules::save(self, id.as_deref(), rule.clone())? }),
            Mail::RuleRemove { id } => {
                crate::rules::remove(self, id)?;
                json!({ "ok": true })
            }
            Mail::RuleLook { rule } => json!(crate::rules::look(self, rule.clone())?),
            Mail::RuleRun { rule } => {
                let (count, run) = crate::rules::run(self, rule.clone())?;
                json!({ "count": count, "run": run })
            }
            Mail::RuleUndo { run } => json!({ "count": crate::rules::undo(self, *run)? }),
            Mail::FolderRemove { folder } => {
                let (folders, was) = crate::folders::remove(self, folder)?;
                json!({ "folders": folders, "was": was })
            }
            Mail::Outside => json!(crate::outside::standing(self, &account)?),
            Mail::Drafts => json!(crate::drafts::list(self)?),
            Mail::DraftOpen { id } => crate::drafts::open(self, id)?,
            Mail::DraftHold { id, held } => {
                crate::drafts::hold(self, id, *held)?;
                json!({ "ok": true })
            }
            Mail::DraftRemove { draft } => {
                crate::drafts::remove(self, &draft.id, &draft.stamp)?;
                json!({ "ok": true })
            }
            Mail::DraftLastOpen => crate::drafts::last_open(&self.dir)?,
            Mail::DraftSave { .. } | Mail::DraftKeepOpen { .. } => return Err("kept above".into()),
            Mail::Look { id, index } => {
                let (name, bytes) = self.attachment(id, *index)?;
                json!(commonty_app_core::commands::view(&name, &bytes))
            }
            Mail::Pictures { id } => crate::pictures::of(self, id)?,
            Mail::Shared => {
                #[cfg(target_os = "android")]
                let given = commonty_app_device::android::opened_share();
                #[cfg(not(target_os = "android"))]
                let given: Option<commonty_app_core::commands::Shared> = None;
                json!(given)
            }
            Mail::PhotoSizes { files } => json!(crate::photos::sizes(self, files)?),
            Mail::PhotoSize { files, size } => json!(crate::photos::resize(self, files, *size)?),
            Mail::AttachShared { files, size } => self.attach_picked(files, &commonty_app_device::shared_in::files(), *size)?,
            Mail::AttachPasted { files, pasted } => {
                let bytes = |p: &commonty_app_core::commands::Pasted| Ok((p.name.clone(), base64::engine::general_purpose::STANDARD.decode(&p.base64).map_err(|e| e.to_string())?));
                self.attach_files(files, pasted.iter().map(bytes).collect::<Result<_, String>>()?)?
            }
            Mail::Attach { .. } | Mail::AttachDropped { .. } | Mail::Save { .. } | Mail::SaveAll { .. } | Mail::OpenLink { .. } | Mail::Print { .. } => {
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
        let confirm = confirm.map(|who| (send::address(self, to), who.to_string())).into_iter().collect();
        let letter = Letter { to, cc: "", bcc: "", subject, body, confirm: &confirm, files: &[] };
        Ok(match send::send(self, &letter, None, false)? {
            Sent::Done(None) => json!({ "ok": true }),
            Sent::Done(Some(why)) => json!({ "ok": true, "notKept": why }),
            Sent::Later | Sent::Full | Sent::Stopped => return Err("The mail service did not answer: not sent".into()),
            Sent::Aliases(whose) => json!({ "ok": false, "aliasOf": whose.into_values().next() }),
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

    /// The newest unread mail of the inbox, and when it came, as a phone's
    /// notice says it: {id, who, subject, reply}. A member by name, mail from
    /// outside by the address its checks passed for; none for any other
    fn to_say(&self) -> Option<(u64, Value)> {
        let e = self.list_mail(&MailFilter { unread: true, ..Default::default() }).ok()?.0.into_iter().max_by_key(|e| e.received)?;
        let who = match e.label.as_str() {
            "" if e.member => &e.from,
            "verified" => &e.from_address,
            _ => return None,
        };
        Some((e.received, json!({ "id": e.id, "who": who, "subject": e.subject, "reply": e.can_reply })))
    }

    /// A draft's files and those the person picked, each kept on this device
    fn attach_picked(&self, files: &[DraftFile], picked: &[Picked], size: PhotoSize) -> Result<Value, String> {
        self.account_key()?;
        let picked: Vec<_> = picked.iter().cloned().map(crate::photos::From::Picked).collect();
        Ok(json!(crate::photos::attach(self, files, &picked, size)?))
    }

    /// Photos just taken, whose files are gone
    #[cfg(any(test, target_os = "android"))]
    fn attach_taken(&self, files: &[DraftFile], taken: Vec<(String, Vec<u8>)>, size: PhotoSize) -> Result<Value, String> {
        self.account_key()?;
        let taken: Vec<_> = taken.into_iter().map(|(name, b)| crate::photos::From::Bytes(name, Arc::new(b))).collect();
        Ok(json!(crate::photos::attach(self, files, &taken, size)?))
    }

    /// Files to attach as (name, bytes), however they were picked
    fn attach_files(&self, files: &[DraftFile], picked: Vec<(String, Vec<u8>)>) -> Result<Value, String> {
        self.account_key()?;
        let mut all = crate::drafts::attached(self, files)?;
        let mut kept = files.to_vec();
        for (name, bytes) in picked {
            if bytes.len() > message::MOST {
                return Err(message::TOO_LARGE.into());
            }
            let name = message::safe_file_name(&name);
            all.push(Attached { mime: message::mime_for(&name).into(), name: name.clone(), bytes });
            if !message::fits(&all, "") {
                return Err(message::TOO_LARGE.into());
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

    /// A message as a page for paper, under who it is from and to and `when`
    /// it came. `pictures`: with those on other servers that the person has
    /// shown in it now
    fn mail_page(&self, id: &str, when: &str, pictures: bool) -> Result<String, String> {
        let account = self.account_key()?;
        let e = entry_in(self, &lists::here(self, &last_list(self, &account))?.0.all(), id)?;
        let (raw, v) = (raw_of(self, &e)?, seen(self, &e));
        let came = if pictures { crate::pictures::shown(self, id) } else { Default::default() };
        let (shown, people) = (message::show_with(&raw, &came), message::people(&raw));
        // as over an open message: an address that dresses up as another is said alone
        let mut from = if v.from_address.is_empty() || v.from == v.from_address { v.from.clone() } else if v.spoofed { v.from_address.clone() } else { format!("{} <{}>", v.from, v.from_address) };
        if v.label == "unverified" || v.label == "unchecked" {
            from += " (sender not verified)";
        }
        let to = if people.to.is_empty() { v.to.clone() } else { people.to.join(", ") };
        let files = shown.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
        let all = [("From", from), ("To", to), ("Cc", people.cc.join(", ")), ("Bcc", people.bcc.join(", ")), ("Date", when.chars().take(80).collect()), ("Attached", files)];
        let said: Vec<_> = all.into_iter().filter(|(_, s)| !s.is_empty()).collect();
        Ok(message::print_page(if v.subject.is_empty() { "(no subject)" } else { &v.subject }, &said, &shown))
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

    /// All of a message's, in the folder the person picked, each beside what is
    /// there already. Answers how many
    #[cfg(not(target_os = "android"))]
    fn save_attachments(&self, id: &str, into: &Path) -> Result<usize, String> {
        let all = self.with_message(id, |raw| Ok(message::attachments(raw)))?;
        for (name, bytes) in &all {
            commonty_app_core::files::add_file(into, name, bytes)?;
        }
        Ok(all.len())
    }

    /// All of a message's as one zip, named as its subject: that name, the zip
    /// and how many are in it. Kept as they are, not packed smaller: most are
    /// already
    #[cfg(any(test, target_os = "android"))]
    fn zipped_attachments(&self, id: &str) -> Result<(String, Vec<u8>, usize), String> {
        let account = self.account_key()?;
        let subject = view(&entry_in(self, &lists::here(self, &last_list(self, &account))?.0.all(), id)?).subject;
        let all = self.with_message(id, |raw| Ok(message::attachments(raw)))?;
        let as_is = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let (mut out, mut had) = (zip::ZipWriter::new(std::io::Cursor::new(Vec::new())), std::collections::HashSet::new());
        for (name, bytes) in &all {
            // (a disk may take "A.txt" and "a.txt" for one)
            let name = (1..).map(|n| commonty_app_core::files::numbered(name, n)).find(|n| had.insert(n.to_lowercase())).unwrap_or_default();
            out.start_file(name, as_is).map_err(|e| e.to_string())?;
            std::io::Write::write_all(&mut out, bytes).map_err(|e| e.to_string())?;
        }
        let bytes = out.finish().map_err(|e| e.to_string())?.into_inner();
        let name = if subject.trim().is_empty() { "Attachments".into() } else { subject };
        Ok((message::safe_file_name(&format!("{}.zip", name.chars().take(80).collect::<String>())), bytes, all.len()))
    }

    /// One attachment's name and bytes, for a save dialog that takes them
    fn attachment(&self, id: &str, index: usize) -> Result<(String, Vec<u8>), String> {
        self.with_message(id, |raw| message::attachment(raw, index).map(|a| (a.0, a.2)).ok_or_else(|| "no such attachment".into()))
    }

    /// A part of one attachment for the file viewer, at most PIECE. The message
    /// is opened once for all of them, and the file let go with its last one;
    /// nothing is given once locked
    fn attachment_part(&self, id: &str, index: usize, start: u64, len: u64) -> Result<Played, String> {
        let sitting = self.this_sitting().ok_or("locked")?;
        let which = format!("{id} {index}");
        let held = sitting.memory(|l: &mut Looked| l.0.take()).ok_or("locked")?.filter(|(w, _)| *w == which);
        let all = match held {
            Some((_, b)) => b,
            None => Arc::new(self.attachment(id, index)?.1),
        };
        let at = usize::try_from(start).ok().filter(|at| *at < all.len()).ok_or("past the file's end")?;
        let end = all.len().min(at + PIECE.min(usize::try_from(len).unwrap_or(PIECE)));
        let (bytes, total) = (all[at..end].to_vec(), all.len() as u64);
        sitting.memory(|l: &mut Looked| if end < all.len() { l.0 = Some((which, all)); }).ok_or("locked")?;
        Ok(Played { bytes, start, total })
    }

    /// A link of a message, as listed with it, for the system browser
    fn mail_link(&self, id: &str, index: usize) -> Result<String, String> {
        self.with_message(id, |raw| message::link(raw, index))
    }

    // the member mail keys last seen, kept in the app's data folder and
    // nowhere else
    fn load_seen_keys(&self, users: &commonty_app_device::signin::Users) -> Result<(), String> {
        use commonty_accounts::users::hex32;
        let row = |(k, s, g): (String, u64, u64)| Some((hex32(&k).ok()?, s, g));
        let seen = trust::read(&self.dir, trust::MAIL_KEYS, row)?;
        // the keys only let more through: without them a count that began
        // again is refused, as before. An earlier version may have moved the
        // counts on since, and a key of another count says nothing
        let row = |(k, s, g, key): (String, u64, u64, String)| Some(((hex32(&k).ok()?, s, g), hex32(&key).ok()?));
        let keys: std::collections::HashMap<_, _> = trust::read(&self.dir, trust::MAIL_KEYS_WHOLE, row).unwrap_or_default().into_iter().collect();
        users.remember_mail_keys(&seen.into_iter().map(|at| (at.0, at.1, at.2, keys.get(&at).copied())).collect::<Vec<_>>());
        Ok(())
    }

    fn save_seen_keys(&self, users: &commonty_app_device::signin::Users) -> Result<(), String> {
        let seen = users.mail_keys_seen();
        let v: Vec<(String, u64, u64)> = seen.iter().map(|(k, s, g, _)| (hex::encode(k), *s, *g)).collect();
        trust::write(&self.dir, trust::MAIL_KEYS, &v)?;
        let keys: Vec<(String, u64, u64, String)> = seen.iter().filter_map(|(k, s, g, key)| Some((hex::encode(k), *s, *g, hex::encode((*key)?)))).collect();
        // one that is damaged begins anew, and a mail goes without it
        let kept = trust::write(&self.dir, trust::MAIL_KEYS_WHOLE, &keys)
            .or_else(|_| commonty_storage::kept::write_twice(&self.dir.join(trust::MAIL_KEYS_WHOLE), &serde_json::to_vec(&keys).unwrap_or_default()).map_err(|e| e.to_string()));
        if let Err(e) = kept {
            eprintln!("mail: the keys seen are not kept: {e}");
        }
        Ok(())
    }
}
