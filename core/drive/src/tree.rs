//! The drive's tree (files-drive.md, What it looks like): the top with
//! exactly two folders, Files (the person's own files, and a folder for
//! each family or organisation space) and Photos (their own library,
//! flat). Built from what the device holds (the catalog's listing, the
//! spaces' listings, the Photos records), with the app's own filters, and
//! swapped in whole: a listing takes no lock but the pointer's.
use crate::names::{self, System};
use commonty_accounts_core::access::{level, Rung};
use commonty_photos_core::library::{Item, Library};
use commonty_storage_core::index::VersionId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Never in the drive, as never on the Files screen: the inbox's own files
/// and the app's settings (app/core apps.rs FOLDER)
pub const HIDDEN: &[&str] = &["mail/", ".commonty/"];

/// Whether a stored name is one the Files screen and the drive show
pub fn shows(name: &str) -> bool {
    !HIDDEN.iter().any(|h| name.starts_with(h))
}

/// A node's stable name: what it is, never what it is shown as, so a
/// rename on another system or a clash settled anew keeps it
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Id(pub String);

// a stored path in an id: as it is when UTF-8, else in hex under its own letter
fn enc(scheme: char, path: &[u8]) -> String {
    match std::str::from_utf8(path) {
        Ok(s) => format!("{scheme}:{s}"),
        Err(_) => format!("{}:{}", scheme.to_ascii_uppercase(), hex::encode(path)),
    }
}

