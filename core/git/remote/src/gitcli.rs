// Git itself, run as the git command: packs are made and taken in by git,
// never by code of ours. Every call runs in the repository git started the
// helper for (GIT_DIR is in the environment), or in `dir` when given.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Default)]
pub struct Git {
    // a repository to run in; None for the one in the environment
    pub dir: Option<PathBuf>,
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

    // A pack of what `want` reaches and `have` does not, in memory: whole,
    // never thin, so it opens on its own. With its object count.
    pub fn pack(&self, want: &[String], have: &[String]) -> Result<(Vec<u8>, u32), String> {
        let mut child = self
            .cmd()
            .args(["pack-objects", "--revs", "--stdout", "-q", "--delta-base-offset"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("git: {e}"))?;
        {
            // git reads every line before it writes the pack
            let mut i = child.stdin.take().ok_or("git pack-objects: no input")?;
            let mut text = String::new();
            for w in want {
                text.push_str(&format!("{w}\n"));
            }
            for h in have {
                text.push_str(&format!("^{h}\n"));
            }
            i.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        }
        let o = child.wait_with_output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(format!(
                "git pack-objects: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ));
        }
        let head = o.stdout.get(..12).ok_or("git pack-objects wrote no pack")?;
        if &head[..4] != b"PACK" {
            return Err("git pack-objects wrote something else".into());
        }
        let n = u32::from_be_bytes([head[8], head[9], head[10], head[11]]);
        Ok((o.stdout, n))
    }

    // a pack taken into the repository by git, which checks every object
    pub fn index_pack(&self, pack: &[u8]) -> Result<(), String> {
        self.index_pack_inner(pack, false).map(|_| ())
    }

    /// Keep a fetched pack until the caller has installed refs. The remote
    /// helper hands the returned file to Git with its `lock` protocol line;
    /// Git removes it after completing the fetch. An existing keep is not ours.
    pub fn index_pack_kept(&self, pack: &[u8]) -> Result<Option<PathBuf>, String> {
        self.index_pack_inner(pack, true)
    }

    fn index_pack_inner(&self, pack: &[u8], keep: bool) -> Result<Option<PathBuf>, String> {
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
        let wrote = i.write_all(pack);
        drop(i);
        let o = child.wait_with_output().map_err(|e| e.to_string())?;
        if !o.status.success() || wrote.is_err() {
            return Err(format!(
                "git index-pack: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ));
        }
        let output = String::from_utf8(o.stdout).map_err(|_| "git index-pack: invalid output")?;
        match output.trim().strip_prefix("keep\t") {
            Some(hash) if hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()) => {
                let path = self.out(&["rev-parse", "--path-format=absolute", "--git-path",
                    &format!("objects/pack/pack-{hash}.keep")])?;
                if path.contains(['\n', '\r']) {
                    return Err("the repository path cannot be represented in Git's lock protocol".into());
                }
                Ok(Some(PathBuf::from(path)))
            }
            Some(_) => Err("git index-pack: invalid pack identity".into()),
            None => Ok(None),
        }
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
        unprotected.index_pack(&pack).unwrap();
        unprotected.out(&["gc", "--prune=now"]).unwrap();
        assert!(!unprotected.has(&oid));

        let destination = tempfile::tempdir().unwrap();
        let fetched = Git::at(destination.path());
        fetched.out(&["init", "-q", "--bare"]).unwrap();
        let keep = fetched.index_pack_kept(&pack).unwrap().expect("new keep");
        assert!(keep.is_absolute() && keep.is_file());
        // A duplicate import must not claim another fetch's keep for cleanup.
        assert!(fetched.index_pack_kept(&pack).unwrap().is_none());
        fetched.out(&["gc", "--prune=now"]).unwrap();
        assert!(fetched.has(&oid), "unreferenced fetch data must survive maintenance");
        fetched.out(&["update-ref", "refs/tags/fetched", &oid]).unwrap();
        std::fs::remove_file(keep).unwrap();
        fetched.out(&["gc", "--prune=now"]).unwrap();
        fetched.out(&["fsck", "--full"]).unwrap();
        assert!(fetched.has(&oid), "the ref retains the object after the keep is released");
    }
}
