//! The drive on Windows, what needs no system call (files-drive.md, Who
//! serves it, Hydration, Changes both ways): what a placeholder's identity
//! carries, where each node sits in the folder, the range a fetch is
//! answered with, what the system is told after a new tree, and what a
//! change seen in the folder is to the drive core. `cf.rs` makes the Cloud
//! Files calls and `windows.rs` runs the worker; this part is tested on
//! every system.
// compiled on Linux for its tests alone
#![cfg_attr(not(windows), allow(dead_code))]
use super::local::{Local, Snap};
use super::read::{self, Env, ReadErr, Source};
use commonty_drive::diff::{diff, Change};
use commonty_drive::stage::{self, Refused, Target};
use commonty_drive::store::{Root, Spot};
use commonty_drive::tree::{Home, Id, Kind, Node, Tree};
use commonty_drive::VersionId;
use std::sync::Arc;
use std::time::Instant;

/// Cloud Files moves data in whole 4 KiB blocks but at the file's end
pub(crate) const BLOCK: u64 = 4096;
/// Placeholders made in one call (files-drive.md, From other devices)
pub(crate) const BATCH: usize = 1000;
/// The longest identity Cloud Files keeps
const MOST_IDENTITY: usize = 4000;
const MAGIC: &str = "commonty-drive 1";

/// What a placeholder carries: its node, and the version a save from it
/// goes on top of
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    /// None when the id is longer than Cloud Files keeps: found by its path
    pub id: Option<Id>,
    pub version: Option<VersionId>,
}

impl Identity {
    pub fn of(n: &Node) -> Identity {
        Identity { id: Some(n.id.clone()), version: n.version }
    }

    pub fn encode(&self) -> Vec<u8> {
        let v = self.version.map_or_else(|| "-".to_string(), |v| format!("{}:{}", v.device, v.seq));
        let id = self.id.as_ref().map_or("", |i| i.0.as_str());
        let mut out = format!("{MAGIC}\n{v}\n{id}");
        if out.len() > MOST_IDENTITY {
            out = format!("{MAGIC}\n{v}\n");
        }
        out.into_bytes()
    }

    pub fn decode(b: &[u8]) -> Option<Identity> {
        let s = std::str::from_utf8(b).ok()?;
        let mut parts = s.splitn(3, '\n');
        if parts.next()? != MAGIC {
            return None;
        }
        let version = match parts.next()? {
            "-" => None,
            v => {
                let (d, q) = v.split_once(':')?;
                Some(VersionId { device: d.parse().ok()?, seq: q.parse().ok()? })
            }
        };
        let id = parts.next().filter(|i| !i.is_empty()).map(|i| Id(i.to_string()));
        Some(Identity { id, version })
    }
}

/// A node's place under the sync root, as Windows names it ("Files\a\b.txt")
pub(crate) fn rel_path(tree: &Tree, id: &Id) -> String {
    tree.path(id).join("\\")
}

/// The node at a place under the sync root
pub(crate) fn node_at<'t>(tree: &'t Tree, rel: &str) -> Option<&'t Node> {
    let parts: Vec<&str> = rel.split('\\').filter(|p| !p.is_empty()).collect();
    tree.at(&parts)
}

/// The node a placeholder stands for: by its identity, else by its place
pub(crate) fn node_of<'t>(tree: &'t Tree, ident: &Identity, rel: &str) -> Option<&'t Node> {
    match &ident.id {
        Some(id) => tree.get(id),
        None => node_at(tree, rel),
    }
}

/// Where a place under the sync root lands in the drive: the node there,
/// or a new name inside the nearest folder the tree has (a folder made
/// here and not committed yet takes its stored name as typed)
pub(crate) fn target_at(tree: &Tree, rel: &str) -> Result<Target, Refused> {
    let parts: Vec<&str> = rel.split('\\').filter(|p| !p.is_empty()).collect();
    let mut here = tree.get(&Id::root()).ok_or(Refused::NotFound)?;
    let mut i = 0;
    while i < parts.len() {
        match tree.child(&here.id, parts[i]) {
            Some(n) => {
                here = n;
                i += 1;
            }
            None => break,
        }
    }
    if i == parts.len() {
        return stage::target_of(tree, &here.id).ok_or(Refused::Top);
    }
    let mut t = stage::target_in(tree, &here.id, parts[i])?;
    for p in &parts[i + 1..] {
        t = t.child(p)?;
    }
    Ok(t)
}

