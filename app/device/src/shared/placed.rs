//! A save for a shared space whose file somebody else deleted or renamed
//! before it could go there. It is held, before anything is written under
//! another name, until the person says where it goes (files.md, Shared
//! spaces). What is known of it stands sealed in a file of its own beside the
//! queue, whose form earlier versions read and refuse to see changed.
use super::*;
use crate::sitting::OfSitting;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const BESIDE: &str = "shared/beside";
const BESIDE_MOST: usize = 256 * 1024;

/// Where the person sends a save that is held
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum To {
    /// a new version of the file under the name it has since
    Now,
    /// a file of its old name there, again
    Again,
    /// the person's own files
    Mine,
    /// thrown away
    None,
}

/// What is known of one kept file besides the file itself
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Beside {
    account: Key,
    /// the kept file this one was saved over: it goes first
    after: Option<String>,
    pub(super) lost: Option<Lost>,
    /// why the space refused it: not tried until the person says so
    #[serde(default)]
    pub(super) refused: Option<String>,
    /// the space had no room for it: it is tried with every round
    #[serde(default)]
    pub(super) full: bool,
}

/// A kept file its space refused, for its row in Files
pub(crate) struct Refused {
    pub(crate) kept: String,
    pub(crate) space: String,
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) why: String,
}

/// A space with no room, and what waits here for it: the kept file's name to
/// the file's
pub(crate) struct Full {
    pub(crate) record: String,
    pub(crate) files: BTreeMap<String, String>,
    // the first that found no room
    first: String,
}

/// Its file is not there any more; `now`: the name it has since
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Lost {
    now: Option<String>,
}

#[derive(Default)]
struct Known(BTreeMap<String, Beside>);
impl OfSitting for Known {
    const APP: &'static str = "files";
}

