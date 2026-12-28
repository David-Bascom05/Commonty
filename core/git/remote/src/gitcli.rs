// Git itself, run as the git command: packs are made and taken in by git,
// never by code of ours. Every call runs in the repository git started the
// helper for (GIT_DIR is in the environment), or in `dir` when given.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Default)]
pub struct Git {
    // a repository to run in; None for the one in the environment
    pub dir: Option<PathBuf>,
}

/// An imported pack and only the keep created by this import. Temporary
/// keeps are released on errors; the remote helper transfers one to Git.
pub struct KeptPack {
    pub id: String,
    pub keep: Option<PathBuf>,
}

impl Drop for KeptPack {
    fn drop(&mut self) {
        if let Some(path) = &self.keep {
            let _ = std::fs::remove_file(path);
        }
    }
}

struct ScratchPack(PathBuf);
impl Drop for ScratchPack {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Git {
    pub fn at(dir: &Path) -> Git {
        Git {
            dir: Some(dir.to_path_buf()),
        }
    }

    pub fn cmd(&self) -> Command {
        let mut c = Command::new("git");
        if let Some(d) = &self.dir {
            // that repository alone: nothing of one git ran this in
            for v in [
                "GIT_DIR",
                "GIT_WORK_TREE",
                "GIT_INDEX_FILE",
                "GIT_OBJECT_DIRECTORY",
                "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                "GIT_COMMON_DIR",
                "GIT_NAMESPACE",
            ] {
                c.env_remove(v);
            }
            c.arg("--git-dir").arg(d);
        }
        // never ask anyone anything
        c.env("GIT_TERMINAL_PROMPT", "0");
        c
    }

    pub(crate) fn lines(&self, args: &[&str]) -> Result<Vec<String>, String> {
        Ok(self.out(args)?.lines().map(str::to_string).collect())
    }

