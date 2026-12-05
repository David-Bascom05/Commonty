//! Reading one repository on this device, a bare git repository, by asking
//! git itself (as `git-remote-commonty` does: git is never reimplemented),
//! into the shapes of docs/design/git.md's API. Every name, ref and path is
//! checked (core's git.rs) before it is handed to git, after
//! `--end-of-options` or `--` where git takes them
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Text shown up to this many bytes (git.md, Blob)
pub const MOST_TEXT: u64 = 1 << 20;
/// A commit's diff: at most this many files, and lines each (git.md, CommitDiff)
pub const MOST_FILES: usize = 300;
pub const MOST_LINES: usize = 3000;

// the fields of a commit, NUL apart, as `log` and `for-each-ref` write them
const SUMMARY: &str = "%H%x00%s%x00%an%x00%ae%x00%at%x00%cn%x00%ce%x00%ct%x00%P";

pub struct Repo {
    pub dir: PathBuf,
}

/// git, for one repository
pub fn git_at(dir: &Path) -> Command {
    let mut c = git();
    c.arg("--git-dir").arg(dir);
    c
}

/// git, asking nothing of anyone and reading no configuration but a
/// repository's own
pub fn git() -> Command {
    let mut c = Command::new("git");
    c.args(["-c", "core.quotepath=off", "-c", "color.ui=never", "-c", "log.showSignature=false"]);
    c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", null_file());
    // a path is a path, never pathspec magic
    c.env("GIT_LITERAL_PATHSPECS", "1");
    c.env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE");
    c.stdin(Stdio::null());
    c
}

fn null_file() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

fn not_installed(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        "git is not installed on this computer".into()
    } else {
        format!("git: {e}")
    }
}

impl Repo {
    pub fn at(dir: &Path) -> Repo {
        Repo { dir: dir.to_path_buf() }
    }

    pub fn cmd(&self) -> Command {
        git_at(&self.dir)
    }

    pub fn out(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        let o = self.cmd().args(args).stderr(Stdio::piped()).output().map_err(not_installed)?;
        if !o.status.success() {
            let err = String::from_utf8_lossy(&o.stderr);
            return Err(err.lines().next().unwrap_or("git failed").trim_start_matches("fatal: ").to_string());
        }
        Ok(o.stdout)
    }

    fn text(&self, args: &[&str]) -> Result<String, String> {
        Ok(String::from_utf8_lossy(&self.out(args)?).trim_end().to_string())
    }