/// The range a fetch is answered with: from the 4 KiB block the request
/// starts in to the end of the chunk it ends in (read ahead to the chunk's
/// end), then up to a whole block, so every transfer but the file's last
/// is whole blocks. Never shorter than the request
pub(crate) fn fetch_range(src: &Source, offset: u64, len: u64) -> (u64, u64) {
    let total = src.len();
    let start = (offset / BLOCK * BLOCK).min(total);
    let want = offset.saturating_add(len.max(1)).min(total);
    let chunks = src.covering(offset.min(total.saturating_sub(1)), want.saturating_sub(offset).max(1));
    let mut end = want;
    if let Some(last) = chunks.end.checked_sub(1) {
        end = end.max(src.chunk_end(last));
    }
    end = end.div_ceil(BLOCK).saturating_mul(BLOCK).min(total);
    (start, end)
}

/// Bytes handed to the system in whole blocks as they arrive: what is left
/// of a block waits for the next piece, or the file's end
pub(crate) struct Aligner {
    at: u64,
    total: u64,
    held: Vec<u8>,
}

impl Aligner {
    pub fn new(at: u64, total: u64) -> Aligner {
        Aligner { at, total, held: Vec::new() }
    }

    /// More bytes in: the whole blocks to hand out now, at their offset
    pub fn push(&mut self, bytes: &[u8]) -> Option<(u64, Vec<u8>)> {
        self.held.extend_from_slice(bytes);
        let end = self.at + self.held.len() as u64;
        let whole = if end == self.total { self.held.len() } else { (self.held.len() as u64 / BLOCK * BLOCK) as usize };
        if whole == 0 {
            return None;
        }
        let rest = self.held.split_off(whole);
        let out = std::mem::replace(&mut self.held, rest);
        let at = self.at;
        self.at += whole as u64;
        Some((at, out))
    }
}

/// Why a fetch was not answered with bytes, as the system is told
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FetchErr {
    /// still locked when the unlock window's time ran out
    Locked,
    Offline,
    Late,
    /// no such file now, another version, or no box sent the right bytes
    Failed(String),
}

impl From<ReadErr> for FetchErr {
    fn from(e: ReadErr) -> FetchErr {
        match e {
            ReadErr::Locked => FetchErr::Locked,
            ReadErr::Offline => FetchErr::Offline,
            ReadErr::Late => FetchErr::Late,
            ReadErr::Failed(e) => FetchErr::Failed(e),
        }
    }
}

/// The reader of a node's bytes: its plan or its space's shared file
pub(crate) fn source(snap: &Snap, n: &Node) -> Result<Arc<Source>, FetchErr> {
    let utf8 = |p: &[u8]| String::from_utf8(p.to_vec()).ok();
    let reader = match &n.home {
        Home::Own(p) => utf8(p).and_then(|p| snap.plans.get(&p)).map(|p| p as Arc<dyn read::Chunked>),
        Home::Space { record, path } => utf8(path).and_then(|p| snap.shared.get(&Spot::space(record, &p)).cloned()),
        _ => None,
    };
    let reader = reader.ok_or_else(|| FetchErr::Failed(format!("nothing to read for {}", n.name)))?;
    Ok(Arc::new(Source::new(reader, n.id.clone())))
}

/// Where a fetch's bytes go: whole blocks at their offset
pub(crate) type Give<'a> = dyn FnMut(u64, &[u8]) -> Result<(), String> + 'a;

/// A fetch: the placeholder's node at the version it carries, read by
/// chunks (each checked before a byte of it is handed out) and handed out
/// in whole blocks as each chunk arrives. Waits for the unlock window
/// while locked; each chunk has the call's deadline. `ahead`: a program
/// reading in order, whose next chunks are fetched meanwhile. Takes nothing
/// but the snapshot's pointer, never the client. Where it ended
pub(crate) fn fetch(local: &Local, ident: &Identity, rel: &str, offset: u64, len: u64, ahead: bool, give: &mut Give<'_>) -> Result<u64, FetchErr> {
    let snap = local.wait_unlocked()?;
    let n = node_of(&snap.tree, ident, rel).ok_or_else(|| FetchErr::Failed(format!("{rel} is no longer here")))?;
    if n.kind != Kind::File || n.version != ident.version {
        // the placeholder is behind the tree: the worker updates it, and no
        // byte of another version is served meanwhile
        return Err(FetchErr::Failed(format!("{rel} changed")));
    }
    let src = source(&snap, n)?;
    let (start, end) = fetch_range(&src, offset, len);
    let offline = local.offline_fn();
    let env = Env { kept: &local.kept, offline: &*offline, deadline: Instant::now() + local.deadline };
    let memo = std::sync::Mutex::new(None);
    let mut out = Aligner::new(start, src.len());
    for i in src.covering(start, end - start) {
        let (a, b) = (src.chunk_start(i).max(start), src.chunk_end(i).min(end));
        let bytes = read::range(&env, &src, a, b - a, &memo)?;
        if let Some((at, block)) = out.push(&bytes) {
            give(at, &block).map_err(FetchErr::Failed)?;
        }
    }
    if ahead && end < src.len() {
        read::ahead(local.kept.clone(), src.clone(), end, local.offline_fn(), local.deadline);
    }
    Ok(end)
}

