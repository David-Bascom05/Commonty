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
use std::collections::{BTreeMap, BTreeSet};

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
    /// kept at hand, or no longer
    Star { names: Vec<String>, on: bool },
    /// kept back from a recovery contact, a folder with all in it, or no longer
    KeepBack { names: Vec<String>, on: bool },
    /// into the folder `to`, beside what is there
    Copy { names: Vec<String>, to: String },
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
    /// who has what stands in a shared space, and what they may do
    Who { items: Vec<crate::given::Item>, space: String },
    /// a copy given to a shared space
    Share { names: Vec<String>, space: String },
    /// one whose name is taken, or none for all that ask
    Answer { id: Option<u64>, how: crate::uploads::How },
    /// files or folders of a shared space get other names, in the same folder
    /// of it or, within one shared folder, in another
    Name { space: String, names: Vec<crate::shared::Rename> },
    /// files or folders of a shared space go to its Trash, by the names shown
    Bin { space: String, items: Vec<crate::given::Binned> },
    /// and come back from there, by the names they have in it
    Unbin { space: String, items: Vec<crate::given::Binned> },
    /// who could read files of a shared space once they are in another
    AcrossReaders { space: String, items: Vec<crate::given::Binned>, to: String, into: Option<String> },
    /// files or folders of a shared space go to another, or into another
    /// shared folder of it: the folder `into`, "" the top
    Across { space: String, items: Vec<crate::given::Binned>, to: String, into: Option<String> },
    /// and back, by what `Across` gave
    AcrossBack { ids: Vec<String> },
    /// a save whose file in a shared space is gone, and where it goes
    Place { id: String, to: crate::shared::To },
    Retry { id: u64 },
    Pause { on: bool },
    /// one, or none for all not in yet
    Stop { id: Option<u64> },
    /// what stayed out of an upload was seen
    Seen {},
    /// saved to this computer, where the person says in the system's dialog
    Download { names: Vec<String> },
    DownloadRetry {},
    DownloadStop {},
    /// the files that say every word of `query`, each with the line found
    /// (commonty-app-files, search.rs)
    Search { query: String },
    /// an Excel file of the person's own, changed (commonty-app-files, sheets.rs)
    Sheet { ask: Sheet },
}

/// What a spreadsheet open is asked. Only `Open` names a file: a save goes to
/// the one that was opened. `sheet` is a name of the file's; `order` how the
/// region writes a day ("mdy", "dmy", "ymd"), `now` this moment here, in days
/// from 1900 as Excel counts them; `area` is top, left, bottom and right
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Sheet {
    /// `sum`: of the bytes the page shows, which must be the ones changed
    Open { name: String, sum: u32 },
    /// what stands in a cell as it is typed
    Look { session: u64, sheet: String, row: u32, column: u32, order: String, now: f64 },
    Set { session: u64, sheet: String, cells: Vec<(u32, u32, String)>, order: String, now: f64 },
    /// cells held, to be put elsewhere in the same file with their formulas
    Copy { session: u64, sheet: String, area: [u32; 4], cut: bool },
    Paste { session: u64, sheet: String, area: [u32; 4], now: f64 },
    /// the first row of an area into its others, or its first column
    Fill { session: u64, sheet: String, area: [u32; 4], across: bool, now: f64 },
    Undo { session: u64 },
    Redo { session: u64 },
    Save { session: u64 },
    Close { session: u64 },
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

/// Whether folders are made, and files renamed, moved and kept at a reserved
/// name: earlier versions store none of these. Off, all that is written is a
/// file under the very name it is shown by, and a deletion.
pub(crate) const ARRANGES: bool = true;

// a file or a folder's own entry: the name it is shown under, the name
// storage lists it under, and its name were it no conflict copy
struct Entry {
    shown: String,
    stored: String,
    plain: String,
    size: u64,
    time: u64,
    /// what a second version is shown as (second.rs)
    label: Option<String>,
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
    let labels = if files.iter().any(|l| l.conflict) {
        crate::second::own(files.iter().map(|l| (l.name.as_str(), l.path.as_str(), l.conflict, l.version.seq, l.time)))
    } else {
        vec![None; files.len()]
    };
    let mut out: Vec<Entry> = files
        .into_iter()
        .zip(shown)
        .zip(labels)
        .filter_map(|((l, shown), label)| {
            let shown = shown?;
            let plain = if l.conflict { names::shown(&l.path) } else { shown.clone() };
            Some(Entry { shown, stored: l.name, plain, size: l.size, time: l.time, label: label.map(|l| names::shown(&l)) })
        })
        .collect();
    out.extend(c.folders().into_iter().map(|f| format!("{f}/")).filter(|f| names::keeper(f).is_none()).map(|f| {
        let shown = names::shown(&f);
        Entry { plain: shown.clone(), shown, stored: f, size: 0, time: 0, label: None }
    }));
    out.sort_by(|a, b| a.shown.cmp(&b.shown));
    out
}

/// One of the person's own files as it is now, for what reads them all
/// behind the window (the search inside files)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub name: String,
    /// the name storage has it under
    pub stored: String,
    /// what is in it: two files with the same bytes have the same
    pub content: [u8; 32],
    pub size: u64,
    pub time: u64,
}

