// Git LFS for commonty:// repositories: `git-lfs-commonty`, a standalone
// custom transfer agent for stock git-lfs (git-lfs's custom-transfers
// protocol: one JSON object a line, init, upload or download, terminate).
// Objects are kept where the repository is: in storage, encrypted, for a
// private one; on every box, in the clear, for a public one. Every object is
// checked against its oid, the SHA-256 of its bytes, going in and coming
// back, so a box cannot hand back other bytes (git.md, Large files). The
// agent hands each object to the Commonty app, which stores and reads it
// (`store`, `fetch`; docs/design/agent.md).

use crate::app::Local;
use crate::area::{Area, Public};
use crate::device::Settings;
use crate::gitcli::Git;
use crate::repo::{self, Fresh};
use commonty_agent::client::Client as Agent;
use commonty_agent::proto::Request;
use crate::storage::Storage;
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

// The app's side: one object from a program, in a file of the app's, stored
// where the repository is. A public repository is written only on a view
// known current (repo::Fresh); a draft release's file is not written there
pub fn store(c: &mut dyn Storage, local: &Local, repo: &str, oid: &str, file: &Path, draft: bool) -> Result<(), String> {
    let fresh = Fresh::sync(c, Settings::seen(&local.dir, repo)?);
    let (meta, public) = repo::locate(c, repo);
    if let Some((_, m)) = &meta {
        let _ = Settings::remember(&local.dir, repo, m.seq);
    }
    if public && !draft {
        fresh.may_publish(c, meta.as_ref().map(|(_, m)| m))?;
        let m = meta.map(|(_, m)| m).ok_or("no such repository")?;
        return store_public(c, repo, oid, file, &|| fresh.still_public(&m));
    }
    let mut a = repo::area(c, repo, false);
    // storage's own list is trusted; what boxes list is not
    if a.lfs_objects().iter().any(|o| o == oid) {
        return Ok(());
    }
    a.lfs_put(oid, file)?;
    a.done()
}

// An upload may run for hours: the repository is looked up again before
// the first part and every few hundred MB, and once more at the end; one
// gone private since takes nothing more in the clear, and what this object
// put in the clear is taken back
// (the boxes say public, and so does the users service's current record).
fn store_public(c: &mut dyn Storage, repo: &str, oid: &str, path: &Path, ordered: &dyn Fn() -> bool) -> Result<(), String> {
    let size = crate::area::check_object(oid, path)?;
    let mut p = Public::of(c, repo);
    let name = repo.to_string();
    let mut still = || repo::locate(c, &name).1 && ordered();
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    p.lfs_put_while(oid, size, f, &mut still)?;
    if !still() {
        let _ = p.lfs_delete(oid);
        return Err("the repository went private while this ran: what it wrote in the clear was taken back".into());
    }
    Ok(())
}

// The app's side: one object read where the repository is, checked against
// its oid and size, into `dest`; after a sync if it is not there yet
pub fn fetch(c: &mut dyn Storage, repo: &str, oid: &str, size: u64, dest: &Path) -> Result<(), String> {
    let (_, public) = repo::locate(c, repo);
    let r = repo::area(c, repo, public).lfs_get(oid, size, dest);
    let r = match r {
        // pushed from another device since this one last synced
        Err(_) => {
            let _ = c.sync();
            let (_, public) = repo::locate(c, repo);
            repo::area(c, repo, public).lfs_get(oid, size, dest)
        }
        r => r,
    };
    r.map(|_| ())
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

// The command's side: git-lfs's events, each object handed to the app
struct Transfer {
    agent: Agent,
    repo: String,
    owner: Option<String>,
    upload: bool,
    // where downloads are written for git-lfs to take
    tmp: PathBuf,
}

impl Transfer {
    fn init(m: &Value) -> Result<Transfer, String> {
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
        let (agent, username) = crate::helper::connect()?;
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
        Ok(Transfer { agent, repo, owner: (owner != username).then_some(owner), upload, tmp })
    }

    fn upload(&mut self, oid: &str, path: &Path) -> Result<(), String> {
        if !self.upload {
            return Err("an upload in a download".into());
        }
        let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let size = f.metadata().map_err(|e| e.to_string())?.len();
        let req = Request::GitLfsUpload { repo: self.repo.clone(), oid: oid.to_string(), size, draft: false }.in_owner(self.owner.as_deref());
        self.agent.call_with(&req, &mut f).map(|_| ())
    }

    fn download(&mut self, oid: &str, size: u64) -> Result<PathBuf, String> {
        if !commonty_git_core::lfs::oid_ok(oid.as_bytes()) {
            return Err(format!("{oid}: not a Git LFS object id"));
        }
        let dest = self.tmp.join(format!("commonty-{oid}"));
        let req = Request::GitLfsDownload { repo: self.repo.clone(), oid: oid.to_string(), size }.in_owner(self.owner.as_deref());
        let r = self.agent.call(&req).and_then(|_| {
            let mut f = std::fs::File::create(&dest).map_err(|e| e.to_string())?;
            self.agent.take(&mut f, size)?;
            f.flush().map_err(|e| e.to_string())?;
            drop(f);
            // the app checked it; checked again here before git-lfs takes it
            let got = crate::area::check_object(oid, &dest)?;
            if got != size {
                return Err("the object is not its pointer's size".into());
            }
            Ok(())
        });
        match r {
            Ok(()) => Ok(dest),
            Err(e) => {
                let _ = std::fs::remove_file(&dest);
                Err(e)
            }
        }
    }
}

pub fn run(input: impl BufRead, out: &mut impl Write) -> Result<(), String> {
    let mut agent: Option<Transfer> = None;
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
            Some("init") => match Transfer::init(&m) {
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
