//! Reading a repository for Commonty's pages (docs/design/git.md, API):
//! trees, files, history and diffs, in the shapes the pages take, read with
//! gitoxide. The box serves public repositories with it; the app reads the
//! owner's own copies with it. `search` indexes and searches them.

pub mod search;

use gix::objs::tree::EntryMode;
pub use gix::ObjectId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BinaryHeap, HashSet};
use std::path::Path;

pub const MOST_TEXT: usize = 1 << 20;
pub const MOST_FILES: usize = 300;
pub const MOST_LINES: usize = 3000;
pub const MOST_LIMIT: usize = 100;
pub const DEFAULT_LIMIT: usize = 30;
// commits looked at for one page of history, at most
const MOST_WALK: usize = 200_000;
const CONTEXT: u32 = 3;

#[derive(Debug, PartialEq)]
pub enum Error {
    NotFound(String),
    Bad(String),
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotFound(s) | Error::Bad(s) | Error::Failed(s) => write!(f, "{s}"),
        }
    }
}

fn failed<E: std::fmt::Display>(e: E) -> Error {
    Error::Failed(e.to_string())
}

type R<T> = Result<T, Error>;

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub name: String,
    pub email: String,
    pub time: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommitSummary {
    pub id: String,
    pub summary: String,
    pub author: Person,
    pub committer: Person,
    pub parents: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Commit {
    #[serde(flatten)]
    pub summary: CommitSummary,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommitList {
    pub commits: Vec<CommitSummary>,
    pub next: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RefInfo {
    pub name: String,
    pub commit: CommitSummary,
    pub conflict_of: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TreeEntry {
    pub name: String,
    pub path: String,
    pub kind: &'static str,
    pub mode: String,
    pub id: String,
    pub size: Option<u64>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    #[serde(rename = "ref")]
    pub reference: String,
    pub commit: String,
    pub path: String,
    pub entries: Vec<TreeEntry>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Blob {
    #[serde(rename = "ref")]
    pub reference: String,
    pub commit: String,
    pub path: String,
    pub id: String,
    pub size: u64,
    pub binary: bool,
    pub truncated: bool,
    pub text: Option<String>,
    pub language: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub kind: &'static str,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    pub header: String,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub status: &'static str,
    pub additions: u32,
    pub deletions: u32,
    pub binary: bool,
    pub truncated: bool,
    pub hunks: Vec<Hunk>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommitDiff {
    pub commit: Commit,
    pub files: Vec<FileDiff>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Contributor {
    pub name: String,
    pub commits: usize,
    pub last: i64,
}

// a file as text, if it is text: no NUL in its first 8000 bytes, and UTF-8
pub fn as_text(bytes: &[u8]) -> Option<&str> {
    let head = &bytes[..bytes.len().min(8000)];
    if head.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

// the language a file is shown in, by its name
pub fn language(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if name == "makefile" {
        return Some("make");
    }
    if name == "dockerfile" {
        return Some("dockerfile");
    }
    let ext = name.rsplit_once('.')?.1;
    Some(match ext {
        "rs" => "rust",
        "py" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "tsx" => "typescript",
        "jsx" => "javascript",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "cpp",
        "go" => "go",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "rb" => "ruby",
        "php" => "php",
        "cs" => "csharp",
        "sh" | "bash" | "zsh" => "shell",
        "nix" => "nix",
        "lean" => "lean",
        "md" | "markdown" => "markdown",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "json" => "json",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "sql" => "sql",
        "hs" => "haskell",
        "ml" | "mli" => "ocaml",
        "lua" => "lua",
        "zig" => "zig",
        "ex" | "exs" => "elixir",
        "erl" => "erlang",
        "scala" => "scala",
        "dart" => "dart",
        "vue" => "vue",
        "svelte" => "svelte",
        "xml" => "xml",
        "tex" => "tex",
        "r" => "r",
        "jl" => "julia",
        "pl" | "pm" => "perl",
        "kicad_sch" | "kicad_pcb" => "kicad",
        "txt" => "text",
        _ => return None,
    })
}

/// What a repository is made of: its code by language, and who wrote it
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct About {
    pub languages: Vec<Language>,
    pub contributors: Vec<Contributor>,
    /// the commits the contributors are counted from
    pub commits: usize,
    /// older commits were left uncounted
    pub cut: bool,
    /// the days with commits, oldest first: days since 1970 in UTC by the
    /// author's clock, and how many. A merge counts for none, as above
    pub days: Vec<(i64, usize)>,
}

/// A count of a history, kept to count on from: what `About` says of the
/// commit `tip`, and every commit already counted
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Counted {
    pub tip: String,
    seen: HashSet<String>,
    // by author address: the time of their latest commit, the name on it, and
    // how many commits
    by: BTreeMap<String, (i64, String, usize)>,
    cut: bool,
    languages: Vec<(String, u64)>,
    days: BTreeMap<i64, usize>,
}

impl Counted {
    pub fn about(&self) -> About {
        // two addresses under one name are one person, as `git shortlog` counts:
        // git on their computer signs with one, a merge in the app with another
        let mut named: BTreeMap<String, Contributor> = BTreeMap::new();
        for (last, name, commits) in self.by.values() {
            let one = named.entry(name.trim().to_lowercase()).or_insert_with(|| Contributor { name: name.clone(), commits: 0, last: i64::MIN });
            one.commits += commits;
            if *last > one.last {
                (one.last, one.name) = (*last, name.clone());
            }
        }
        let mut contributors: Vec<Contributor> = named.into_values().collect();
        contributors.sort_by(|a, b| b.commits.cmp(&a.commits).then(b.last.cmp(&a.last)).then(a.name.cmp(&b.name)));
        let languages = self.languages.iter().map(|(name, bytes)| Language { name: name.clone(), bytes: *bytes }).collect();
        About { languages, contributors, commits: self.seen.len(), cut: self.cut, days: self.days.iter().map(|(d, n)| (*d, *n)).collect() }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Language {
    pub name: String,
    pub bytes: u64,
}

// not code: left out of a repository's languages, as GitHub leaves them out
const PROSE: [&str; 6] = ["markdown", "text", "json", "yaml", "toml", "xml"];

// a path inside a repository: plain parts, never "." or ".."
pub fn clean_path(path: &str) -> R<Vec<String>> {
    let parts: Vec<String> = path
        .split('/')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    if parts.iter().any(|p| p == "." || p == ".." || p.contains('\0')) || path.len() > 4096 {
        return Err(Error::Bad("not a path in a repository".into()));
    }
    Ok(parts)
}

fn kind_of(mode: EntryMode) -> &'static str {
    if mode.is_tree() {
        "dir"
    } else if mode.is_link() {
        "link"
    } else if mode.is_commit() {
        "submodule"
    } else {
        "file"
    }
}

fn hex_ok(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// a branch or tag name a page may name: what git allows, without rev syntax
fn ref_name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 240
        && !s.contains("..")
        && !s.starts_with('-')
        && s.bytes().all(|b| {
            b > 32 && b < 127 && !matches!(b, b'~' | b'^' | b':' | b'?' | b'*' | b'[' | b'\\' | b'@')
        })
}

pub struct Repo {
    r: gix::Repository,
}

// one entry of a tree, owned
#[derive(Clone)]
struct Ent {
    mode: EntryMode,
    name: String,
    id: ObjectId,
}

/// The files of one commit (`Repo::beside`)
pub struct Files<'a> {
    of: &'a Repo,
    root: ObjectId,
    pub commit: String,
}

impl Files<'_> {
    /// A file by its path from the root, None where there is none: a link or a
    /// folder is none, and nor is one longer than `most`. Of a folder, asked for
    /// with a "/" after it, the names of the files in it, one on each line
    pub fn get(&self, path: &str, most: u64) -> R<Option<Vec<u8>>> {
        let folder = path.strip_suffix('/');
        let Some(e) = self.of.at(self.root, &clean_path(folder.unwrap_or(path))?)? else { return Ok(None) };
        if folder.is_some() {
            if !e.mode.is_tree() {
                return Ok(None);
            }
            let files = self.of.entries(e.id)?.into_iter().filter(|e| kind_of(e.mode) == "file" && !e.name.contains('\n'));
            let names = files.map(|e| e.name).collect::<Vec<_>>().join("\n");
            return Ok(Some(names.into_bytes()).filter(|n| n.len() as u64 <= most));
        }
        let short = || self.of.size(e.id).is_some_and(|n| n <= most);
        if kind_of(e.mode) != "file" || !short() { Ok(None) } else { self.of.bytes(e.id).map(Some) }
    }
}

fn id_of(s: &str) -> R<ObjectId> {
    if !hex_ok(s) {
        return Err(Error::Bad("a commit id".into()));
    }
    ObjectId::from_hex(s.as_bytes()).map_err(|e| Error::Bad(e.to_string()))
}

impl Repo {
    pub fn open(path: &Path) -> R<Repo> {
        Ok(Repo {
            r: gix::open(path).map_err(failed)?,
        })
    }

    // A ref as a page names it (a branch, a tag or a commit id), or the
    // default branch: the name to show and the commit
    pub fn resolve(&self, reference: Option<&str>, default_branch: &str) -> R<(String, ObjectId)> {
        let name = reference.filter(|r| !r.is_empty()).unwrap_or(default_branch);
        if hex_ok(name) {
            let id = ObjectId::from_hex(name.as_bytes()).map_err(|e| Error::Bad(e.to_string()))?;
            let c = self.peel(id)?;
            if !self.reachable(c)? {
                return Err(Error::NotFound("no such commit".into()));
            }
            return Ok((name.to_string(), c));
        }
        if !ref_name_ok(name) {
            return Err(Error::Bad("not a branch, tag or commit".into()));
        }
        for full in [format!("refs/heads/{name}"), format!("refs/tags/{name}")] {
            if let Ok(id) = self.r.rev_parse_single(full.as_str()) {
                return Ok((name.to_string(), self.peel(id.detach())?));
            }
        }
        Err(Error::NotFound(format!("no branch or tag {name}")))
    }

    // Whether a branch or tag reaches this commit: an id alone shows only
    // what is served, never what a force-push left behind
    pub fn reachable(&self, commit: ObjectId) -> R<bool> {
        let mut stack: Vec<ObjectId> = Vec::new();
        for p in ["refs/heads/", "refs/tags/"] {
            stack.extend(self.refs(p)?.into_iter().map(|(_, c)| c));
        }
        let mut seen = HashSet::new();
        while let Some(c) = stack.pop() {
            if c == commit {
                return Ok(true);
            }
            if !seen.insert(c) || seen.len() > MOST_WALK {
                continue;
            }
            if let Ok((_, ps)) = self.parents(c) {
                stack.extend(ps);
            }
        }
        Ok(false)
    }

    fn peel(&self, id: ObjectId) -> R<ObjectId> {
        let o = self
            .r
            .find_object(id)
            .map_err(|_| Error::NotFound("no such commit".into()))?;
        let c = o
            .peel_to_commit()
            .map_err(|_| Error::NotFound("not a commit".into()))?;
        Ok(c.id)
    }

    // the refs under a prefix ("refs/heads/", "refs/tags/"), name and commit
    pub fn refs(&self, prefix: &str) -> R<Vec<(String, ObjectId)>> {
        let mut out = Vec::new();
        let platform = self.r.references().map_err(failed)?;
        for r in platform.all().map_err(failed)? {
            let Ok(mut r) = r else { continue };
            let name = r.name().as_bstr().to_string();
            if !name.starts_with(prefix) {
                continue;
            }
            if let Ok(id) = r.peel_to_id() {
                if let Ok(c) = self.peel(id.detach()) {
                    out.push((name[prefix.len()..].to_string(), c));
                }
            }
        }
        out.sort();
        Ok(out)
    }

    pub fn summary(&self, id: ObjectId) -> R<CommitSummary> {
        Ok(self.commit(id)?.summary)
    }

    pub fn commit(&self, id: ObjectId) -> R<Commit> {
        let c = self
            .r
            .find_commit(id)
            .map_err(|_| Error::NotFound("no such commit".into()))?;
        let d = c.decode().map_err(failed)?;
        let person = |s: Result<gix::actor::SignatureRef<'_>, _>| -> Person {
            match s {
                Ok(s) => Person {
                    name: s.name.to_string().trim().to_string(),
                    email: s.email.to_string().trim().to_string(),
                    time: s.seconds(),
                },
                Err(_) => Person {
                    name: String::new(),
                    email: String::new(),
                    time: 0,
                },
            }
        };
        let message = d.message.to_string();
        let summary = message.lines().next().unwrap_or("").trim().to_string();
        Ok(Commit {
            summary: CommitSummary {
                id: id.to_string(),
                summary,
                author: person(d.author()),
                committer: person(d.committer()),
                parents: d.parents().map(|p| p.to_string()).collect(),
            },
            message,
        })
    }

    fn tree_of(&self, commit: ObjectId) -> R<ObjectId> {
        let c = self.r.find_commit(commit).map_err(failed)?;
        let d = c.decode().map_err(failed)?;
        Ok(d.tree())
    }

    fn parents(&self, commit: ObjectId) -> R<(i64, Vec<ObjectId>)> {
        let c = self.r.find_commit(commit).map_err(failed)?;
        let d = c.decode().map_err(failed)?;
        let t = d.committer().map(|s| s.seconds()).unwrap_or(0);
        Ok((t, d.parents().collect()))
    }

    fn entries(&self, tree: ObjectId) -> R<Vec<Ent>> {
        let t = self.r.find_tree(tree).map_err(failed)?;
        let d = t.decode().map_err(failed)?;
        Ok(d
            .entries
            .iter()
            .map(|e| Ent {
                mode: e.mode,
                name: e.filename.to_string(),
                id: e.oid.to_owned(),
            })
            .collect())
    }

    // the entry at a path under a tree; the root as a tree for no path
    fn at(&self, root: ObjectId, parts: &[String]) -> R<Option<Ent>> {
        let mut cur = Ent {
            mode: EntryMode::from(gix::objs::tree::EntryKind::Tree),
            name: String::new(),
            id: root,
        };
        for p in parts {
            if !cur.mode.is_tree() {
                return Ok(None);
            }
            match self.entries(cur.id)?.into_iter().find(|e| &e.name == p) {
                Some(e) => cur = e,
                None => return Ok(None),
            }
        }
        Ok(Some(cur))
    }

    fn size(&self, id: ObjectId) -> Option<u64> {
        self.r.find_header(id).ok().map(|h| h.size())
    }

    fn bytes(&self, id: ObjectId) -> R<Vec<u8>> {
        Ok(self.r.find_object(id).map_err(failed)?.detach().data)
    }

    pub fn tree(&self, reference: Option<&str>, default_branch: &str, path: &str) -> R<Tree> {
        let (name, commit) = self.resolve(reference, default_branch)?;
        let parts = clean_path(path)?;
        let root = self.tree_of(commit)?;
        let e = self
            .at(root, &parts)?
            .ok_or_else(|| Error::NotFound(format!("no {path} here")))?;
        if !e.mode.is_tree() {
            return Err(Error::Bad(format!("{path} is a file")));
        }
        let base = parts.join("/");
        let mut entries: Vec<TreeEntry> = self
            .entries(e.id)?
            .into_iter()
            .map(|x| {
                let kind = kind_of(x.mode);
                TreeEntry {
                    path: if base.is_empty() { x.name.clone() } else { format!("{base}/{}", x.name) },
                    size: if kind == "file" { self.size(x.id) } else { None },
                    mode: format!("{:06o}", x.mode.value()),
                    id: x.id.to_string(),
                    name: x.name,
                    kind,
                }
            })
            .collect();
        entries.sort_by(|a, b| (a.kind != "dir", &a.name).cmp(&(b.kind != "dir", &b.name)));
        Ok(Tree {
            reference: name,
            commit: commit.to_string(),
            path: base,
            entries,
        })
    }

    // the files of one commit, found once, for reading several of them
    pub fn beside(&self, reference: Option<&str>, default_branch: &str) -> R<Files<'_>> {
        let (_, commit) = self.resolve(reference, default_branch)?;
        Ok(Files { of: self, root: self.tree_of(commit)?, commit: commit.to_string() })
    }

    // a file's bytes, whole (for raw)
    pub fn raw(&self, reference: Option<&str>, default_branch: &str, path: &str) -> R<Vec<u8>> {
        self.raw_within(reference, default_branch, path, u64::MAX)
    }

    // the same for a file of at most `most` bytes
    pub fn raw_within(&self, reference: Option<&str>, default_branch: &str, path: &str, most: u64) -> R<Vec<u8>> {
        let (_, commit) = self.resolve(reference, default_branch)?;
        let e = self
            .at(self.tree_of(commit)?, &clean_path(path)?)?
            .filter(|e| !e.mode.is_tree() && !e.mode.is_commit())
            .ok_or_else(|| Error::NotFound(format!("no file {path} here")))?;
        if self.size(e.id).is_none_or(|n| n > most) {
            return Err(Error::Bad("too big for this".into()));
        }
        self.bytes(e.id)
    }

    pub fn blob(&self, reference: Option<&str>, default_branch: &str, path: &str) -> R<Blob> {
        let (name, commit) = self.resolve(reference, default_branch)?;
        let parts = clean_path(path)?;
        let e = self
            .at(self.tree_of(commit)?, &parts)?
            .filter(|e| !e.mode.is_tree() && !e.mode.is_commit())
            .ok_or_else(|| Error::NotFound(format!("no file {path} here")))?;
        let bytes = self.bytes(e.id)?;
        let path = parts.join("/");
        let text = as_text(&bytes);
        let truncated = text.is_some() && bytes.len() > MOST_TEXT;
        Ok(Blob {
            reference: name,
            commit: commit.to_string(),
            id: e.id.to_string(),
            size: bytes.len() as u64,
            binary: text.is_none(),
            truncated,
            text: text.map(|t| {
                let mut end = t.len().min(MOST_TEXT);
                while !t.is_char_boundary(end) {
                    end -= 1;
                }
                t[..end].to_string()
            }),
            language: language(&path),
            path,
        })
    }

    pub fn readme(&self, reference: Option<&str>, default_branch: &str) -> R<Option<Blob>> {
        let (_, commit) = self.resolve(reference, default_branch)?;
        let root = self.entries(self.tree_of(commit)?)?;
        let order = ["readme.md", "readme.markdown", "readme", "readme.txt", "readme.rst", "readme.org"];
        for want in order {
            if let Some(e) = root.iter().find(|e| e.name.to_ascii_lowercase() == want && e.mode.is_blob()) {
                return self.blob(reference, default_branch, &e.name).map(Some);
            }
        }
        Ok(None)
    }

    // History from a ref, newest first by committer time, as git log shows
    // it; with a path, the commits that changed it from their first parent
    pub fn commits(
        &self,
        reference: Option<&str>,
        default_branch: &str,
        path: &str,
        limit: Option<usize>,
        after: Option<&str>,
    ) -> R<CommitList> {
        let (_, start) = self.resolve(reference, default_branch)?;
        let parts = clean_path(path)?;
        let limit = limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MOST_LIMIT);
        let after = match after.filter(|a| !a.is_empty()) {
            Some(a) if hex_ok(a) => Some(ObjectId::from_hex(a.as_bytes()).map_err(|e| Error::Bad(e.to_string()))?),
            Some(_) => return Err(Error::Bad("after is a commit id".into())),
            None => None,
        };
        let mut heap = BinaryHeap::new();
        let mut seen = HashSet::new();
        let (t, _) = self.parents(start)?;
        heap.push((t, start));
        seen.insert(start);
        let mut passed = after.is_none();
        let mut out = Vec::new();
        let mut walked = 0;
        while let Some((_, id)) = heap.pop() {
            walked += 1;
            if walked > MOST_WALK {
                break;
            }
            let (_, parents) = self.parents(id)?;
            for p in &parents {
                if seen.insert(*p) {
                    if let Ok((t, _)) = self.parents(*p) {
                        heap.push((t, *p));
                    }
                }
            }
            if !passed {
                passed = Some(id) == after;
                continue;
            }
            if !parts.is_empty() {
                let here = self.at(self.tree_of(id)?, &parts)?.map(|e| e.id);
                let before = match parents.first() {
                    Some(p) => self.at(self.tree_of(*p)?, &parts)?.map(|e| e.id),
                    None => None,
                };
                if here == before {
                    continue;
                }
            }
            if out.len() == limit {
                let next = out.last().map(|c: &CommitSummary| c.id.clone());
                return Ok(CommitList { commits: out, next });
            }
            out.push(self.summary(id)?);
        }
        Ok(CommitList {
            commits: out,
            next: None,
        })
    }

    pub fn commit_diff(&self, id: &str) -> R<CommitDiff> {
        if !hex_ok(id) {
            return Err(Error::Bad("a commit id".into()));
        }
        let id = ObjectId::from_hex(id.as_bytes()).map_err(|e| Error::Bad(e.to_string()))?;
        if !self.reachable(id)? {
            return Err(Error::NotFound("no such commit".into()));
        }
        let commit = self.commit(id)?;
        let (_, parents) = self.parents(id)?;
        let (files, truncated) = self.changes(parents.first().copied(), id)?;
        Ok(CommitDiff { commit, files, truncated })
    }

    // what a pull request changes: from where it left its base to its head,
    // which a branch or tag must reach (as for one commit)
    pub fn diff_between(&self, from: &str, to: &str) -> R<(Vec<FileDiff>, bool)> {
        if !self.reachable(id_of(to)?)? || !self.reachable(id_of(from)?)? {
            return Err(Error::NotFound("no such commit".into()));
        }
        self.between(from, to)
    }

    /// The same in a member's own copy, where a commit no branch reaches any
    /// more (a merged pull request's) is theirs to read. Never for a visitor
    pub fn between(&self, from: &str, to: &str) -> R<(Vec<FileDiff>, bool)> {
        self.changes(Some(id_of(from)?), id_of(to)?)
    }

    // the files that differ between two commits, renames found; and whether
    // there were more than are shown
    fn changes(&self, from: Option<ObjectId>, to: ObjectId) -> R<(Vec<FileDiff>, bool)> {
        let old = from.map(|p| self.tree_of(p)).transpose()?;
        let mut changes = Vec::new();
        self.diff_trees(old, Some(self.tree_of(to)?), "", &mut changes)?;
        // a file deleted and one added with the same bytes: a rename
        let mut renamed = Vec::new();
        let mut i = 0;
        while i < changes.len() {
            if changes[i].old.is_none() {
                let nid = changes[i].new.as_ref().map(|e| e.id);
                if let Some(j) = changes
                    .iter()
                    .position(|c| c.new.is_none() && c.old.as_ref().map(|e| e.id) == nid)
                {
                    let gone = changes.remove(j);
                    if j < i {
                        i -= 1;
                    }
                    let mut add = changes.remove(i);
                    add.old_path = Some(gone.path.clone());
                    add.old = gone.old;
                    renamed.push(add);
                    continue;
                }
            }
            i += 1;
        }
        changes.extend(renamed);
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        let truncated = changes.len() > MOST_FILES;
        changes.truncate(MOST_FILES);
        let mut files = Vec::new();
        for c in changes {
            files.push(self.file_diff(c)?);
        }
        Ok((files, truncated))
    }

    fn diff_trees(&self, a: Option<ObjectId>, b: Option<ObjectId>, prefix: &str, out: &mut Vec<Change>) -> R<()> {
        let list = |t: Option<ObjectId>| -> R<BTreeMap<String, Ent>> {
            Ok(match t {
                Some(t) => self.entries(t)?.into_iter().map(|e| (e.name.clone(), e)).collect(),
                None => BTreeMap::new(),
            })
        };
        let (old, new) = (list(a)?, list(b)?);
        let names: std::collections::BTreeSet<&String> = old.keys().chain(new.keys()).collect();
        for n in names {
            let path = if prefix.is_empty() { n.clone() } else { format!("{prefix}/{n}") };
            let (o, w) = (old.get(n), new.get(n));
            if let (Some(o), Some(w)) = (o, w) {
                if o.id == w.id && o.mode == w.mode {
                    continue;
                }
            }
            let ot = o.filter(|e| e.mode.is_tree()).map(|e| e.id);
            let wt = w.filter(|e| e.mode.is_tree()).map(|e| e.id);
            if ot.is_some() || wt.is_some() {
                self.diff_trees(ot, wt, &path, out)?;
            }
            let of = o.filter(|e| !e.mode.is_tree()).cloned();
            let wf = w.filter(|e| !e.mode.is_tree()).cloned();
            if of.is_some() || wf.is_some() {
                out.push(Change {
                    path,
                    old_path: None,
                    old: of,
                    new: wf,
                });
            }
        }
        Ok(())
    }

    fn content(&self, e: &Option<Ent>) -> R<Option<Vec<u8>>> {
        match e {
            Some(e) if !e.mode.is_commit() => Ok(Some(self.bytes(e.id)?)),
            _ => Ok(None),
        }
    }

    fn file_diff(&self, c: Change) -> R<FileDiff> {
        let status = match (&c.old, &c.new, &c.old_path) {
            (_, _, Some(_)) => "renamed",
            (None, Some(_), _) => "added",
            (Some(_), None, _) => "deleted",
            _ => "modified",
        };
        let (ob, nb) = (self.content(&c.old)?, self.content(&c.new)?);
        let empty: Vec<u8> = Vec::new();
        let (ot, nt) = (
            as_text(ob.as_ref().unwrap_or(&empty)),
            as_text(nb.as_ref().unwrap_or(&empty)),
        );
        let mut d = FileDiff {
            path: c.path,
            old_path: c.old_path,
            status,
            additions: 0,
            deletions: 0,
            binary: false,
            truncated: false,
            hunks: vec![],
        };
        let big = ob.as_ref().map_or(0, |b| b.len()) > MOST_TEXT || nb.as_ref().map_or(0, |b| b.len()) > MOST_TEXT;
        match (ot, nt) {
            (Some(o), Some(n)) if !big => {
                let (hunks, adds, dels, cut) = unified(o, n);
                d.hunks = hunks;
                d.additions = adds;
                d.deletions = dels;
                d.truncated = cut;
            }
            (Some(_), Some(_)) => d.truncated = true,
            _ => d.binary = true,
        }
        Ok(d)
    }

    // every file at a commit: path, id, size; for the search index
    pub fn files(&self, commit: ObjectId, most: usize) -> R<Vec<(String, ObjectId, u64)>> {
        let mut out = Vec::new();
        let mut stack = vec![(String::new(), self.tree_of(commit)?)];
        while let Some((base, t)) = stack.pop() {
            for e in self.entries(t)? {
                let path = if base.is_empty() { e.name.clone() } else { format!("{base}/{}", e.name) };
                if e.mode.is_tree() {
                    stack.push((path, e.id));
                } else if e.mode.is_blob() {
                    if out.len() >= most {
                        return Ok(out);
                    }
                    out.push((path, e.id, self.size(e.id).unwrap_or(0)));
                }
            }
        }
        Ok(out)
    }

    // commits the history of `commit` holds (at most MOST_WALK counted)
    pub fn commit_count(&self, commit: ObjectId) -> R<usize> {
        let mut seen = HashSet::new();
        let mut stack = vec![commit];
        while let Some(c) = stack.pop() {
            if seen.len() >= MOST_WALK {
                break;
            }
            if seen.insert(c) {
                stack.extend(self.parents(c)?.1);
            }
        }
        Ok(seen.len())
    }

    pub fn about(&self, reference: Option<&str>, default_branch: &str) -> R<About> {
        let (_, start) = self.resolve(reference, default_branch)?;
        Ok(self.count(start, None, MOST_WALK)?.about())
    }

    /// Counts the history of `tip`, newest commits first and at most `most`.
    /// With `before`, a count of a commit `tip` descends from, only the
    /// commits since are read; after a rewrite it counts anew
    pub fn count(&self, tip: ObjectId, before: Option<Counted>, most: usize) -> R<Counted> {
        let older = before.filter(|b| !b.cut && ObjectId::from_hex(b.tip.as_bytes()).is_ok());
        if let Some(mut c) = older {
            let was = ObjectId::from_hex(c.tip.as_bytes()).map_err(|e| Error::Bad(e.to_string()))?;
            if self.walk(tip, Some(was), &mut c, most)? {
                return self.counted(tip, c);
            }
        }
        let mut c = Counted::default();
        self.walk(tip, None, &mut c, most)?;
        self.counted(tip, c)
    }

    fn counted(&self, tip: ObjectId, mut c: Counted) -> R<Counted> {
        let mut bytes: BTreeMap<&'static str, u64> = BTreeMap::new();
        for (path, _, size) in self.files(tip, 100_000)? {
            if let Some(name) = language(&path).filter(|l| !PROSE.contains(l)) {
                *bytes.entry(name).or_default() += size;
            }
        }
        c.languages = bytes.into_iter().filter(|(_, b)| *b > 0).map(|(name, bytes)| (name.to_string(), bytes)).collect();
        c.languages.sort_by_key(|l| std::cmp::Reverse(l.1));
        c.tip = tip.to_string();
        Ok(c)
    }

    /// Who wrote the history of `commit`, most commits first: one person per
    /// address, under the name they used last. The address is not said
    pub fn contributors(&self, commit: ObjectId) -> R<Vec<Contributor>> {
        Ok(self.count(commit, None, MOST_WALK)?.about().contributors)
    }

    // Adds to `c` the commits of `tip` it has not seen. False when `was`, the
    // commit it counted last, turns out not to be one of them: a rewrite
    fn walk(&self, tip: ObjectId, was: Option<ObjectId>, c: &mut Counted, most: usize) -> R<bool> {
        let mut found = was.is_none_or(|w| w == tip);
        let (mut queued, mut next) = (HashSet::new(), BinaryHeap::new());
        if !c.seen.contains(&tip.to_string()) {
            queued.insert(tip);
            next.push((self.parents(tip)?.0, tip));
        }
        while let Some((_, id)) = next.pop() {
            if c.seen.len() >= most {
                c.cut = true;
                break;
            }
            let (author, parents) = (self.summary(id)?.author, self.parents(id)?.1);
            // a merge is read through and counts for no one, as on GitHub
            if parents.len() < 2 {
                let at = c.by.entry(author.email.trim().to_lowercase()).or_insert((i64::MIN, String::new(), 0));
                if author.time > at.0 {
                    (at.0, at.1) = (author.time, author.name.trim().to_string());
                }
                at.2 += 1;
                *c.days.entry(author.time.div_euclid(86_400)).or_default() += 1;
            }
            c.seen.insert(id.to_string());
            for p in parents {
                found |= was == Some(p);
                if !c.seen.contains(&p.to_string()) && queued.insert(p) {
                    next.push((self.parents(p)?.0, p));
                }
            }
        }
        Ok(found)
    }

    // every file at a ref, for "Go to file"
    pub fn paths(&self, reference: Option<&str>, default_branch: &str) -> R<Vec<String>> {
        let (_, commit) = self.resolve(reference, default_branch)?;
        let mut p: Vec<String> = self.files(commit, 100_000)?.into_iter().map(|(p, _, _)| p).collect();
        p.sort();
        Ok(p)
    }

    /// The files' paths as far as their folders' lists are here (a first copy
    /// being made), and whether some are not
    pub fn paths_here(&self, reference: Option<&str>, default_branch: &str) -> R<(Vec<String>, bool)> {
        let (_, commit) = self.resolve(reference, default_branch)?;
        let (mut out, mut lacks) = (Vec::new(), false);
        let mut stack = vec![(String::new(), self.entries(self.tree_of(commit)?)?)];
        while let Some((base, entries)) = stack.pop() {
            for e in entries {
                let path = if base.is_empty() { e.name } else { format!("{base}/{}", e.name) };
                if e.mode.is_tree() {
                    match self.entries(e.id) {
                        Ok(within) => stack.push((path, within)),
                        Err(_) => lacks = true,
                    }
                } else if e.mode.is_blob() && out.len() < 100_000 {
                    out.push(path);
                }
            }
        }
        out.sort();
        Ok((out, lacks))
    }

    // For each entry of the tree at `path`, the last commit that changed
    // it: newest first by committer time, as history is shown
    pub fn last(&self, reference: Option<&str>, default_branch: &str, path: &str) -> R<BTreeMap<String, CommitSummary>> {
        let (_, start) = self.resolve(reference, default_branch)?;
        let parts = clean_path(path)?;
        let here = self
            .at(self.tree_of(start)?, &parts)?
            .filter(|e| e.mode.is_tree())
            .ok_or_else(|| Error::NotFound(format!("no folder {path} here")))?;
        let mut left: BTreeMap<String, ObjectId> = self.entries(here.id)?.into_iter().map(|e| (e.name, e.id)).collect();
        let mut out = BTreeMap::new();
        let mut heap = BinaryHeap::new();
        let mut seen = HashSet::new();
        heap.push((self.parents(start)?.0, start));
        seen.insert(start);
        let mut walked = 0;
        while let Some((_, id)) = heap.pop() {
            walked += 1;
            if left.is_empty() || walked > MOST_WALK {
                break;
            }
            let (_, parents) = self.parents(id)?;
            for p in &parents {
                if seen.insert(*p) {
                    if let Ok((t, _)) = self.parents(*p) {
                        heap.push((t, *p));
                    }
                }
            }
            let mine = self.at(self.tree_of(id)?, &parts)?.filter(|e| e.mode.is_tree()).map(|e| e.id);
            let theirs = match parents.first() {
                Some(p) => self.at(self.tree_of(*p)?, &parts)?.filter(|e| e.mode.is_tree()).map(|e| e.id),
                None => None,
            };
            if mine == theirs {
                continue;
            }
            let ids = |t: Option<ObjectId>| -> R<BTreeMap<String, ObjectId>> {
                Ok(match t {
                    Some(t) => self.entries(t)?.into_iter().map(|e| (e.name, e.id)).collect(),
                    None => BTreeMap::new(),
                })
            };
            let (now, before) = (ids(mine)?, ids(theirs)?);
            let changed: Vec<String> = left
                .keys()
                .filter(|n| now.get(*n) != before.get(*n) && now.get(*n) == left.get(*n))
                .cloned()
                .collect();
            if changed.is_empty() {
                continue;
            }
            let s = self.summary(id)?;
            for n in changed {
                left.remove(&n);
                out.insert(n, s.clone());
            }
        }
        Ok(out)
    }

    pub fn object(&self, id: ObjectId) -> R<Vec<u8>> {
        self.bytes(id)
    }

    pub fn path_id(&self, commit: ObjectId, path: &str) -> R<Option<ObjectId>> {
        Ok(self.at(self.tree_of(commit)?, &clean_path(path)?)?.map(|e| e.id))
    }
}

struct Change {
    path: String,
    old_path: Option<String>,
    old: Option<Ent>,
    new: Option<Ent>,
}

// a line diff, git's histogram with its slider heuristics, as unified hunks
// with three lines around each change; (hunks, added, deleted, cut short)
pub fn unified(old: &str, new: &str) -> (Vec<Hunk>, u32, u32, bool) {
    use gix::diff::blob::{diff_with_slider_heuristics, Algorithm, InternedInput};
    let input = InternedInput::new(old, new);
    let diff = diff_with_slider_heuristics(Algorithm::Histogram, &input);
    let ol: Vec<&str> = old.split_inclusive('\n').collect();
    let nl: Vec<&str> = new.split_inclusive('\n').collect();
    let hunks: Vec<_> = diff.hunks().collect();
    let (mut adds, mut dels) = (0u32, 0u32);
    let mut out: Vec<Hunk> = Vec::new();
    let mut shown = 0usize;
    let mut cut = false;
    let mut g = 0;
    let strip = |s: &str| s.strip_suffix('\n').map(|s| s.strip_suffix('\r').unwrap_or(s)).unwrap_or(s).to_string();
    while g < hunks.len() {
        let mut end = g;
        while end + 1 < hunks.len() && hunks[end + 1].before.start - hunks[end].before.end <= 2 * CONTEXT {
            end += 1;
        }
        let first = &hunks[g];
        let last = &hunks[end];
        let lead = first.before.start.min(CONTEXT).min(first.after.start);
        let (mut o, mut n) = (first.before.start - lead, first.after.start - lead);
        let (os, ns) = (o, n);
        let trail = (ol.len() as u32 - last.before.end).min(CONTEXT).min(nl.len() as u32 - last.after.end);
        let mut lines = Vec::new();
        for h in &hunks[g..=end] {
            while o < h.before.start {
                lines.push(Line { kind: "context", old: Some(o + 1), new: Some(n + 1), text: strip(ol[o as usize]) });
                o += 1;
                n += 1;
            }
            for k in h.before.clone() {
                lines.push(Line { kind: "del", old: Some(k + 1), new: None, text: strip(ol[k as usize]) });
                dels += 1;
            }
            for k in h.after.clone() {
                lines.push(Line { kind: "add", old: None, new: Some(k + 1), text: strip(nl[k as usize]) });
                adds += 1;
            }
            o = h.before.end;
            n = h.after.end;
        }
        for _ in 0..trail {
            lines.push(Line { kind: "context", old: Some(o + 1), new: Some(n + 1), text: strip(ol[o as usize]) });
            o += 1;
            n += 1;
        }
        let header = format!("@@ -{},{} +{},{} @@", os + 1, o - os, ns + 1, n - ns);
        if shown + lines.len() > MOST_LINES {
            cut = true;
        } else {
            shown += lines.len();
            out.push(Hunk { header, lines });
        }
        g = end + 1;
    }
    (out, adds, dels, cut)
}