pub fn shown(c: &Client) -> Vec<Shown> {
    entries(c).into_iter().filter(|e| !is_folder(&e.shown)).filter_map(|e| {
        let content = c.resolve(&e.stored).ok()?.content;
        Some(Shown { name: e.shown, stored: e.stored, content, size: e.size, time: e.time })
    }).collect()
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

/// The stored names of the person's file `name`, or of all in the folder; None
/// when there is none of that name
pub fn stored(d: &Device, name: &str) -> Result<Option<Vec<String>>, String> {
    let all = entries(&*d.read_copy()?);
    let mut found = of(&all, name).peekable();
    Ok(found.peek().is_some().then(|| found.filter(|e| !is_folder(&e.shown)).map(|e| e.stored.clone()).collect()))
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
pub(crate) fn relocate(c: &mut Client, wanted: &[(String, String)], keep: bool) -> Result<Value, String> {
    let all = entries(c);
    let mut taken = taken(&all);
    let had = [(STARS, marks(c, STARS, &taken)), (KEPT_BACK, backs(c, &all))];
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
    // what is on them is on the new names first: a file is under no name without it
    let moved: Vec<(String, String)> = wanted.iter().zip(&got).map(|((from, _), to)| (from.clone(), to.clone())).collect();
    let mut old = had.iter().map(|(of, had)| marks_follow(c, of, had, &moved)).collect::<Result<Vec<_>, _>>()?.concat();
    // a conflict copy that is left behind is kept back by the name it is of
    let left: BTreeSet<String> = all.iter().filter(|e| e.plain != e.shown && !going.contains(e.stored.as_str())).map(|e| mark_at(KEPT_BACK, &e.plain)).collect();
    old.retain(|m| !left.contains(m));
    let still = stay_back(c, &had[1].1, &all, &moved)?;
    c.rename_all(&moves).map_err(|e| e.to_string())?;
    if !old.is_empty() {
        c.delete_all(&old).map_err(|e| e.to_string())?;
    }
    Ok(json!({ "names": got, "stillBack": still }))
}

// a star is a small file of its own, so two devices star and unstar without
// writing over each other's. Its name is made of the name shown, which alone
// says what has one: none is read for it
const STARS: &str = ".commonty/files/stars/";
// what the person keeps back from a recovery contact
// (docs/design/recovery-contacts.md) is marked the same way
const KEPT_BACK: &str = ".commonty/files/kept-back/";

fn mark_at(of: &str, name: &str) -> String {
    use sha2::Digest;
    format!("{of}{}", hex::encode(&sha2::Sha256::digest(name.as_bytes())[..16]))
}

// those of `names` that are marked
fn marks(c: &Client, of: &str, names: &BTreeSet<String>) -> BTreeSet<String> {
    let there: BTreeSet<String> = c.list().into_iter().filter(|l| l.path.starts_with(of)).map(|l| l.path).collect();
    if there.is_empty() {
        return BTreeSet::new();
    }
    names.iter().filter(|n| there.contains(&mark_at(of, n))).cloned().collect()
}

fn mark(c: &mut Client, of: &str, names: &[String], on: bool) -> Result<Value, String> {
    let there = entries(c);
    let all = taken(&there);
    if of == KEPT_BACK && !on {
        let back = backs(c, &there);
        // a conflict copy is kept back with the file it is of
        if let Some(e) = there.iter().find(|e| e.plain != e.shown && names.contains(&e.shown) && back.contains(&e.plain) && !names.contains(&e.plain)) {
            return Err(format!("{}: let {} be opened first. This is another version of it", last(&e.shown), last(&e.plain)));
        }
    }
    let had = marks(c, of, &names.iter().cloned().collect());
    if on {
        if let Some(n) = names.iter().find(|n| !all.contains(*n)) {
            return Err(none(n));
        }
        for n in names.iter().filter(|n| !had.contains(*n)) {
            c.put(&mark_at(of, n), n.as_bytes()).map_err(|e| e.to_string())?;
        }
    } else if !had.is_empty() {
        c.delete_all(&had.iter().map(|n| mark_at(of, n)).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    }
    Ok(json!({ "names": names }))
}

// the marks of what moves go with it: `had` those there are, `moved` is
// (from, to), as shown. Put on the new names; the old ones, to take away after
fn marks_follow(c: &mut Client, of: &str, had: &BTreeSet<String>, moved: &[(String, String)]) -> Result<Vec<String>, String> {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    for s in had {
        let to = moved.iter().find_map(|(from, to)| if is_folder(from) { s.strip_prefix(from.as_str()).map(|r| format!("{to}{r}")) } else { (s == from).then(|| to.clone()) });
        if let Some(to) = to.filter(|to| to != s) {
            old.push(mark_at(of, s));
            new.push(to);
        }
    }
    for n in &new {
        c.put(&mark_at(of, n), n.as_bytes()).map_err(|e| e.to_string())?;
    }
    // a name another moves into keeps its mark
    old.retain(|o| !new.iter().any(|n| mark_at(of, n) == *o));
    Ok(old)
}

// what is marked as kept back, by name; the file a conflict copy is of too,
// though it may be there under no name of its own
fn backs(c: &Client, all: &[Entry]) -> BTreeSet<String> {
    let mut names = taken(all);
    all.iter().filter(|e| e.plain != e.shown).for_each(|e| with_folders(&e.plain, &mut names));
    marks(c, KEPT_BACK, &names)
}

fn with_folders(name: &str, names: &mut BTreeSet<String>) {
    names.extend(name.match_indices('/').map(|(i, _)| name[..=i].to_string()));
    names.insert(name.into());
}

// whether it, or a folder it is in, is among them
fn is_back(back: &BTreeSet<String>, name: &str) -> bool {
    back.contains(name) || name.match_indices('/').any(|(i, _)| back.contains(&name[..=i]))
}

/// The person's own files, each with whether it is kept back from a recovery
/// contact: it, the file it is a conflict copy of, or a folder it is in
pub fn kept_back(c: &Client) -> Vec<(Shown, bool)> {
    let all = entries(c);
    let back = backs(c, &all);
    let out: BTreeSet<&str> = all.iter().filter(|e| is_back(&back, &e.shown) || is_back(&back, &e.plain)).map(|e| e.stored.as_str()).collect();
    shown(c).into_iter().map(|s| { let out = out.contains(s.stored.as_str()); (s, out) }).collect()
}

// what leaves a place kept back, or is no conflict copy of such a file any
// more, stays kept back by a mark of its own, put on the new name before it
// moves: only the person's word lets it in. `moved` is (from, to); those
// marked so, by their new names. What has a mark itself takes that along
fn stay_back(c: &mut Client, back: &BTreeSet<String>, all: &[Entry], moved: &[(String, String)]) -> Result<Vec<String>, String> {
    let mut still = Vec::new();
    for (from, to) in moved.iter().filter(|(from, to)| from != to && !back.contains(from)) {
        let was = is_back(back, from) || of(all, from).any(|e| e.shown == *from && is_back(back, &e.plain));
        if was && !is_back(back, to) {
            c.put(&mark_at(KEPT_BACK, to), to.as_bytes()).map_err(|e| e.to_string())?;
            still.push(to.clone());
        }
    }
    Ok(still)
}

fn copy(c: &mut Client, names: &[String], to: &str, arranges: bool) -> Result<Value, String> {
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
            let at = names::place(&new);
            // a folder that holds nothing, and a reserved name, are the new form's
            if is_folder(&e.shown) {
                folders.extend(arranges.then_some(new));
            } else if arranges || at == new {
                copies.push((e.stored.clone(), at));
            } else {
                return Err(format!("{new}: Commonty keeps files of its own under that name"));
            }
        }
        taken.insert(to.clone());
        got.push(to);
    }
    if copies.is_empty() && folders.is_empty() {
        return Err("There is no file in it to copy".into());
    }
    // a copy of what is kept back is kept back as well
    let had = backs(c, &all);
    let copied: Vec<(String, String)> = names.iter().cloned().zip(got.iter().cloned()).collect();
    marks_follow(c, KEPT_BACK, &had, &copied)?;
    let still = stay_back(c, &had, &all, &copied)?;
    c.copy_all(&copies).map_err(|e| e.to_string())?;
    for f in &folders { make(c, f)?; }
    Ok(json!({ "names": got, "stillBack": still }))
}

// what a person sees of a file's past: its versions, and those from before it
// was renamed; never a deletion, nor what an app kept under its own name
fn versions(c: &Client, name: &str) -> Result<Vec<commonty_storage::client::HistoryEntry>, String> {
    let at = crate::device::persons_file(c, name)?;
    let of = c.history(&at).map_err(|e| e.to_string())?;
    Ok(of.into_iter().filter(|h| !h.deleted && names::keeper(&h.path).is_none()).collect())
}

fn restore(c: &mut Client, name: &str, version: &str, arranges: bool) -> Result<Value, String> {
    let id = version_of(version).ok_or("which version?")?;
    if !versions(c, name)?.iter().any(|h| h.version == id) {
        return Err(none(name));
    }
    let at = crate::device::persons_file(c, name)?;
    if !arranges && at != name {
        return Err(format!("{name}: made by a newer Commonty, and changed there"));
    }
    c.restore_all(&[(at, id)]).map_err(|e| e.to_string())?;
    Ok(json!({ "names": [name] }))
}

fn delete(c: &mut Client, names: &[String], arranges: bool) -> Result<Value, String> {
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
            // another device's, in the form this one does not write
            if !arranges && (is_folder(&e.stored) || e.stored != e.shown) {
                return Err(format!("{}: made by a newer Commonty, and deleted there", e.shown.trim_end_matches('/')));
            }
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
    if arranges {
        keep_folders(c, &all, &names.iter().map(String::as_str).collect::<Vec<_>>(), &going)?;
    }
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

fn put_back(c: &mut Client, items: &[Gone], folders: &[String], arranges: bool) -> Result<Value, String> {
    let mut taken = taken(&entries(c));
    let in_trash: BTreeSet<VersionId> = c.deleted().iter().map(|l| l.version).collect();
    let (mut back, mut beside, mut again, mut got) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut renamed = Vec::new();
    for g in items {
        let id = version_of(&g.version).ok_or("which file?")?;
        // only what the person deleted: never an app's file, nor another's name
        let versions = c.version(id).filter(|v| !v.deleted && names::keeper(&String::from_utf8_lossy(&v.path)).is_none());
        let was = versions.ok_or_else(|| none(&g.name))?;
        let stored = String::from_utf8_lossy(&was.path).into_owned();
        let shown = names::shown(&stored);
        if !arranges && stored != shown {
            return Err(format!("{shown}: made by a newer Commonty, and put back there"));
        }
        // out of Trash it is the file it was, beside another of its name a
        // conflict copy; only where a folder has the name it gets one of its own
        if in_trash.contains(&id) && !(arranges && taken.contains(&format!("{shown}/"))) {
            again.push(id);
            taken.insert(shown.clone());
            got.push(shown);
            continue;
        }
        let to = free(&shown, &taken);
        // at its own place again, if nothing took the name
        if to == shown || arranges {
            back.push((if to == shown { stored } else { names::place(&to) }, id));
        } else {
            // its old name is taken: a new file of the same bytes, which are
            // not read: they may be on a box alone
            beside.push((to.clone(), id));
        }
        taken.insert(to.clone());
        if to != shown { renamed.push((shown, to.clone())); }
        got.push(to);
    }
    // one that comes back under another name is kept back as it was
    let mut names = BTreeSet::new();
    renamed.iter().for_each(|(was, to)| { with_folders(was, &mut names); with_folders(to, &mut names); });
    let had = marks(c, KEPT_BACK, &names);
    for (_, to) in renamed.iter().filter(|(was, to)| is_back(&had, was) && !is_back(&had, to)) {
        c.put(&mark_at(KEPT_BACK, to), to.as_bytes()).map_err(|e| e.to_string())?;
    }
    for f in folders.iter().filter(|f| arranges && !f.is_empty()) {
        let bare = f.trim_end_matches('/');
        if !taken.contains(bare) {
            make(c, &format!("{bare}/"))?;
        }
    }
    c.restore_beside(&back, &beside, &again).map_err(|e| e.to_string())?;
    // storage names the copies among them
    let there = c.list();
    let called: BTreeMap<VersionId, String> = names::persons(there.iter().map(|l| (l.name.as_str(), l.path.as_str()))).zip(&there)
        .filter_map(|(shown, l)| Some((c.version(l.version)?.parent?, shown?))).collect();
    for (name, g) in got.iter_mut().zip(items) {
        if let Some(n) = version_of(&g.version).filter(|v| again.contains(v)).and_then(|v| called.get(&v)) {
            name.clone_from(n);
        }
    }
    Ok(json!({ "names": got }))
}

impl Device {
    /// What Files' screen asks for and changes, in the person's own files
    pub fn files(&self, action: &Action) -> Result<Value, String> {
        match action {
            Action::Uploads {} => return self.uploads(),
            Action::Seen {} => return self.upload_seen(),
            Action::Dropped { to, space } => return self.upload_take_dropped(to, space.as_deref()),
            Action::Readers { names, space } => return self.share_readers(names, space),
            Action::Share { names, space } => return self.share(names, space),
            Action::Who { items, space } => return self.space_who(items, space),
            Action::Answer { id, how } => return self.upload_answer(*id, *how),
            Action::Name { space, names } => return self.space_rename(space, names),
            Action::Bin { space, items } => return self.space_bin(space, items),
            Action::Unbin { space, items } => return self.space_unbin(space, items),
            Action::AcrossReaders { space, items, to, into } => return self.across_readers(space, items, to, into.as_deref()),
            Action::Across { space, items, to, into } => return self.space_across(space, items, to, into.as_deref()),
            Action::AcrossBack { ids } => return self.space_across_back(ids),
            Action::Place { id, to } => {
                self.space_place(id, *to)?;
                return self.uploads();
            }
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
        if let Some(space) = &settings.space {
            return match action {
                Action::List {} => Ok(json!({ "things": self.things()?, "folders": [], "renames": self.space_writes(), "bins": self.space_writes() })),
                Action::Trash {} => self.space_binned(space),
                _ => Err("Only in your own files".into()),
            };
        }
        let done = self.own_files(action, settings.files_apps);
        if done.is_ok() && !matches!(action, Action::List {} | Action::Trash {} | Action::Versions { .. } | Action::Star { .. }) {
            crate::hooks::contact_things_changed(self, "files");
            self.uploads_follow();
        }
        done
    }

    fn own_files(&self, action: &Action, with_apps: bool) -> Result<Value, String> {
        let change = |f: &dyn Fn(&mut Client) -> Result<Value, String>| self.by("files").with_client_mut(f);
        // what is kept on this device stays so under its new name
        let carried = |from: &mut dyn Iterator<Item = &String>, done: Result<Value, String>| {
            if let Ok(done) = &done {
                let to = done["names"].as_array().into_iter().flatten().filter_map(Value::as_str);
                self.here_moved("files", &from.cloned().zip(to.map(str::to_string)).collect::<Vec<_>>());
            }
            done
        };
        match action {
            Action::List {} => {
                let c = self.read_copy()?;
                let all = entries(&c);
                let names = taken(&all);
                let (starred, mut back) = (marks(&c, STARS, &names), backs(&c, &all));
                back.extend(all.iter().filter(|e| e.plain != e.shown && back.contains(&e.plain)).map(|e| e.shown.clone()).collect::<Vec<_>>());
                back.retain(|n| names.contains(n));
                let (folders, files): (Vec<Entry>, Vec<Entry>) = all.into_iter().partition(|e| is_folder(&e.shown));
                let things: Vec<Value> = files.iter().map(|e| {
                    let mut t = json!({ "name": e.shown, "size": e.size, "time": e.time });
                    if let Some(l) = &e.label { t["label"] = json!(l); }
                    t
                }).collect();
                let folders: BTreeSet<&str> = folders.iter().map(|e| e.shown.as_str()).collect();
                Ok(json!({ "things": things, "folders": folders, "stars": starred, "keptBack": back, "token": self.files_token()?, "arranges": self.arranges(), "apps": if with_apps { apps(&c) } else { Vec::new() } }))
            }
            Action::Trash {} => {
                let c = self.read_copy()?;
                Ok(json!(gone(&c).into_iter().map(|(name, l)| json!({ "name": name, "version": version_said(l.version), "size": l.size, "time": l.time })).collect::<Vec<_>>()))
            }
            Action::NewFolder { .. } | Action::Rename { .. } | Action::Move { .. } | Action::MoveBack { .. } if !self.arranges() => Err("not in this version".into()),
            Action::Star { names, on } => change(&|c| mark(c, STARS, names, *on)),
            Action::KeepBack { names, on } => change(&|c| mark(c, KEPT_BACK, names, *on)),
            Action::Versions { name } => {
                let c = self.read_copy()?;
                let of = versions(&c, name)?;
                Ok(json!(of.iter().map(|h| json!({ "version": version_said(h.version), "size": h.size, "time": h.time, "device": h.device })).collect::<Vec<_>>()))
            }
            Action::Copy { names, to } => change(&|c| copy(c, names, to, self.arranges())),
            Action::Restore { name, version } => change(&|c| restore(c, name, version, self.arranges())),
            Action::NewFolder { name } => change(&|c| new_folder(c, name)),
            Action::Rename { name, to } => carried(&mut [name].into_iter(), change(&|c| {
                let to = if is_folder(name) { format!("{}/", to.trim_end_matches('/')) } else { to.clone() };
                relocate(c, &[(name.clone(), to)], false)
            })),
            Action::Move { names, to } => carried(&mut names.iter(), change(&|c| {
                let to = if to.is_empty() || is_folder(to) { to.clone() } else { format!("{to}/") };
                let mut done = relocate(c, &names.iter().map(|n| (n.clone(), format!("{to}{}", last(n)))).collect::<Vec<_>>(), true)?;
                // what takes it back: Undo hands it to MoveBack as it is
                let back: Vec<_> = done["names"].as_array().into_iter().flatten().zip(names).map(|(now, before)| json!([now, before])).collect();
                done["undo"] = json!({ "do": "moveBack", "names": back });
                Ok(done)
            })),
            Action::MoveBack { names } => carried(&mut names.iter().map(|(from, _)| from), change(&|c| relocate(c, names, true))),
            Action::Delete { names } => change(&|c| delete(c, names, self.arranges())),
            Action::PutBack { items, folders } => change(&|c| put_back(c, items, folders, self.arranges())),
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

    // switched off, what is stored holds only what earlier versions store too
    #[test]
    fn what_friends_keeps_is_no_file_of_the_persons() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        let kept = [".commonty/people/ab", ".commonty/people-faces/ab", ".commonty/people-lists/ab"];
        put(&d, &kept);
        put(&d, &["mine.txt"]);
        assert_eq!(all(&d), ["mine.txt"]);
        for n in kept {
            assert!(ask(&d, json!({ "do": "rename", "name": n, "to": "x" })).is_err(), "{n}");
            assert!(ask(&d, json!({ "do": "delete", "names": [n] })).is_err(), "{n}");
            assert_eq!(d.get_file(n).unwrap(), n.as_bytes());
        }
    }

    #[test]
    fn without_arranging_only_files_and_deletions_are_stored() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        d.arranges.store(false, std::sync::atomic::Ordering::Relaxed);
        put(&d, &["In/a.txt", "b.txt"]);
        assert_eq!(ask(&d, json!({ "do": "list" })).unwrap()["arranges"], false);
        for no in [
            json!({ "do": "newFolder", "name": "Work" }),
            json!({ "do": "rename", "name": "b.txt", "to": "c.txt" }),
            json!({ "do": "move", "names": ["b.txt"], "to": "In" }),
            json!({ "do": "moveBack", "names": [["b.txt", "c.txt"]] }),
        ] {
            assert!(ask(&d, no.clone()).is_err(), "{no}");
        }
        // the last file of a folder goes, the folder with it, and comes back
        let gone = ask(&d, json!({ "do": "delete", "names": ["In/"] })).unwrap();
        assert_eq!(all(&d), ["b.txt"]);
        ask(&d, gone["undo"].clone()).unwrap();
        assert_eq!(all(&d), ["In/a.txt", "b.txt"]);
        // its name taken meanwhile: beside it, a new file with nothing before it
        let gone = ask(&d, json!({ "do": "delete", "names": ["b.txt"] })).unwrap();
        d.with_client_mut(|c| c.put("b.txt", b"another").map(drop).map_err(|e| e.to_string())).unwrap();
        assert_eq!(ask(&d, gone["undo"].clone()).unwrap()["names"], json!(["b (2).txt"]));
        assert_eq!((d.get_file("b (2).txt").unwrap(), d.get_file("b.txt").unwrap()), (b"b.txt".to_vec(), b"another".to_vec()));
        let c = d.read_copy().unwrap();
        assert_eq!(c.history("b (2).txt").unwrap().len(), 1);
        assert_eq!(c.folders(), [""; 0]);
        // a name an app would take for its own is refused, any other is as it is
        assert!(d.place(&c, "mail/a.txt").is_err() && d.place(&c, "photos/state").is_err());
        assert_eq!(d.place(&c, "photos/cat.jpg").unwrap(), "photos/cat.jpg");
        assert!(c.list().iter().all(|l| !l.path.starts_with('~')));
        drop(c);
        // a copy is a file as any other, and an earlier version comes back
        assert_eq!(ask(&d, json!({ "do": "copy", "names": ["In/", "b.txt"], "to": "" })).unwrap()["names"], json!(["In (2)/", "b (3).txt"]));
        assert_eq!(all(&d), ["In (2)/a.txt", "In/a.txt", "b (2).txt", "b (3).txt", "b.txt"]);
        let past = ask(&d, json!({ "do": "versions", "name": "b.txt" })).unwrap();
        ask(&d, json!({ "do": "restore", "name": "b.txt", "version": past.as_array().unwrap().last().unwrap()["version"] })).unwrap();
        assert_eq!(d.get_file("b.txt").unwrap(), b"b.txt");
        assert!(ask(&d, json!({ "do": "copy", "names": ["b.txt"], "to": "mail" })).is_err());
    }

    // put back with its name free or taken since the Trash was drawn, its bytes
    // here or on a box that says nothing: at once, whole after a restart, and
    // where Files arranges nothing, stored as a file saved there
    #[test]
    fn a_file_is_put_back_beside_a_box_that_says_nothing() {
        use crate::testing::{again, let_go, until_whole, with_slow_box};
        for (arranges, here, taken) in [false, true].into_iter().flat_map(|a| [(a, true, false), (a, true, true), (a, false, false), (a, false, true)]) {
            let tmp = tempfile::tempdir().unwrap();
            let (d, slow) = with_slow_box(tmp.path());
            d.arranges.store(arranges, std::sync::atomic::Ordering::Relaxed);
            let was = [b'a'; 5000];
            d.save_file("a.txt", &was).unwrap();
            ask(&d, json!({ "do": "delete", "names": ["a.txt"] })).unwrap();
            let gone = ask(&d, json!({ "do": "trash" })).unwrap();
            if taken { d.save_file("a.txt", b"another").unwrap(); }
            until_whole(&d);
            if !here { assert!(let_go(tmp.path()) > 0); }
            slow.hold();
            let (tell, told) = std::sync::mpsc::channel();
            let (at, back) = (d.clone(), json!({ "do": "putBack", "items": [{ "name": "a.txt", "version": gone[0]["version"] }] }));
            std::thread::spawn(move || tell.send(ask(&at, back)));
            let done = told.recv_timeout(std::time::Duration::from_millis(500));
            slow.release();
            let name = if taken { "a (2).txt" } else { "a.txt" };
            assert_eq!(done.expect("it waits for the box"), Ok(json!({ "names": [name] })), "its bytes here {here}, its name taken {taken}, arranges {arranges}");
            if !arranges { assert_eq!(d.with_client(|c| Ok(new_form(c))).unwrap(), [""; 0]); }
            until_whole(&d);
            drop(d);
            let d = again(tmp.path());
            d.unlock(PIN).unwrap();
            d.with_client_mut(|c| {
                c.attach(crate::testing::PLACE, "r", "h", "box", slow.clone());
                assert_eq!(c.get(name).unwrap(), was);
                if taken { assert_eq!(c.get("a.txt").unwrap(), b"another"); }
                Ok(())
            }).unwrap();
        }
    }

    // what of the stored versions earlier versions of the app never wrote: a
    // folder's own entry, a reserved name, a version that goes on from another path
    fn new_form(c: &Client) -> Vec<String> {
        let all = c.every_version();
        let at: std::collections::BTreeMap<_, _> = all.iter().map(|v| (v.id, &v.path)).collect();
        all.iter()
            .filter(|v| v.path.ends_with(b"/") || v.path.starts_with(b"~") || v.parent.is_some_and(|p| at.get(&p).is_some_and(|was| **was != v.path)))
            .map(|v| format!("{v:?}"))
            .collect()
    }

    // everything Files can be asked, and a program's save and delete, over
    // `names`: refused or done
    fn everything(d: &Device, from: &std::path::Path, names: &[&str]) {
        let quiet = || {
            let began = std::time::Instant::now();
            while d.uploads().unwrap()["active"] == true {
                assert!(began.elapsed() < std::time::Duration::from_secs(20), "{}", d.uploads().unwrap());
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        std::fs::create_dir_all(from.join("mail/empty")).unwrap();
        std::fs::create_dir_all(from.join("In/none")).unwrap();
        for f in ["mail/a.txt", "In/up.txt", "state"] { std::fs::write(from.join(f), "up").unwrap(); }
        for to in ["", "In", "photos", "mail"] {
            for how in [crate::uploads::How::Both, crate::uploads::How::Version, crate::uploads::How::Skip] {
                d.upload(["mail", "In", "state"].map(|n| from.join(n)).to_vec(), to, None).unwrap();
                quiet();
                d.upload_answer(None, how).unwrap();
                quiet();
                d.upload_stop(None).unwrap();
            }
        }
        for n in names {
            let (folder, bare) = (n.ends_with('/'), n.trim_end_matches('/'));
            let _ = ask(d, json!({ "do": "newFolder", "name": bare }));
            let _ = ask(d, json!({ "do": "rename", "name": n, "to": "other" }));
            let _ = ask(d, json!({ "do": "move", "names": [n], "to": "In" }));
            let _ = ask(d, json!({ "do": "moveBack", "names": [[n, "x"]] }));
            if let Ok(gone) = ask(d, json!({ "do": "delete", "names": [n] })) {
                // back at its place, then beside another of its name
                ask(d, gone["undo"].clone()).unwrap();
                if !folder {
                    ask(d, json!({ "do": "delete", "names": [n] })).unwrap();
                    put(d, &[bare]);
                    ask(d, gone["undo"].clone()).unwrap();
                }
            }
            for on in [true, true, false, true] { let _ = ask(d, json!({ "do": "star", "names": [n], "on": on })); }
            for to in ["", "In", "photos", "mail"] { let _ = ask(d, json!({ "do": "copy", "names": [n], "to": to })); }
            if let Ok(past) = ask(d, json!({ "do": "versions", "name": n })) {
                for v in past.as_array().unwrap() { let _ = ask(d, json!({ "do": "restore", "name": n, "version": v["version"] })); }
            }
            if !folder {
                let _ = d.with_client_mut(|c| { let at = d.place(c, n)?; c.put(&at, b"saved").map(drop).map_err(|e| e.to_string()) });
                let _ = d.with_client_mut(|c| { let at = d.to_change(c, n)?; c.delete(&at).map(drop).map_err(|e| e.to_string()) });
            }
        }
        for t in trash(d).as_array().unwrap() { let _ = ask(d, json!({ "do": "putBack", "items": [{ "name": t["name"], "version": t["version"] }], "folders": ["Gone/"] })); }
    }

    // switched off, nothing of the new stored form is written, whatever is asked
    #[test]
    fn with_arranging_off_nothing_is_written_in_the_new_form() {
        let tmp = tempfile::tempdir().unwrap();
        // the app starts with it on
        assert!(crate::testing::alone(&tmp.path().join("new")).arranges());
        let d = opened(tmp.path());
        let names = ["In/a.txt", "b.txt", "photos/cat.jpg", "In/", "mail/a.txt", "photos/state", ".commonty/x", "git/a/b"];
        put(&d, &["In/a.txt", "b.txt", "photos/cat.jpg", "mail/index.json"]);
        crate::testing::arranging(&d, false);
        everything(&d, &tmp.path().join("from"), &names);
        d.with_client(|c| { assert_eq!(new_form(c), [""; 0]); assert!(c.every_version().len() > 30, "much was done"); Ok(()) }).unwrap();
        // and the check sees each of the three
        crate::testing::arranging(&d, true);
        for (n, a) in [(1, json!({ "do": "newFolder", "name": "New" })), (2, json!({ "do": "rename", "name": "b.txt", "to": "c.txt" }))] {
            ask(&d, a).unwrap();
            assert_eq!(d.with_client(|c| Ok(new_form(c).len())).unwrap(), n);
        }
        d.with_client_mut(|c| { let at = d.place(c, "mail/b.txt")?; c.put(&at, b"x").map(drop).map_err(|e| e.to_string()) }).unwrap();
        assert_eq!(d.with_client(|c| Ok(new_form(c).len())).unwrap(), 3);
    }

    // another device writes the new form already: this one shows it, and
    // whatever is done here leaves each such record the newest of its path
    #[test]
    fn with_arranging_off_another_devices_new_form_is_read_and_left_as_it_is() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, mut b) = crate::device::tests::with_a_second(tmp.path());
        crate::testing::arranging(&d, false);
        let sync = |b: &mut Client| for _ in 0..3 {
            d.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
            b.sync().unwrap();
        };
        b.put("was.txt", b"moved").unwrap();
        b.put("Old/deep/x.txt", b"x").unwrap();
        b.rename("was.txt", "Work/is.txt").unwrap();
        b.rename_folder("Old", "New").unwrap();
        b.make_folder("Empty").unwrap();
        b.make_folder("Work").unwrap();
        b.put("~mail/a.txt", b"kept apart").unwrap();
        b.put("~mail/gone.txt", b"gone").unwrap();
        b.delete("~mail/gone.txt").unwrap();
        sync(&mut b);
        let written = new_form(&b);
        assert!(written.len() >= 6, "{written:?}");
        let heads = |c: &Client| -> Vec<String> { ["Empty/", "Work/", "~mail/a.txt", "~mail/gone.txt"].iter().flat_map(|p| c.versions_of(p)).map(|v| format!("{v:?}")).collect() };
        let before = heads(&b);
        // read as it is
        assert_eq!(all(&d), ["Empty/", "New/deep/x.txt", "Work/", "Work/is.txt", "mail/a.txt"]);
        for (n, t) in [("Work/is.txt", "moved"), ("New/deep/x.txt", "x"), ("mail/a.txt", "kept apart")] { assert_eq!(d.view(n).unwrap().text.as_deref(), Some(t), "{n}"); }
        assert!(ask(&d, json!({ "do": "delete", "names": ["Empty/"] })).unwrap_err().contains("newer Commonty"));
        assert!(ask(&d, json!({ "do": "delete", "names": ["mail/a.txt"] })).is_err());
        let past = ask(&d, json!({ "do": "versions", "name": "mail/a.txt" })).unwrap();
        assert!(ask(&d, json!({ "do": "restore", "name": "mail/a.txt", "version": past[0]["version"] })).unwrap_err().contains("newer Commonty"));
        assert!(ask(&d, json!({ "do": "copy", "names": ["Empty/"], "to": "" })).is_err());
        everything(&d, &tmp.path().join("from"), &["Empty/", "Work/", "mail/a.txt", "In/up.txt"]);
        sync(&mut b);
        for (who, now, at) in [("here", d.with_client(|c| Ok(new_form(c))).unwrap(), d.with_client(|c| Ok(heads(c))).unwrap()), ("there", new_form(&b), heads(&b))] {
            assert_eq!(now, written, "{who}");
            assert_eq!(at, before, "{who}");
        }
        assert!(b.folders().contains(&"Empty".to_string()) && b.get("Work/is.txt").unwrap() == b"moved" && b.get("~mail/a.txt").unwrap() == b"kept apart");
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

    // a folder with all in it, and a file; it goes with a move and into a copy,
    // and what is put in such a folder later is kept back from then on
    #[test]
    fn what_is_kept_back_stays_so_under_every_name() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &["f/a.txt", "f/in/b.txt", "c.txt", "d.txt"]);
        let back = || {
            let mut all: Vec<String> = kept_back(&d.read_copy().unwrap()).into_iter().filter(|x| x.1).map(|x| x.0.name).collect();
            all.sort();
            all
        };
        let keep = |names: Value, on: bool| ask(&d, json!({ "do": "keepBack", "names": names, "on": on }));
        assert_eq!(back(), Vec::<String>::new());
        keep(json!(["f/", "c.txt"]), true).unwrap();
        assert_eq!(ask(&d, json!({ "do": "list" })).unwrap()["keptBack"], json!(["c.txt", "f/"]));
        assert_eq!(back(), ["c.txt", "f/a.txt", "f/in/b.txt"]);
        ask(&d, json!({ "do": "rename", "name": "f/", "to": "g" })).unwrap();
        ask(&d, json!({ "do": "rename", "name": "c.txt", "to": "e.txt" })).unwrap();
        assert_eq!(back(), ["e.txt", "g/a.txt", "g/in/b.txt"]);
        // the old name is anybody's again
        put(&d, &["f/new.txt", "c.txt", "g/new.txt"]);
        assert_eq!(back(), ["e.txt", "g/a.txt", "g/in/b.txt", "g/new.txt"]);
        ask(&d, json!({ "do": "copy", "names": ["g/", "e.txt"], "to": "" })).unwrap();
        assert_eq!(back().len(), 8, "{:?}", back());
        // deleted and put back, it is kept back again
        let undo = ask(&d, json!({ "do": "delete", "names": ["g/"] })).unwrap()["undo"].clone();
        ask(&d, undo).unwrap();
        assert!(back().contains(&"g/a.txt".to_string()));
        keep(json!(["g/", "g (2)/", "e.txt", "e (2).txt"]), false).unwrap();
        assert_eq!(back(), Vec::<String>::new());
        assert!(keep(json!(["photos/state"]), true).is_err() && keep(json!(["none"]), true).is_err());
    }

    // out of a folder kept back, by whatever way: said, and kept back by itself
    #[test]
    fn what_leaves_a_folder_kept_back_stays_kept_back() {
        let tmp = tempfile::tempdir().unwrap();
        let d = opened(tmp.path());
        put(&d, &["f/a.txt", "f/b.txt", "f/c.txt", "f/in/d.txt", "f/in/e.txt", "z.txt", "o/x.txt"]);
        let back = |n: &str| kept_back(&d.read_copy().unwrap()).into_iter().find(|x| x.0.name == n).unwrap_or_else(|| panic!("no {n}")).1;
        let ask = |v: Value| ask(&d, v).unwrap();
        ask(json!({ "do": "keepBack", "names": ["f/"], "on": true }));
        assert_eq!(ask(json!({ "do": "move", "names": ["f/a.txt", "f/in/", "z.txt"], "to": "o" }))["stillBack"], json!(["o/a.txt", "o/in/"]));
        assert!(back("o/a.txt") && back("o/in/d.txt") && !back("o/z.txt") && !back("o/x.txt"));
        assert_eq!(ask(json!({ "do": "rename", "name": "f/b.txt", "to": "b.txt" }))["stillBack"], json!(["b.txt"]));
        assert_eq!(ask(json!({ "do": "copy", "names": ["f/c.txt"], "to": "o" }))["stillBack"], json!(["o/c.txt"]));
        assert!(back("b.txt") && back("o/c.txt") && back("f/c.txt"));
        // moved within it, nothing is said; and the folder's word still lets that in
        assert_eq!(ask(json!({ "do": "rename", "name": "f/c.txt", "to": "f/k.txt" }))["stillBack"], json!([]));
        ask(json!({ "do": "keepBack", "names": ["f/"], "on": false }));
        assert!(!back("f/k.txt") && back("b.txt") && back("o/in/e.txt"));
        ask(json!({ "do": "keepBack", "names": ["o/in/", "b.txt"], "on": false }));
        assert!(!back("b.txt") && !back("o/in/e.txt") && back("o/a.txt"));

        // put back from Trash under another name, as its own is a folder's now
        let undo = ask(json!({ "do": "delete", "names": ["o/a.txt"] }))["undo"].clone();
        put(&d, &["o/a.txt/new.txt"]);
        assert_eq!(ask(undo)["names"], json!(["o/a (2).txt"]));
        assert!(back("o/a (2).txt"));
    }

    // another device's version of a file kept back has a name of its own here
    #[test]
    fn the_second_version_of_a_file_kept_back_is_kept_back_too() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, mut b) = crate::device::tests::with_a_second(tmp.path());
        d.save_file("a/plan.txt", b"ours").unwrap();
        ask(&d, json!({ "do": "keepBack", "names": ["a/plan.txt"], "on": true })).unwrap();
        b.put("a/plan.txt", b"theirs, longer").unwrap();
        for _ in 0..3 {
            d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
            b.sync().unwrap();
        }
        let all = || kept_back(&d.read_copy().unwrap()).into_iter().filter(|x| x.0.name.starts_with("a/") || x.0.name.starts_with("b")).map(|x| (x.0.name, x.1)).collect::<Vec<_>>();
        let second = all().into_iter().map(|x| x.0).find(|n| n != "a/plan.txt").unwrap();
        assert!(all().len() == 2 && all().iter().all(|x| x.1), "{:?}", all());
        assert!(ask(&d, json!({ "do": "list" })).unwrap()["keptBack"].as_array().unwrap().contains(&json!(second)));
        assert!(ask(&d, json!({ "do": "keepBack", "names": [second], "on": false })).is_err());
        // the second under a name of its own, the first still there
        let r = ask(&d, json!({ "do": "rename", "name": second, "to": "a/mine.txt" })).unwrap();
        assert_eq!(r["stillBack"], json!(["a/mine.txt"]));
        assert_eq!(all(), [("a/mine.txt".into(), true), ("a/plan.txt".into(), true)]);
    }

    #[test]
    fn a_second_version_left_behind_stays_kept_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, mut b) = crate::device::tests::with_a_second(tmp.path());
        d.save_file("a/plan.txt", b"ours").unwrap();
        ask(&d, json!({ "do": "keepBack", "names": ["a/plan.txt"], "on": true })).unwrap();
        b.put("a/plan.txt", b"theirs, longer").unwrap();
        for _ in 0..3 {
            d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
            b.sync().unwrap();
        }
        let all = || kept_back(&d.read_copy().unwrap()).into_iter().filter(|x| x.0.name.starts_with("a/") || x.0.name.starts_with("b")).map(|x| (x.0.name, x.1)).collect::<Vec<_>>();
        // the first goes elsewhere, and then the second
        ask(&d, json!({ "do": "rename", "name": "a/plan.txt", "to": "b1.txt" })).unwrap();
        assert!(all().len() == 2 && all().iter().all(|x| x.1), "{:?}", all());
        let second = all().into_iter().map(|x| x.0).find(|n| n != "b1.txt").unwrap();
        ask(&d, json!({ "do": "rename", "name": second, "to": "b2.txt" })).unwrap();
        assert_eq!(all(), [("b1.txt".into(), true), ("b2.txt".into(), true)]);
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

    // a file and a copy another device made of it: each by itself in Trash, and
    // back as what it was, one by one or both by Undo, renaming on or off
    #[test]
    fn a_deleted_copy_is_in_trash_by_itself_and_comes_back_as_it_was() {
        for arranges in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let d = opened(tmp.path());
            crate::testing::arranging(&d, arranges);
            put(&d, &["plan.txt"]);
            crate::testing::typed_elsewhere(&d, "plan.txt", b"another's");
            let both = || all(&d).into_iter().map(|n| (d.view(&n).unwrap().text.unwrap(), n)).collect::<Vec<_>>();
            let before = both();
            let names: Vec<String> = before.iter().map(|b| b.1.clone()).collect();
            assert_eq!(names.len(), 2);
            for gone in &names {
                ask(&d, json!({ "do": "delete", "names": [gone] })).unwrap();
                let t = trash(&d);
                assert_eq!((t.as_array().unwrap().len(), &t[0]["name"], all(&d).len()), (1, &json!("plan.txt"), 1), "{gone}");
                let back = ask(&d, json!({ "do": "putBack", "items": [{ "name": t[0]["name"], "version": t[0]["version"] }] })).unwrap();
                assert_eq!((back["names"].clone(), both(), trash(&d)), (json!([gone]), before.clone(), json!([])), "{gone}");
            }
            let undo = ask(&d, json!({ "do": "delete", "names": names })).unwrap()["undo"].clone();
            assert_eq!((trash(&d).as_array().unwrap().len(), all(&d).len()), (2, 0));
            assert_eq!(ask(&d, undo).unwrap()["names"], json!(names));
            assert_eq!((both(), trash(&d)), (before, json!([])));
        }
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
        crate::testing::arranging(&d, true);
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

    // both versions are listed, the second by whose it is and when, and it is
    // opened, read and deleted by the name it has
    #[test]
    fn a_file_changed_on_two_devices_is_listed_twice_by_names_a_person_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let (d, mut b) = crate::device::tests::with_a_second(tmp.path());
        d.save_file("a/plan.txt", b"ours").unwrap();
        b.put("a/plan.txt", b"theirs, longer").unwrap();
        for _ in 0..3 {
            d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap();
            b.sync().unwrap();
        }
        let list = ask(&d, json!({ "do": "list" })).unwrap();
        let there = |l: &serde_json::Value| l["things"].as_array().unwrap().iter().filter(|t| t["name"].as_str().unwrap().starts_with("a/")).cloned().collect::<Vec<_>>();
        let of = |k: &str| there(&list).iter().filter_map(|t| t[k].as_str().map(String::from)).collect::<Vec<_>>();
        assert_eq!((of("name").len(), of("label").len()), (2, 1), "{list}");
        let label = &of("label")[0];
        assert!(label.starts_with("a/plan (") && label.contains("'s version, ") && label.ends_with(").txt") && !label.contains("conflict"), "{label}");
        let second = of("name").into_iter().find(|n| n != "a/plan.txt").unwrap();
        ask(&d, json!({ "do": "delete", "names": [second] })).unwrap();
        let left = ask(&d, json!({ "do": "list" })).unwrap();
        assert_eq!(there(&left).iter().map(|t| (t["name"].as_str().unwrap(), t["label"].is_null())).collect::<Vec<_>>(), [("a/plan.txt", true)]);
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
