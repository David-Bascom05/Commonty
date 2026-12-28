//! Which files of a shared space this device added, so that it may take them
//! back (given.rs). The space itself names only who saved a file last, and one
//! who changed another's file did not add it. Kept sealed on this device, per
//! shared namespace; another device of the person's knows nothing of it.
//!
//! Someone else may take a file away and put another under its name. The space
//! counts its edits: one edit since this device last looked is a change to the
//! file that was there, and of more nobody can say. Then the note is let go,
//! and the file is left alone.
use crate::shared::read_limited;
use commonty_accounts_core::log::Key;
use commonty_accounts_keys::content::Content;
use commonty_accounts_worker::content::Namespace;
use commonty_storage::boxes::atomic_write;
use commonty_storage::keys::{seal_to, DeviceKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const LIMIT: usize = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Default)]
#[serde(deny_unknown_fields)]
struct Added {
    account: Key,
    namespace: String,
    /// the space's edits when this device last looked
    edits: u64,
    /// each file by name, and its version then
    files: BTreeMap<String, Key>,
}

fn name_of(namespace: &Namespace) -> String {
    format!("{}/{}/{}", namespace.record, namespace.service, namespace.thing)
}

fn at(dir: &Path, namespace: &Namespace) -> PathBuf {
    dir.join("shared/added").join(blake3::hash(name_of(namespace).as_bytes()).to_hex().as_str())
}

// one that cannot be read says nothing: nothing is taken back by it
fn read(dir: &Path, device: &dyn DeviceKey, account: Key, namespace: &Namespace) -> Option<Added> {
    let sealed = match read_limited(&at(dir, namespace), LIMIT + 4096) {
        Ok(sealed) => sealed,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => { eprintln!("what this device added to a shared space cannot be read: {e}"); return None; }
    };
    let plain = Zeroizing::new(device.unseal(&sealed).ok()?);
    serde_json::from_slice::<Added>(&plain).ok().filter(|a| a.account == account && a.namespace == name_of(namespace))
}

fn write(dir: &Path, device: &dyn DeviceKey, namespace: &Namespace, added: &Added) -> Result<(), String> {
    let plain = Zeroizing::new(serde_json::to_vec(added).map_err(|e| e.to_string())?);
    if plain.len() > LIMIT { return Err("too many files".into()); }
    let sealed = seal_to(&device.seal_public(), &plain).map_err(|e| e.to_string())?;
    let at = at(dir, namespace);
    let name = at.file_name().and_then(|n| n.to_str()).ok_or("no name")?;
    atomic_write(&dir.join("shared/added"), name, &sealed, None).map_err(|e| e.to_string())
}

impl Added {
    // what still holds, with the space as it is now
    fn look(&mut self, edits: u64, version: impl Fn(&str) -> Option<Key>) {
        let one = edits == self.edits.saturating_add(1);
        self.files.retain(|name, was| match version(name) {
            Some(now) if now == *was => true,
            Some(now) if one => { *was = now; true }
            _ => false,
        });
        self.edits = edits;
    }
}

/// Each time a space is opened, and after what was done there. Nothing is
/// refused for want of it: what is not known is left alone
pub(crate) fn looked(dir: &Path, device: &dyn DeviceKey, account: Key, content: &Content<'_>) {
    let namespace = content.namespace();
    let Some(was) = read(dir, device, account, namespace) else { return };
    let mut now = was.clone();
    now.look(content.edits(), |n| content.version(n));
    if now == was { return; }
    if let Err(e) = write(dir, device, namespace, &now) {
        eprintln!("what this device added to a shared space is not kept: {e}");
    }
}

/// The files that are new since `before` are this device's
pub(crate) fn added(dir: &Path, device: &dyn DeviceKey, account: Key, content: &Content<'_>, before: &BTreeSet<String>) {
    let namespace = content.namespace();
    let mut all = read(dir, device, account, namespace).unwrap_or_else(|| Added { account, namespace: name_of(namespace), ..Added::default() });
    all.look(content.edits(), |n| content.version(n));
    for e in content.entries().into_iter().filter(|e| !before.contains(&e.name)) {
        if let Some(v) = content.version(&e.name) { all.files.insert(e.name, v); }
    }
    if let Err(e) = write(dir, device, namespace, &all) {
        eprintln!("what this device added to a shared space is not kept: {e}");
    }
}

/// The names there that this device added, as far as it can tell
pub(crate) fn mine(dir: &Path, device: &dyn DeviceKey, account: Key, content: &Content<'_>) -> BTreeSet<String> {
    let Some(mut all) = read(dir, device, account, content.namespace()) else { return BTreeSet::new() };
    all.look(content.edits(), |n| content.version(n));
    all.files.into_keys().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_let_go_when_it_may_be_another_one() {
        let was = Added { edits: 5, files: BTreeMap::from([("a".into(), [1; 32])]), ..Added::default() };
        // the space's edits, the version there, whether it is still this device's
        for (edits, version, still) in [(5, Some(1), true), (9, Some(1), true), (6, Some(2), true), (7, Some(2), false), (6, None, false), (4, Some(2), false)] {
            let mut now = was.clone();
            now.look(edits, |_| version.map(|v| [v; 32]));
            assert_eq!((now.files.contains_key("a"), now.edits), (still, edits), "{edits} {version:?}");
        }
    }
}
