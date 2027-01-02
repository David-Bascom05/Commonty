//! Reading storage without waiting (docs/design/storage.md, Reading on the
//! device). Reads run on a read copy of the client (storage's
//! `Client::read_copy`), never on the client itself and never holding the
//! device's state: the sync and the uploader keep the client as long as they
//! like and no screen waits. A new copy replaces the last after every change
//! the device finishes, and before the client goes out, so a read is always
//! as new as the last change finished, never older. A copy costs a pointer
//! to the catalog; the catalog itself is copied only when the client next
//! changes it while a read still holds the old one. Files saved while the client is
//! out wait in the device's inbox, sealed to the account, and are read back
//! from memory here until the client takes them in. A lock revokes every
//! copy of the sitting: one still held by a read under way decrypts nothing
//! more, and its keys are wiped when the last holder lets it go.
use commonty_storage::client::Client;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Mail's index and filter (commonty-app-mail names them by these)
pub const MAIL_INDEX: &str = "mail/index.json";
pub const MAIL_FILTER: &str = "mail/filter.json";
/// and the first words of each message
pub const MAIL_WORDS: &str = "mail/words.json";
/// and the person's folders
pub const MAIL_FOLDERS: &str = "mail/folders.json";
/// and what is done with mail as it comes in
pub const MAIL_RULES: &str = "mail/rules.json";
/// and the colour and place of each label
pub const MAIL_LABELS: &str = "mail/labels.json";
/// and what is put off until a time
pub const MAIL_LATER: &str = "mail/later.json";
/// and the signature
pub const MAIL_SIGNATURE: &str = "mail/signature.json";

/// Folders whose small files (storage's KEEP_FILE_MAX) stay on this device
/// once read: what screens draw from. Never library files.
pub const KEPT: &[&str] = &[
    commonty_app_core::apps::FOLDER,
    MAIL_INDEX,
    MAIL_FILTER,
    MAIL_WORDS,
    MAIL_FOLDERS,
    MAIL_RULES,
    MAIL_LABELS,
    MAIL_SIGNATURE,
    MAIL_LATER,
    "photos/state",
    "photos/settings",
    "photos/colours",
    "photos/switches",
    "photos/memories-away",
    "photos/memories-seen",
    "photos/looks",
    "photos/marks/",
    "photos/looked/",
    "photos/giving/",
    "photos/given/",
    "photos/drawn/",
    "photos/collages/d/",
    "photos/stickers",
    "photos/words/",
    "movies/state",
    "movies/trash",
    "movies/prefs",
    "projects/teams/",
    "projects/money/",
    "projects/you",
];

/// Those of them that no other app's files push out: every record of an app
/// that opens whole or not at all. What an attachment is stays out of it
pub const ALWAYS: &[&str] = &[
    ".commonty/passwords/items/",
    ".commonty/passwords/folders/",
    ".commonty/passwords/sends/",
    ".commonty/passwords/emergency/",
    ".commonty/passwords/trash/",
];

/// The files a save may leave in the inbox while a sync has the client:
/// plain state a screen keeps (what is shown, preferences), whose loss in a
/// crash costs nothing but the change itself. Never keys, counters, grants
/// or records of who may do what: those go into the catalog before they
/// count (`Device::save_file`). A saved talk of the translator's
/// (`TRANSLATIONS`) is one too: a new file of the person's own, whole
pub const DEFERRABLE: &[&str] = &["photos/settings", "movies/prefs", commonty_app_core::apps::FILE, commonty_app_core::apps::ORDER_FILE];

/// Where the translator's saved talks go (app/translate)
pub const TRANSLATIONS: &str = "Translations/";

pub fn deferrable(name: &str) -> bool {
    DEFERRABLE.contains(&name) || name.strip_prefix(TRANSLATIONS).is_some_and(|n| !n.is_empty() && !n.contains('/'))
}

/// The window's names for the services a changed file belongs to (app.js,
/// `commonty-changed`)
pub fn services_of(name: &str) -> Vec<&'static str> {
    match commonty_app_core::names::keeper(name) {
        Some("photos") => vec!["photos", "home"],
        Some("movies") => vec!["movies", "home"],
        Some("mail") => vec!["mail"],
        Some("git") => vec!["git"],
        Some("music") => vec!["music"],
        Some("projects") => vec!["projects"],
        Some("ai") => vec!["ai"],
        Some("monty") => vec!["monty"],
        Some(_) if name.starts_with(".commonty/pages") => vec!["pages"],
        Some(_) if name.starts_with(".commonty/people/") || name.starts_with(".commonty/people-faces/") || name.starts_with(crate::invites::FOLDER) => vec!["people"],
        Some(_) if name.starts_with(".commonty/passwords/") => vec!["passwords"],
        Some(_) if name.starts_with(".commonty/dictation/") => vec!["dictation"],
        // every screen that draws them: the window's own list (shared/emoji)
        Some(_) if name == commonty_app_core::emoji::FILE || name.starts_with(commonty_app_core::emoji::PICTURES) => vec!["emoji"],
        Some(_) if name.starts_with(crate::fonts::OWN) => vec!["fonts"],
        Some(_) => vec!["home", "settings"],
        // a person's own, whatever its folder is called
        None => vec!["files", "home"],
    }
}

// the app registered under the first folder of `name`. A folder named projects,
// music or ai may be the person's own: only the app's own files there are its. One
// named dictation always is: Dictation keeps nothing outside `.commonty/`
fn own(name: &str) -> Option<&'static str> {
    let (folder, _) = name.split_once('/')?;
    if folder == "dictation" || ["projects", "music", "ai"].contains(&folder) && !commonty_app_core::apps::own_file(name) {
        return None;
    }
    crate::hooks::registered(folder)
}