    fn out(&self, args: &[&str]) -> Result<String, String> {
        let o = self
            .cmd()
            .args(args)
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if !o.status.success() {
            return Err(format!(
                "git {}: {}",
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&o.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    }

    pub fn rev_parse(&self, spec: &str) -> Result<String, String> {
        self.out(&["rev-parse", "--verify", "--end-of-options", spec])
    }

    pub fn has(&self, oid: &str) -> bool {
        self.cmd()
            .args(["cat-file", "-e", oid])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    pub fn kind(&self, oid: &str) -> Option<String> {
        self.out(&["cat-file", "-t", oid]).ok()
    }

    // whether `a` is in `b`'s history (or is b)
    pub fn is_ancestor(&self, a: &str, b: &str) -> Result<bool, String> {
        let s = self
            .cmd()
            .args(["merge-base", "--is-ancestor", a, b])
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("git: {e}"))?;
        match s.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(format!("git merge-base could not compare {a} and {b}")),
        }
    }

    // the commits `old` reaches and `new` does not (all of them, with no new)
    pub fn count(&self, old: &str, new: Option<&str>) -> Result<u64, String> {
        let mut args = vec!["rev-list", "--count", old];
        if let Some(n) = new {
            args.extend(["--not", n]);
        }
        self.out(&args)?.parse().map_err(|_| "git rev-list counted nothing".to_string())
    }

    // a pack in a file taken into the repository by git, which checks every object
    pub fn index_pack_file(&self, pack: &Path) -> Result<(), String> {
        let f = std::fs::File::open(pack).map_err(|e| e.to_string())?;
        let o = self
            .cmd()
            .args(["index-pack", "--stdin", "--fix-thin"])
            .stdin(f)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if !o.status.success() {
            return Err(format!("git index-pack: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        Ok(())
    }

    // Everything `want` reaches and `have` does not, one to a line with its
    // path, in the order a new device can use it while it comes (early.rs):
    // the commits, every folder's list of what is pushed, its small files from
    // the smallest on (the README before them), older folders, then the rest.
    // git's own order is by folder, a large file before the next folder's list
    fn in_order(&self, want: &[String], have: &[String]) -> Result<Vec<u8>, String> {
        let text: String = want.iter().map(|w| format!("{w}\n")).chain(have.iter().map(|h| format!("^{h}\n"))).collect();
        let listed = self.fed(&["rev-list", "--objects", "--stdin"], text.into_bytes())?;
        let mut rank: HashMap<Vec<u8>, (u8, u64)> = HashMap::new();
        for w in want {
            rank.entry(w.clone().into_bytes()).or_insert((0, 0));
            // what is no commit has no folders
            if let Ok(root) = self.fed(&["rev-parse", "--verify", "--quiet", &format!("{w}^{{tree}}")], vec![]) {
                rank.entry(root.trim_ascii().to_vec()).or_insert((1, 0));
                for e in self.fed(&["ls-tree", "-r", "-t", "-l", "-z", w], vec![])?.split(|b| *b == 0) {
                    // <mode> <kind> <id> <size>\t<path>
                    let Some(tab) = e.iter().position(|b| *b == b'\t') else { continue };
                    let mut f = e[..tab].split(|b| *b == b' ').filter(|w| !w.is_empty());
                    let (Some(kind), Some(id)) = (f.nth(1), f.next()) else { continue };
                    let size = f.next().and_then(|n| std::str::from_utf8(n).ok()?.parse().ok()).unwrap_or(0);
                    let readme = e[tab + 1..].get(..6).is_some_and(|n| n.eq_ignore_ascii_case(b"readme"));
                    rank.entry(id.to_vec()).or_insert(if kind == b"tree" { (1, 0) } else { (if readme || size <= 256 << 10 { 2 } else { 4 }, if readme { 0 } else { size + 1 }) });
                }
            }
        }
        let id = |line: &[u8]| line.split(|b| *b == b' ').next().unwrap_or_default().to_vec();
        let lines: Vec<&[u8]> = listed.split(|b| *b == b'\n').filter(|l| !l.is_empty()).collect();
        // of the rest a commit is told by having no path, folders are asked for
        let rest: Vec<Vec<u8>> = lines.iter().filter(|l| l.contains(&b' ')).map(|l| id(l)).filter(|i| !rank.contains_key(i)).collect();
        let kinds = self.fed(&["cat-file", "--batch-check=%(objecttype)"], rest.iter().flat_map(|i| [&i[..], b"\n"].concat()).collect())?;
        for (i, kind) in rest.into_iter().zip(kinds.split(|b| *b == b'\n')) {
            rank.insert(i, if kind == b"blob" { (5, 0) } else { (3, 0) });
        }
        let mut lines: Vec<((u8, u64), &[u8])> = lines.into_iter().map(|l| (rank.get(&id(l)).copied().unwrap_or((0, 0)), l)).collect();
        // among the like, as git had them
        lines.sort_by_key(|(r, _)| *r);
        Ok(lines.into_iter().flat_map(|(_, l)| [l, b"\n"].concat()).collect())
    }

    // what git answers to `input`, written while it is read
    pub(crate) fn fed(&self, args: &[&str], input: Vec<u8>) -> Result<Vec<u8>, String> {
        let mut child = self.cmd().args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("git: {e}"))?;
        let mut to = child.stdin.take().ok_or("git: no input")?;
        let o = std::thread::scope(|s| {
            // one that stops reading says why itself
            s.spawn(move || { let _ = to.write_all(&input); });
            child.wait_with_output()
        })
        .map_err(|e| e.to_string())?;
        if o.status.success() { Ok(o.stdout) } else { Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&o.stderr).trim())) }
    }

    // A pack of what `want` reaches and `have` does not, in memory: whole,
    // never thin, so it opens on its own. With its object count.
    pub fn pack(&self, want: &[String], have: &[String]) -> Result<(Vec<u8>, u32), String> {
        let objects = self.in_order(want, have)?;
        let pack = self.fed(&["pack-objects", "--stdout", "-q", "--delta-base-offset"], objects)?;
        let head = pack.get(..12).ok_or("git pack-objects wrote no pack")?;
        if &head[..4] != b"PACK" {
            return Err("git pack-objects wrote something else".into());
        }
        let n = u32::from_be_bytes([head[8], head[9], head[10], head[11]]);
        Ok((pack, n))
    }

    // a pack taken into the repository by git, which checks every object
    pub fn index_pack(&self, pack: &[u8]) -> Result<(), String> {
        self.index_pack_inner(&mut &pack[..], false).map(|_| ())
    }

    /// Keep a fetched pack until the caller has installed refs. The remote
    /// helper hands the returned file to Git with its `lock` protocol line;
    /// Git removes it after completing the fetch. An existing keep is not ours.
    pub fn index_pack_kept(&self, pack: &[u8]) -> Result<KeptPack, String> {
        self.index_pack_inner(&mut &pack[..], true)
    }

    fn index_pack_inner(&self, pack: &mut dyn Read, keep: bool) -> Result<KeptPack, String> {
        let mut command = self.cmd();
        command.args(["index-pack", "--stdin", "--fix-thin"]);
        if keep {
            command.arg("--keep=Commonty fetch awaiting refs");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("git: {e}"))?;
        let mut i = child.stdin.take().ok_or("git index-pack: no input")?;
        let wrote = std::io::copy(pack, &mut i);
        drop(i);
        let o = child.wait_with_output().map_err(|e| e.to_string())?;
        if !o.status.success() || wrote.is_err() {
            return Err(format!(
                "git index-pack: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ));
        }
        let output = String::from_utf8(o.stdout).map_err(|_| "git index-pack: invalid output")?;
        let (kind, hash) = output.trim().split_once('\t').ok_or("git index-pack: invalid output")?;
        if !matches!(kind, "keep" | "pack") || hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("git index-pack: invalid pack identity".into());
        }
        let keep = if kind == "keep" { Some(self.pack_path(hash, "keep")?) } else { None };
        Ok(KeptPack { id: hash.to_string(), keep })
    }

    fn pack_path(&self, hash: &str, extension: &str) -> Result<PathBuf, String> {
        let path = self.out(&[
            "rev-parse", "--path-format=absolute", "--git-path",
            &format!("objects/pack/pack-{hash}.{extension}"),
        ])?;
        if path.contains(['\n', '\r']) {
            return Err("the repository path cannot be represented in Git's lock protocol".into());
        }
        Ok(PathBuf::from(path))
    }

    /// A persistent cache entry is usable only while its physical pack and
    /// index still exist. Take our own keep before checking or advertising it;
    /// an existing keep belongs to another operation, so refetch conservatively.
    pub fn protect_pack(&self, id: &str) -> Result<Option<KeptPack>, String> {
        if id.len() != 40 || !id.bytes().all(|b| b.is_ascii_hexdigit()) { return Ok(None); }
        let path = self.pack_path(id, "keep")?;
        let mut file = match commonty_agent::server::private_file(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let kept = KeptPack { id: id.to_string(), keep: Some(path) };
        file.write_all(b"Commonty cached fetch awaiting refs\n").map_err(|e| e.to_string())?;
        if self.pack_path(id, "pack")?.is_file() && self.pack_path(id, "idx")?.is_file() {
            Ok(Some(kept))
        } else {
            Ok(None)
        }
    }

    /// Git's fetch helper protocol accepts just one keep. Repack every
    /// incoming object (including objects not reached by the requested refs)
    /// into one pack, through a private file rather than a second large buffer.
    /// Intermediate keeps remain live until the combined pack is protected.
    pub fn combine_packs(&self, packs: &mut [KeptPack], path: &Path) -> Result<KeptPack, String> {
        let output = commonty_agent::server::private_file(path).map_err(|e| e.to_string())?;
        let scratch = ScratchPack(path.to_path_buf());
        let mut child = self.cmd().args(["pack-objects", "--stdout", "--delta-base-offset"])
            .stdin(Stdio::piped()).stdout(output).stderr(Stdio::piped()).spawn()
            .map_err(|e| format!("git pack-objects: {e}"))?;
        let mut input = child.stdin.take().ok_or("git pack-objects: no input")?;
        let feed = (|| {
            for pack in packs.iter() {
                let index = std::fs::File::open(self.pack_path(&pack.id, "idx")?).map_err(|e| e.to_string())?;
                let mut listed = self.cmd().arg("show-index").stdin(index)
                    .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
                let objects = listed.stdout.take().ok_or("git show-index: no output")?;
                let copied = (|| {
                    for line in BufReader::new(objects).lines() {
                        let line = line.map_err(|e| e.to_string())?;
                        let object = line.split_whitespace().nth(1).ok_or("git show-index: missing object")?;
                        if object.len() != 40 || !object.bytes().all(|b| b.is_ascii_hexdigit()) {
                            return Err("git show-index: invalid object".to_string());
                        }
                        writeln!(input, "{object}").map_err(|e| e.to_string())?;
                    }
                    Ok(())
                })();
                if copied.is_err() { let _ = listed.kill(); }
                let listed = listed.wait_with_output().map_err(|e| e.to_string())?;
                copied?;
                if !listed.status.success() {
                    return Err(format!("git show-index: {}", String::from_utf8_lossy(&listed.stderr).trim()));
                }
            }
            Ok::<(), String>(())
        })();
        drop(input);
        if feed.is_err() { let _ = child.kill(); }
        let result = child.wait_with_output().map_err(|e| e.to_string())?;
        feed?;
        if !result.status.success() {
            return Err(format!("git pack-objects: {}", String::from_utf8_lossy(&result.stderr).trim()));
        }
        let mut file = std::fs::File::open(&scratch.0).map_err(|e| e.to_string())?;
        let mut combined = self.index_pack_inner(&mut file, true)?;
        // Repacking identical object sets may reproduce an input pack. Its
        // existing keep belongs to us, so transfer it instead of deleting it.
        if let Some(original) = packs.iter_mut().find(|p| {
            combined.keep.is_none() && p.id == combined.id && p.keep.is_some()
        }) {
            combined.keep = original.keep.take();
        }
        Ok(combined)
    }

    // Every blob `want` brings and `have` lacks: (id, size, path)
    pub fn blobs(&self, want: &[String], have: &[String]) -> Result<Vec<(String, u64, String)>, String> {
        let mut list = self
            .cmd()
            .args(["rev-list", "--objects", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("git: {e}"))?;
        {
            let mut i = list.stdin.take().ok_or("git rev-list: no input")?;
            let mut text = String::new();
            for w in want {
                text.push_str(&format!("{w}\n"));
            }
            for h in have {
                text.push_str(&format!("^{h}\n"));
            }
            i.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        }
        let objects = list.stdout.take().ok_or("git rev-list: no output")?;
        let check = self
            .cmd()
            .args([
                "cat-file",
                "--batch-check=%(objecttype) %(objectname) %(objectsize) %(rest)",
            ])
            .stdin(Stdio::from(objects))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("git: {e}"))?;
        let mut found = Vec::new();
        let out = check.stdout.ok_or("git cat-file: no output")?;
        for line in BufReader::new(out).lines() {
            let line = line.map_err(|e| e.to_string())?;
            let mut p = line.splitn(4, ' ');
            if p.next() != Some("blob") {
                continue;
            }
            let id = p.next().unwrap_or("").to_string();
            let size: u64 = p.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            found.push((id, size, p.next().unwrap_or("").to_string()));
        }
        let ok = list.wait().is_ok_and(|s| s.success());
        if !ok {
            return Err("git rev-list failed".into());
        }
        Ok(found)
    }

    // The files over `most` bytes that `want` brings and `have` lacks: path, size
    pub fn large(&self, want: &[String], have: &[String], most: u64) -> Result<Vec<(String, u64)>, String> {
        Ok(self
            .blobs(want, have)?
            .into_iter()
            .filter(|(_, s, _)| *s > most)
            .map(|(_, s, p)| (p, s))
            .collect())
    }

    // The Git LFS pointers among blobs: (path, oid, size), one per oid
    pub fn pointers(&self, blobs: &[(String, u64, String)]) -> Result<Vec<(String, String, u64)>, String> {
        use commonty_git_core::lfs::{pointer, MOST_POINTER};
        let small: Vec<&(String, u64, String)> = blobs
            .iter()
            .filter(|(_, s, _)| (100..=MOST_POINTER as u64).contains(s))
            .collect();
        if small.is_empty() {
            return Ok(vec![]);
        }
        let mut child = self
            .cmd()
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("git: {e}"))?;
        let mut input = child.stdin.take().ok_or("git cat-file: no input")?;
        let ids: String = small.iter().map(|(id, _, _)| format!("{id}\n")).collect();
        // written while the answers are read, so neither side waits on the other
        let writer = std::thread::spawn(move || input.write_all(ids.as_bytes()));
        let stdout = child.stdout.take().ok_or("git cat-file: no output");
        let read = |stdout: std::process::ChildStdout| -> Result<Vec<(String, String, u64)>, String> {
            let mut out = BufReader::new(stdout);
            let mut found = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for (_, _, path) in &small {
                let mut head = String::new();
                out.read_line(&mut head).map_err(|e| e.to_string())?;
                let size: usize = head
                    .trim_end()
                    .rsplit(' ')
                    .next()
                    .and_then(|s| s.parse().ok())
                    .filter(|s| *s <= MOST_POINTER)
                    .ok_or("git cat-file: an odd answer")?;
                let mut body = vec![0u8; size + 1];
                std::io::Read::read_exact(&mut out, &mut body).map_err(|e| e.to_string())?;
                body.pop();
                if let Some((at, n)) = pointer(&body) {
                    let oid = String::from_utf8_lossy(&body[at..at + 64]).into_owned();
                    if seen.insert(oid.clone()) {
                        found.push((path.clone(), oid, n));
                    }
                }
            }
            Ok(found)
        };
        let r = stdout.map_err(str::to_string).and_then(read);
        // a failed read leaves git and the writer blocked: git is ended first
        if r.is_err() {
            let _ = child.kill();
        }
        let _ = child.wait();
        let _ = writer.join();
        r
    }

    // The bare repository's refs made exactly `want`, by self. Whether a ref
    // went or moved somewhere that does not contain where it was.
    pub fn set_refs(&self, want: &std::collections::BTreeMap<String, String>) -> Result<bool, String> {
        let o = self
            .cmd()
            .args(["for-each-ref", "--format=%(objectname) %(refname)"])
            .output()
            .map_err(|e| e.to_string())?;
        let have: std::collections::BTreeMap<String, String> = String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter_map(|l| l.split_once(' ').map(|(o, r)| (r.to_string(), o.to_string())))
            .collect();
        let mut cmds = String::new();
        let mut dropped = false;
        for (r, oid) in want {
            match have.get(r) {
                Some(old) if old == oid => continue,
                Some(old) => dropped |= !self.is_ancestor(old, oid).unwrap_or(false),
                None => {}
            }
            cmds.push_str(&format!("update {r} {oid}\n"));
        }
        for r in have.keys() {
            if !want.contains_key(r) {
                cmds.push_str(&format!("delete {r}\n"));
                dropped = true;
            }
        }
        if cmds.is_empty() {
            return Ok(false);
        }
        let mut child = self
            .cmd()
            .args(["update-ref", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        child
            .stdin
            .take()
            .ok_or("no input")?
            .write_all(cmds.as_bytes())
            .map_err(|e| e.to_string())?;
        let o = child.wait_with_output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(format!("git update-ref: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        Ok(dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combined_fetch_keeps_every_incoming_object_with_one_lock() {
        let source = tempfile::tempdir().unwrap();
        let from = Git::at(source.path());
        from.out(&["init", "-q", "--bare"]).unwrap();
        let destination = tempfile::tempdir().unwrap();
        let fetched = Git::at(destination.path());
        fetched.out(&["init", "-q", "--bare"]).unwrap();
        let mut ids = Vec::new();
        let mut imported = Vec::new();
        for bytes in [b"first object's bytes".as_slice(), b"second object's different bytes".as_slice()] {
            let mut hash = from.cmd().args(["hash-object", "-w", "--stdin"])
                .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            hash.stdin.take().unwrap().write_all(bytes).unwrap();
            let object = hash.wait_with_output().unwrap();
            assert!(object.status.success());
            let id = String::from_utf8(object.stdout).unwrap().trim().to_string();
            let (pack, _) = from.pack(std::slice::from_ref(&id), &[]).unwrap();
            imported.push(fetched.index_pack_kept(&pack).unwrap());
            ids.push(id);
        }
        let scratch = destination.path().join("incoming.pack");
        let mut combined = fetched.combine_packs(&mut imported, &scratch).unwrap();
        assert!(!scratch.exists());
        drop(imported);
        let keeps = || std::fs::read_dir(destination.path().join("objects/pack")).unwrap()
            .filter_map(Result::ok).filter(|e| e.path().extension().is_some_and(|e| e == "keep")).count();
        assert_eq!(keeps(), 1, "only the one Git can release remains");
        fetched.out(&["gc", "--prune=now"]).unwrap();
        for id in &ids { assert!(fetched.has(id), "every incoming object must survive"); }
        fetched.out(&["update-ref", "refs/tags/fetched", &ids[0]]).unwrap();
        std::fs::remove_file(combined.keep.take().unwrap()).unwrap();
        assert_eq!(keeps(), 0);
        fetched.out(&["gc", "--prune=now"]).unwrap();
        fetched.out(&["fsck", "--full"]).unwrap();
        assert!(fetched.has(&ids[0]));
    }

    #[test]
    fn fetched_pack_survives_gc_until_refs_are_installed() {
        let source = tempfile::tempdir().unwrap();
        let from = Git::at(source.path());
        from.out(&["init", "-q", "--bare"]).unwrap();
        let mut hash = from.cmd().args(["hash-object", "-w", "--stdin"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        hash.stdin.take().unwrap().write_all(b"fetched before its ref exists").unwrap();
        let object = hash.wait_with_output().unwrap();
        assert!(object.status.success());
        let oid = String::from_utf8(object.stdout).unwrap().trim().to_string();
        let (pack, _) = from.pack(std::slice::from_ref(&oid), &[]).unwrap();

        // Control: without a keep, maintenance is allowed to discard it.
        let discarded = tempfile::tempdir().unwrap();
        let unprotected = Git::at(discarded.path());
        unprotected.out(&["init", "-q", "--bare"]).unwrap();
        let cached = unprotected.index_pack_inner(&mut &pack[..], false).unwrap();
        unprotected.out(&["gc", "--prune=now"]).unwrap();
        assert!(!unprotected.has(&oid));
        assert!(unprotected.protect_pack(&cached.id).unwrap().is_none(),
            "a remembered pack removed by GC must be fetched again");

        let destination = tempfile::tempdir().unwrap();
        let fetched = Git::at(destination.path());
        fetched.out(&["init", "-q", "--bare"]).unwrap();
        let mut imported = fetched.index_pack_kept(&pack).unwrap();
        let keep = imported.keep.as_ref().expect("new keep");
        assert!(keep.is_absolute() && keep.is_file());
        // A duplicate import must not claim another fetch's keep for cleanup.
        assert!(fetched.index_pack_kept(&pack).unwrap().keep.is_none());
        assert!(fetched.protect_pack(&imported.id).unwrap().is_none(),
            "another operation's keep cannot be claimed by this cache");
        fetched.out(&["gc", "--prune=now"]).unwrap();
        assert!(fetched.has(&oid), "unreferenced fetch data must survive maintenance");
        fetched.out(&["update-ref", "refs/tags/fetched", &oid]).unwrap();
        std::fs::remove_file(imported.keep.take().unwrap()).unwrap();
        fetched.out(&["gc", "--prune=now"]).unwrap();
        fetched.out(&["fsck", "--full"]).unwrap();
        assert!(fetched.has(&oid), "the ref retains the object after the keep is released");
    }
}
