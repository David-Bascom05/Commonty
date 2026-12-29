//! Folders of this computer whose new songs go into the library by themselves
//! (docs/design/music.md, Gaps, A watched folder): looked through after each
//! unlock and every few minutes while unlocked. How they are looked through is
//! the apps' shared part (commonty-shared-take, watched.rs). It goes one way:
//! a file deleted there stays in Music, and a song deleted in Music does not
//! come back. Which folders, and what was taken, is kept sealed on this device.
use crate::music::{import_one, is_audio, opened, Store};
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_music_store::Music;
use commonty_shared_take::watched::{Disk, New, Progress, Take, Watched};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

const FILE: &str = "folders.sealed";

#[derive(Default)]
struct Folders {
    now: Progress,
    going: bool,
    // what is kept is read, changed and written by one at a time
    turn: Arc<Mutex<()>>,
}
impl OfSitting for Folders {
    const APP: &'static str = "music";
}

fn kept(device: &Device) -> Result<Watched, String> {
    match std::fs::read(device.dir.join("music").join(FILE)) {
        Ok(b) => {
            let open = device.with_client(|c| c.device_key().unseal(&b).map_err(|e| e.to_string()))?;
            serde_json::from_slice(&open).map_err(|e| format!("this device's music folders do not read: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Watched::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn change(sitting: &Sitting, how: impl FnOnce(&mut Watched)) -> Result<(), String> {
    let device = sitting.device();
    let turn = sitting.memory(|f: &mut Folders| f.turn.clone()).ok_or("Commonty is locked")?;
    let _mine = turn.lock().unwrap_or_else(|e| e.into_inner());
    let mut w = kept(device)?;
    how(&mut w);
    let text = serde_json::to_vec(&w).map_err(|e| e.to_string())?;
    let sealed = device.with_client(|c| commonty_storage::keys::seal_to(&c.device_key().seal_public(), &text).map_err(|e| e.to_string()))?;
    let dir = device.dir.join("music");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    commonty_storage::boxes::atomic_write(&dir, FILE, &sealed, None).map_err(|e| e.to_string())
}

/// The folders, by name, and how it is going
pub(crate) fn view(device: &Device) -> Result<Value, String> {
    let progress = device.this_sitting().and_then(|s| s.memory(|f: &mut Folders| f.now.clone())).ok_or("Commonty is locked")?;
    Ok(kept(device)?.view(&progress))
}

/// Folders the person picked; their songs begin to come in now
pub(crate) fn add(device: &Device, folders: Vec<PathBuf>) -> Result<Value, String> {
    change(&device.this_sitting().ok_or("Commonty is locked")?, |w| w.add(folders))?;
    look(device);
    view(device)
}

/// No longer watched; the songs that came from it stay
pub(crate) fn remove(device: &Device, at: usize) -> Result<Value, String> {
    change(&device.this_sitting().ok_or("Commonty is locked")?, |w| w.remove(at))?;
    view(device)
}

/// The folders looked through, behind the window: nothing without any, or while it goes
pub(crate) fn look(device: &Device) {
    device.behind("music", |s| if let Err(e) = pass(s, now() as i64) { eprintln!("music: the watched folders wait: {e}") });
}

pub(crate) fn pass(sitting: &Sitting, now: i64) -> Result<(), String> {
    let mut w = kept(sitting.device())?;
    if w.folders().is_empty() || sitting.memory(|f: &mut Folders| std::mem::replace(&mut f.going, true)) != Some(false) { return Ok(()); }
    let done = opened(sitting.device()).and_then(|o| {
        // a big folder writes this device's state every so often, not after each song
        o.lib.read().unwrap_or_else(|e| e.into_inner()).hold_saves();
        w.pass(now, &Disk, &Taking { sitting, lib: &o.lib, now });
        let saved = o.lib.read().unwrap_or_else(|e| e.into_inner()).release_saves();
        saved
    });
    sitting.memory(|f: &mut Folders| f.going = false);
    done
}

struct Taking<'a> { sitting: &'a Sitting, lib: &'a RwLock<Music>, now: i64 }
impl Take for Taking<'_> {
    fn wants(&self, path: &Path) -> bool { is_audio(path) }
    fn going(&self) -> bool { self.sitting.now() }
    fn take(&self, new: New) -> Result<(), String> { take(self.lib, &Store(self.sitting.device()), new, self.now) }
    fn keep(&self, known: &Watched) {
        if let Err(e) = change(self.sitting, |w| w.learn(known)) { eprintln!("music: what came from the watched folders is not noted yet: {e}"); }
    }
    fn progress(&self, now: &Progress) { self.sitting.memory(|f: &mut Folders| f.now = now.clone()); }
}

/// One new file into the library, unless its very bytes are a song there already
fn take(lib: &RwLock<Music>, b: &dyn commonty_music_store::Blobs, new: New, now: i64) -> Result<(), String> {
    let named = |e: String| format!("{}: {e}", new.file.name);
    let song = &new.file;
    let held = || lib.read().unwrap_or_else(|e| e.into_inner());
    let adder = held().adder(b).map_err(named)?;
    let print = song.open().and_then(|mut f| adder.print(&mut f)).map_err(|e| named(e.to_string()))?;
    if held().holds(&print).is_some() { return Ok(()); }
    import_one(lib, b, song, now).map(|_| ()).map_err(named)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::tests::{wav, Mem};
    use commonty_music_core::access::Library as Whose;
    use std::cell::RefCell;

    struct To<'a> { lib: &'a RwLock<Music>, mem: &'a Mem, how: RefCell<Progress> }
    impl Take for To<'_> {
        fn wants(&self, p: &Path) -> bool { is_audio(p) }
        fn going(&self) -> bool { true }
        fn take(&self, new: New) -> Result<(), String> { take(self.lib, self.mem, new, 100) }
        fn keep(&self, _: &Watched) {}
        fn progress(&self, now: &Progress) { *self.how.borrow_mut() = now.clone(); }
    }

    #[test]
    fn new_songs_of_a_watched_folder_come_in_once_and_one_deleted_in_music_stays_away() {
        let (src, db) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mem = Mem::default();
        let lib = RwLock::new(Music::open(db.path(), [1; 32], [2; 32], [3; 32], "me", Whose::Personal("me".into()), "me").unwrap());
        let to = To { lib: &lib, mem: &mem, how: RefCell::default() };
        let songs = || lib.read().unwrap().tracks().count();
        std::fs::write(src.path().join("One.wav"), wav(8000, 1, 220.0)).unwrap();
        std::fs::write(src.path().join("cover.jpg"), b"not a song").unwrap();
        let mut w = Watched::default();
        w.add(vec![src.path().to_path_buf()]);
        let later = now() as i64 + 3600;
        w.pass(later, &Disk, &to);
        w.pass(later, &Disk, &to);
        assert_eq!((songs(), to.how.borrow().failed.clone()), (1, Vec::new()));
        // the same bytes under another name, or watched on a second computer: one song
        std::fs::copy(src.path().join("One.wav"), src.path().join("Again.wav")).unwrap();
        w.pass(later, &Disk, &to);
        let mut second = Watched::default();
        second.add(vec![src.path().to_path_buf()]);
        second.pass(later, &Disk, &to);
        assert_eq!(songs(), 1);
        // a file that is no song is said by its name, and the next one still comes
        std::fs::write(src.path().join("Broken.flac"), b"fLaC").unwrap();
        std::fs::write(src.path().join("Two.wav"), wav(8000, 1, 330.0)).unwrap();
        w.pass(later, &Disk, &to);
        assert_eq!(songs(), 2);
        assert!(to.how.borrow().failed[0].starts_with("Broken.flac: "), "{:?}", to.how.borrow().failed);
        // deleted in Music: its file, still there, does not bring it back
        let two = lib.read().unwrap().tracks().find(|t| t.title().as_deref() == Some("Two")).unwrap().id.clone();
        lib.write().unwrap().remove(&mem, &two, 200).unwrap();
        w.pass(later, &Disk, &to);
        assert_eq!(songs(), 1);
        lib.write().unwrap().restore(&mem, &two).unwrap();
        // gone from the folder: still in Music
        std::fs::remove_file(src.path().join("Two.wav")).unwrap();
        w.pass(later, &Disk, &to);
        assert_eq!(songs(), 2);
    }
}