    /// The commit a ref names, or the default branch's
    pub fn resolve(&self, at: Option<&str>) -> Result<String, String> {
        let r = match at {
            Some(r) => r.to_string(),
            None => self.default_branch(),
        };
        self.text(&["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{r}^{{commit}}")])
            .ok()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("no branch, tag or commit {r}"))
    }

    pub fn default_branch(&self) -> String {
        self.text(&["symbolic-ref", "--short", "HEAD"]).unwrap_or_else(|_| "main".into())
    }

    /// Branches (or tags), each with its commit
    pub fn refs(&self, under: &str) -> Result<Vec<Value>, String> {
        let fmt = "%(refname:short)%00%(objectname)%00%(subject)%00%(authorname)%00%(authoremail)%00%(authordate:unix)%00%(committername)%00%(committeremail)%00%(committerdate:unix)%00%(parent)%1e";
        let raw = self.out(&["for-each-ref", &format!("--format={fmt}"), under])?;
        Ok(raw
            .split(|b| *b == 0x1e)
            .map(|r| String::from_utf8_lossy(r).trim_matches('\n').to_string())
            .filter(|r| !r.is_empty())
            .filter_map(|r| {
                let (name, rest) = r.split_once('\0')?;
                let commit = summary(rest)?;
                let conflict = name.rsplit_once("-conflict-").filter(|(_, h)| h.len() == 8 && h.bytes().all(|c| c.is_ascii_hexdigit())).map(|(b, _)| b.to_string());
                Some(json!({ "name": name, "commit": commit, "conflictOf": conflict }))
            })
            .collect())
    }

    pub fn count(&self, commit: &str) -> u64 {
        self.text(&["rev-list", "--count", "--end-of-options", commit]).ok().and_then(|s| s.parse().ok()).unwrap_or(0)
    }

    /// The entries of a folder: folders first, then by name
    pub fn tree(&self, at: Option<&str>, path: Option<&str>) -> Result<Value, String> {
        let commit = self.resolve(at)?;
        let mut entries = self.ls(&commit, path, false)?;
        if entries.is_empty() && path.is_some() {
            return Err(format!("no folder {} here", path.unwrap_or_default()));
        }
        entries.sort_by(|a, b| {
            let dir = |v: &Value| v["kind"] != "dir";
            dir(a).cmp(&dir(b)).then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
        });
        Ok(json!({ "ref": at.map(String::from).unwrap_or_else(|| self.default_branch()), "commit": commit, "path": path.unwrap_or(""), "entries": entries }))
    }

    // ls-tree of one folder, or of one path itself (`one`)
    fn ls(&self, commit: &str, path: Option<&str>, one: bool) -> Result<Vec<Value>, String> {
        let mut args = vec!["ls-tree", "-l", "-z", "--end-of-options", commit];
        let spec;
        // no "--" without a path: with literal pathspecs it would list nothing
        if let Some(p) = path {
            spec = if one { p.to_string() } else { format!("{p}/") };
            args.push("--");
            args.push(&spec);
        }
        let raw = self.out(&args)?;
        Ok(raw
            .split(|b| *b == 0)
            .filter(|r| !r.is_empty())
            .filter_map(|r| {
                let r = String::from_utf8_lossy(r);
                let (meta, full) = r.split_once('\t')?;
                let mut m = meta.split_whitespace();
                let (mode, kind, id, size) = (m.next()?, m.next()?, m.next()?, m.next()?);
                let kind = match (kind, mode) {
                    ("tree", _) => "dir",
                    ("commit", _) => "submodule",
                    (_, "120000") => "link",
                    _ => "file",
                };
                let name = full.rsplit('/').next().unwrap_or(full);
                Some(json!({ "name": name, "path": full, "kind": kind, "mode": mode, "id": id, "size": size.parse::<u64>().ok() }))
            })
            .collect())
    }

    /// One file, as text when it is and up to MOST_TEXT
    pub fn blob(&self, at: Option<&str>, path: &str) -> Result<Value, String> {
        let commit = self.resolve(at)?;
        let entry = self.ls(&commit, Some(path), true)?.into_iter().next().ok_or_else(|| format!("no file {path} here"))?;
        if entry["kind"] == "dir" {
            return Err(format!("{path} is a folder"));
        }
        let id = entry["id"].as_str().unwrap_or_default().to_string();
        let size = entry["size"].as_u64().unwrap_or(0);
        let mut child = self.cmd().args(["cat-file", "blob", &id]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(not_installed)?;
        let mut bytes = Vec::new();
        if let Some(o) = child.stdout.take() {
            let _ = o.take(MOST_TEXT).read_to_end(&mut bytes);
        }
        let _ = child.kill();
        let _ = child.wait();
        let truncated = size > MOST_TEXT;
        let binary = bytes.iter().take(8000).any(|b| *b == 0) || (std::str::from_utf8(&bytes).is_err() && !truncated);
        let text = (!binary).then(|| String::from_utf8_lossy(&bytes).into_owned());
        Ok(json!({ "ref": at.map(String::from).unwrap_or_else(|| self.default_branch()), "commit": commit, "path": path, "id": id,
            "size": size, "binary": binary, "truncated": truncated, "text": text, "language": language_of(path) }))
    }

    /// The README at the top, if there is one
    pub fn readme(&self, at: Option<&str>) -> Result<Value, String> {
        let commit = self.resolve(at)?;
        let entries = self.ls(&commit, None, false)?;
        let rank = |n: &str| {
            let l = n.to_ascii_lowercase();
            match l.as_str() {
                "readme.md" => 0,
                "readme.markdown" => 1,
                "readme" => 2,
                "readme.txt" => 3,
                _ if l.starts_with("readme.") => 4,
                _ => 9,
            }
        };
        let best = entries.iter().filter(|e| e["kind"] == "file").map(|e| e["name"].as_str().unwrap_or_default()).min_by_key(|n| rank(n)).filter(|n| rank(n) < 9);
        match best {
            Some(n) => self.blob(Some(&commit), n).map(|mut b| {
                b["ref"] = json!(at.map(String::from).unwrap_or_else(|| self.default_branch()));
                b
            }),
            None => Ok(Value::Null),
        }
    }

    /// History from a ref, newest first, paged by the last id shown
    pub fn commits(&self, at: Option<&str>, path: Option<&str>, limit: usize, after: Option<&str>) -> Result<Value, String> {
        let commit = self.resolve(at)?;
        let fmt = format!("--format={SUMMARY}%x1e");
        let mut args = vec!["log", "-z", &fmt, "--end-of-options", &commit, "--"];
        if let Some(p) = path {
            args.push(p);
        }
        let mut child = self.cmd().args(&args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(not_installed)?;
        let mut out: Vec<Value> = Vec::new();
        let mut started = after.is_none();
        if let Some(o) = child.stdout.take() {
            for rec in BufReader::new(o).split(0x1e) {
                let Ok(rec) = rec else { break };
                // the NUL git puts between commits, never a field's own (a root
                // commit's empty parents end in one)
                let s = String::from_utf8_lossy(&rec).trim_start_matches(['\n', '\0']).to_string();
                let Some(c) = summary(&s) else { continue };
                if !started {
                    let id = c["id"].as_str().unwrap_or_default();
                    started = after.is_some_and(|a| id.starts_with(a));
                    continue;
                }
                out.push(c);
                if out.len() > limit {
                    break;
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        let next = if out.len() > limit {
            out.truncate(limit);
            out.last().map(|c| c["id"].clone())
        } else {
            None
        };
        Ok(json!({ "commits": out, "next": next }))
    }

    /// One commit and what it changed from its first parent
    pub fn commit(&self, id: &str) -> Result<Value, String> {
        let full = self.text(&["rev-parse", "--verify", "--quiet", "--end-of-options", &format!("{id}^{{commit}}")]).ok().filter(|s| !s.is_empty()).ok_or_else(|| format!("no commit {id}"))?;
        let raw = self.out(&["log", "-1", &format!("--format={SUMMARY}%x00%B"), "--end-of-options", &full])?;
        let s = String::from_utf8_lossy(&raw);
        let mut c = summary(&s).ok_or("a commit git did not describe")?;
        let message = s.splitn(10, '\0').nth(9).unwrap_or_default().trim_end().to_string();
        c["message"] = json!(message);
        let parent = c["parents"][0].as_str().map(String::from);
        let base: Vec<String> = match &parent {
            Some(p) => vec![p.clone(), full.clone()],
            None => vec!["--root".into(), full.clone()],
        };
        let mut names = vec!["diff-tree", "-r", "-z", "-M", "--name-status", "--no-commit-id"];
        names.extend(base.iter().map(String::as_str));
        let listed = self.out(&names)?;
        let mut files = Vec::new();
        let mut parts = listed.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).into_owned());
        while let Some(status) = parts.next() {
            let (kind, old, new) = match status.chars().next() {
                Some('R') | Some('C') => {
                    let old = parts.next().unwrap_or_default();
                    (if status.starts_with('R') { "renamed" } else { "added" }, Some(old), parts.next().unwrap_or_default())
                }
                Some('A') => ("added", None, parts.next().unwrap_or_default()),
                Some('D') => ("deleted", None, parts.next().unwrap_or_default()),
                _ => ("modified", None, parts.next().unwrap_or_default()),
            };
            files.push((kind, old, new));
        }
        let truncated = files.len() > MOST_FILES;
        files.truncate(MOST_FILES);
        let mut patch = vec!["diff-tree", "-r", "-p", "-M", "--no-commit-id", "--no-color", "--no-ext-diff", "--unified=3"];
        patch.extend(base.iter().map(String::as_str));
        let raw = self.out(&patch)?;
        let text = String::from_utf8_lossy(&raw);
        let sections = split_patch(&text);
        let files: Vec<Value> = files
            .into_iter()
            .enumerate()
            .map(|(i, (status, old, path))| {
                let section = sections.get(i).map(String::as_str).unwrap_or("");
                file_diff(status, old, path, section)
            })
            .collect();
        Ok(json!({ "commit": c, "files": files, "truncated": truncated }))
    }

    /// The last commit to touch each entry of a folder
    pub fn last(&self, at: Option<&str>, path: Option<&str>) -> Result<Value, String> {
        let commit = self.resolve(at)?;
        let entries = self.ls(&commit, path, false)?;
        let mut out = serde_json::Map::new();
        for e in entries.iter().take(200) {
            let p = e["path"].as_str().unwrap_or_default();
            let raw = self.out(&["log", "-1", &format!("--format={SUMMARY}"), "--end-of-options", &commit, "--", p])?;
            if let Some(c) = summary(&String::from_utf8_lossy(&raw)) {
                out.insert(e["name"].as_str().unwrap_or_default().to_string(), c);
            }
        }
        Ok(Value::Object(out))
    }

    /// Every file's path
    pub fn paths(&self, at: Option<&str>) -> Result<Vec<String>, String> {
        let commit = self.resolve(at)?;
        let raw = self.out(&["ls-tree", "-r", "-z", "--name-only", "--end-of-options", &commit])?;
        Ok(raw.split(|b| *b == 0).filter(|p| !p.is_empty()).take(50_000).map(|p| String::from_utf8_lossy(p).into_owned()).collect())
    }

    /// The main language at a commit, by bytes
    pub fn language(&self, commit: &str) -> Option<String> {
        let raw = self.out(&["ls-tree", "-r", "-l", "-z", "--end-of-options", commit]).ok()?;
        let mut by: std::collections::BTreeMap<&'static str, u64> = Default::default();
        for r in raw.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let r = String::from_utf8_lossy(r);
            let Some((meta, path)) = r.split_once('\t') else { continue };
            let size = meta.split_whitespace().nth(3).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            if let Some(l) = language_of(path) {
                if l != "Markdown" && l != "JSON" {
                    *by.entry(l).or_default() += size;
                }
            }
        }
        by.into_iter().max_by_key(|(_, n)| *n).map(|(l, _)| l.to_string())
    }

    /// Lines with every word of the query (any case), at a commit: up to
    /// three lines a file, `ranges` the words' places in characters
    pub fn grep(&self, commit: &str, words: &[String], path_has: Option<&str>) -> Vec<(String, Vec<Value>)> {
        if words.is_empty() {
            return vec![];
        }
        let mut args: Vec<String> = ["grep", "-n", "-I", "-i", "-F", "-z", "--full-name", "--no-color", "--all-match"].iter().map(|s| s.to_string()).collect();
        for w in words {
            args.push("-e".into());
            args.push(w.clone());
        }
        // a commit id this reader resolved: never an option
        args.push(commit.into());
        let Ok(raw) = self.cmd().args(&args).stderr(Stdio::null()).output() else { return vec![] };
        let mut files: Vec<(String, Vec<Value>)> = Vec::new();
        let lower: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
        for line in raw.stdout.split(|b| *b == b'\n') {
            // <commit>:<path>\0<n>\0<text>
            let mut f = line.splitn(3, |b| *b == 0);
            let (Some(at), Some(n), Some(text)) = (f.next(), f.next(), f.next()) else { continue };
            let at = String::from_utf8_lossy(at);
            let path = at.split_once(':').map(|(_, p)| p.to_string()).unwrap_or_default();
            if path_has.is_some_and(|h| !path.to_lowercase().contains(&h.to_lowercase())) {
                continue;
            }
            let text = String::from_utf8_lossy(text).into_owned();
            let ranges = ranges_of(&text, &lower);
            if ranges.is_empty() {
                continue;
            }
            let number: u64 = String::from_utf8_lossy(n).parse().unwrap_or(0);
            let shown: String = text.chars().take(400).collect();
            let entry = json!({ "number": number, "text": shown, "ranges": ranges });
            match files.last_mut() {
                Some((p, l)) if *p == path => {
                    if l.len() < 3 {
                        l.push(entry)
                    }
                }
                _ => files.push((path, vec![entry])),
            }
            if files.len() > 500 {
                break;
            }
        }
        files
    }
}

// where each word is in a line, in characters
fn ranges_of(text: &str, words: &[String]) -> Vec<[usize; 2]> {
    let chars: Vec<char> = text.chars().collect();
    let low: Vec<char> = text.to_lowercase().chars().collect();
    if low.len() != chars.len() {
        return vec![[0, 0]];
    }
    let mut out = Vec::new();
    for w in words {
        let w: Vec<char> = w.chars().collect();
        if w.is_empty() {
            continue;
        }
        let mut i = 0;
        while i + w.len() <= low.len() {
            if low[i..i + w.len()] == w[..] {
                out.push([i, i + w.len()]);
                i += w.len();
            } else {
                i += 1;
            }
        }
    }
    out.sort();
    out
}

fn summary(s: &str) -> Option<Value> {
    let f: Vec<&str> = s.splitn(10, '\0').collect();
    if f.len() < 9 || f[0].len() < 40 {
        return None;
    }
    let person = |n: &str, e: &str, t: &str| json!({ "name": n, "email": e.trim_matches(|c| c == '<' || c == '>'), "time": t.trim().parse::<u64>().unwrap_or(0) });
    Some(json!({
        "id": f[0], "summary": f[1],
        "author": person(f[2], f[3], f[4]), "committer": person(f[5], f[6], f[7]),
        "parents": f[8].split_whitespace().collect::<Vec<_>>(),
    }))
}

// a patch cut at each file's "diff --git" line
fn split_patch(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            out.push(String::new());
        }
        if let Some(cur) = out.last_mut() {
            cur.push_str(line);
        }
    }
    out
}

