//! Folders of this computer whose new films and episodes go into the person's
//! library by themselves (docs/design/movies.md, Import): looked through after
//! each unlock and every few minutes while unlocked. How they are looked
//! through is the apps' shared part (commonty-shared-take, watched.rs).
//! Nothing in a folder is ever changed or deleted. It goes one way: a file
//! deleted there stays in Movies, and one removed in Movies does not come back.
use crate::movies::{opened, Job, MoviesExt, ME};
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_movies_core::library::{self, Incoming, Kind};
use commonty_movies_core::name;
use commonty_shared_take::watched::{New, Progress, Take, Watched};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const KEPT: &str = "folders";

#[derive(Default)]
struct Folders {
    now: Progress,
    going: bool,
    // what is kept is read, changed and written by one at a time
    turn: Arc<Mutex<()>>,
}
impl OfSitting for Folders {
    const APP: &'static str = "movies";
}

/// What is kept of them, sealed on this device
#[derive(Clone, Default, Serialize, Deserialize)]
struct Kept {
    watched: Watched,
    // the title each name read from a file went to: once the person gave it
    // another name, its next episodes still go there
    #[serde(default)]
    went: BTreeMap<String, String>,
}

fn kept(device: &Device) -> Result<Kept, String> {
    let o = opened(device, ME)?;
    let kept = o.lib.read().unwrap_or_else(|e| e.into_inner()).local(KEPT)?;
    kept.map_or(Ok(Kept::default()), |b| serde_json::from_slice(&b).map_err(|e| format!("this device's film folders do not read: {e}")))
}

fn change(sitting: &Sitting, how: impl FnOnce(&mut Kept)) -> Result<(), String> {
    let device = sitting.device();
    let turn = sitting.memory(|f: &mut Folders| f.turn.clone()).ok_or("locked")?;
    let _mine = turn.lock().unwrap_or_else(|e| e.into_inner());
    let mut k = kept(device)?;
    how(&mut k);
    let text = serde_json::to_vec(&k).map_err(|e| e.to_string())?;
    let o = opened(device, ME)?;
    let done = o.lib.read().unwrap_or_else(|e| e.into_inner()).put_local(KEPT, &text);
    done
}

/// The folders, by name, and how it is going
pub(crate) fn view(device: &Device) -> Result<Value, String> {
    let progress = device.this_sitting().and_then(|s| s.memory(|f: &mut Folders| f.now.clone())).ok_or("locked")?;
    Ok(kept(device)?.watched.view(&progress))
}

/// Folders the person picked; their films begin to come in now
pub(crate) fn add(device: &Device, folders: Vec<PathBuf>) -> Result<Value, String> {
    change(&device.this_sitting().ok_or("locked")?, |k| k.watched.add(folders))?;
    look(device);
    view(device)
}

/// No longer watched; what came from it stays
pub(crate) fn remove(device: &Device, at: usize) -> Result<Value, String> {
    change(&device.this_sitting().ok_or("locked")?, |k| k.watched.remove(at))?;
    view(device)
}

/// The folders looked through, behind the window
pub(crate) fn look(device: &Device) {
    device.behind("movies", |s| if let Err(e) = pass(s, now() as i64) { eprintln!("movies: the watched folders wait: {e}") });
}

/// Nothing without a folder, or while it goes already
pub(crate) fn pass(sitting: &Sitting, now: i64) -> Result<(), String> {
    let device = sitting.device();
    // (a device whose Movies was never opened keeps none, and gets none for this)
    if !device.dir.join("movies").exists() { return Ok(()); }
    let Kept { mut watched, went } = kept(device)?;
    if watched.folders().is_empty() || sitting.memory(|f: &mut Folders| std::mem::replace(&mut f.going, true)) != Some(false) { return Ok(()); }
    let folders = watched.folders().to_vec();
    let taking = Taking { sitting, folders, went: RefCell::new(went), new: Cell::new(false) };
    watched.pass(now, &taking);
    sitting.memory(|f: &mut Folders| f.going = false);
    if taking.new.get() && sitting.now() {
        // their posters and details, as after an import
        device.movies_lookup(&serde_json::json!({ "space": ME }));
        device.tell_page("movies");
    }
    Ok(())
}

struct Taking<'a> { sitting: &'a Sitting, folders: Vec<PathBuf>, went: RefCell<BTreeMap<String, String>>, new: Cell<bool> }
impl Take for Taking<'_> {
    fn wants(&self, path: &Path) -> bool { path.file_name().is_some_and(|n| library::is_video(&n.to_string_lossy())) }
    // one the person adds by hand goes first: the rest comes in the next pass
    fn going(&self) -> bool { self.sitting.now() && !crate::movies::adding(self.sitting) }
    fn take(&self, new: New) -> Result<(), String> { self.film(&new).map_err(|e| format!("{}: {e}", new.name)) }
    fn keep(&self, known: &Watched) {
        let went = self.went.borrow().clone();
        if let Err(e) = change(self.sitting, |k| { k.watched.learn(known); k.went = went; }) { eprintln!("movies: what came from the watched folders is not noted yet: {e}"); }
    }
    fn progress(&self, now: &Progress) { self.sitting.memory(|f: &mut Folders| f.now = now.clone()); }
}

