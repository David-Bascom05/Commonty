//! Mail's drafts (docs/design/email.md, Drafts): one saved name a draft,
//! `mail/drafts/<id>`, holding who it is to, the subject, the text and the
//! list of attached files, saved through core's one way to save
//! (commonty_app_device::saves). Each attached file is kept in storage under
//! a random name; its hash is in the draft alone, which is sealed.
//! A draft changed on two devices holds both texts until the person removes
//! one.
use commonty_app_core::commands::{Begun, DraftFile, DraftRef, DraftText};
use commonty_app_core::message::{self, Attached};
use commonty_app_device::device::Device;
use commonty_app_device::saves::{NotSaved, Saves, Stamp, MOST_BYTES, MOST_WAITING_BYTES};
use commonty_storage::boxes::atomic_write;
use commonty_storage::kept;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const NAMES: &str = "mail/drafts/";
// the attached files in storage
const STORED: &str = "mail/drafts-files/";
// the draft the window has open, in the app's folder
const OPEN: &str = "mail-open.json";
const WHICH: &str = "which draft was open";
// a file a draft being sent, by its id
const SENDING: &str = "mail-sending";
// a file a draft that goes as soon as the mail service answers, by its id
const WAITING: &str = "mail-waiting";
// said once something saved here was found damaged
const SET_ASIDE: &str = "Something saved on this device is damaged and does not open. It is set aside, not deleted.";

// a file Mail keeps here that gave no answer. A draft may be the only copy of
// what a person wrote, and what is kept of one is read the same way: no file
// is nothing, one that cannot be read now (`now`) is said and left alone, one
// that does not open is set aside, never deleted, and said
struct Unread {
    now: bool,
    say: String,
}

fn note_at<T: DeserializeOwned>(path: &Path, what: &str) -> Result<Option<T>, Unread> {
    let now = |e: std::io::Error| Unread { now: true, say: format!("{what} cannot be read now: {e}") };
    let Some(bytes) = kept::read(path).map_err(now)? else { return Ok(None) };
    if let Ok(v) = serde_json::from_slice(&bytes) {
        return Ok(Some(v));
    }
    kept::set_aside(path, &bytes).and_then(|_| std::fs::remove_file(path)).map_err(now)?;
    Err(Unread { now: false, say: format!("{what} is damaged. It is set aside, not deleted.") })
}


/// A draft as it is saved
#[derive(Serialize, Deserialize)]
struct Draft {
    #[serde(flatten)]
    text: DraftText,
    /// when it was typed (seconds)
    #[serde(default)]
    at: u64,
}

/// The form of a draft that holds more than a To, a subject, a text and files,
/// or that goes by itself. The first versions with drafts save one again with
/// those four alone, so they are not to open it: there `to` is a text, and
/// this one is refused, said, and left as it is. `form` is for the next such
/// change: a version refuses the forms it does not know
#[derive(Serialize, Deserialize)]
struct Whole {
    to: (),
    form: u8,
    draft: Draft,
}

const FORM: u8 = 1;

// what the first versions with drafts would lose, or not know of
fn needs_whole(t: &DraftText) -> bool {
    !t.cc.is_empty() || !t.bcc.is_empty() || t.begun.is_some() || t.files_of.is_some() || t.answers.is_some() || t.goes || t.files.iter().any(|f| !f.id.is_empty())
}

pub(crate) fn saves(d: &Device) -> Saves {
    d.saves("mail")
}

