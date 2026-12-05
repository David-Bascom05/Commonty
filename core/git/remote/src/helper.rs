// git-remote-commonty: git's remote helper protocol (gitremote-helpers(7)),
// with the fetch, push and option capabilities. Git does the rest: it
// compares refs, refuses what is not a fast-forward, and checks every object
// it takes in.

use crate::device::{self, Settings};
use crate::gitcli::Git;
use crate::record::{hex, unhex32};
use crate::repo::{self, Fresh, Loaded, Update};
use commonty_git_core::tips::Mark;
use commonty_storage::client::Client;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub struct Helper {
    c: Client,
    repo: String,
    username: String,
    git: Git,
    // this remote's own folder in the repository: what it saw, what it fetched
    state: PathBuf,
    // what `list for-push` told git, which git compared against
    listed: BTreeMap<String, String>,
    loaded: Option<Loaded>,
    fresh: Fresh,
    dir: PathBuf,
}

fn read_marks(file: &std::path::Path) -> BTreeMap<String, Mark> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let mut p = l.splitn(3, ' ');
            let seq = p.next()?.parse().ok()?;
            let id = unhex32(p.next()?)?;
            Some((p.next()?.to_string(), Mark { seq, id }))
        })
        .collect()
}

fn write_marks(file: &std::path::Path, marks: &BTreeMap<String, Mark>) -> Result<(), String> {
    let text: String = marks
        .iter()
        .map(|(r, m)| format!("{} {} {r}\n", m.seq, hex(&m.id)))
        .collect();
    save(file, text.as_bytes())
}

// written whole or not at all, readable by this user alone
fn save(file: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let dir = file.parent().ok_or("no folder")?;
    let name = file.file_name().and_then(|n| n.to_str()).ok_or("no name")?;
    commonty_storage::boxes::atomic_write(dir, name, bytes, None).map_err(|e| e.to_string())
}

impl Helper {
    pub fn open(url: &str) -> Result<Helper, String> {
        let (owner, repo) = repo::parse_url(url)?;
        let dir = device::storage_dir();
        let username = Settings::read(&dir).username.ok_or(
            "this device does not know its username yet: run `commonty-git name <username>`",
        )?;
        if owner != username {
            return Err(format!(
                "{owner}/{repo} is not yours: clone it from https://git.commonty.org/{owner}/{repo}.git"
            ));
        }
        let mut c = device::open(&dir)?;
        // what other devices pushed; offline is fine for reading and for a
        // private push, the device's own copy answers
        let fresh = Fresh::sync(&mut c, Settings::seen(&dir, &repo));
        // a repository git runs this in sends its large files through
        // git-lfs-commonty, set up here once
        if let Some(d) = std::env::var_os("GIT_DIR") {
            crate::lfs::setup(&Git::at(Path::new(&d)));
        }
        let git_dir = PathBuf::from(std::env::var_os("GIT_DIR").unwrap_or_else(|| ".git".into()));
        let state = git_dir
            .join("commonty")
            .join(&hex(blake3::hash(format!("{owner}/{repo}").as_bytes()).as_bytes())[..16]);
        std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
        Ok(Helper {
            c,
            repo,
            username,
            git: Git::default(),
            state,
            listed: BTreeMap::new(),
            loaded: None,
            fresh,
            dir,
        })
    }

    fn load(&mut self) -> Loaded {
        let owner = self.c.owner();
        let signers = self.c.signers();
        let (meta, public) = repo::locate(&mut self.c, &self.repo);
        if let Some((_, m)) = &meta {
            if let Err(e) = Settings::remember(&self.dir, &self.repo, m.seq) {
                eprintln!("commonty: {e}");
            }
        }
        let l = Loaded::load(repo::area(&mut self.c, &self.repo, public).as_mut(), &owner, &self.repo, &signers);
        let unread = l.refused.iter().filter(|r| r.contains("pieces could be read")).count();
        for r in l.refused.iter().filter(|r| !r.contains("pieces could be read")) {
            eprintln!("commonty: left out, did not check out: {r}");
        }
        if unread > 0 {
            eprintln!("commonty: {unread} record(s) not reachable now; using what this device kept");
        }
        l.with_kept(&self.state, &owner, &self.repo, &signers)
    }