/// What the system is told to turn the folder from one tree into another
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PhOp {
    /// placeholders made in a folder, at most `BATCH` a call
    Create { parent: String, nodes: Vec<Node> },
    /// a placeholder's times, size, identity and read-only mark; `content`
    /// when its bytes changed (a hydrated copy is dehydrated, a pinned one
    /// fetched again)
    Update { path: String, node: Box<Node>, content: bool },
    Delete { path: String, folder: bool },
}

/// The placeholder changes from the tree last told to the new one: removals
/// deepest first, then updates, then new placeholders shallowest first in
/// batches by folder
pub(crate) fn placeholder_ops(old: &Tree, new: &Tree) -> Vec<PhOp> {
    let mut out = Vec::new();
    let mut creates: Vec<(String, Vec<Node>)> = Vec::new();
    for c in diff(old, new) {
        match c {
            Change::Delete(id) => {
                if let Some(o) = old.get(&id).filter(|o| o.parent.is_some()) {
                    out.push(PhOp::Delete { path: rel_path(old, &id), folder: o.kind == Kind::Folder });
                }
            }
            Change::Update(n) => {
                if n.parent.is_none() {
                    continue;
                }
                let content = old.get(&n.id).is_some_and(|o| o.version != n.version || o.size != n.size);
                out.push(PhOp::Update { path: rel_path(new, &n.id), node: Box::new(n), content });
            }
            Change::Create(n) => {
                if n.parent.is_none() {
                    continue;
                }
                let parent = n.parent.as_ref().map_or_else(String::new, |p| rel_path(new, p));
                match creates.iter_mut().find(|(p, v)| *p == parent && v.len() < BATCH) {
                    Some((_, v)) => v.push(n),
                    None => creates.push((parent, vec![n])),
                }
            }
        }
    }
    // a parent before what goes in it: shallowest folders first
    creates.sort_by_key(|(p, _)| p.matches('\\').count() + usize::from(!p.is_empty()));
    out.extend(creates.into_iter().map(|(parent, nodes)| PhOp::Create { parent, nodes }));
    out
}

/// A node's times as Windows counts them (100 ns since 1601)
pub(crate) fn filetime(unix_secs: i64) -> i64 {
    (unix_secs + 11_644_473_600) * 10_000_000
}

/// A program as the mass-change guard knows it: the image the kernel
/// started it from and the user it runs as, never a name it gives itself.
/// Callers the drive cannot see are counted together
pub(crate) fn program(image: Option<&str>, sid: Option<&str>) -> String {
    match (image.filter(|i| !i.is_empty()), sid) {
        (Some(i), Some(s)) => format!("{i} [{s}]"),
        (_, Some(s)) => format!("{} [{s}]", super::local::UNKNOWN),
        _ => super::local::UNKNOWN.to_string(),
    }
}

/// What a callback may do to a node: the top folders and each space's
/// folder stay, a space read at Read or Comment is read only
pub(crate) fn may_change(tree: &Tree, rel: &str) -> Result<(), Refused> {
    let Some(n) = node_at(tree, rel) else {
        // not in the tree (a file made here and not committed): only inside a
        // place the person may write, and nothing that cannot be resolved
        return match target_at(tree, rel)? {
            Target::Store(s) if !s.path.is_empty() && stage::writable(tree, &s.root) => Ok(()),
            _ => Err(Refused::ReadOnly),
        };
    };
    if n.fixed || n.parent.is_none() {
        return Err(Refused::Fixed);
    }
    if n.read_only {
        return Err(Refused::ReadOnly);
    }
    if let Ok(Target::Store(s)) = target_at(tree, rel) {
        if !stage::writable(tree, &s.root) {
            return Err(Refused::ReadOnly);
        }
    }
    Ok(())
}

