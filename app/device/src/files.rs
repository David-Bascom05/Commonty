//! What Files does to the person's own files: folders, renames, moves,
//! deletes and Trash (docs/design/files.md). Everything here speaks the names
//! the person sees; where each lies is names.rs's to say, and an app's own
//! files are never among them. A folder is named with a slash after it.
//!
//! A change waits for a sync's step as long as it takes and is never refused
//! for one; the screen shows it done meanwhile. Each is one change in storage:
//! all of it or none. Nothing is ever written over: a name that is taken
//! becomes "name (2)".
use crate::device::Device;
use commonty_app_core::names;
use commonty_storage::client::Client;
use commonty_storage::VersionId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// One thing asked of Files
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    /// the files, and the folders with no file in them; the apps' own files
    /// apart from them, if Files' switch shows them. In a shared space, its files
    List {},
    Trash {},
    NewFolder { name: String },
    /// one file or folder, to a whole name
    Rename { name: String, to: String },
    /// into the folder `to` ("" the top)
    Move { names: Vec<String>, to: String },
    /// a move taken back: each `[now, before]`, whole names
    MoveBack { names: Vec<(String, String)> },
    Delete { names: Vec<String> },
    /// into the folder `to`, beside what is there
    Copy { names: Vec<String>, to: String },
    /// kept at hand, or no longer
    Star { names: Vec<String>, on: bool },
    /// a file's versions, the newest first
    Versions { name: String },
    /// an earlier one made the file's newest
    Restore { name: String, version: String },
    PutBack { items: Vec<Gone>, #[serde(default)] folders: Vec<String> },
    /// what is on its way in (uploads.rs)
    Uploads {},
    /// files or folders the person picks in the system's dialog, into `to`
    Pick { to: String, folders: bool, space: Option<String> },
    /// what the person dropped on the window, into `to`
    Dropped { to: String, space: Option<String> },
    /// who could read them once given to a shared space
    Readers { names: Vec<String>, space: String },
    /// a copy given to a shared space
    Share { names: Vec<String>, space: String },
    /// a file pasted into `to`, its bytes in base64: they come from the
    /// clipboard, which gives no path
    Paste { to: String, name: String, data: String, space: Option<String> },
    /// one whose name is taken, or none for all that ask
    Answer { id: Option<u64>, how: crate::uploads::How },
    Retry { id: u64 },
    Pause { on: bool },
    /// one, or none for all not in yet
    Stop { id: Option<u64> },
    /// saved to this computer, where the person says in the system's dialog
    Download { names: Vec<String> },
    DownloadRetry {},
    DownloadStop {},
}

impl Action {
    /// Whether a person did it: the page asks for the list and the uploads by
    /// itself, and that keeps no one signed in
    pub fn by_the_person(&self) -> bool {
        !matches!(self, Action::List {} | Action::Uploads {})
    }
}

/// A file in Trash: its name, and the version it was
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gone {
    pub name: String,
    pub version: String,
}

fn version_said(v: VersionId) -> String {
    format!("{:x}.{:x}", v.device, v.seq)
}

fn version_of(s: &str) -> Option<VersionId> {
    let (device, seq) = s.split_once('.')?;
    Some(VersionId { device: u64::from_str_radix(device, 16).ok()?, seq: u64::from_str_radix(seq, 16).ok()? })
}

// a file or a folder's own entry: the name it is shown under, the name
// storage lists it under, and its name were it no conflict copy
struct Entry {
    shown: String,
    stored: String,
    plain: String,
    size: u64,
    time: u64,
}

fn is_folder(name: &str) -> bool {
    name.ends_with('/')
}

fn parent(name: &str) -> &str {
    let n = name.strip_suffix('/').unwrap_or(name);
    n.rfind('/').map_or("", |i| &n[..=i])
}

fn entries(c: &Client) -> Vec<Entry> {
    let files = c.list();
    let shown: Vec<_> = names::persons(files.iter().map(|l| (l.name.as_str(), l.path.as_str()))).collect();
    let mut out: Vec<Entry> = files
        .into_iter()
        .zip(shown)
        .filter_map(|(l, shown)| {
            let shown = shown?;
            let plain = if l.conflict { names::shown(&l.path) } else { shown.clone() };
            Some(Entry { shown, stored: l.name, plain, size: l.size, time: l.time })
        })
        .collect();
    out.extend(c.folders().into_iter().map(|f| format!("{f}/")).filter(|f| names::keeper(f).is_none()).map(|f| {
        let shown = names::shown(&f);
        Entry { plain: shown.clone(), shown, stored: f, size: 0, time: 0 }
    }));
    out.sort_by(|a, b| a.shown.cmp(&b.shown));
    out
}

// every name taken: the files, and each folder there is, with its slash
fn taken(all: &[Entry]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for e in all {
        out.insert(e.shown.clone());
        out.extend(e.shown.match_indices('/').map(|(i, _)| e.shown[..=i].to_string()));
    }
    out
}

pub(crate) fn names_taken(c: &Client) -> BTreeSet<String> {
    taken(&entries(c))
}

// `name`, or the first "name (2)" nothing has, neither file nor folder
pub(crate) fn free(name: &str, taken: &BTreeSet<String>) -> String {
    let folder = is_folder(name);
    let bare = name.strip_suffix('/').unwrap_or(name);
    let is_free = |n: &str| !taken.contains(n) && !taken.contains(&format!("{n}/"));
    let made = if is_free(bare) {
        bare.to_string()
    } else {
        (2..).map(|n| if folder { format!("{bare} ({n})") } else { names::numbered(bare, n) }).find(|n| is_free(n)).unwrap_or_default()
    };
    if folder { made + "/" } else { made }
}