/// A kept file's bytes, checked against what was kept when it was saved
struct Kept<'a> {
    base: std::path::PathBuf,
    source: &'a commonty_storage::outbox::Source,
    key: Arc<dyn DeviceKey>,
    next: u64,
    chain: Key,
    chunk: Zeroizing<Vec<u8>>,
    at: usize,
}
impl std::io::Read for Kept<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.at == self.chunk.len() {
            if self.next == self.source.chunks {
                // told before the last of it is taken for the whole
                return if self.chain == self.source.chain { Ok(0) } else { Err(std::io::Error::other("queued source commitment mismatch")) };
            }
            self.chunk = commonty_storage::outbox::read_chunk(&self.base, self.source, self.next, self.key.as_ref()).map_err(std::io::Error::other)?;
            self.chain = commonty_storage::outbox::extend_chain(&self.chain, &self.chunk);
            (self.next, self.at) = (self.next + 1, 0);
        }
        let n = out.len().min(self.chunk.len() - self.at);
        out[..n].copy_from_slice(&self.chunk[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// Whether the file a save was made from is gone from its name; with the name
/// it has since, if it was renamed as it was
pub(super) fn gone(content: &Content<'_>, edit: &commonty_accounts_keys::content::FileEdit) -> Result<Option<Lost>, String> {
    let Some(base) = &edit.base else { return Ok(None) };
    let there = content.mark(&edit.name)?;
    if there.as_ref() == Some(base) {
        return Ok(None);
    }
    let now = content.marked(base)?;
    Ok((there.is_none() || now.is_some()).then_some(Lost { now }))
}

impl Device {
    pub(super) fn beside(&self, kept: &str) -> Beside {
        let known = |f: &mut dyn FnMut(&mut Known) -> Option<Beside>| self.this_sitting().and_then(|s| s.memory(|k: &mut Known| f(k))).flatten();
        if let Some(b) = known(&mut |k| k.0.get(kept).cloned()) {
            return b;
        }
        let read = || -> Result<Beside, String> {
            let sealed = match read_limited(&self.dir.join(BESIDE).join(beside_file(kept)?), BESIDE_MOST) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Beside::default()),
                Err(e) => return Err(e.to_string()),
            };
            let plain = Zeroizing::new(self.read_copy()?.device_key().unseal(&sealed).map_err(|e| e.to_string())?);
            let b: Beside = serde_json::from_slice(&plain).map_err(|e| e.to_string())?;
            Ok(if b.account == self.account_key()? { b } else { Beside::default() })
        };
        // one that cannot be read is found out again when its turn comes
        let b = read().unwrap_or_else(|e| {
            eprintln!("shared: what is known of a kept file cannot be read: {e}");
            Beside::default()
        });
        known(&mut |k| k.0.insert(kept.into(), b.clone()));
        b
    }

    fn keep_beside(&self, kept: &str, mut b: Beside) -> Result<(), String> {
        b.account = self.account_key()?;
        let plain = serde_json::to_vec(&b).map_err(|e| e.to_string())?;
        let sealed = seal_to(&self.read_copy()?.device_key().seal_public(), &plain).map_err(|e| e.to_string())?;
        atomic_write(&self.dir.join(BESIDE), &beside_file(kept)?, &sealed, None).map_err(|e| e.to_string())?;
        if let Some(s) = self.this_sitting() {
            s.memory(|k: &mut Known| k.0.insert(kept.into(), b));
        }
        Ok(())
    }

    /// `kept` is known by another thing. On a disk that takes no more it is
    /// known until the app is locked
    pub(super) fn note_beside(&self, kept: &str, change: impl FnOnce(&mut Beside)) {
        let was = self.beside(kept);
        let mut b = was.clone();
        change(&mut b);
        if b == was { return; }
        if let Err(e) = self.keep_beside(kept, b.clone()) {
            eprintln!("shared: what is known of a kept file is not stored: {e}");
            if let Some(s) = self.this_sitting() { s.memory(|k: &mut Known| k.0.insert(kept.into(), b)); }
        }
    }

    /// Why the space refused `kept`, if it did
    pub(super) fn refused_why(&self, kept: &str) -> Option<String> {
        self.beside(kept).refused
    }

    /// Those the spaces refused
    pub(crate) fn space_refused(&self) -> Result<Vec<Refused>, String> {
        Ok(self.space_all()?.into_iter().filter_map(|w| self.refused_why(&w.kept).map(|why| Refused { kept: w.kept, space: w.record, name: w.name, size: w.size, why })).collect())
    }

    /// The space the file kept at `path` is for
    pub(super) fn space_of(&self, path: &std::path::Path) -> Option<String> {
        let kept = path.file_name()?.to_str()?;
        self.space_all().ok()?.into_iter().find(|w| w.kept == kept).map(|w| w.record)
    }

    /// The spaces with no room, and all that waits for each
    pub(crate) fn space_full(&self) -> Result<Vec<Full>, String> {
        let mut full: Vec<Full> = Vec::new();
        let all = self.space_all()?;
        for w in &all {
            if self.beside(&w.kept).full && !full.iter().any(|f| f.record == w.record) {
                full.push(Full { record: w.record.clone(), files: BTreeMap::new(), first: w.name.clone() });
            }
        }
        if full.is_empty() { return Ok(full); }
        for w in all {
            let b = self.beside(&w.kept);
            if b.lost.is_some() || b.refused.is_some() { continue; }
            if let Some(f) = full.iter_mut().find(|f| f.record == w.record) { f.files.insert(w.kept, w.name); }
        }
        full.retain(|f| !f.files.is_empty());
        Ok(full)
    }

    /// The same for Files, one of each by name
    pub(crate) fn space_full_said(&self) -> Result<Vec<Value>, String> {
        Ok(self.space_full()?.into_iter().map(|f| json!({ "space": f.record, "name": f.first, "count": f.files.len() })).collect())
    }

    // the kept file itself is gone: sent, or let go
    pub(super) fn beside_done(&self, kept: &str) {
        if let Some(s) = self.this_sitting() {
            s.memory(|k: &mut Known| k.0.remove(kept));
        }
        let gone = beside_file(kept).map(|f| std::fs::remove_file(self.dir.join(BESIDE).join(f)));
        if let Ok(Err(e)) = gone {
            if e.kind() != std::io::ErrorKind::NotFound {
                eprintln!("shared: what was known of a kept file is not removed: {e}");
            }
        }
    }

    /// One that waits for the person, or for the one it was saved over: not
    /// tried, and counted as nothing left to send
    pub(super) fn is_held(&self, path: &std::path::Path) -> bool {
        let Some(kept) = path.file_name().and_then(|n| n.to_str()) else { return false };
        let b = self.beside(kept);
        b.lost.is_some() || b.after.is_some_and(|a| self.kept_file(&a).exists())
    }

    /// How many it was saved over, one over the other
    pub(super) fn space_depth(&self, kept: &str) -> usize {
        let (mut n, mut at) = (0, self.beside(kept).after);
        // no line is longer than what a damaged one may cost
        while let Some(a) = at.filter(|a| n < 4096 && self.kept_file(a).exists()) {
            (n, at) = (n + 1, self.beside(&a).after);
        }
        n
    }

    fn kept_file(&self, kept: &str) -> std::path::PathBuf {
        self.dir.join("shared/outbox").join(kept)
    }

    /// What a save of `name` is made from, for when it is sent: the file as
    /// `now` found it on the boxes, else as the space's list last had it here;
    /// or a save of it that waits here still, which then goes first
    pub(super) fn space_over(&self, record: &str, name: &str, edit: Option<commonty_accounts_keys::content::FileEdit>) -> Result<(Option<commonty_accounts_keys::content::FileEdit>, Option<String>), String> {
        use commonty_accounts_keys::content::FileEdit;
        let thing = match &edit {
            Some(e) => Some(e.namespace.thing.clone()),
            None => self.space_one(record, name)?.map(|(thing, _)| thing),
        };
        let all = self.space_all()?;
        let waits = all.into_iter().filter(|w| w.record == record && w.name == name && w.source.is_some())
            .rfind(|w| w.namespace.is_none() || thing.is_none() || w.namespace == thing);
        let at = |thing: String, base: Option<Key>| -> Result<FileEdit, String> {
            let mut e = FileEdit::new(Namespace { record: record.into(), service: "files".into(), thing }, name, &[], now())?;
            e.base = base;
            Ok(e)
        };
        if let Some(w) = waits {
            let edit = match w.namespace { Some(t) => Some(at(t, w.base)?), None => None };
            return Ok((edit, Some(w.kept)));
        }
        if edit.is_some() {
            return Ok((edit, None));
        }
        Ok((match self.space_one(record, name)? { Some((t, Some(mark))) => Some(at(t, Some(mark))?), _ => None }, None))
    }

    pub(super) fn keep_after(&self, kept: &str, after: Option<String>) -> Result<(), String> {
        match after {
            Some(a) => self.keep_beside(kept, Beside { after: Some(a), ..Default::default() }),
            None => Ok(()),
        }
    }

    /// Held from here on: Files shows it, and it is tried no more
    pub(super) fn space_lost(&self, kept: &str, lost: Lost) -> Result<(), String> {
        let mut intent = self.space_kept(kept)?;
        if let (Some(edit), Some(now)) = (intent.edit.as_mut(), &lost.now) {
            // renamed from here meanwhile: no question, it goes along
            if self.named_here(&edit.namespace.thing, &edit.name, now) {
                edit.name = now.clone();
                (intent.name, intent.progress, intent.chain) = (now.clone(), None, [0; 32]);
                return self.save_stream_intent(kept, &intent);
            }
        }
        self.keep_beside(kept, Beside { lost: Some(lost), ..self.beside(kept) })?;
        self.tell_page("files");
        Ok(())
    }

    // those saved over `kept` while it waited, itself first
    fn space_line(&self, kept: &str) -> Result<Vec<String>, String> {
        let mut line = vec![kept.to_string()];
        let mut left: Vec<String> = self.space_all()?.into_iter().map(|w| w.kept).filter(|k| k != kept).collect();
        while let Some(i) = left.iter().position(|k| self.beside(k).after.as_ref() == line.last()) {
            line.push(left.remove(i));
        }
        Ok(line)
    }

    /// `kept` is in the space, as `name`: what was saved over it here is made
    /// from that, and goes next
    pub(super) fn space_followed(&self, kept: &str, namespace: &Namespace, name: &str, mark: Option<Key>) -> Result<(), String> {
        for next in self.space_line(kept)?.into_iter().skip(1).take(1) {
            let mut intent = self.space_kept(&next)?;
            let mut edit = commonty_accounts_keys::content::FileEdit::new(namespace.clone(), name, &[], intent.time)?;
            (edit.id, edit.base) = (intent.id, mark);
            intent.name = name.into();
            (intent.edit, intent.progress, intent.chain) = (Some(edit), None, [0; 32]);
            self.save_stream_intent(&next, &intent)?;
        }
        Ok(())
    }

    pub(super) fn space_kept(&self, kept: &str) -> Result<StreamIntent, String> {
        let sealed = read_limited(&self.kept_file(kept), 16 * 1024 * 1024 + 4096).map_err(|e| e.to_string())?;
        let plain = Zeroizing::new(self.read_copy()?.device_key().unseal(&sealed).map_err(|e| e.to_string())?);
        let intent: StreamIntent = serde_json::from_slice(&plain).map_err(|e| e.to_string())?;
        if intent.account != self.account_key()? {
            return Err("it belongs to another account".into());
        }
        Ok(intent)
    }

    /// The saves that wait for the person to say where they go, of every space
    pub(crate) fn space_waits(&self) -> Result<Vec<Value>, String> {
        Ok(self.space_all()?.into_iter().filter_map(|w| {
            let lost = self.beside(&w.kept).lost?;
            Some(json!({ "id": w.kept, "space": w.record, "name": w.name, "now": lost.now }))
        }).collect())
    }

    /// The person's answer for one of them. What was saved over it since goes
    /// where it goes. One that cannot be placed stays
    pub fn space_place(&self, id: &str, to: To) -> Result<(), String> {
        // only one that waits: `id` is never a path. One answered already is
        // where it was sent
        if !self.space_all()?.iter().any(|w| w.kept == id) {
            return Ok(());
        }
        let Some(lost) = self.beside(id).lost else { return Ok(()) };
        let line = self.space_line(id)?;
        match to {
            To::Now | To::Again => {
                let mut intent = self.space_kept(id)?;
                let edit = intent.edit.as_mut().ok_or("missing shared namespace")?;
                if to == To::Now {
                    // renamed again, changed or deleted by then: looked at
                    // again as it goes
                    edit.name = lost.now.ok_or("It was deleted there")?;
                } else {
                    // over nothing: a file of that name by then stays beside it
                    edit.base = None;
                }
                intent.name = edit.name.clone();
                (intent.progress, intent.chain) = (None, [0; 32]);
                self.save_stream_intent(id, &intent)?;
                self.keep_beside(id, Beside { lost: None, ..self.beside(id) })?;
                self.shared_send();
            }
            To::Mine => {
                let mut at = None;
                for kept in line {
                    let intent = self.space_kept(&kept)?;
                    let mut from = Kept { base: self.dir.join("shared/outbox-data"), source: &intent.source, key: self.read_copy()?.device_key(), next: 0, chain: [0; 32], chunk: Zeroizing::new(Vec::new()), at: 0 };
                    let by = self.by("files");
                    match &at {
                        None => {
                            let name = intent.name.rsplit('/').next().unwrap_or(&intent.name);
                            let c = self.read_copy()?;
                            let place = self.place(&c, &crate::files::free(name, &crate::files::names_taken(&c)))?;
                            by.take_new_file(&place, &mut from)?;
                            at = Some(place);
                        }
                        // saved over the one before: its next version
                        Some(place) => by.take_file(place, &mut from)?,
                    }
                    self.shared_drop(&kept)?;
                }
            }
            // the last first: cut off, none is left without the one before it
            To::None => for kept in line.iter().rev() { self.shared_drop(kept)?; },
        }
        self.tell_page("files");
        Ok(())
    }
}

// its name is made here, from the id: never a path of its own
fn beside_file(kept: &str) -> Result<String, String> {
    let id = kept.strip_suffix(".stream").ok_or("not a kept file")?;
    Ok(format!("{}.sealed", hex::encode(commonty_accounts::users::hex32(id)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_files_id_is_never_a_path() {
        for bad in ["../../keyring.stream", "x.stream", "x", ""] {
            assert!(beside_file(bad).is_err(), "{bad}");
        }
        assert_eq!(beside_file(&format!("{}.stream", "ab".repeat(32))).unwrap(), format!("{}.sealed", "ab".repeat(32)));
    }

    // the page's words for it (files.md)
    #[test]
    fn the_answers_are_the_pages() {
        for (said, to) in [("now", To::Now), ("again", To::Again), ("mine", To::Mine), ("none", To::None)] {
            let a: crate::files::Action = serde_json::from_value(json!({ "do": "place", "id": "x", "to": said })).unwrap();
            assert!(matches!(a, crate::files::Action::Place { to: t, .. } if t == to));
        }
    }
}