/// Whether a renamed node may land at `to` (None: outside the folder, a
/// move out, which is a deletion here)
pub(crate) fn may_rename(tree: &Tree, from: &str, to: Option<&str>) -> Result<(), Refused> {
    may_change(tree, from)?;
    if let Some(to) = to {
        match target_at(tree, to)? {
            Target::Store(s) if !stage::writable(tree, &s.root) => return Err(Refused::ReadOnly),
            Target::Store(s) if s.root == Root::Own && s.path.is_empty() => return Err(Refused::Fixed),
            Target::Store(_) => {}
            // the Photos folder's edits come with its own step
            _ => return Err(Refused::ReadOnly),
        }
    }
    Ok(())
}

/// A place under the sync root from the full path a callback names: None
/// when it is not under the root (a move out)
pub(crate) fn under_root(root: &str, full: &str) -> Option<String> {
    // a volume's root may be named with or without its letter
    let drop_volume = |s: &str| -> String {
        let s = s.replace('/', "\\");
        match s.split_once(':') {
            Some((v, rest)) if !v.contains('\\') => rest.to_string(),
            _ => s,
        }
    };
    inside(&drop_volume(root), &drop_volume(full))
}

// one name the same as another as NTFS compares names: each character to
// its one simple capital (its upcase table), never one that grows
fn same_name(a: &str, b: &str) -> bool {
    a == b || a.chars().map(commonty_drive::names::upcase).eq(b.chars().map(commonty_drive::names::upcase))
}