// a draft's and a file's names come from the window: nothing but these
fn hex_of(s: &str, len: usize) -> Result<&str, String> {
    (s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .then_some(s)
        .ok_or_else(|| "not a draft's".to_string())
}

// where storage has an attached file: under the hash of its bytes where the
// version before kept it
fn stored(f: &DraftFile) -> Result<String, String> {
    let at = if f.id.is_empty() { hex_of(&f.hash, 64)? } else { hex_of(&f.id, 32)? };
    Ok(format!("{STORED}{at}"))
}

fn name_of(id: &str) -> Result<String, String> {
    Ok(format!("{NAMES}{}", hex_of(id, 32)?))
}

fn encode(text: &DraftText) -> Result<Vec<u8>, String> {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    bytes_as_saved(Draft { text: text.clone(), at })
}

fn bytes_as_saved(draft: Draft) -> Result<Vec<u8>, String> {
    let bytes = if needs_whole(&draft.text) { serde_json::to_vec(&Whole { to: (), form: FORM, draft }) } else { serde_json::to_vec(&draft) };
    bytes.map_err(|e| e.to_string())
}

fn decode(bytes: &[u8]) -> Option<Draft> {
    serde_json::from_slice(bytes).ok().or_else(|| serde_json::from_slice::<Whole>(bytes).ok().filter(|w| w.form == FORM).map(|w| w.draft))
}

fn empty(d: &DraftText) -> bool {
    d.to.trim().is_empty() && d.cc.trim().is_empty() && d.bcc.trim().is_empty() && d.subject.trim().is_empty() && d.body.trim().is_empty() && d.files.is_empty()
}

fn stamp_of(s: &str) -> Result<Stamp, String> {
    s.parse()
}

/// Works locked, offline and during a sync: on this disk when it returns.
/// `on` is what the window typed it on
pub(crate) fn save(d: &Device, id: &str, text: &DraftText, on: Option<&str>) -> Result<Value, String> {
    for f in &text.files {
        stored(f)?;
        hex_of(&f.hash, 64)?;
    }
    let (name, bytes, on) = (name_of(id)?, encode(text)?, on.map(stamp_of).transpose()?);
    let s = saves(d);
    // before anything is written over one that does not open
    let (damaged, _) = s.set_aside_damaged(Some(&name));
    match s.save(&name, &bytes, on) {
        Ok(stamp) if damaged > 0 => Ok(json!({ "stamp": stamp.to_string(), "warning": SET_ASIDE })),
        Ok(stamp) => Ok(json!({ "stamp": stamp.to_string() })),
        // the window keeps its text as a draft of its own
        Err(NotSaved::Changed) => Ok(json!({ "changed": true })),
        Err(e) => Err(e.to_string()),
    }
}

// the names of the drafts there are
fn names(d: &Device) -> Result<BTreeSet<String>, String> {
    let mut names = saves(d).names(NAMES)?;
    names.retain(|n| n.strip_prefix(NAMES).is_some_and(|id| hex_of(id, 32).is_ok()));
    Ok(names)
}

// every text of a draft, the one that is the draft first; none when there is
// no such draft, an error when one of them cannot be read
fn texts(s: &Saves, name: &str) -> Result<Vec<(Draft, Stamp, u64)>, String> {
    let not_now = |e: String| format!("a draft cannot be read now: {e}");
    let Some(read) = s.read(name).map_err(not_now)? else { return Ok(vec![]) };
    let unread = || "a draft cannot be read by this version".to_string();
    let first = decode(&read.bytes).ok_or_else(unread)?;
    let mut all = vec![(first, read.stamp, 0)];
    all[0].2 = all[0].0.at;
    for o in &read.others {
        let bytes = s.read_other(name, o.stamp).map_err(not_now)?;
        all.push((decode(&bytes).ok_or_else(unread)?, o.stamp, o.at));
    }
    Ok(all)
}

// where the files are that the texts of a draft name
fn files_of(s: &Saves, name: &str) -> Result<BTreeSet<String>, String> {
    Ok(texts(s, name)?.into_iter().flat_map(|t| t.0.text.files).filter_map(|f| stored(&f).ok()).collect())
}

// sends that were cut off finished, and what does not open set aside; what
// there is to say of either
fn tidy(d: &Device) -> Vec<String> {
    let mut problems = finish_sends(d);
    let (damaged, why) = saves(d).set_aside_damaged(None);
    problems.extend((damaged > 0).then(|| SET_ASIDE.to_string()));
    problems.extend(why);
    problems
}

/// Every draft, the newest first
pub(crate) fn list(d: &Device) -> Result<Vec<Value>, String> {
    let mut problems = tidy(d);
    let s = saves(d);
    let mut rows = Vec::new();
    for name in names(d)? {
        let all = match texts(&s, &name) {
            Ok(all) => all,
            Err(e) => {
                problems.push(e);
                continue;
            }
        };
        let Some((t, _, _)) = all.first() else { continue };
        if empty(&t.text) && all.len() == 1 {
            continue;
        }
        let to = [&t.text.to, &t.text.cc, &t.text.bcc].into_iter().flat_map(|f| crate::send::names(f)).collect::<Vec<_>>().join(", ");
        let id = name.strip_prefix(NAMES).unwrap_or_default();
        let sends = (all.len() == 1).then(|| crate::later::sent_at(d, id, &content_of(&t.text))).flatten().map(|s| s.0);
        let had: Vec<_> = t.text.begun.iter().flat_map(|b| &b.had).map(|h| &h.name).collect();
        rows.push((t.at, json!({
            "id": id,
            "to": to,
            "had": had, "subject": t.text.subject, "at": t.at, "files": t.text.files.len(), "versions": all.len(),
            "maybeSent": maybe_sent(d, id),
            "waits": waits(d, id, &t.text), "sends": sends,
        })));
    }
    rows.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    problems.dedup();
    Ok(rows.into_iter().map(|r| r.1).chain(problems.into_iter().map(|p| json!({ "problem": p }))).collect())
}

// a text as the window shows it
fn shown(t: &DraftText, stamp: Stamp) -> Value {
    json!({ "to": t.to, "cc": t.cc, "bcc": t.bcc, "subject": t.subject, "body": t.body, "files": t.files, "begun": t.begun, "filesOf": t.files_of, "answers": t.answers, "goes": t.goes, "stamp": stamp.to_string() })
}

/// The draft as the window opens it, another device's text beside it; none
/// once it was sent or discarded
pub(crate) fn open(d: &Device, id: &str) -> Result<Value, String> {
    let name = name_of(id)?;
    let mut problems = tidy(d);
    let s = saves(d);
    // its files back where a removal that did not see this draft took them
    for file in files_of(&s, &name)? {
        if !s.held(&file) && s.stamp(&file)?.is_none() {
            if let Err(e) = bring_back(d, &file) {
                eprintln!("mail: an attached file not brought back: {e}");
            }
        }
    }
    let Some(read) = s.read(&name)? else {
        // not to be taken for sent or discarded while something is wrong
        return if problems.is_empty() { Ok(Value::Null) } else { Err(problems.join(" ")) };
    };
    let unread = || "this draft cannot be read by this version".to_string();
    let now = decode(&read.bytes).ok_or_else(unread)?;
    let mut out = shown(&now.text, read.stamp);
    out["id"] = id.into();
    out["waits"] = waits(d, id, &now.text).into();
    out["maybeSent"] = maybe_sent(d, id).into();
    out["sends"] = crate::later::sent_at(d, id, &content_of(&now.text)).filter(|_| read.others.is_empty()).map(|s| s.0).into();
    problems.dedup();
    if !problems.is_empty() {
        out["problem"] = problems.join(" ").into();
    }
    out["others"] = read
        .others
        .iter()
        .map(|o| {
            let mut v = shown(&decode(&s.read_other(&name, o.stamp)?).ok_or_else(unread)?.text, o.stamp);
            v["at"] = o.at.into();
            Ok(v)
        })
        .collect::<Result<Vec<_>, String>>()?
        .into();
    Ok(out)
}

/// Sent, discarded or one version let go, everywhere: what `stamp` stands
/// for; a newer save stays
pub(crate) fn remove(d: &Device, id: &str, stamp: &str) -> Result<(), String> {
    let name = name_of(id)?;
    let s = saves(d);
    // one that cannot be read whole goes all the same, and its files stay
    let had = files_of(&s, &name).unwrap_or_else(|e| {
        eprintln!("mail: the files of a draft let go stay: {e}");
        BTreeSet::new()
    });
    s.remove(&name, stamp_of(stamp)?).map_err(|e| e.to_string())?;
    // nothing is left of a send of it to finish
    if s.read(&name).is_ok_and(|r| r.is_none()) {
        not_sent(d, id);
        waits_no_more(d, id);
    }
    if had.is_empty() {
        return Ok(());
    }
    // its files go too, unless a draft still names them, or cannot be read now
    // and so may name them
    if let Some(e) = s.set_aside_damaged(None).1 {
        eprintln!("mail: the files of a draft let go stay: {e}");
        return Ok(());
    }
    let mut kept = BTreeSet::new();
    for n in names(d)? {
        match files_of(&s, &n) {
            Ok(files) => kept.extend(files),
            Err(e) => {
                eprintln!("mail: the files of a draft let go stay, another draft is not read: {e}");
                return Ok(());
            }
        }
    }
    for file in had.difference(&kept) {
        if s.held(file) {
            s.delete(file)?;
        }
        while let Some(stamp) = s.stamp(file)? {
            s.remove(file, stamp).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// of what core lets an app have waiting for the boxes, as much as only texts
// and records may take
const ROOM: u64 = 64 << 20;

/// A message or an attached file, new under its name, kept by core's saves;
/// with much waiting for the boxes already it goes into storage itself, as
/// soon as that is free: it is kept however long the boxes are away, and
/// takes no draft's or list's room
pub(crate) fn keep_whole(d: &Device, name: &str, bytes: &[u8]) -> Result<(), String> {
    if keep_soon(&saves(d), name, bytes)? {
        return Ok(());
    }
    d.by("mail").with_client_mut(|c| {
        c.put(name, bytes).map_err(|e| e.to_string())?;
        c.save().map_err(|e| e.to_string())
    })
}

// into core's saves; no: too much waits there
fn keep_soon(s: &Saves, name: &str, bytes: &[u8]) -> Result<bool, String> {
    let waits: u64 = s.waiting().iter().map(|w| w.bytes).sum();
    if bytes.len() > MOST_BYTES || waits + bytes.len() as u64 + ROOM > MOST_WAITING_BYTES {
        return Ok(false);
    }
    match s.save(name, bytes, None) {
        Err(NotSaved::TooMuchWaiting) => Ok(false),
        done => done.map(|_| true).map_err(|e| e.to_string()),
    }
}

/// A picked file kept, for a draft to name
pub(crate) fn keep_file(d: &Device, name: &str, bytes: &[u8]) -> Result<DraftFile, String> {
    let id = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let name = message::safe_file_name(name);
    let file = DraftFile { id, mime: message::mime_for(&name).into(), size: bytes.len() as u64, name, hash: blake3::hash(bytes).to_hex().to_string() };
    let at = stored(&file)?;
    // much waits for the boxes, or it is too large for a save: a file, which
    // waits for no sync either
    if !keep_soon(&saves(d), &at, bytes)? {
        saves(d).add_file(&at, Some(file.size), &mut &bytes[..])?;
    }
    Ok(file)
}

/// An attached file's bytes
fn bytes_of(d: &Device, file: &DraftFile) -> Result<Vec<u8>, String> {
    let name = stored(file)?;
    let s = saves(d);
    let read = match s.held(&name) {
        true => s.range(&name, 0, u64::MAX).map(Some),
        false => s.read(&name).map(|t| t.map(|t| t.bytes)),
    };
    let bytes = read.and_then(|b| b.map_or_else(|| bring_back(d, &name), Ok)).map_err(|e| {
        eprintln!("mail: an attached file is not here: {e}");
        "an attached file has not reached this device yet".to_string()
    })?;
    (blake3::hash(&bytes).to_hex().as_str() == file.hash).then_some(bytes).ok_or_else(|| "an attached file was changed".to_string())
}

// A removal elsewhere could not see a draft this device had not sent yet, so
// its file may be gone though a draft names it. Storage keeps deleted files
// (90 days, storage.md): read from there and put back
fn bring_back(d: &Device, stored: &str) -> Result<Vec<u8>, String> {
    let c = d.read_copy()?;
    let version = c.versions_of(stored).into_iter().filter(|v| !v.deleted && !c.is_forgotten(v.id)).max_by_key(|v| v.time).ok_or("it was never here")?;
    let bytes = c.read_version(&version).map_err(|e| e.to_string())?;
    keep_whole(d, stored, &bytes)?;
    Ok(bytes)
}

// A send is written down before the message goes and again once the mail
// service has it, so that a draft of a message delivered is not left behind
#[derive(Serialize, Deserialize)]
struct Sending {
    stamp: String,
    delivered: bool,
}

fn sending_file(id: &str) -> Result<String, String> {
    Ok(format!("{SENDING}/{}", hex_of(id, 32)?))
}

fn sending_of(d: &Device, id: &str) -> Result<Option<Sending>, Unread> {
    let Ok(file) = sending_file(id) else { return Ok(None) };
    note_at(&d.dir.join(file), "whether a draft was sent")
}

fn note(d: &Device, draft: &DraftRef, delivered: bool) -> Result<(), String> {
    let bytes = serde_json::to_vec(&Sending { stamp: draft.stamp.clone(), delivered }).map_err(|e| e.to_string())?;
    atomic_write(&d.dir, &sending_file(&draft.id)?, &bytes, None).map_err(|e| e.to_string())
}

/// What a draft knows of its going, every version of it together
pub(crate) fn begun(d: &Device, draft: &DraftRef) -> Result<Begun, String> {
    let mut out: Option<Begun> = None;
    for (t, _, _) in texts(&saves(d), &name_of(&draft.id)?)? {
        let Some(b) = t.text.begun else { continue };
        match &mut out {
            None => out = Some(b),
            Some(all) => {
                for h in b.had {
                    match all.had.iter_mut().find(|x| x.account == h.account) {
                        Some(x) => x.copied |= h.copied,
                        None => all.had.push(h),
                    }
                }
            }
        }
    }
    Ok(out.unwrap_or_default())
}

/// The message a draft answers
pub(crate) fn answers(d: &Device, draft: &DraftRef) -> Result<Option<String>, String> {
    Ok(texts(&saves(d), &name_of(&draft.id)?)?.into_iter().find_map(|(t, _, _)| t.text.answers))
}

/// A draft on its way: who has it, kept in it
pub(crate) struct Going<'a> {
    pub d: &'a Device,
    pub draft: DraftRef,
    pub begun: Begun,
}

impl Going<'_> {
    /// Written into the draft as it is now: another device may have changed
    /// it since. Its words are left as they are
    pub(crate) fn save(&mut self) -> Result<(), String> {
        let (s, name) = (saves(self.d), name_of(&self.draft.id)?);
        for _ in 0..3 {
            let Some(now) = s.read(&name)? else { return Ok(()) };
            let mut text = decode(&now.bytes).ok_or("this draft cannot be read by this version")?;
            text.text.begun = (!self.begun.words.is_empty()).then(|| self.begun.clone());
            let bytes = bytes_as_saved(text)?;
            match s.save(&name, &bytes, Some(now.stamp)) {
                Ok(stamp) => {
                    self.draft.stamp = stamp.to_string();
                    return Ok(());
                }
                Err(NotSaved::Changed) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("the draft is being changed elsewhere".into())
    }
}

/// The message of this draft is about to go
pub(crate) fn sending(d: &Device, draft: &DraftRef) -> Result<(), String> {
    match sending_of(d, &draft.id) {
        Err(u) if u.now => Err(u.say),
        _ => note(d, draft, false),
    }
}

/// The mail service did not take it
pub(crate) fn not_sent(d: &Device, id: &str) {
    // one that cannot be read is left
    if let (Ok(file), Ok(Some(_))) = (sending_file(id), sending_of(d, id)) {
        let _ = std::fs::remove_file(d.dir.join(file));
    }
}

/// The mail service has it: the draft is let go. Cut off here, the next look
/// at the drafts does it
pub(crate) fn delivered(d: &Device, draft: &DraftRef, of: &str) {
    // changed while it went: what it says now nobody has, and it stays
    if matches!(says(d, &draft.id, of), Ok(false)) {
        not_sent(d, &draft.id);
        return;
    }
    if let Err(e) = note(d, draft, true) {
        eprintln!("mail: sent, not written down: {e}");
    }
    finish(d, &draft.id, &draft.stamp);
}

// sent is sent: a draft not let go is told in the log and tried again
fn finish(d: &Device, id: &str, stamp: &str) {
    match remove(d, id, stamp) {
        Ok(()) => not_sent(d, id),
        Err(e) => eprintln!("mail: sent, its draft not let go: {e}"),
    }
}

/// What Send was pressed for: whom it is to, its words and its files. The
/// names as the mail service takes them, for the window sends them trimmed
pub(crate) fn content(to: &str, cc: &str, bcc: &str, subject: &str, body: &str, files: &[(String, String)]) -> String {
    let mut h = blake3::Hasher::new_derive_key("commonty mail 2026-12-26 what Send was pressed for");
    let mut part = |p: &str| {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    };
    for field in [to, cc, bcc] {
        part(&crate::send::names(field).collect::<Vec<_>>().join(","));
    }
    part(subject);
    part(body);
    for (name, hash) in files {
        part(name);
        part(hash);
    }
    h.finalize().to_hex().to_string()
}

fn content_of(t: &DraftText) -> String {
    let files: Vec<_> = t.files.iter().map(|f| (message::safe_file_name(&f.name), f.hash.clone())).collect();
    content(&t.to, &t.cc, &t.bcc, &t.subject, &t.body, &files)
}

// Send was pressed for just this (`content`): a draft that says anything else,
// changed here or on another device, waits for the person again. On this
// device alone
#[derive(Serialize, Deserialize)]
struct Waits {
    #[serde(default)]
    of: String,
    /// discarded, and its Undo not passed: it does not go meanwhile
    #[serde(default)]
    held: bool,
    /// when Send was pressed (seconds)
    #[serde(default)]
    at: u64,
    /// until when its Undo stands: it does not go by itself before
    #[serde(default)]
    undo: u64,
    /// the aliases the person confirmed and whom each reaches, as `sealed_name`
    #[serde(default)]
    confirm: Vec<String>,
}

/// how long a mail that Send was pressed for has its Undo (mail.js, HELD)
const UNDO: u64 = 6;

// an alias and whom it reaches, for a file that is not sealed: a hash that
// nobody without the account's key can guess at
fn sealed_name(d: &Device, alias: &str, whom: &str) -> Result<String, String> {
    let key = blake3::derive_key("commonty mail 2026-12-29 aliases confirmed for a mail that waits", &d.account_key()?);
    Ok(blake3::keyed_hash(&key, format!("{alias}\0{whom}").as_bytes()).to_hex().to_string())
}

/// Whether the person confirmed each of these for the draft that waits
pub(crate) fn confirmed(d: &Device, id: &str, whose: &BTreeMap<String, String>) -> bool {
    let Ok(Some(w)) = waits_of(d, id) else { return false };
    whose.iter().all(|(alias, whom)| sealed_name(d, alias, whom).is_ok_and(|h| w.confirm.contains(&h)))
}

/// Send was pressed for the draft kept here, and its Undo stands; none: taken
/// back
pub(crate) fn pressed(d: &Device, id: &str, confirm: Option<&BTreeMap<String, String>>) -> Result<(), String> {
    let Some(confirm) = confirm else { return no_note(d, id) };
    let all = texts(&saves(d), &name_of(id)?)?;
    let [(t, _, _)] = &all[..] else { return Err("this draft is gone, or has two versions".into()) };
    write_press(d, id, &content_of(&t.text), confirm, UNDO)
}

#[cfg(all(test, unix))]
pub(crate) fn undo_passed(d: &Device, id: &str) {
    let w = waits_of(d, id).unwrap().unwrap();
    write_waits(d, id, &Waits { undo: 1, ..w }).unwrap();
}

/// Whether its Undo still stands. (Never for longer than it can: a clock put
/// back holds up no mail)
pub(crate) fn undo_stands(d: &Device, id: &str) -> bool {
    let now = crate::records::now();
    matches!(waits_of(d, id), Ok(Some(w)) if w.undo > now && w.undo <= now + UNDO)
}

pub(crate) fn waits_file(id: &str) -> Result<String, String> {
    Ok(format!("{WAITING}/{}", hex_of(id, 32)?))
}

fn waits_of(d: &Device, id: &str) -> Result<Option<Waits>, String> {
    note_at(&d.dir.join(waits_file(id)?), "whether a draft waits").map_err(|u| u.say)
}

fn write_waits(d: &Device, id: &str, w: &Waits) -> Result<(), String> {
    let bytes = serde_json::to_vec(w).map_err(|e| e.to_string())?;
    atomic_write(&d.dir, &waits_file(id)?, &bytes, None).map_err(|e| e.to_string())
}

fn waits(d: &Device, id: &str, t: &DraftText) -> bool {
    matches!(waits_of(d, id), Ok(Some(w)) if !w.held && w.of == content_of(t) && !overtaken(d, id, &w))
}

// a time given or taken back since Send was pressed, here or on another
// device: the later choice stands
fn overtaken(d: &Device, id: &str, w: &Waits) -> bool {
    crate::later::chosen(d, id, &w.of).is_some_and(|at| at > w.at)
}

/// Written before it is tried, so that an app that ends meanwhile goes on
pub(crate) fn wait(d: &Device, id: &str, of: &str, confirm: &BTreeMap<String, String>) -> Result<(), String> {
    write_press(d, id, of, confirm, 0)
}

fn write_press(d: &Device, id: &str, of: &str, confirm: &BTreeMap<String, String>, undo: u64) -> Result<(), String> {
    let now = crate::records::now();
    // (another device's clock may be ahead)
    let at = now.max(crate::later::chosen(d, id, of).unwrap_or(0));
    let confirm = confirm.iter().map(|(alias, whom)| sealed_name(d, alias, whom)).collect::<Result<_, _>>()?;
    write_waits(d, id, &Waits { of: of.into(), held: false, at, undo: if undo > 0 { now + undo } else { 0 }, confirm })
}

/// The draft kept here goes by itself from `when` on, while it says what it
/// says now, or no more
pub(crate) fn send_at(d: &Device, id: &str, when: Option<u64>, confirm: &BTreeMap<String, String>) -> Result<(), String> {
    let all = texts(&saves(d), &name_of(id)?)?;
    let Some((t, _, _)) = all.first() else { return Err("no such draft".into()) };
    if when.is_some() && all.len() > 1 {
        return Err("this draft has two versions: choose one first".into());
    }
    if when.is_some() {
        goes(d, id)?;
        // Send pressed before that with no line would let it go at once
        no_note(d, id).map_err(|e| format!("this draft still waits to be sent: {e}"))?;
    }
    crate::later::send_at(d, id, &content_of(&t.text), when, confirm)
}

/// The draft kept here waits, or goes by itself: a version that does not know
/// of that is not to show it as one that stays. Its words are left as they are
pub(crate) fn goes(d: &Device, id: &str) -> Result<(), String> {
    let (s, name) = (saves(d), name_of(id)?);
    for _ in 0..3 {
        let Some(now) = s.read(&name)?.filter(|r| r.others.is_empty()) else { return Ok(()) };
        let mut draft = decode(&now.bytes).ok_or("this draft cannot be read by this version")?;
        if needs_whole(&draft.text) {
            return Ok(());
        }
        draft.text.goes = true;
        match s.save(&name, &bytes_as_saved(draft)?, Some(now.stamp)) {
            Err(NotSaved::Changed) => {}
            done => return done.map(drop).map_err(|e| e.to_string()),
        }
    }
    Err("the draft is being changed elsewhere".into())
}

/// Its time has come: it waits as one that Send was pressed for. Not one that
/// says something else by now, was sent or discarded, or is held
pub(crate) fn time_has_come(d: &Device, id: &str, of: &str) -> Result<(), String> {
    if waits_of(d, id)?.is_some_and(|w| w.held || !overtaken(d, id, &w)) {
        return Ok(());
    }
    let all = texts(&saves(d), &name_of(id)?)?;
    if all.len() == 1 && content_of(&all[0].0.text) == of {
        wait(d, id, of, &BTreeMap::new())?;
    }
    Ok(())
}

/// Discarded, it is held back at once; its Undo lets it wait again
pub(crate) fn hold(d: &Device, id: &str, held: bool) -> Result<(), String> {
    // one that goes by itself has a note only while it is held
    if let Some((_, when, of)) = crate::later::sends(d).into_iter().find(|s| s.0 == id) {
        if held {
            return write_waits(d, id, &Waits { of, held, at: crate::records::now(), undo: 0, confirm: vec![] });
        }
        if when > crate::records::now() {
            waits_no_more(d, id);
            return Ok(());
        }
    }
    match waits_of(d, id)? {
        Some(w) => write_waits(d, id, &Waits { held, ..w }),
        None => Ok(()),
    }
}

fn no_note(d: &Device, id: &str) -> Result<(), String> {
    match std::fs::remove_file(d.dir.join(waits_file(id)?)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn waits_no_more(d: &Device, id: &str) {
    no_note(d, id).unwrap_or_else(|e| eprintln!("mail: a draft still said to wait: {e}"));
}

/// What Send was pressed for is settled: `of` waits no more. What Send was
/// pressed for since does
pub(crate) fn settled(d: &Device, id: &str, of: &str) {
    if matches!(waits_of(d, id), Ok(Some(w)) if w.of == of) {
        waits_no_more(d, id);
    }
}

/// The ids of the drafts said to wait
pub(crate) fn waiting(d: &Device) -> Result<Vec<String>, String> {
    let all = match std::fs::read_dir(d.dir.join(WAITING)) {
        Ok(all) => all,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("what waits to be sent cannot be read now: {e}")),
    };
    let ids = all.flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    Ok(ids.filter(|id| matches!(waits_of(d, id), Ok(Some(w)) if !w.held)).collect())
}

/// The draft as it is now, if it still waits and says what Send was pressed
/// for: that is `content`, the last of the three. An error when it cannot be
/// read now
pub(crate) fn still_waits(d: &Device, id: &str) -> Result<Option<(DraftRef, DraftText, String)>, String> {
    // the note first: one written after it is about a newer text
    let Some(w) = waits_of(d, id)?.filter(|w| !w.held) else { return Ok(None) };
    let mut all = texts(&saves(d), &name_of(id)?)?;
    if all.len() != 1 || content_of(&all[0].0.text) != w.of || overtaken(d, id, &w) {
        settled(d, id, &w.of);
        return Ok(None);
    }
    let (t, stamp, _) = all.remove(0);
    Ok(Some((DraftRef { id: id.into(), stamp: stamp.to_string() }, t.text, w.of)))
}

/// Whether the draft kept here says just this
pub(crate) fn says(d: &Device, id: &str, of: &str) -> Result<bool, String> {
    Ok(texts(&saves(d), &name_of(id)?)?.first().is_some_and(|t| content_of(&t.0.text) == of))
}

fn finish_sends(d: &Device) -> Vec<String> {
    let not_now = |e: std::io::Error| format!("what was being sent cannot be read now: {e}");
    let all = match std::fs::read_dir(d.dir.join(SENDING)) {
        Ok(all) => all,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return vec![],
        Err(e) => return vec![not_now(e)],
    };
    let mut problems = Vec::new();
    for entry in all {
        let id = match entry {
            Ok(entry) => entry.file_name().to_string_lossy().into_owned(),
            Err(e) => {
                problems.push(not_now(e));
                continue;
            }
        };
        match sending_of(d, &id) {
            Ok(Some(s)) if s.delivered => finish(d, &id, &s.stamp),
            Ok(_) => {}
            Err(u) => problems.push(u.say),
        }
    }
    problems
}

// sent, and no answer heard: it may have arrived
fn maybe_sent(d: &Device, id: &str) -> bool {
    match sending_of(d, id) {
        Ok(Some(s)) => !s.delivered,
        // a note set aside as damaged cannot say it was not sent
        Ok(None) => sending_file(id).is_ok_and(|f| d.dir.join(format!("{f}.unreadable-1")).exists()),
        Err(_) => true,
    }
}

/// A draft's files as they go into a message
pub(crate) fn attached(d: &Device, files: &[DraftFile]) -> Result<Vec<Attached>, String> {
    files
        .iter()
        .map(|f| {
            let name = message::safe_file_name(&f.name);
            Ok(Attached { mime: message::mime_for(&name).into(), name, bytes: bytes_of(d, f)? })
        })
        .collect()
}

/// The draft the window has open, and where in it: opened again after a lock
/// or a restart. None once the person leaves it
pub(crate) fn keep_open(app: &Path, open: Option<&Value>) -> Result<(), String> {
    // read first: one that cannot be read now is not written over
    if let Err(u) = note_at::<Value>(&app.join(OPEN), WHICH) {
        if u.now {
            return Err(u.say);
        }
    }
    match open {
        Some(v) => atomic_write(app, OPEN, v.to_string().as_bytes(), None).map_err(|e| e.to_string()),
        None => match std::fs::remove_file(app.join(OPEN)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
    }
}

pub(crate) fn last_open(app: &Path) -> Result<Value, String> {
    note_at(&app.join(OPEN), WHICH).map(|v| v.unwrap_or(Value::Null)).map_err(|u| u.say)
}

#[cfg(test)]
pub(crate) mod older;
#[cfg(test)]
mod tests;