fn file_diff(status: &str, old: Option<String>, path: String, section: &str) -> Value {
    let mut hunks: Vec<Value> = Vec::new();
    let (mut adds, mut dels, mut lines) = (0u64, 0u64, 0usize);
    let mut binary = false;
    let mut truncated = false;
    let (mut a, mut b) = (0u64, 0u64);
    let mut in_hunks = false;
    for line in section.lines() {
        if !in_hunks {
            if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
                binary = true;
            }
            if !line.starts_with("@@") {
                continue;
            }
            in_hunks = true;
        }
        if let Some(rest) = line.strip_prefix("@@") {
            let nums: Vec<u64> = rest
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
                .filter_map(|s| s.parse().ok())
                .collect();
            let plus = rest.find('+').unwrap_or(0);
            a = nums.first().copied().unwrap_or(1);
            b = rest[plus..].split(|c: char| !c.is_ascii_digit()).find(|s| !s.is_empty()).and_then(|s| s.parse().ok()).unwrap_or(1);
            hunks.push(json!({ "header": line, "lines": [] }));
            continue;
        }
        let Some(h) = hunks.last_mut() else { continue };
        let (kind, o, n) = match line.as_bytes().first() {
            Some(b'+') => {
                adds += 1;
                b += 1;
                ("add", Value::Null, json!(b - 1))
            }
            Some(b'-') => {
                dels += 1;
                a += 1;
                ("del", json!(a - 1), Value::Null)
            }
            Some(b'\\') => continue,
            _ => {
                a += 1;
                b += 1;
                ("context", json!(a - 1), json!(b - 1))
            }
        };
        lines += 1;
        if lines > MOST_LINES {
            truncated = true;
            continue;
        }
        let text = line.get(1..).unwrap_or("");
        if let Some(l) = h["lines"].as_array_mut() {
            l.push(json!({ "kind": kind, "old": o, "new": n, "text": text }));
        }
    }
    json!({ "path": path, "oldPath": old, "status": status, "additions": adds, "deletions": dels, "binary": binary, "truncated": truncated, "hunks": hunks })
}