    fn list(&mut self, out: &mut impl Write) -> Result<(), String> {
        let l = self.load();
        let seen_file = self.state.join("seen");
        let behind = l.behind(&read_marks(&seen_file));
        if !behind.is_empty() {
            return Err(format!(
                "{} went back to an older push than this repository saw: the boxes answered with old records. Nothing was taken.",
                behind.join(", ")
            ));
        }
        let mut marks = read_marks(&seen_file);
        marks.extend(l.marks());
        write_marks(&seen_file, &marks)?;
        self.listed.clear();
        let listing = l.listing();
        for (r, oid) in &listing {
            writeln!(out, "{oid} {r}").map_err(|e| e.to_string())?;
            self.listed.insert(r.clone(), oid.clone());
        }
        if let Some(d) = l.default_branch() {
            writeln!(out, "@{d} HEAD").map_err(|e| e.to_string())?;
        }
        writeln!(out).map_err(|e| e.to_string())?;
        self.loaded = Some(l);
        Ok(())
    }

    // every pack this repository has not taken in yet
    fn fetch(&mut self) -> Result<(), String> {
        let (_, public) = repo::locate(&mut self.c, &self.repo);
        let file = self.state.join("packs");
        let mut done: BTreeSet<String> = std::fs::read_to_string(&file)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        let mut area = repo::area(&mut self.c, &self.repo, public);
        for p in area.packs() {
            if done.contains(&p) {
                continue;
            }
            let bytes = area.get_pack(&p)?;
            self.git.index_pack(&bytes)?;
            done.insert(p);
            let text: String = done.iter().map(|p| format!("{p}\n")).collect();
            save(&file, text.as_bytes())?;
        }
        Ok(())
    }

    fn push(&mut self, specs: &[String], out: &mut impl Write) -> Result<(), String> {
        let mut updates = Vec::new();
        for s in specs {
            let (force, s) = match s.strip_prefix('+') {
                Some(rest) => (true, rest),
                None => (false, s.as_str()),
            };
            let (src, dst) = s.split_once(':').ok_or("an odd push line")?;
            let src = if src.is_empty() {
                None
            } else {
                Some(self.git.rev_parse(src)?)
            };
            updates.push(Update {
                src,
                dst: dst.to_string(),
                force,
            });
        }
        // git-lfs's pre-push hook ran since this opened, saving its objects
        // through this device's storage: what it wrote is read again, so
        // nothing of it is written over
        self.c = device::open(&self.dir)?;
        let (answers, l) = repo::push(
            &mut self.c,
            &self.git,
            &self.repo,
            &self.username,
            &updates,
            &self.listed,
            &self.fresh,
            &self.state,
        );
        for (dst, a) in &answers {
            match a {
                Ok(()) => writeln!(out, "ok {dst}"),
                Err(e) => writeln!(out, "error {dst} {e}"),
            }
            .map_err(|e| e.to_string())?;
        }
        writeln!(out).map_err(|e| e.to_string())?;
        let seen_file = self.state.join("seen");
        let mut marks = read_marks(&seen_file);
        marks.extend(l.marks());
        write_marks(&seen_file, &marks)
    }

    pub fn run(&mut self, input: impl BufRead, out: &mut impl Write) -> Result<(), String> {
        let mut lines = input.lines();
        while let Some(line) = lines.next() {
            let line = line.map_err(|e| e.to_string())?;
            match line.as_str() {
                "" => break,
                "capabilities" => write!(out, "fetch\npush\noption\n\n"),
                "list" | "list for-push" => {
                    self.list(out)?;
                    Ok(())
                }
                l if l.starts_with("option ") => {
                    let known = ["option verbosity", "option progress", "option followtags", "option cloning"];
                    if known.iter().any(|k| l.starts_with(k)) {
                        writeln!(out, "ok")
                    } else {
                        writeln!(out, "unsupported")
                    }
                }
                l if l.starts_with("fetch ") => {
                    // a batch: every fetch line, then a blank one
                    for more in lines.by_ref() {
                        if more.map_err(|e| e.to_string())?.is_empty() {
                            break;
                        }
                    }
                    self.fetch()?;
                    writeln!(out)
                }
                l if l.starts_with("push ") => {
                    let mut specs = vec![l["push ".len()..].to_string()];
                    for more in lines.by_ref() {
                        let more = more.map_err(|e| e.to_string())?;
                        match more.strip_prefix("push ") {
                            Some(s) => specs.push(s.to_string()),
                            None => break,
                        }
                    }
                    self.push(&specs, out)?;
                    Ok(())
                }
                other => return Err(format!("git asked for something this helper does not do: {other}")),
            }
            .map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
