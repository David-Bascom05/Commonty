//! The folder as the file manager lists it, made from one read copy of the
//! storage: the names the Files screen shows. A node's number says what it is,
//! a file's its version too: a file saved anew is another node, and one opened
//! before goes on as it was
use commonty_app_core::apps::hidden_from_files;
use commonty_storage::client::Client;
use std::collections::{BTreeMap, HashMap};

pub(crate) const ROOT: u64 = 1;
pub(crate) const FILES: u64 = 2;

pub(crate) enum Node {
    Folder(BTreeMap<String, u64>),
    // `name`: as storage has it
    File { name: String, size: u64, time: u64 },
}

pub(crate) struct Tree {
    nodes: HashMap<u64, Node>,
}

// a folder has no version
fn number(name: &str, version: Option<[u64; 2]>) -> u64 {
    let mut h = blake3::Hasher::new();
    for part in version.iter().flatten() {
        h.update(&part.to_le_bytes());
    }
    // a name begins with no NUL
    h.update(b"\0");
    h.update(name.as_bytes());
    let mut b = [0; 8];
    b.copy_from_slice(&h.finalize().as_bytes()[..8]);
    // never the two that are taken
    u64::from_le_bytes(b) | 1 << 63
}

// "report.txt" -> "report (file).txt", then "report (file 2).txt"
fn beside(name: &str, n: u32) -> String {
    let (stem, end) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    if n < 2 { format!("{stem} (file){end}") } else { format!("{stem} (file {n}){end}") }
}

fn shown(name: &str) -> bool {
    !hidden_from_files(name) && name.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains('\0'))
}

impl Tree {
    pub fn of(c: &Client) -> Tree {
        Tree::made(c.list().into_iter().map(|l| (l.name, [l.version.device, l.version.seq], l.size, l.time)).collect())
    }

    pub fn made(files: Vec<(String, [u64; 2], u64, u64)>) -> Tree {
        let mut t = Tree { nodes: HashMap::from([(ROOT, Node::Folder(BTreeMap::from([("Files".into(), FILES)]))), (FILES, Node::Folder(BTreeMap::new()))]) };
        let files: Vec<_> = files.into_iter().filter(|f| shown(&f.0)).collect();
        // every folder first: it keeps its name before a file of that name
        for (name, ..) in &files {
            t.folder(name.rsplit_once('/').map_or("", |(d, _)| d));
        }
        for (name, version, size, time) in files {
            let (dir, last) = name.rsplit_once('/').unwrap_or(("", &name));
            let dir = t.folder(dir);
            let at = number(&name, Some(version));
            if let Some(Node::Folder(kids)) = t.nodes.get_mut(&dir) {
                let free = std::iter::once(last.to_string()).chain((1..).map(|n| beside(last, n))).find(|n| !kids.contains_key(n));
                kids.extend(free.map(|n| (n, at)));
            }
            t.nodes.insert(at, Node::File { name, size, time });
        }
        t
    }

    fn folder(&mut self, path: &str) -> u64 {
        if path.is_empty() {
            return FILES;
        }
        let at = number(path, None);
        if let std::collections::hash_map::Entry::Vacant(e) = self.nodes.entry(at) {
            e.insert(Node::Folder(BTreeMap::new()));
            let (up, last) = path.rsplit_once('/').unwrap_or(("", path));
            let up = self.folder(up);
            if let Some(Node::Folder(kids)) = self.nodes.get_mut(&up) {
                kids.insert(last.to_string(), at);
            }
        }
        at
    }

    pub fn get(&self, at: u64) -> Option<&Node> {
        self.nodes.get(&at)
    }
}