/// What the window is told of a change to `name`: those above, and the app
/// whose folder it is in
pub fn screens_of(name: &str) -> impl Iterator<Item = &'static str> + use<> {
    services_of(name).into_iter().chain(own(name))
}

/// The apps told of a change to `name` (hooks.rs, `synced`): the same, and the
/// one whose folder it is under `.commonty/`, which Files does not show
pub fn apps_of(name: &str) -> impl Iterator<Item = &'static str> + use<> {
    let hidden = name.strip_prefix(commonty_app_core::apps::FOLDER).and_then(own);
    screens_of(name).filter(|s| *s != "home").chain(hidden)
}

/// The largest file `Device::save_file` takes for a service's store while a
/// sync has the client (it is held in memory until taken in)
pub const SAVE_FILE_MAX: usize = 1 << 20;

/// The most a read the window asked for waits on the boxes
pub const READ_DEADLINE: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct Views {
    inner: Mutex<State>,
}

#[derive(Default)]
struct State {
    // the newest read copy, and the sitting it was made in
    view: Option<(u64, Arc<Client>)>,
    // files saved into the inbox while the client was out, by name
    written: HashMap<String, Arc<Vec<u8>>>,
    // the sitting's revocation, shared by every copy made in it: set at the
    // lock, so a copy still held by a read under way or the refresh opens
    // nothing more (storage's `Client::revoked`)
    revoked: Option<(u64, Arc<AtomicBool>)>,
}

fn guard<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Views {
    /// The client changed, came back, or was just opened, in sitting
    /// `epoch`: its copy from now on. Called with the device's state held,
    /// so copies come in order: a newer one never gives way to an older one.
    pub fn changed(&self, c: &Client, epoch: u64) {
        let mut copy = c.read_copy();
        let mut s = guard(&self.inner);
        let flag = match &s.revoked {
            Some((e, f)) if *e == epoch => f.clone(),
            _ => {
                let f = Arc::new(AtomicBool::new(false));
                s.revoked = Some((epoch, f.clone()));
                f
            }
        };
        copy.revoked = Some(flag);
        s.view = Some((epoch, Arc::new(copy)));
    }

    /// The copy of sitting `epoch`, None while there is none (locked)
    pub fn take(&self, epoch: u64) -> Option<Arc<Client>> {
        guard(&self.inner).view.as_ref().filter(|(e, _)| *e == epoch).map(|(_, c)| c.clone())
    }

    /// A file saved into the inbox while the client is out: read back from here
    pub fn wrote(&self, name: &str, bytes: Vec<u8>) {
        guard(&self.inner).written.insert(name.to_string(), Arc::new(bytes));
    }

    pub fn written(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        guard(&self.inner).written.get(name).cloned()
    }

    pub fn any_written(&self) -> bool {
        !guard(&self.inner).written.is_empty()
    }

    /// The client took the inbox in: its files are the client's now
    pub fn taken_in(&self) {
        guard(&self.inner).written.clear();
    }

    /// Locked: every copy and every file read back goes, with their keys
    pub fn forget(&self) {
        let mut s = guard(&self.inner);
        if let Some((_, f)) = s.revoked.take() {
            f.store(true, Ordering::SeqCst);
        }
        s.view = None;
        s.written.clear();
    }

    #[cfg(test)]
    pub fn has_view(&self) -> bool {
        guard(&self.inner).view.is_some()
    }
}

/// `f` on another thread, waited for at most `deadline`: past it the window
/// is told the boxes did not answer, and the read finishes on its own (it
/// holds only its copy of the client, nothing the device waits on)
pub fn within<T: Send + 'static>(deadline: Duration, f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let f = crate::hooks::as_here(f);
    std::thread::Builder::new()
        .name("storage-read".into())
        .spawn(move || {
            let _ = tx.send(f());
        })
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(deadline) {
        Ok(r) => r,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(format!("the boxes did not answer within {} seconds", deadline.as_secs())),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err("the read stopped".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::services_of;

    // each app's own records redraw its own screen, not Settings or Home
    #[test]
    fn a_changed_file_names_the_screens_that_show_it() {
        for (name, screens) in [
            (".commonty/pages/d/u/k/1", &["pages"][..]),
            (".commonty/pages-prefs", &["pages"]),
            (".commonty/passwords/items/a.json", &["passwords"]),
            (".commonty/dictation/history/2026-12/a.json", &["dictation"]),
            ("dictation/letter.txt", &["files", "home"]),
            (commonty_app_core::emoji::FILE, &["emoji"]),
            (".commonty/fonts/0.400-400.Mine", &["fonts"]),
            (commonty_app_core::apps::FILE, &["home", "settings"]),
            (commonty_app_core::apps::ORDER_FILE, &["home", "settings"]),
            ("mail/in/1", &["mail"]),
            ("projects/you", &["projects"]),
            ("projects/house/plan.pdf", &["files", "home"]),
            ("music/settings", &["music"]),
            ("music/song.mp3", &["files", "home"]),
            ("notes.txt", &["files", "home"]),
            ("~photos/cat.jpg", &["files", "home"]),
            ("photos/2026/cat.jpg", &["files", "home"]),
            ("projects/house/plan.pdf", &["files", "home"]),
            ("projects/you", &["projects"]),
            ("music/settings", &["music"]),
            ("monty/memory.json", &["monty"]),
        ] {
            assert_eq!(services_of(name), screens, "{name}");
        }
    }
}