/// What of `path` is inside the folder `dir`, part by part with case
/// ignored, in `path`'s own spelling ("" for `dir` itself); never sliced
/// by the byte lengths of another spelling
pub(crate) fn inside(dir: &str, path: &str) -> Option<String> {
    let parts = |s: &str| s.split('\\').filter(|p| !p.is_empty()).map(str::to_string).collect::<Vec<String>>();
    let (d, p) = (parts(dir), parts(path));
    if p.len() < d.len() || !d.iter().zip(&p).all(|(a, b)| same_name(a, b)) {
        return None;
    }
    Some(p[d.len()..].join("\\"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::read::Chunked;
    use commonty_accounts_core::access::Rung;
    use commonty_drive::names::System;
    use commonty_drive::tree::{self, File, Sources, Space};

    fn file(p: &str, seq: u64, size: u64) -> File {
        File { path: p.as_bytes().to_vec(), version: Some(VersionId { device: 1, seq }), size, time: 1_700_000_000, conflict: false }
    }

    fn tree_of(files: Vec<File>, spaces: Vec<Space>) -> Tree {
        tree::build(&Sources { files, spaces, ..Default::default() }, System::Windows)
    }

    struct Fixed(Vec<u64>);
    impl Chunked for Fixed {
        fn chunks(&self) -> Vec<([u8; 32], u64)> {
            self.0.iter().enumerate().map(|(i, l)| ([i as u8; 32], *l)).collect()
        }
        fn sealed_chunk(&self, _: usize) -> Result<Vec<u8>, ReadErr> {
            Err(ReadErr::Offline)
        }
        fn open_chunk(&self, _: usize, _: &[u8]) -> Result<Vec<u8>, ReadErr> {
            Err(ReadErr::Offline)
        }
    }

    #[test]
    fn identity_carries_the_node_and_the_version() {
        let i = Identity { id: Some(Id::own(b"a/b.txt", false)), version: Some(VersionId { device: 7, seq: 42 }) };
        assert_eq!(Identity::decode(&i.encode()), Some(i));
        let new = Identity { id: Some(Id::own(b"n.txt", false)), version: None };
        assert_eq!(Identity::decode(&new.encode()), Some(new));
        assert_eq!(Identity::decode(b"someone else's"), None);
        // an id longer than Cloud Files keeps: the version stays, the node is found by its place
        let long = Identity { id: Some(Id::own("x".repeat(5000).as_bytes(), false)), version: Some(VersionId { device: 1, seq: 2 }) };
        let back = Identity::decode(&long.encode()).unwrap();
        assert!(long.encode().len() <= MOST_IDENTITY && back.id.is_none() && back.version == long.version);
    }

    #[test]
    fn fetches_read_ahead_to_chunk_ends_in_whole_blocks() {
        let src = Source::new(Arc::new(Fixed(vec![10_000, 10_000, 5_000])), Id::own(b"f", false));
        // the first block asked: to the first chunk's end, up to a whole block
        assert_eq!(fetch_range(&src, 0, 4096), (0, 12_288));
        // a block in the second chunk: from its block to the second chunk's end
        assert_eq!(fetch_range(&src, 12_288, 4096), (12_288, 20_480));
        // the last: to the file's end, which needs no whole block
        assert_eq!(fetch_range(&src, 20_480, 4096), (20_480, 25_000));
        assert_eq!(fetch_range(&src, 0, 25_000), (0, 25_000));
        for (o, l) in [(0, 1), (4096, 100), (8192, 8192), (24_576, 424)] {
            let (s, e) = fetch_range(&src, o, l);
            assert!(s <= o && e >= o + l && s % BLOCK == 0 && (e % BLOCK == 0 || e == 25_000), "{o}+{l}: {s}..{e}");
        }
    }

    #[test]
    fn bytes_go_out_in_whole_blocks() {
        let mut a = Aligner::new(0, 10_000);
        assert_eq!(a.push(&[1; 3000]), None);
        let (at, b) = a.push(&[2; 3000]).unwrap();
        assert_eq!((at, b.len()), (0, 4096));
        let (at, b) = a.push(&[3; 4000]).unwrap();
        assert_eq!((at, b.len()), (4096, 10_000 - 4096), "the file's end goes out whole");
    }

    #[test]
    fn placeholders_follow_the_tree_in_batches() {
        let mut files: Vec<File> = (0..2500).map(|i| file(&format!("big/f{i}"), 1, 10)).collect();
        files.push(file("a/b/c.txt", 1, 3));
        let old = tree_of(vec![file("gone.txt", 1, 1), file("same.txt", 1, 1), file("edit.txt", 1, 5)], vec![]);
        let mut with = files.clone();
        with.push(file("same.txt", 1, 1));
        with.push(file("edit.txt", 2, 6));
        let new = tree_of(with, vec![]);
        let ops = placeholder_ops(&old, &new);
        assert!(matches!(&ops[0], PhOp::Delete { path, folder: false } if path == "Files\\gone.txt"));
        assert!(ops.iter().any(|o| matches!(o, PhOp::Update { path, content: true, .. } if path == "Files\\edit.txt")));
        assert!(!ops.iter().any(|o| matches!(o, PhOp::Update { path, .. } | PhOp::Delete { path, .. } if path.contains("same"))));
        let creates: Vec<(&String, usize)> = ops.iter().filter_map(|o| match o {
            PhOp::Create { parent, nodes } => Some((parent, nodes.len())),
            _ => None,
        }).collect();
        assert!(creates.iter().all(|c| c.1 <= BATCH));
        assert_eq!(creates.iter().filter(|c| c.0 == "Files\\big").map(|c| c.1).sum::<usize>(), 2500);
        let pos = |p: &str| creates.iter().position(|c| c.0 == p).unwrap();
        assert!(pos("Files") < pos("Files\\a") && pos("Files\\a") < pos("Files\\a\\b"), "folders before what goes in them");
    }

    #[test]
    fn places_map_both_ways() {
        let t = tree_of(vec![file("docs/CON.txt", 1, 1), file("a<b.txt", 1, 1)], vec![]);
        let n = t.get(&Id::own(b"docs/CON.txt", false)).unwrap();
        assert_eq!(rel_path(&t, &n.id), "Files\\docs\\CON_.txt");
        assert_eq!(node_at(&t, "Files\\docs\\con_.txt").map(|n| &n.id), Some(&n.id), "Windows ignores case");
        assert_eq!(target_at(&t, "Files\\a\u{FF1C}b.txt"), Ok(Target::Store(Spot::own("a<b.txt"))));
        assert_eq!(target_at(&t, "Files\\new\\deeper\\x.txt"), Ok(Target::Store(Spot::own("new/deeper/x.txt"))));
        assert_eq!(target_at(&t, "Files\\..\\x"), Err(Refused::Name("not a usable name: \"..\"".into())));
        assert_eq!(target_at(&t, "Stray.txt"), Err(Refused::Top));
        assert_eq!(under_root("C:\\Users\\me\\Commonty", "\\Users\\me\\Commonty\\Files\\a.txt").as_deref(), Some("Files\\a.txt"));
        assert_eq!(under_root("C:\\Users\\me\\Commonty", "C:\\Users\\me\\Desktop\\a.txt"), None);
        assert_eq!(under_root("C:\\Users\\me\\Commonty", "C:\\Users\\me\\Commonty2\\a.txt"), None);
    }

    #[test]
    fn threat_read_only_space_refuses_rename_and_delete() {
        let space = |rung| Space { record: "r".into(), name: "Acme".into(), rung, files_hidden: false, files: vec![file("plan.pdf", 1, 1)], folders: vec![] };
        let t = tree_of(vec![file("mine.txt", 1, 1)], vec![space(Rung::Read)]);
        assert_eq!(may_change(&t, "Files\\Acme\\plan.pdf"), Err(Refused::ReadOnly));
        assert_eq!(may_change(&t, "Files\\Acme"), Err(Refused::Fixed));
        assert_eq!(may_change(&t, "Files"), Err(Refused::Fixed));
        assert_eq!(may_rename(&t, "Files\\mine.txt", Some("Files\\Acme\\mine.txt")), Err(Refused::ReadOnly));
        assert_eq!(may_change(&t, "Files\\mine.txt"), Ok(()));
        let w = tree_of(vec![], vec![space(Rung::Write)]);
        assert_eq!(may_change(&w, "Files\\Acme\\plan.pdf"), Ok(()));
        assert_eq!(may_rename(&w, "Files\\Acme\\plan.pdf", None), Ok(()), "a move out is a deletion there");
    }

    #[test]
    fn threat_hostile_names_case_folding_that_changes_length_resolves_right() {
        // lowercasing these changes their length in bytes
        for name in ["\u{130}stanbul.txt", "STRA\u{1E9E}E.txt", "\u{3A3}\u{3A3}.txt"] {
            let t = tree_of(vec![file(name, 1, 1), file("x.txt", 1, 1)], vec![]);
            let rel = format!("Files\\{name}");
            assert_eq!(node_at(&t, &rel).map(|n| n.name.as_str()), Some(name));
            let full = format!("C:\\Users\\\u{130}lker\\Commonty\\{rel}");
            assert_eq!(under_root("c:\\USERS\\\u{130}LKER\\commonty", &full).as_deref(), Some(rel.as_str()), "{name}");
            assert_eq!(under_root("C:\\Users\\\u{130}lker\\Commonty", &full).as_deref(), Some(rel.as_str()));
            let upper: String = name.chars().map(commonty_drive::names::upcase).collect();
            assert_eq!(inside(&format!("FILES\\{upper}"), &format!("{rel}\\a\u{3A3}.txt")).as_deref(), Some("a\u{3A3}.txt"));
        }
        assert_eq!(inside("Files\\ab", "Files\\abc\\x"), None, "a part, never a prefix of one");
        // two names NTFS keeps apart, which lowercasing would take for one
        assert_eq!(inside("Files\\\u{130}", "Files\\i\u{307}\\x"), None);
        assert_eq!(inside("Files\\\u{130}", "Files\\\u{130}\\x").as_deref(), Some("x"));
        let t = tree_of(vec![file("\u{130}.txt", 1, 1), file("i\u{307}.txt", 1, 2)], vec![]);
        assert_eq!(t.list(&Id::files()).len(), 2);
        let a = node_at(&t, "Files\\\u{130}.txt").unwrap();
        let b = node_at(&t, "Files\\i\u{307}.txt").unwrap();
        assert_ne!(a.id, b.id, "each found as itself");
    }

    #[test]
    fn threat_an_unresolvable_place_is_refused() {
        let t = tree_of(vec![file("a.txt", 1, 1)], vec![]);
        assert!(may_change(&t, "Stray.txt").is_err(), "nothing new at the top");
        assert!(may_change(&t, "Files\\..\\x").is_err());
        assert!(may_change(&t, "").is_err());
        assert_eq!(may_change(&t, "Files\\new.txt"), Ok(()), "a file made here, in one's own files");
        assert!(may_rename(&t, "Files\\a.txt", Some("Files\\..\\b")).is_err());
    }

    #[test]
    fn threat_mass_delete_programs_known_by_image_and_user() {
        let a = program(Some("\\Device\\HarddiskVolume3\\Windows\\explorer.exe"), Some("S-1-5-21-1"));
        assert_eq!(a, "\\Device\\HarddiskVolume3\\Windows\\explorer.exe [S-1-5-21-1]");
        assert_ne!(a, program(Some("\\Device\\HarddiskVolume3\\Windows\\explorer.exe"), Some("S-1-5-21-2")));
        // nothing seen of the caller: every such caller in one count
        assert_eq!(program(None, None), program(Some(""), None));
    }
}