/// A language by a file's name
pub fn language_of(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if name == "Makefile" {
        return Some("Makefile");
    }
    if name == "Dockerfile" {
        return Some("Dockerfile");
    }
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "rs" => "Rust",
        "c" | "h" => "C",
        "cc" | "cpp" | "hpp" | "cxx" => "C++",
        "nix" => "Nix",
        "yml" | "yaml" => "YAML",
        "md" | "markdown" => "Markdown",
        "lean" => "Lean",
        "py" => "Python",
        "js" | "mjs" | "cjs" => "JavaScript",
        "ts" | "tsx" => "TypeScript",
        "go" => "Go",
        "sh" | "bash" => "Shell",
        "toml" => "TOML",
        "json" => "JSON",
        "html" => "HTML",
        "css" => "CSS",
        "rb" => "Ruby",
        "java" => "Java",
        "kt" => "Kotlin",
        "swift" => "Swift",
        "hs" => "Haskell",
        "lua" => "Lua",
        "sql" => "SQL",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_becomes_hunks_with_line_numbers() {
        let section = "diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -2,3 +2,3 @@ fn a\n keep\n-old\n+new\n\\ No newline at end of file\n";
        let d = file_diff("modified", None, "x".into(), section);
        assert_eq!(d["additions"], 1);
        assert_eq!(d["deletions"], 1);
        let l = &d["hunks"][0]["lines"];
        assert_eq!(d["hunks"][0]["header"], "@@ -2,3 +2,3 @@ fn a");
        assert_eq!(l[0], json!({ "kind": "context", "old": 2, "new": 2, "text": "keep" }));
        assert_eq!(l[1], json!({ "kind": "del", "old": 3, "new": null, "text": "old" }));
        assert_eq!(l[2], json!({ "kind": "add", "old": null, "new": 3, "text": "new" }));
        assert_eq!(l.as_array().unwrap().len(), 3);
        let bin = file_diff("added", None, "b".into(), "diff --git a/b b/b\nnew file mode 100644\nBinary files /dev/null and b/b differ\n");
        assert_eq!(bin["binary"], true);
        // a line that looks like a header inside a hunk is a line
        let tricky = file_diff("modified", None, "x".into(), "diff --git a/x b/x\n@@ -1 +1 @@\n-Binary files a\n+--- b\n");
        assert_eq!(tricky["binary"], false);
        assert_eq!(tricky["hunks"][0]["lines"][1]["text"], "--- b");
    }

    #[test]
    fn words_are_found_in_characters() {
        assert_eq!(ranges_of("fn Main() { main }", &["main".into()]), vec![[3, 7], [12, 16]]);
        assert_eq!(ranges_of("äb main", &["main".into()]), vec![[3, 7]]);
    }

    #[test]
    fn languages_by_name() {
        assert_eq!(language_of("src/main.rs"), Some("Rust"));
        assert_eq!(language_of("a/Makefile"), Some("Makefile"));
        assert_eq!(language_of("LICENSE"), None);
    }
}