// the last part of a name, its slash with it if it is a folder's
fn last(name: &str) -> &str {
    &name[parent(name).len()..]
}

// what of `all`, by their shown names in order, is the file `name`, or in the
// folder `name`: no other is looked at
fn of<'a>(all: &'a [Entry], name: &'a str) -> impl Iterator<Item = &'a Entry> {
    all[all.partition_point(|e| e.shown.as_str() < name)..].iter().take_while(move |e| if is_folder(name) { e.shown.starts_with(name) } else { e.shown == name })
}

fn none(name: &str) -> String {
    format!("{}: no such file", name.trim_end_matches('/'))
}

// a folder that holds files alone, and would go with the last of what is
// `picked` in it: kept as a folder of its own first, as a file manager keeps
// one that was emptied
fn keep_folders(c: &mut Client, all: &[Entry], picked: &[&str], going: &BTreeSet<&str>) -> Result<(), String> {
    let emptied: BTreeSet<&str> = picked.iter().map(|n| parent(n)).filter(|f| !f.is_empty()).collect();
    for f in emptied {
        let goes_too = picked.iter().any(|n| is_folder(n) && f.starts_with(n));
        if !goes_too && of(all, f).all(|e| going.contains(e.stored.as_str())) {
            make(c, f)?;
        }
    }
    Ok(())
}

pub(crate) fn make(c: &mut Client, folder: &str) -> Result<(), String> {
    c.make_folder(names::place(folder).trim_end_matches('/')).map(|_| ()).map_err(|e| e.to_string())
}

fn new_folder(c: &mut Client, name: &str) -> Result<Value, String> {
    let made = free(&format!("{}/", name.trim_end_matches('/')), &taken(&entries(c)));
    make(c, &made)?;
    Ok(json!({ "name": made }))
}

// each `(from, to)` moved, `to` a whole name; the names they got
fn relocate(c: &mut Client, wanted: &[(String, String)], keep: bool) -> Result<Value, String> {
    let all = entries(c);
    let mut taken = taken(&all);
    let (mut moves, mut got, mut going) = (Vec::new(), Vec::new(), BTreeSet::new());
    for (from, to) in wanted {
        if is_folder(from) && to.starts_with(from.as_str()) && to != from {
            return Err("A folder cannot go into itself".into());
        }
        if of(&all, from).next().is_none() {
            return Err(none(from));
        }
        if to == from {
            got.push(from.clone());
            continue;
        }
        let to = free(to, &taken);
        for e in of(&all, from).filter(|e| going.insert(e.stored.as_str())) {
            // a folder's things under its new name, a file by it
            let new = if is_folder(from) { format!("{to}{}", &e.plain[from.len()..]) } else { to.clone() };
            moves.push((e.stored.clone(), names::place(&new)));
        }
        taken.insert(to.clone());
        got.push(to);
    }
    if keep {
        let picked: Vec<&str> = wanted.iter().filter(|(from, to)| from != to).map(|(from, _)| from.as_str()).collect();
        keep_folders(c, &all, &picked, &going)?;
    }
    c.rename_all(&moves).map_err(|e| e.to_string())?;
    let moved: Vec<(String, String)> = wanted.iter().zip(&got).map(|((from, _), to)| (from.clone(), to.clone())).collect();
    stars_follow(c, &moved)?;
    Ok(json!({ "names": got }))
}

fn copy(c: &mut Client, names: &[String], to: &str) -> Result<Value, String> {
    let all = entries(c);
    let mut taken = taken(&all);
    let folder = if to.is_empty() { String::new() } else { format!("{}/", to.trim_end_matches('/')) };
    let (mut copies, mut folders, mut got) = (Vec::new(), Vec::new(), Vec::new());
    for name in names {
        if of(&all, name).next().is_none() {
            return Err(none(name));
        }
        if is_folder(name) && folder.starts_with(name.as_str()) {
            return Err("A folder cannot go into itself".into());
        }
        let to = free(&format!("{folder}{}", last(name)), &taken);
        for e in of(&all, name) {
            let new = if is_folder(name) { format!("{to}{}", &e.shown[name.len()..]) } else { to.clone() };
            if is_folder(&e.shown) { folders.push(new) } else { copies.push((e.stored.clone(), names::place(&new))) }
        }
        taken.insert(to.clone());
        got.push(to);
    }
    c.copy_all(&copies).map_err(|e| e.to_string())?;
    for f in &folders { make(c, f)?; }
    Ok(json!({ "names": got }))
}

// what a person sees of a file's past: its versions, and those from before it
// was renamed; never a deletion, nor what an app kept under its own name
fn versions(c: &Client, name: &str) -> Result<Vec<commonty_storage::client::HistoryEntry>, String> {
    let at = crate::device::persons_file(c, name)?;
    let of = c.history(&at).map_err(|e| e.to_string())?;
    Ok(of.into_iter().filter(|h| !h.deleted && names::keeper(&h.path).is_none()).collect())
}

fn restore(c: &mut Client, name: &str, version: &str) -> Result<Value, String> {
    let id = version_of(version).ok_or("which version?")?;
    if !versions(c, name)?.iter().any(|h| h.version == id) {
        return Err(none(name));
    }
    let at = crate::device::persons_file(c, name)?;
    c.restore_all(&[(at, id)]).map_err(|e| e.to_string())?;
    Ok(json!({ "names": [name] }))
}

// a star is a small file of its own that holds the name shown, so two devices
// star and unstar without writing over each other's
const STARS: &str = ".commonty/files/stars/";

