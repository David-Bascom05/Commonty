// Git LFS for commonty:// repositories: `git-lfs-commonty`, a standalone
// custom transfer agent for stock git-lfs (git-lfs's custom-transfers
// protocol: one JSON object a line, init, upload or download, terminate).
// Objects are kept where the repository is: in storage, encrypted, for a
// private one; on every box, in the clear, for a public one. Every object is
// checked against its oid, the SHA-256 of its bytes, going in and coming
// back, so a box cannot hand back other bytes (git.md, Large files).

use crate::device::{self, Settings};
use crate::area::{Area, Public};
use crate::gitcli::Git;
use crate::repo::{self, Fresh};
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub const AGENT: &str = "git-lfs-commonty";

// What the helper sets in a repository it runs for, so stock git-lfs sends
// this repository's large files through the agent: nothing for anyone to
// type. git-lfs's own filters are set too when git-lfs is here and no
// configuration names them yet.
pub fn setup(git: &Git) {
    let get = |k: &str| {
        git.cmd()
            .args(["config", "--get", k])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let set = |k: &str, v: &str| {
        if get(k).as_deref() != Some(v) {
            let _ = git.cmd().args(["config", "--local", k, v]).status();
        }
    };
    set("lfs.standalonetransferagent", "commonty");
    set("lfs.customtransfer.commonty.path", AGENT);
    set("lfs.customtransfer.commonty.concurrent", "false");
    // locking needs an LFS server, which a commonty:// repository has none of
    set("lfs.locksverify", "false");
    let has_lfs = git
        .cmd()
        .args(["lfs", "version"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if has_lfs && get("filter.lfs.process").is_none() {
        set("filter.lfs.process", "git-lfs filter-process");
        set("filter.lfs.smudge", "git-lfs smudge -- %f");
        set("filter.lfs.clean", "git-lfs clean -- %f");
        set("filter.lfs.required", "true");
    }
}

// git-lfs's filters for this user, as its installers set them, when git-lfs
// is here and no configuration names them: a large file is taken in as a
// pointer from the first `git add`, before any commonty:// remote has run
pub fn install() {
    let git = Git::default();
    let set = |scope: &str| {
        git.cmd()
            .args(["config", scope, "--get", "filter.lfs.process"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if set("--global") || set("--system") {
        return;
    }
    let r = git
        .cmd()
        .args(["lfs", "install", "--skip-repo"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    if !r.is_ok_and(|s| s.success()) {
        eprintln!("commonty-git: git-lfs is not installed: large files (Git LFS) need it");
    }
}

struct Agent {
    c: Client,
    repo: String,
    public: bool,
    upload: bool,
    // objects the place holds, read once
    stored: Option<std::collections::BTreeSet<String>>,
    // where downloads are written for git-lfs to take
    tmp: PathBuf,
    synced: bool,
}

fn error(code: u32, message: &str) -> Value {
    json!({ "code": code, "message": message })
}

// the address git-lfs's remote stands for: a name in the configuration, or
// the address itself
fn remote_url(git: &Git, remote: &str, upload: bool) -> Result<String, String> {
    if remote.starts_with("commonty:") {
        return Ok(remote.to_string());
    }
    // as git itself reads it: pushurl for an upload, insteadOf applied
    let mut args = vec!["remote", "get-url"];
    if upload {
        args.push("--push");
    }
    args.extend(["--", remote]);
    if let Ok(o) = git.cmd().args(&args).output() {
        let v = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if o.status.success() && !v.is_empty() {
            return Ok(v);
        }
    }
    Err(format!("git-lfs named the remote {remote:?}, which has no address"))
}

impl Agent {
    fn init(m: &Value) -> Result<Agent, String> {
        let upload = match m["operation"].as_str() {
            Some("upload") => true,
            Some("download") => false,
            _ => return Err("git-lfs asked for an operation that is not upload or download".into()),
        };
        let git = Git::default();
        let remote = m["remote"].as_str().unwrap_or("origin");
        let url = remote_url(&git, remote, upload)?;
        if !url.starts_with("commonty:") {
            return Err(format!(
                "{url} is not a commonty:// repository: this repository sends its large files to Commonty (lfs.standalonetransferagent)"
            ));
        }
        let (owner, repo) = repo::parse_url(&url)?;
        let dir = device::storage_dir();
        let username = Settings::read(&dir).username.ok_or(
            "this device does not know its username yet: run `commonty-git name <username>`",
        )?;
        if owner != username {
            return Err(format!(
                "{owner}/{repo} is not yours: its large files come from https://git.commonty.org/{owner}/{repo}.git"
            ));
        }
        let mut c = device::open(&dir)?;
        // writing needs a current view: a public repository is written only
        // with every box answering (repo::Fresh)
        let fresh = upload.then(|| Fresh::sync(&mut c, Settings::seen(&dir, &repo)));
        let (meta, public) = repo::locate(&mut c, &repo);
        if let Some((_, m)) = &meta {
            let _ = Settings::remember(&dir, &repo, m.seq);
        }
        if public {
            if let Some(f) = &fresh {
                f.may_publish(&c, meta.as_ref().map(|(_, m)| m))?;
            }
        }
        let git_dir = git
            .cmd()
            .args(["rev-parse", "--git-common-dir"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
            .unwrap_or_else(|| PathBuf::from(".git"));
        let tmp = git_dir.join("lfs").join("tmp");
        std::fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let tmp = std::fs::canonicalize(&tmp).map_err(|e| e.to_string())?;
        Ok(Agent {
            c,
            repo,
            public,
            upload,
            synced: fresh.as_ref().is_some_and(|f| f.synced),
            stored: None,
            tmp,
        })
    }

    fn stored(&mut self) -> &std::collections::BTreeSet<String> {
        if self.stored.is_none() {
            let s = repo::area(&mut self.c, &self.repo, self.public).lfs_objects().into_iter().collect();
            self.stored = Some(s);
        }
        self.stored.get_or_insert_with(Default::default)
    }

    fn upload(&mut self, oid: &str, path: &Path) -> Result<(), String> {
        if !self.upload {
            return Err("an upload in a download".into());
        }
        // storage's own list is trusted; what boxes list is not (a box can
        // list parts it does not hold), so a public object is always sent
        if !self.public && self.stored().contains(oid) {
            return Ok(());
        }
        if self.public {
            return self.upload_public(oid, path);
        }
        let mut a = repo::area(&mut self.c, &self.repo, self.public);
        a.lfs_put(oid, path)?;
        a.done()?;
        drop(a);
        if let Some(s) = self.stored.as_mut() {
            s.insert(oid.to_string());
        }
        Ok(())
    }

    // An upload may run for hours: the repository is looked up again before
    // the first part and every few hundred MB, and once more at the end; one
    // gone private since takes nothing more in the clear, and what this
    // object put in the clear is taken back.
    fn upload_public(&mut self, oid: &str, path: &Path) -> Result<(), String> {
        let size = crate::area::check_object(oid, path)?;
        let mut p = Public::of(&self.c, &self.repo);
        let (c, name) = (&mut self.c, self.repo.clone());
        let mut still = || repo::locate(c, &name).1;
        let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
        p.lfs_put_while(oid, size, f, &mut still)?;
        if !still() {
            let _ = p.lfs_delete(oid);
            return Err("the repository went private while this ran: what it wrote in the clear was taken back".into());
        }
        Ok(())
    }

    fn download(&mut self, oid: &str, size: u64) -> Result<PathBuf, String> {
        if !commonty_git_core::lfs::oid_ok(oid.as_bytes()) {
            return Err(format!("{oid}: not a Git LFS object id"));
        }
        let dest = self.tmp.join(format!("commonty-{oid}"));
        let r = repo::area(&mut self.c, &self.repo, self.public).lfs_get(oid, size, &dest);
        let r = match r {
            // pushed from another device since this one last synced
            Err(_) if !self.synced => {
                self.synced = true;
                let _ = self.c.sync();
                repo::area(&mut self.c, &self.repo, self.public).lfs_get(oid, size, &dest)
            }
            r => r,
        };
        match r {
            Ok(_) => Ok(dest),
            Err(e) => {
                let _ = std::fs::remove_file(&dest);
                Err(e)
            }
        }
    }
}

pub fn run(input: impl BufRead, out: &mut impl Write) -> Result<(), String> {
    let mut agent: Option<Agent> = None;
    let send = |out: &mut dyn Write, v: Value| -> Result<(), String> {
        writeln!(out, "{v}").and_then(|_| out.flush()).map_err(|e| e.to_string())
    };
    for line in input.lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let m: Value = serde_json::from_str(&line).map_err(|e| format!("git-lfs sent something else: {e}"))?;
        let oid = m["oid"].as_str().unwrap_or("").to_string();
        match m["event"].as_str() {
            Some("init") => match Agent::init(&m) {
                Ok(a) => {
                    agent = Some(a);
                    send(out, json!({}))?;
                }
                Err(e) => send(out, json!({ "error": error(32, &e) }))?,
            },
            Some("upload") => {
                let size = m["size"].as_u64().unwrap_or(0);
                let path = PathBuf::from(m["path"].as_str().unwrap_or(""));
                let r = match agent.as_mut() {
                    Some(a) => a.upload(&oid, &path),
                    None => Err("no init".into()),
                };
                match r {
                    Ok(()) => {
                        send(out, json!({ "event": "progress", "oid": oid, "bytesSoFar": size, "bytesSinceLast": size }))?;
                        send(out, json!({ "event": "complete", "oid": oid }))?;
                    }
                    Err(e) => send(out, json!({ "event": "complete", "oid": oid, "error": error(2, &e) }))?,
                }
            }
            Some("download") => {
                let size = m["size"].as_u64().unwrap_or(0);
                let r = match agent.as_mut() {
                    Some(a) => a.download(&oid, size),
                    None => Err("no init".into()),
                };
                match r {
                    Ok(p) => {
                        send(out, json!({ "event": "progress", "oid": oid, "bytesSoFar": size, "bytesSinceLast": size }))?;
                        send(out, json!({ "event": "complete", "oid": oid, "path": p.to_string_lossy() }))?;
                    }
                    Err(e) => send(out, json!({ "event": "complete", "oid": oid, "error": error(2, &e) }))?,
                }
            }
            Some("terminate") => break,
            _ => {}
        }
    }
    Ok(())
}
