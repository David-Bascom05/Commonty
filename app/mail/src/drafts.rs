//! Mail's drafts (docs/design/email.md, Drafts): one saved name a draft,
//! `mail/drafts/<id>`, holding who it is to, the subject, the text and the
//! list of attached files, saved through core's one way to save
//! (commonty_app_device::saves). Each attached file is kept in storage under
//! a random name; its hash is in the draft alone, which is sealed.
//! A draft changed on two devices holds both texts until the person removes
//! one.
use commonty_app_core::commands::{DraftFile, DraftRef, DraftText};
use commonty_app_core::message::{self, Attached};
use commonty_app_device::device::Device;
use commonty_app_device::saves::{NotSaved, Saves, Stamp};
use commonty_storage::boxes::atomic_write;
use commonty_storage::kept;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

const NAMES: &str = "mail/drafts/";
// the attached files in storage
const STORED: &str = "mail/drafts-files/";
// the draft the window has open, in the app's folder
const OPEN: &str = "mail-open.json";
const WHICH: &str = "which draft was open";
// a file a draft being sent, by its id
const SENDING: &str = "mail-sending";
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
    serde_json::to_vec(&Draft { text: text.clone(), at }).map_err(|e| e.to_string())
}

fn decode(bytes: &[u8]) -> Option<Draft> {
    serde_json::from_slice(bytes).ok()
}

fn empty(d: &DraftText) -> bool {
    d.to.trim().is_empty() && d.subject.trim().is_empty() && d.body.trim().is_empty() && d.files.is_empty()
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
        rows.push((t.at, json!({
            "id": name.strip_prefix(NAMES).unwrap_or_default(),
            "to": t.text.to, "subject": t.text.subject, "at": t.at, "files": t.text.files.len(), "versions": all.len(),
            "maybeSent": maybe_sent(d, name.strip_prefix(NAMES).unwrap_or_default()),
        })));
    }
    rows.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    problems.dedup();
    Ok(rows.into_iter().map(|r| r.1).chain(problems.into_iter().map(|p| json!({ "problem": p }))).collect())
}

// a text as the window shows it
fn shown(t: &DraftText, stamp: Stamp) -> Value {
    json!({ "to": t.to, "subject": t.subject, "body": t.body, "files": t.files, "stamp": stamp.to_string() })
}

/// The draft as the window opens it, another device's text beside it; none
/// once it was sent or discarded
pub(crate) fn open(d: &Device, id: &str) -> Result<Value, String> {
    let name = name_of(id)?;
    let mut problems = tidy(d);
    let s = saves(d);
    // its files back where a removal that did not see this draft took them
    for file in files_of(&s, &name)? {
        if s.stamp(&file)?.is_none() {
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
    let mut out = shown(&decode(&read.bytes).ok_or_else(unread)?.text, read.stamp);
    out["id"] = id.into();
    out["maybeSent"] = maybe_sent(d, id).into();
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
        while let Some(stamp) = s.stamp(file)? {
            s.remove(file, stamp).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// A picked file kept, for a draft to name
pub(crate) fn keep_file(d: &Device, name: &str, bytes: &[u8]) -> Result<DraftFile, String> {
    let id = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let name = message::safe_file_name(name);
    let file = DraftFile { id, mime: message::mime_for(&name).into(), size: bytes.len() as u64, name, hash: blake3::hash(bytes).to_hex().to_string() };
    saves(d).save(&stored(&file)?, bytes, None).map_err(|e| e.to_string())?;
    Ok(file)
}

/// An attached file's bytes
fn bytes_of(d: &Device, file: &DraftFile) -> Result<Vec<u8>, String> {
    let name = stored(file)?;
    let read = saves(d).read(&name).map(|t| t.map(|t| t.bytes));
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
    saves(d).save(stored, &bytes, None).map_err(|e| e.to_string())?;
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
pub(crate) fn delivered(d: &Device, draft: &DraftRef) {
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
mod tests;