impl Id {
    pub fn root() -> Id {
        Id(String::new())
    }
    pub fn files() -> Id {
        Id("files".into())
    }
    pub fn photos() -> Id {
        Id("photos".into())
    }
    pub fn own(path: &[u8], folder: bool) -> Id {
        Id(format!("{}{}", enc('o', path), if folder { "/" } else { "" }))
    }
    pub fn space(record: &str, path: &[u8], folder: bool) -> Id {
        if path.is_empty() {
            return Id(format!("s:{record}"));
        }
        let p = match std::str::from_utf8(path) {
            Ok(s) => format!(":{s}"),
            Err(_) => format!("~{}", hex::encode(path)),
        };
        Id(format!("s:{record}{p}{}", if folder { "/" } else { "" }))
    }
    pub fn photo(entry: &[u8; 32]) -> Id {
        Id(format!("p:{}", hex::encode(entry)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Folder,
    File,
}

/// Where a node's content lives
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Home {
    Root,
    Files,
    Photos,
    Own(Vec<u8>),
    Space { record: String, path: Vec<u8> },
    Photo([u8; 32]),
}

/// What a photo's record says, exposed without reading the original
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoMeta {
    pub taken: i64,
    pub offset_minutes: i16,
    pub place: Option<(f64, f64)>,
    pub camera: Option<String>,
    pub width: u32,
    pub height: u32,
    pub kind: String,
    pub video: bool,
    pub caption: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: Id,
    pub parent: Option<Id>,
    /// as this system shows it (Names across systems)
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub created: i64,
    pub modified: i64,
    /// the version a save from this file goes on top of
    pub version: Option<VersionId>,
    /// nothing in it or of it may change (a space read at Read or Comment,
    /// a name not UTF-8)
    pub read_only: bool,
    /// never renamed, moved or deleted from the drive: the top folders and
    /// each space's folder
    pub fixed: bool,
    pub conflict: bool,
    pub photo: Option<PhotoMeta>,
    pub home: Home,
}

/// A file as storage lists it: `path` is the name to show and ask for (a
/// conflict's own name for a conflict)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: Vec<u8>,
    pub version: Option<VersionId>,
    pub size: u64,
    pub time: u64,
    pub conflict: bool,
}

/// A family or organisation space the person belongs to, with their rung
/// there and what of its Files they may read
#[derive(Clone, Debug)]
pub struct Space {
    pub record: String,
    pub name: String,
    pub rung: Rung,
    /// the organisation hides Files in its space (app.md, Apps)
    pub files_hidden: bool,
    pub files: Vec<File>,
    pub folders: Vec<Vec<u8>>,
}

/// Everything a tree is built from, all held on the device
#[derive(Clone, Debug, Default)]
pub struct Sources<'a> {
    pub files: Vec<File>,
    /// empty folders' own entries
    pub folders: Vec<Vec<u8>>,
    pub spaces: Vec<Space>,
    /// the person's own library
    pub photos: Option<&'a Library>,
    /// Settings, Apps: Files and Photos each on or off
    pub files_off: bool,
    pub photos_off: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Tree {
    // in an order of its own: whoever goes through it does so the same way each time
    nodes: BTreeMap<Id, Node>,
    kids: BTreeMap<Id, Vec<Id>>,
    names: BTreeMap<(Id, String), Id>,
    sys: Option<System>,
    /// stored names refused while building (a part that would climb out)
    pub refused: usize,
}

impl PartialEq for Tree {
    fn eq(&self, o: &Tree) -> bool {
        self.nodes == o.nodes
    }
}

pub fn writes(rung: Rung) -> bool {
    level(rung) >= level(Rung::Write)
}

fn folder(id: Id, parent: &Id, home: Home, read_only: bool, fixed: bool) -> Node {
    Node {
        id,
        parent: Some(parent.clone()),
        name: String::new(),
        kind: Kind::Folder,
        size: 0,
        created: 0,
        modified: 0,
        version: None,
        read_only,
        fixed,
        conflict: false,
        photo: None,
        home,
    }
}

// a stored name with nothing in it that climbs, for a name storage did not check
fn plain_part(name: &str, fallback: &str) -> String {
    let n: String = name.chars().map(|c| if matches!(c, '/' | '\\' | '\0') { '_' } else { c }).collect();
    if n.is_empty() || n == "." || n == ".." {
        fallback.to_string()
    } else {
        n
    }
}

struct Builder {
    nodes: BTreeMap<Id, Node>,
    // each node's stored part, which orders and names it
    parts: BTreeMap<Id, Vec<u8>>,
    refused: usize,
}

impl Builder {
    fn add(&mut self, n: Node, part: Vec<u8>) {
        self.parts.insert(n.id.clone(), part);
        self.nodes.insert(n.id.clone(), n);
    }

    // a file's folders, each made once, then the file; refused whole when
    // any part would climb out
    #[allow(clippy::too_many_arguments)]
    fn file_at(&mut self, top: &Id, path: &[u8], kind: Kind, f: Option<&File>, read_only: bool, idf: &dyn Fn(&[u8], bool) -> Id, home: &dyn Fn(&[u8]) -> Home) {
        if !names::path_ok(path) {
            self.refused += 1;
            return;
        }
        let mut parent = top.clone();
        let mut end = 0;
        let parts: Vec<&[u8]> = path.split(|b| *b == b'/').collect();
        for (i, part) in parts.iter().enumerate() {
            end += part.len() + usize::from(i > 0);
            let here = &path[..end];
            let last = i == parts.len() - 1;
            if last && kind == Kind::File {
                let f = f.expect("a file has its listing");
                let utf8 = std::str::from_utf8(part).is_ok();
                let n = Node {
                    id: idf(here, false),
                    parent: Some(parent.clone()),
                    name: String::new(),
                    kind: Kind::File,
                    size: f.size,
                    created: f.time as i64,
                    modified: f.time as i64,
                    version: f.version,
                    read_only: read_only || !utf8,
                    fixed: false,
                    conflict: f.conflict,
                    photo: None,
                    home: home(here),
                };
                self.add(n, part.to_vec());
                return;
            }
            let id = idf(here, true);
            if !self.nodes.contains_key(&id) {
                let ro = read_only || std::str::from_utf8(part).is_err();
                self.add(folder(id.clone(), &parent, home(here), ro, false), part.to_vec());
            }
            if let (Some(f), Some(n)) = (f, self.nodes.get_mut(&id)) {
                n.modified = n.modified.max(f.time as i64);
            }
            parent = id;
        }
    }
}

/// The tree as `sys` shows it, from what the device holds
pub fn build(src: &Sources<'_>, sys: System) -> Tree {
    let mut b = Builder { nodes: BTreeMap::new(), parts: BTreeMap::new(), refused: 0 };
    let root = Id::root();
    b.add(
        Node { parent: None, ..folder(root.clone(), &root, Home::Root, true, true) },
        vec![],
    );
    let mut space_names: Vec<String> = Vec::new();
    if !src.files_off {
        let files = Id::files();
        let mut f = folder(files.clone(), &root, Home::Files, false, true);
        f.name = "Files".into();
        b.add(f, b"Files".to_vec());
        let idf = |p: &[u8], folder: bool| Id::own(p, folder);
        let home = |p: &[u8]| Home::Own(p.to_vec());
        for path in &src.folders {
            b.file_at(&files, path.strip_suffix(b"/").unwrap_or(path), Kind::Folder, None, false, &idf, &home);
        }
        for file in src.files.iter().filter(|f| std::str::from_utf8(&f.path).map_or(true, shows)) {
            b.file_at(&files, &file.path, Kind::File, Some(file), false, &idf, &home);
        }
        let mut spaces: Vec<&Space> = src.spaces.iter().filter(|s| !s.files_hidden).collect();
        spaces.sort_by(|a, b| a.name.cmp(&b.name).then(a.record.cmp(&b.record)));
        let shown: Vec<String> = spaces
            .iter()
            .map(|s| names::shown(plain_part(&s.name, &format!("Space {}", &s.record[..s.record.len().min(8)])).as_bytes(), sys).0)
            .collect();
        space_names = names::settle(&shown, &[], sys);
        for (s, name) in spaces.iter().zip(&space_names) {
            let read_only = !writes(s.rung);
            let top = Id::space(&s.record, b"", true);
            let mut n = folder(top.clone(), &files, Home::Space { record: s.record.clone(), path: vec![] }, read_only, true);
            n.name = name.clone();
            b.add(n, name.as_bytes().to_vec());
            let record = s.record.clone();
            let idf = |p: &[u8], folder: bool| Id::space(&record, p, folder);
            let home = |p: &[u8]| Home::Space { record: record.clone(), path: p.to_vec() };
            for path in &s.folders {
                b.file_at(&top, path.strip_suffix(b"/").unwrap_or(path), Kind::Folder, None, read_only, &idf, &home);
            }
            for file in &s.files {
                b.file_at(&top, &file.path, Kind::File, Some(file), read_only, &idf, &home);
            }
        }
    }
    if !src.photos_off {
        let photos = Id::photos();
        let mut p = folder(photos.clone(), &root, Home::Photos, false, true);
        p.name = "Photos".into();
        b.add(p, b"Photos".to_vec());
        if let Some(lib) = src.photos {
            photo_nodes(&mut b, lib, &photos, sys);
        }
    }
    let refused = b.refused;
    let mut nodes = b.nodes;
    name_folders(&mut nodes, &b.parts, &space_names, sys);
    let mut t = from_nodes(nodes, Some(sys));
    t.refused = refused;
    t
}

// "IMG_0001 (3fa2).JPG": of entries with one name, the first taken keeps
// it and each later one shows the first four hex digits of its id, so a
// name never changes as other photos come and go (two later ones sharing
// those, one in 65,536, are told apart as any clash is, with "(2)")
fn photo_nodes(b: &mut Builder, lib: &Library, photos: &Id, sys: System) {
    let shown: Vec<&Item> = lib.items.values().filter(|i| !i.hidden && i.trashed.is_none()).collect();
    let mut groups: BTreeMap<String, Vec<&Item>> = BTreeMap::new();
    for i in &shown {
        groups.entry(sys.key(&plain_part(&i.name, "photo"))).or_default().push(i);
    }
    for (_, mut g) in groups {
        g.sort_by(|a, b| a.taken.cmp(&b.taken).then(a.id.cmp(&b.id)));
        for (n, i) in g.into_iter().enumerate() {
            let base = plain_part(&i.name, "photo");
            let name = if n == 0 {
                base
            } else {
                let (stem, ext) = names::split_ext(&base);
                format!("{stem} ({}){ext}", &hex::encode(i.id)[..4])
            };
            let node = Node {
                id: Id::photo(&i.id),
                parent: Some(photos.clone()),
                name: String::new(),
                kind: Kind::File,
                size: i.bytes,
                created: i.taken,
                modified: i.taken,
                version: None,
                read_only: false,
                fixed: false,
                conflict: false,
                photo: Some(PhotoMeta {
                    taken: i.taken,
                    offset_minutes: i.offset_minutes,
                    place: i.place.as_ref().map(|p| (p.lat, p.lon)),
                    camera: i.camera.clone(),
                    width: i.width,
                    height: i.height,
                    kind: i.kind.clone(),
                    video: i.media == 1,
                    caption: i.caption.clone(),
                }),
                home: Home::Photo(i.id),
            };
            b.add(node, name.into_bytes());
        }
    }
}

// every folder's children named for `sys`: shown, then clashes settled in
// stored order. In Files, the spaces' folders keep their names and an own
// folder with one of them shows as "<name> (mine)"
fn name_folders(nodes: &mut BTreeMap<Id, Node>, parts: &BTreeMap<Id, Vec<u8>>, spaces: &[String], sys: System) {
    let mut kids: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
    for n in nodes.values() {
        if let Some(p) = &n.parent {
            if !matches!(n.home, Home::Space { ref path, .. } if path.is_empty()) && n.parent.as_ref() != Some(&Id::root()) {
                kids.entry(p.clone()).or_default().push(n.id.clone());
            }
        }
    }
    let space_keys: std::collections::BTreeSet<String> = spaces.iter().map(|s| sys.key(s)).collect();
    for (parent, ids) in kids {
        let mut by_part: Vec<(&[u8], Id)> = ids.into_iter().map(|id| (parts[&id].as_slice(), id)).collect();
        by_part.sort_unstable();
        let ids: Vec<Id> = by_part.into_iter().map(|(_, id)| id).collect();
        let in_files = parent == Id::files();
        let shown: Vec<String> = ids
            .iter()
            .map(|id| {
                let mut s = names::shown(&parts[id], sys).0;
                if in_files && nodes[id].kind == Kind::Folder && space_keys.contains(&sys.key(&s)) {
                    s = format!("{s} (mine)");
                }
                s
            })
            .collect();
        let fixed: &[String] = if in_files { spaces } else { &[] };
        for (id, name) in ids.iter().zip(names::settle(&shown, fixed, sys)) {
            if let Some(n) = nodes.get_mut(id) {
                n.name = name;
            }
        }
    }
}

/// A tree from its nodes: each folder's children by name, and the names
/// the system compares, to find a child by the name it was shown as
pub fn from_nodes(nodes: BTreeMap<Id, Node>, sys: Option<System>) -> Tree {
    let mut kids: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
    let mut names = BTreeMap::new();
    let key = |s: &str| sys.map_or_else(|| s.to_string(), |sys| sys.key(s));
    for n in nodes.values() {
        if let Some(p) = &n.parent {
            kids.entry(p.clone()).or_default().push(n.id.clone());
            names.insert((p.clone(), key(&n.name)), n.id.clone());
        }
    }
    for list in kids.values_mut() {
        let mut named: Vec<(&str, Id)> = list.drain(..).map(|id| (nodes[&id].name.as_str(), id)).collect();
        named.sort_unstable();
        list.extend(named.into_iter().map(|(_, id)| id));
    }
    Tree { nodes, kids, names, sys, refused: 0 }
}

impl Tree {
    pub fn system(&self) -> Option<System> {
        self.sys
    }
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    pub fn get(&self, id: &Id) -> Option<&Node> {
        self.nodes.get(id)
    }
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.values()
    }
    pub(crate) fn into_nodes(self) -> BTreeMap<Id, Node> {
        self.nodes
    }

    /// A folder's children, by name: the drive's answer to a listing
    pub fn list(&self, folder: &Id) -> Vec<&Node> {
        self.kids.get(folder).map_or_else(Vec::new, |k| k.iter().filter_map(|id| self.nodes.get(id)).collect())
    }

    /// The child a system names `name` (compared as the system compares)
    pub fn child(&self, folder: &Id, name: &str) -> Option<&Node> {
        let key = self.sys.map_or_else(|| name.to_string(), |s| s.key(name));
        self.names.get(&(folder.clone(), key)).and_then(|id| self.nodes.get(id))
    }

    /// The node at a path of shown names from the drive's top ("Files", ...)
    pub fn at(&self, parts: &[&str]) -> Option<&Node> {
        let mut here = self.nodes.get(&Id::root())?;
        for p in parts {
            here = self.child(&here.id, p)?;
        }
        Some(here)
    }

    /// The shown names from the top down to a node
    pub fn path(&self, id: &Id) -> Vec<String> {
        let mut out = Vec::new();
        let mut here = self.nodes.get(id);
        while let Some(n) = here {
            if n.parent.is_none() {
                break;
            }
            out.push(n.name.clone());
            here = n.parent.as_ref().and_then(|p| self.nodes.get(p));
        }
        out.reverse();
        out
    }

    /// Whether `id` is `folder` or anywhere inside it
    pub fn within(&self, id: &Id, folder: &Id) -> bool {
        let mut here = Some(id);
        while let Some(i) = here {
            if i == folder {
                return true;
            }
            here = self.nodes.get(i).and_then(|n| n.parent.as_ref());
        }
        false
    }

    /// Every file in a folder, at any depth (a file alone for a file)
    pub fn files_in(&self, id: &Id) -> Vec<&Node> {
        let mut out = Vec::new();
        let mut todo = vec![id];
        while let Some(i) = todo.pop() {
            let Some(n) = self.nodes.get(i) else { continue };
            match n.kind {
                Kind::File => out.push(n),
                Kind::Folder => todo.extend(self.kids.get(i).into_iter().flatten()),
            }
        }
        out
    }

    /// Everything inside a folder, at any depth, folders included
    pub fn under(&self, id: &Id) -> Vec<&Node> {
        let mut out = Vec::new();
        let mut todo: Vec<&Id> = self.kids.get(id).into_iter().flatten().collect();
        while let Some(i) = todo.pop() {
            let Some(n) = self.nodes.get(i) else { continue };
            out.push(n);
            todo.extend(self.kids.get(i).into_iter().flatten());
        }
        out
    }

    /// How deep a node is: the top is 0
    pub fn depth(&self, id: &Id) -> usize {
        let mut d = 0;
        let mut here = self.nodes.get(id).and_then(|n| n.parent.as_ref());
        while let Some(p) = here {
            d += 1;
            here = self.nodes.get(p).and_then(|n| n.parent.as_ref());
        }
        d
    }
}

/// The tree in use, swapped in whole after each sync and local change: a
/// listing takes the pointer and nothing else, never the client
#[derive(Default)]
pub struct Shared(Mutex<Arc<Tree>>);

impl Shared {
    pub fn new(t: Tree) -> Shared {
        Shared(Mutex::new(Arc::new(t)))
    }
    pub fn get(&self) -> Arc<Tree> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// The new tree in, the one it replaced back
    pub fn swap(&self, t: Tree) -> Arc<Tree> {
        std::mem::replace(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()), Arc::new(t))
    }
}