impl Taking<'_> {
    // named as Import names it: by the file, and by the folders it lies in
    fn film(&self, new: &New) -> Result<(), String> {
        let base = self.folders.iter().filter(|f| new.path.starts_with(f)).max_by_key(|f| f.as_os_str().len()).and_then(|f| f.parent());
        let folders = new.path.parent().zip(base).and_then(|(d, b)| d.strip_prefix(b).ok()).map(|r| r.iter().map(|c| c.to_string_lossy().into_owned()).collect()).unwrap_or_default();
        let plan = library::plan(&[Incoming { folders, name: new.name.clone() }], false);
        let Some(p) = plan.into_iter().next() else { return Ok(()) };
        let Some(parsed) = p.parsed.into_iter().next() else { return Ok(()) };
        let (mut called, mut year) = (p.name, p.year);
        let read = format!("{:?} {} {}", p.kind, name::key(&called), if p.kind == Kind::Film { year.map(|y| y.to_string()).unwrap_or_default() } else { String::new() });
        let device = self.sitting.device();
        let before = self.went.borrow().get(&read).cloned();
        if let Some(id) = before {
            let o = opened(device, ME)?;
            let lib = o.lib.read().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = lib.library().titles.get(&id).filter(|t| t.kind == p.kind) {
                // removed in Movies: what comes after it stays away too
                if t.trashed.is_some() { return Ok(()); }
                (called, year) = (t.name.clone(), t.year);
            }
        }
        let added = device.movies_add_file(self.sitting, &Job::new(ME, p.kind, called, year, new.path.clone(), parsed), &Cell::new(false))?;
        self.went.borrow_mut().insert(read, added.title);
        if !added.already {
            // the library open in the window draws it
            self.new.set(true);
            device.tell_page("movies");
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use commonty_app_device::testing::{that_knows, KNOWN};
    use serde_json::json;

    #[test]
    fn new_films_of_a_watched_folder_come_in_once_and_a_name_the_person_gave_is_kept() {
        crate::register();
        let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let folder = src.path().join("Videos");
        let show = folder.join("Quite Show").join("Season 1");
        std::fs::create_dir_all(&show).unwrap();
        let film = crate::e2e_no_wait::film(&folder);
        let bytes = std::fs::read(&film).unwrap();
        // each its own file: another tail
        let put = |p: PathBuf, tail: u8| std::fs::write(p, [bytes.clone(), vec![tail; 90 + tail as usize]].concat()).unwrap();
        put(show.join("Quite Show S01E01.mp4"), 1);
        std::fs::write(folder.join("notes.txt"), b"not a film").unwrap();
        let d = that_knows(tmp.path(), KNOWN[0]);
        let home = || d.movies(&json!({ "do": "open" })).unwrap();
        let n = |what: &str| home()[what].as_array().unwrap().len();
        home();
        let s = d.this_sitting().unwrap();
        let later = now() as i64 + 3600;
        change(&s, |k| k.watched.add(vec![folder.clone()])).unwrap();
        // one still being written waits
        pass(&s, now() as i64).unwrap();
        assert_eq!(n("films"), 0);
        for _ in 0..2 { pass(&s, later).unwrap(); }
        assert_eq!((n("films"), n("shows"), view(&d).unwrap()["failed"].clone()), (1, 1, json!([])));
        // a name read wrong and mended by the person: the next episode goes there
        let id = home()["shows"][0].clone();
        d.movies(&json!({ "do": "rename", "id": id, "name": "The Quiet Show" })).unwrap();
        put(show.join("Quite Show S01E02.mp4"), 2);
        pass(&s, later).unwrap();
        assert_eq!(n("shows"), 1);
        let title = d.movies(&json!({ "do": "title", "id": id })).unwrap();
        assert_eq!((title["title"]["name"].clone(), title["videos"].as_array().unwrap().len()), (json!("The Quiet Show"), 2), "{title}");
        // removed in Movies: neither its files nor a new episode bring it back
        d.movies(&json!({ "do": "trash", "id": id })).unwrap();
        put(show.join("Quite Show S01E03.mp4"), 3);
        pass(&s, later).unwrap();
        assert_eq!(n("shows"), 0);
        // the folder is as it was, and one deleted there stays in Movies
        assert_eq!(std::fs::read(&film).unwrap(), bytes);
        std::fs::rename(&film, src.path().join("elsewhere.mp4")).unwrap();
        pass(&s, later).unwrap();
        assert_eq!(n("films"), 1);
        // no longer watched: nothing more comes
        remove(&d, 0).unwrap();
        put(folder.join("Late Test (2021).mp4"), 4);
        pass(&s, later).unwrap();
        assert_eq!((n("films"), view(&d).unwrap()["folders"].clone()), (1, json!([])));
    }
}