fn star_at(name: &str) -> String {
    use sha2::Digest;
    format!("{STARS}{}", hex::encode(&sha2::Sha256::digest(name.as_bytes())[..16]))
}

fn stars(c: &Client) -> BTreeSet<String> {
    let of = c.list().into_iter().filter(|l| l.path.starts_with(STARS) && !l.conflict);
    of.filter_map(|l| String::from_utf8(c.get(&l.name).ok()?).ok()).collect()
}

fn star(c: &mut Client, names: &[String], on: bool) -> Result<Value, String> {
    let had = stars(c);
    if on {
        let all = entries(c);
        if let Some(n) = names.iter().find(|n| of(&all, n).next().is_none()) {
            return Err(none(n));
        }
        for n in names.iter().filter(|n| !had.contains(*n)) {
            c.put(&star_at(n), n.as_bytes()).map_err(|e| e.to_string())?;
        }
    } else {
        let going: Vec<String> = names.iter().filter(|n| had.contains(*n)).map(|n| star_at(n)).collect();
        if !going.is_empty() {
            c.delete_all(&going).map_err(|e| e.to_string())?;
        }
    }
    Ok(json!({ "names": names }))
}

// the stars of what moved go with it: `moved` is (from, to), as shown
fn stars_follow(c: &mut Client, moved: &[(String, String)]) -> Result<(), String> {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    for s in stars(c) {
        let to = moved.iter().find_map(|(from, to)| if is_folder(from) { s.strip_prefix(from.as_str()).map(|r| format!("{to}{r}")) } else { (s == *from).then(|| to.clone()) });
        if let Some(to) = to.filter(|to| *to != s) {
            old.push(star_at(&s));
            new.push(to);
        }
    }
    for n in new {
        c.put(&star_at(&n), n.as_bytes()).map_err(|e| e.to_string())?;
    }
    if !old.is_empty() {
        c.delete_all(&old).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn delete(c: &mut Client, names: &[String]) -> Result<Value, String> {
    let all = entries(c);
    let mut going: BTreeSet<&str> = BTreeSet::new();
    let (mut items, mut folders) = (Vec::new(), Vec::new());
    for name in names {
        if of(&all, name).next().is_none() {
            return Err(none(name));
        }
        if is_folder(name) {
            folders.push(name.clone());
        }
        for e in of(&all, name).filter(|e| going.insert(e.stored.as_str())) {
            if is_folder(&e.shown) {
                folders.push(e.shown.clone());
            } else {
                let v = c.resolve(&e.stored).map_err(|e| e.to_string())?;
                items.push(Gone { name: e.shown.clone(), version: version_said(v.id) });
            }
        }
    }
    folders.sort();
    folders.dedup();
    keep_folders(c, &all, &names.iter().map(String::as_str).collect::<Vec<_>>(), &going)?;
    let going: Vec<String> = going.into_iter().map(str::to_string).collect();
    c.delete_all(&going).map_err(|e| e.to_string())?;
    // what brings it all back: Undo hands it to PutBack as it is
    Ok(json!({ "undo": { "do": "putBack", "items": items, "folders": folders } }))
}

// the apps' own files, each with its app: to look at, never to change
fn apps(c: &Client) -> Vec<Value> {
    c.list().into_iter().filter_map(|l| names::keeper(&l.path).map(|app| json!({ "app": app, "name": l.name, "size": l.size, "time": l.time }))).collect()
}

// the person's deleted files, newest first: name shown, version, size, time
fn gone(c: &Client) -> Vec<(String, commonty_storage::client::Listed)> {
    c.deleted().into_iter().filter(|l| names::keeper(&l.path).is_none()).map(|l| (names::shown(&l.path), l)).collect()
}

fn put_back(c: &mut Client, items: &[Gone], folders: &[String]) -> Result<Value, String> {
    let mut taken = taken(&entries(c));
    let (mut back, mut got) = (Vec::new(), Vec::new());
    for g in items {
        let id = version_of(&g.version).ok_or("which file?")?;
        // only what the person deleted: never an app's file, nor another's name
        let versions = c.version(id).filter(|v| !v.deleted && names::keeper(&String::from_utf8_lossy(&v.path)).is_none());
        let was = versions.ok_or_else(|| none(&g.name))?;
        let stored = String::from_utf8_lossy(&was.path).into_owned();
        let shown = names::shown(&stored);
        let to = free(&shown, &taken);
        // at its own place again, if nothing took the name
        back.push((if to == shown { stored } else { names::place(&to) }, id));
        taken.insert(to.clone());
        got.push(to);
    }
    for f in folders.iter().filter(|f| !f.is_empty()) {
        let bare = f.trim_end_matches('/');
        if !taken.contains(bare) {
            make(c, &format!("{bare}/"))?;
        }
    }
    c.restore_all(&back).map_err(|e| e.to_string())?;
    Ok(json!({ "names": got }))
}

impl Device {
    /// What Files' screen asks for and changes, in the person's own files
    pub fn files(&self, action: &Action) -> Result<Value, String> {
        match action {
            Action::Uploads {} => return self.uploads(),
            Action::Dropped { to, space } => return self.upload_take_dropped(to, space.as_deref()),
            Action::Readers { names, space } => return self.share_readers(names, space),
            Action::Share { names, space } => return self.share(names, space),
            Action::Paste { to, name, data, space } => return self.upload_pasted(name, data, to, space.as_deref()),
            Action::Answer { id, how } => return self.upload_answer(*id, *how),
            Action::Retry { id } => return self.upload_retry(*id),
            Action::Pause { on } => return self.upload_pause(*on),
            Action::Stop { id } => return self.upload_stop(*id),
            Action::DownloadRetry {} => return self.downloads_retry(),
            Action::DownloadStop {} => return self.downloads_stop(),
            // the dialog is the window's to show (commands.rs)
            Action::Pick { .. } | Action::Download { .. } => return Err("picked in the system's dialog".into()),
            _ => {}
        }
        let settings = self.settings();
        if settings.space.is_some() {
            return match action {
                Action::List {} => Ok(json!({ "things": self.things()?, "folders": [] })),
                _ => Err("Only in your own files".into()),
            };
        }
        let change = |f: &dyn Fn(&mut Client) -> Result<Value, String>| self.by("files").with_client_mut(f);
        match action {
            Action::List {} => {
                let c = self.read_copy()?;
                let (folders, files): (Vec<Entry>, Vec<Entry>) = entries(&c).into_iter().partition(|e| is_folder(&e.shown));
                let things: Vec<Value> = files.iter().map(|e| json!({ "name": e.shown, "size": e.size, "time": e.time })).collect();
                let folders: BTreeSet<&str> = folders.iter().map(|e| e.shown.as_str()).collect();
                Ok(json!({ "things": things, "folders": folders, "stars": stars(&c), "token": self.files_token()?, "apps": if settings.files_apps { apps(&c) } else { Vec::new() } }))
            }
            Action::Trash {} => {
                let c = self.read_copy()?;
                Ok(json!(gone(&c).into_iter().map(|(name, l)| json!({ "name": name, "version": version_said(l.version), "size": l.size, "time": l.time })).collect::<Vec<_>>()))
            }
            Action::Versions { name } => {
                let c = self.read_copy()?;
                let of = versions(&c, name)?;
                Ok(json!(of.iter().map(|h| json!({ "version": version_said(h.version), "size": h.size, "time": h.time, "device": h.device })).collect::<Vec<_>>()))
            }
            Action::Star { names, on } => change(&|c| star(c, names, *on)),
            Action::Copy { names, to } => change(&|c| copy(c, names, to)),
            Action::Restore { name, version } => change(&|c| restore(c, name, version)),
            Action::NewFolder { name } => change(&|c| new_folder(c, name)),
            Action::Rename { name, to } => change(&|c| {
                let to = if is_folder(name) { format!("{}/", to.trim_end_matches('/')) } else { to.clone() };
                relocate(c, &[(name.clone(), to)], false)
            }),
            Action::Move { names, to } => change(&|c| {
                let to = if to.is_empty() || is_folder(to) { to.clone() } else { format!("{to}/") };
                let mut done = relocate(c, &names.iter().map(|n| (n.clone(), format!("{to}{}", last(n)))).collect::<Vec<_>>(), true)?;
                // what takes it back: Undo hands it to MoveBack as it is
                let back: Vec<_> = done["names"].as_array().into_iter().flatten().zip(names).map(|(now, before)| json!([now, before])).collect();
                done["undo"] = json!({ "do": "moveBack", "names": back });
                Ok(done)
            }),
            Action::MoveBack { names } => change(&|c| relocate(c, names, true)),
            Action::Delete { names } => change(&|c| delete(c, names)),
            Action::PutBack { items, folders } => change(&|c| put_back(c, items, folders)),
            _ => Err("no such action".into()),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::device::{persons_file, tests::{device, old_device}};
    use commonty_app_core::lock::Why;

    const PIN: Option<&str> = Some("654321");

    fn ask(d: &Device, action: Value) -> Result<Value, String> {
        d.files(&serde_json::from_value(action).map_err(|e| e.to_string())?)
    }

    fn put(d: &Device, names: &[&str]) {
        d.with_client_mut(|c| names.iter().try_for_each(|n| c.put(n, n.as_bytes()).map(|_| ()).map_err(|e| e.to_string()))).unwrap();
    }

    // every file and folder there is, but the one the device began with
    fn all(d: &Device) -> Vec<String> {
        let l = ask(d, json!({ "do": "list" })).unwrap();
        let mut out: Vec<String> = l["things"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).filter(|n| n != "notes.txt").collect();
        out.extend(l["folders"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()));
        out.sort();
        out
    }

    fn trash(d: &Device) -> Value {
        ask(d, json!({ "do": "trash" })).unwrap()
    }

    fn opened(dir: &std::path::Path) -> Device {
        old_device(dir);
        let d = device(dir);
        d.unlock(PIN).unwrap();
        d
    }

    #[test]
    fn a_folder_is_made_renamed_moved_and_keeps_its_files() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        assert_eq!(ask(&d, json!({ "do": "newFolder", "name": "Work" })).unwrap()["name"], "Work/");
        assert_eq!(ask(&d, json!({ "do": "newFolder", "name": "Work" })).unwrap()["name"], "Work (2)/");
        put(&d, &["Work/a.txt", "Work/deep/b.txt", "c.txt"]);
        ask(&d, json!({ "do": "rename", "name": "Work/", "to": "Job" })).unwrap();
        assert_eq!(all(&d), ["Job/", "Job/a.txt", "Job/deep/b.txt", "Work (2)/", "c.txt"]);
        ask(&d, json!({ "do": "move", "names": ["Job/deep/", "c.txt"], "to": "Work (2)" })).unwrap();
        assert_eq!(all(&d), ["Job/", "Job/a.txt", "Work (2)/", "Work (2)/c.txt", "Work (2)/deep/b.txt"]);
        assert_eq!(d.view("Work (2)/deep/b.txt").unwrap().text.as_deref(), Some("Work/deep/b.txt"));
        // into itself, a name that climbs out, one that is not there: refused, nothing done
        let before = all(&d);
        for bad in [
            json!({ "do": "move", "names": ["Job/"], "to": "Job" }),
            json!({ "do": "move", "names": ["Job/a.txt", "none"], "to": "" }),
            json!({ "do": "rename", "name": "Job/a.txt", "to": "../a.txt" }),
            json!({ "do": "newFolder", "name": "a/../.." }),
            json!({ "do": "delete", "names": ["Job/a.txt", "none/"] }),
        ] {
            assert!(ask(&d, bad.clone()).is_err(), "{bad}");
        }
        assert_eq!(all(&d), before);
    }

    #[test]
    fn what_the_page_asks_by_itself_is_not_the_persons_doing() {
        let by = |a: Value| serde_json::from_value::<Action>(a).unwrap().by_the_person();
        assert!(!by(json!({ "do": "list" })) && !by(json!({ "do": "uploads" })));
        assert!(by(json!({ "do": "pause", "on": true })) && by(json!({ "do": "trash" })) && by(json!({ "do": "delete", "names": [] })));
    }

    // back at their own names, with their own bytes, whatever name a taken one
    // made of them; and beside what took their place meanwhile
    #[test]
    fn a_move_is_taken_back() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &["a.txt", "In/a.txt", "In/sub/x.txt", "sub/y.txt"]);
        let before = all(&d);
        let moved = ask(&d, json!({ "do": "move", "names": ["a.txt", "sub/"], "to": "In" })).unwrap();
        assert_eq!(moved["names"], json!(["In/a (2).txt", "In/sub (2)/"]));
        ask(&d, moved["undo"].clone()).unwrap();
        assert_eq!(all(&d), before);
        for n in &before { assert_eq!(d.get_file(n).unwrap(), n.as_bytes(), "{n}"); }
        let moved = ask(&d, json!({ "do": "move", "names": ["a.txt"], "to": "In" })).unwrap();
        put(&d, &["a.txt"]);
        assert_eq!(ask(&d, moved["undo"].clone()).unwrap()["names"], json!(["a (2).txt"]));
        assert_eq!(all(&d), ["In/a.txt", "In/sub/x.txt", "a (2).txt", "a.txt", "sub/y.txt"]);
        assert!(ask(&d, json!({ "do": "moveBack", "names": [["a.txt", "../a.txt"]] })).is_err());
        assert!(ask(&d, json!({ "do": "moveBack", "names": [["photos/state", "x"]] })).is_err());
    }

    // only its size is looked at: here nothing of its bytes can be read
    #[test]
    fn a_file_too_large_to_show_is_not_read() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let size = commonty_app_core::commands::VIEW_LIMIT + 1;
        d.with_client_mut(|c| c.put("film.bin", &vec![b'a'; size]).map(|_| ()).map_err(|e| e.to_string())).unwrap();
        fn empty(dir: &std::path::Path) {
            for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                if e.is_dir() { empty(&e) } else { std::fs::write(e, b"").unwrap() }
            }
        }
        let dir = d.read_copy().unwrap().dir().to_path_buf();
        for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|e| e.is_dir()) { empty(&e); }
        assert!(d.get_file("film.bin").is_err(), "its bytes are still there");
        let v = d.view("film.bin").unwrap();
        assert_eq!((v.size, v.text), (size as u64, None));
    }

    // a folder whose last file is moved or deleted is still there
    #[test]
    fn an_emptied_folder_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &["a/one", "b/two", "c/d/three"]);
        ask(&d, json!({ "do": "move", "names": ["a/one"], "to": "" })).unwrap();
        ask(&d, json!({ "do": "delete", "names": ["b/two"] })).unwrap();
        ask(&d, json!({ "do": "move", "names": ["c/d/"], "to": "a" })).unwrap();
        assert_eq!(all(&d), ["a/", "a/d/three", "b/", "c/", "one"]);
    }

    #[test]
    fn nothing_is_written_over_by_a_move_or_a_rename() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &["a/x.txt", "b/x.txt", "x.txt", "f.d/y"]);
        let moved = ask(&d, json!({ "do": "move", "names": ["a/x.txt", "b/x.txt"], "to": "" })).unwrap();
        assert_eq!(moved["names"], json!(["x (2).txt", "x (3).txt"]));
        ask(&d, json!({ "do": "newFolder", "name": "g" })).unwrap();
        assert_eq!(ask(&d, json!({ "do": "rename", "name": "f.d/", "to": "g" })).unwrap()["names"], json!(["g (2)/"]));
        for (name, body) in [("x.txt", "x.txt"), ("x (2).txt", "a/x.txt"), ("x (3).txt", "b/x.txt"), ("g (2)/y", "f.d/y")] {
            assert_eq!(d.view(name).unwrap().text.as_deref(), Some(body), "{name}");
        }
    }

    // beside what is there, a folder with its empty ones, never into itself
    #[test]
    fn a_copy_is_a_file_of_its_own_beside_the_first() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &["a.txt", "f/x", "photos/state"]);
        ask(&d, json!({ "do": "newFolder", "name": "f/empty" })).unwrap();
        assert_eq!(ask(&d, json!({ "do": "copy", "names": ["a.txt", "f/"], "to": "" })).unwrap()["names"], json!(["a (2).txt", "f (2)/"]));
        ask(&d, json!({ "do": "copy", "names": ["f/"], "to": "f (2)" })).unwrap();
        assert_eq!(all(&d), ["a (2).txt", "a.txt", "f (2)/empty/", "f (2)/f/empty/", "f (2)/f/x", "f (2)/x", "f/empty/", "f/x"]);
        ask(&d, json!({ "do": "delete", "names": ["a.txt"] })).unwrap();
        assert_eq!(d.view("a (2).txt").unwrap().text.as_deref(), Some("a.txt"));
        for bad in [json!({ "do": "copy", "names": ["f/"], "to": "f/empty" }), json!({ "do": "copy", "names": ["photos/state"], "to": "" }), json!({ "do": "copy", "names": ["f/x", "none"], "to": "" })] {
            let before = all(&d);
            assert!(ask(&d, bad.clone()).is_err(), "{bad}");
            assert_eq!(all(&d), before);
        }
    }

    // seen on every device, gone with neither a move nor a rename, and none
    // for what is not the person's
    #[test]
    fn a_star_stays_with_what_it_is_on() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &["f/a.txt", "f/b.txt", "c.txt", "photos/state"]);
        let of = || ask(&d, json!({ "do": "list" })).unwrap()["stars"].clone();
        let star = |names: Value, on: bool| ask(&d, json!({ "do": "star", "names": names, "on": on }));
        star(json!(["f/a.txt", "f/", "c.txt"]), true).unwrap();
        star(json!(["c.txt"]), true).unwrap();
        assert_eq!(of(), json!(["c.txt", "f/", "f/a.txt"]));
        ask(&d, json!({ "do": "rename", "name": "f/", "to": "g" })).unwrap();
        ask(&d, json!({ "do": "move", "names": ["c.txt"], "to": "g" })).unwrap();
        assert_eq!(of(), json!(["g/", "g/a.txt", "g/c.txt"]));
        star(json!(["g/", "never.txt"]), false).unwrap();
        assert_eq!(of(), json!(["g/a.txt", "g/c.txt"]));
        // deleted and put back, it has its star again
        let undo = ask(&d, json!({ "do": "delete", "names": ["g/a.txt"] })).unwrap()["undo"].clone();
        ask(&d, undo).unwrap();
        assert_eq!(of(), json!(["g/a.txt", "g/c.txt"]));
        for bad in [json!(["photos/state"]), json!(["none"])] { assert!(star(bad, true).is_err()); }
        assert!(all(&d).iter().all(|n| !n.contains("stars")), "{:?}", all(&d));
    }

    // every version, also from before a rename; one put back is the newest,
    // and those between stay
    #[test]
    fn an_earlier_version_comes_back_and_none_is_lost() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let save = |n: &str, b: &str| d.with_client_mut(|c| c.put(n, b.as_bytes()).map(|_| ()).map_err(|e| e.to_string())).unwrap();
        save("a.txt", "one");
        save("a.txt", "three");
        ask(&d, json!({ "do": "rename", "name": "a.txt", "to": "b.txt" })).unwrap();
        save("b.txt", "fourth");
        save("other.txt", "x");
        save("photos/state", "app");
        let of = |n: &str| ask(&d, json!({ "do": "versions", "name": n }));
        let sizes = |v: &Value| v.as_array().unwrap().iter().map(|v| v["size"].as_u64().unwrap()).collect::<Vec<_>>();
        let v = of("b.txt").unwrap();
        assert_eq!((sizes(&v).first(), sizes(&v).last()), (Some(&6), Some(&3)), "{v}");
        let first = v.as_array().unwrap().last().unwrap()["version"].clone();
        ask(&d, json!({ "do": "restore", "name": "b.txt", "version": first })).unwrap();
        assert_eq!(d.view("b.txt").unwrap().text.as_deref(), Some("one"));
        assert_eq!(of("b.txt").unwrap().as_array().unwrap().len(), v.as_array().unwrap().len() + 1);
        // another file's version, or an app's file: refused
        let others = of("other.txt").unwrap()[0]["version"].clone();
        assert!(ask(&d, json!({ "do": "restore", "name": "b.txt", "version": others })).is_err());
        assert!(of("photos/state").is_err());
    }

    #[test]
    fn what_was_deleted_is_in_trash_and_comes_back() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &["trip/a.txt", "trip/b.txt", "c.txt", "old.txt"]);
        ask(&d, json!({ "do": "newFolder", "name": "trip/empty" })).unwrap();
        ask(&d, json!({ "do": "delete", "names": ["trip/a.txt"] })).unwrap();
        let before = all(&d);
        // Undo: everything that went just now, the empty folder too, and
        // nothing that had gone before
        let undo = ask(&d, json!({ "do": "delete", "names": ["trip/", "c.txt"] })).unwrap()["undo"].clone();
        assert_eq!(all(&d), ["old.txt"]);
        assert_eq!(trash(&d).as_array().unwrap().len(), 3);
        ask(&d, undo).unwrap();
        let mut back = before.clone();
        back.push("trip/".into());
        back.sort();
        assert_eq!(all(&d), back);
        // from Trash, once its name is taken: beside the new one
        put(&d, &["trip/a.txt"]);
        ask(&d, json!({ "do": "delete", "names": ["c.txt"] })).unwrap();
        put(&d, &["c.txt"]);
        ask(&d, json!({ "do": "rename", "name": "old.txt", "to": "new.txt" })).unwrap();
        assert_eq!(trash(&d), json!([]), "a name used again is not in Trash, nor a renamed file");
        ask(&d, json!({ "do": "delete", "names": ["trip/b.txt"] })).unwrap();
        let t = trash(&d);
        ask(&d, json!({ "do": "newFolder", "name": "trip/b.txt" })).unwrap();
        assert_eq!(ask(&d, json!({ "do": "putBack", "items": [{ "name": t[0]["name"], "version": t[0]["version"] }] })).unwrap()["names"], json!(["trip/b (2).txt"]));
        assert_eq!(d.view("trip/b (2).txt").unwrap().text.as_deref(), Some("trip/b.txt"));
    }

    // a folder called like an app's, part of it where an earlier version put
    // it, beside the app's own files: renamed, deleted and put back without them
    #[test]
    fn an_apps_files_stay_when_the_persons_folder_of_its_name_moves() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let own = format!("photos/o/{}", "a".repeat(64));
        put(&d, &["photos/state", &own, "photos/2026/old.txt", "photos/new.txt"]);
        let there = || for n in ["photos/state", &own] { assert_eq!(d.get_file(n).unwrap(), n.as_bytes(), "{n}"); };
        assert_eq!(all(&d), ["photos/2026/old.txt", "photos/new.txt"]);
        let undo = ask(&d, json!({ "do": "delete", "names": ["photos/"] })).unwrap()["undo"].clone();
        assert_eq!(all(&d), [""; 0]);
        there();
        ask(&d, undo).unwrap();
        assert_eq!(all(&d), ["photos/", "photos/2026/old.txt", "photos/new.txt"]);
        ask(&d, json!({ "do": "rename", "name": "photos/", "to": "movies" })).unwrap();
        assert_eq!(all(&d), ["movies/", "movies/2026/old.txt", "movies/new.txt"]);
        there();
        let c = d.read_copy().unwrap();
        assert_eq!(persons_file(&c, "movies/new.txt").unwrap(), "movies/new.txt");
        // an app's version is not the person's to put back
        d.with_client_mut(|c| c.delete("photos/state").map_err(|e| e.to_string())).unwrap();
        assert!(!trash(&d).to_string().contains("photos/state"));
        let version = d.with_client(|c| Ok(version_said(c.deleted().iter().find(|l| l.name == "photos/state").unwrap().version))).unwrap();
        assert!(ask(&d, json!({ "do": "putBack", "items": [{ "name": "x", "version": version }] })).is_err());
    }

    // the apps' files are listed apart, on Files' switch, which is remembered;
    // naming one changes nothing
    #[test]
    fn the_apps_files_are_listed_on_the_switch_alone_and_never_changed() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &["photos/state", "photos/cat.jpg"]);
        let apps = |d: &Device| ask(d, json!({ "do": "list" })).unwrap()["apps"].clone();
        assert_eq!(apps(&d), json!([]));
        assert!(d.set_setting("filesApps", &json!("yes")).is_err());
        d.set_setting("filesApps", &json!(true)).unwrap();
        drop(d);
        let d = device(tmp.path());
        d.unlock(PIN).unwrap();
        let shown = apps(&d);
        assert!(shown.as_array().unwrap().iter().any(|t| t["name"] == "photos/state" && t["app"] == "photos"), "{shown}");
        assert_eq!(all(&d), ["photos/cat.jpg"]);
        for act in [json!({ "do": "delete", "names": ["photos/state"] }), json!({ "do": "rename", "name": "photos/state", "to": "x" }), json!({ "do": "move", "names": ["photos/state"], "to": "" })] {
            assert!(ask(&d, act.clone()).is_err(), "{act}");
        }
        assert_eq!(d.get_file("photos/state").unwrap(), b"photos/state");
    }

    // a sync has the storage and is at a step it cannot leave: the change is
    // made when it lets go, and the list is read meanwhile
    #[test]
    fn a_change_asked_during_a_sync_is_made() {
        let tmp = tempfile::tempdir().unwrap();
        let d = std::sync::Arc::new(opened(tmp.path()));
        put(&d, &["a.txt"]);
        let (out, is_out) = std::sync::mpsc::channel();
        let (go, may_go) = std::sync::mpsc::channel::<()>();
        let syncing = { let d = d.clone(); std::thread::spawn(move || d.with_client_away(|_| { out.send(()).unwrap(); may_go.recv().unwrap(); })) };
        is_out.recv().unwrap();
        let asked = { let d = d.clone(); std::thread::spawn(move || ask(&d, json!({ "do": "rename", "name": "a.txt", "to": "b.txt" }))) };
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!asked.is_finished(), "refused, or done under the sync");
        assert_eq!(all(&d), ["a.txt"]);
        go.send(()).unwrap();
        syncing.join().unwrap();
        assert!(asked.join().unwrap().is_ok());
        assert_eq!(all(&d), ["b.txt"]);
        d.lock(Why::Asked);
        assert!(ask(&d, json!({ "do": "list" })).is_err());
        assert!(ask(&d, json!({ "do": "delete", "names": ["b.txt"] })).is_err());
    }

    // a box has not answered a sync: what the person changes is done meanwhile
    #[test]
    fn a_change_goes_before_the_rest_of_a_sync() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = crate::testing::with_slow_box(&tmp.path().join("laptop"));
        put(&d, &["a.txt", "b.txt"]);
        slow.hold();
        let syncing = { let d = d.clone(); std::thread::spawn(move || d.sync_whole()) };
        crate::testing::until_a_sync_waits(&d, &slow);
        let (done, is_done) = std::sync::mpsc::channel();
        {
            let d = d.clone();
            std::thread::spawn(move || {
                let undo = ask(&d, json!({ "do": "delete", "names": ["b.txt"] })).unwrap()["undo"].clone();
                ask(&d, json!({ "do": "rename", "name": "a.txt", "to": "c.txt" })).unwrap();
                ask(&d, json!({ "do": "newFolder", "name": "In" })).unwrap();
                ask(&d, json!({ "do": "move", "names": ["c.txt"], "to": "In" })).unwrap();
                ask(&d, undo).unwrap();
                done.send(()).unwrap();
            });
        }
        is_done.recv_timeout(std::time::Duration::from_secs(1)).expect("made while the box is asked");
        assert!(slow.waiting() > 0, "the box answered");
        assert_eq!(all(&d), ["In/", "In/c.txt", "b.txt"]);
        slow.release();
        syncing.join().unwrap().unwrap();
        crate::testing::until_whole(&d);
        assert_eq!(all(&d), ["In/", "In/c.txt", "b.txt"]);
    }

    // One device changes folder d, not knowing yet that another has just made
    // something called n where it comes to lie: a file where d has a folder
    // n, and a folder where d has a file. All of both are there after, on
    // both devices, byte for byte.
    #[test]
    fn a_file_and_a_folder_of_one_name_from_two_devices_are_both_kept_whole() {
        let bytes = |who: &str, n: &str| format!("{who} {n} ").repeat(9000).into_bytes();
        for change in ["rename", "move", "undo", "put back", "rename back"] {
            for ours_is_folder in [true, false] {
                let case = format!("{change}, {}", if ours_is_folder { "a folder meets a file" } else { "a file meets a folder" });
                let tmp = tempfile::tempdir().unwrap();
                let (d, mut b) = crate::device::tests::with_a_second(tmp.path());
                let sync = |b: &mut Client| for _ in 0..3 {
                    d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
                    b.sync().unwrap();
                };
                let (ours, theirs): (&[&str], &[&str]) = if ours_is_folder { (&["n/a.txt", "n/deep/b.txt"], &["n"]) } else { (&["n"], &["n/a.txt", "n/deep/b.txt"]) };
                let ours = [ours, &["other.txt"]].concat();
                for n in &ours {
                    d.save_file(&format!("d/{n}"), &bytes("ours", n)).unwrap();
                }
                sync(&mut b);
                let mut undo = None;
                let to = match change {
                    "rename" => "x",
                    "move" => "y/d",
                    _ => "d",
                };
                // gone or renamed before the other device adds; it does not know
                match change {
                    "undo" | "put back" => undo = Some(ask(&d, json!({ "do": "delete", "names": ["d/"] })).unwrap()["undo"].clone()),
                    "rename back" => drop(ask(&d, json!({ "do": "rename", "name": "d/", "to": "x" })).unwrap()),
                    _ => {}
                }
                let theirs_too = |b: &mut Client| for n in theirs {
                    // the folder is not there on its side: the name is all it has
                    b.put(&format!("{to}/{n}"), &bytes("theirs", n)).unwrap();
                };
                match change {
                    "rename" => drop(ask(&d, json!({ "do": "rename", "name": "d/", "to": "x" })).unwrap()),
                    "move" => drop(ask(&d, json!({ "do": "move", "names": ["d/"], "to": "y" })).unwrap()),
                    "rename back" => drop(ask(&d, json!({ "do": "rename", "name": "x/", "to": "d" })).unwrap()),
                    // at once, and only once the other's is known
                    "undo" => drop(ask(&d, undo.take().unwrap()).unwrap()),
                    _ => {}
                }
                if change == "put back" {
                    sync(&mut b);
                    theirs_too(&mut b);
                    sync(&mut b);
                    let items: Vec<Value> = trash(&d).as_array().unwrap().iter().filter(|t| t["name"].as_str().unwrap().starts_with("d/")).map(|t| json!({ "name": t["name"], "version": t["version"] })).collect();
                    assert_eq!(items.len(), ours.len(), "{case}");
                    ask(&d, json!({ "do": "putBack", "items": items })).unwrap();
                } else {
                    if ["undo", "rename back"].contains(&change) {
                        // over the other's own d: what differs only is new
                        assert!(theirs.iter().all(|n| b.get(&format!("d/{n}")).is_err()), "{case}");
                    }
                    theirs_too(&mut b);
                }
                sync(&mut b);
                let mut want: Vec<Vec<u8>> = ours.iter().map(|n| bytes("ours", n)).chain(theirs.iter().map(|n| bytes("theirs", n))).collect();
                want.sort();
                let whole = |c: &Client| {
                    let all: Vec<Entry> = entries(c).into_iter().filter(|e| e.shown.starts_with(&format!("{to}/")) && !is_folder(&e.shown)).collect();
                    let mut got: Vec<Vec<u8>> = all.iter().map(|e| c.get(&e.stored).unwrap()).collect();
                    got.sort();
                    assert!(got == want, "{case}: {:?}", all.iter().map(|e| &e.shown).collect::<Vec<_>>());
                    let mut names: Vec<String> = all.into_iter().map(|e| e.shown).collect();
                    names.sort();
                    names
                };
                let names = whole(&d.read_copy().unwrap());
                assert_eq!(whole(&b), names, "{case}");
                assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len(), "{case}: one name for two");
                println!("{case}: {names:?}");
                // each by itself after: the folder n goes, the file n stays
                if names.contains(&format!("{to}/n")) {
                    ask(&d, json!({ "do": "delete", "names": [format!("{to}/n/")] })).unwrap();
                    let file = if ours_is_folder { bytes("theirs", "n") } else { bytes("ours", "n") };
                    assert!(d.get_file(&format!("{to}/n")).unwrap() == file, "{case}");
                    ask(&d, json!({ "do": "rename", "name": format!("{to}/"), "to": "last" })).unwrap();
                    sync(&mut b);
                    assert!(b.get("last/n").unwrap() == file, "{case}");
                }
            }
        }
    }
}
