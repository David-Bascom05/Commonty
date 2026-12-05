// git-remote-commonty: git's remote helper protocol (gitremote-helpers(7)),
// with the fetch, push and option capabilities. Git does the rest: it
// compares refs, refuses what is not a fast-forward, and checks every object
// it takes in.

use crate::device::{self, Settings};
use crate::gitcli::Git;
use crate::record::{hex, unhex32};
use crate::repo::{self, Loaded, Update};
use commonty_git_core::tips::Mark;
use commonty_storage::client::Client;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::PathBuf;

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
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, text)
        .and_then(|_| std::fs::rename(&tmp, file))
        .map_err(|e| e.to_string())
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
        // what other devices pushed; offline is fine, the device's own copy answers
        if let Err(e) = c.sync() {
            eprintln!("commonty: not synced ({e}); using what this device has");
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
        })
    }

    fn load(&mut self) -> Loaded {
        let owner = self.c.owner();
        let signers = self.c.signers();
        let (_, public) = repo::locate(&mut self.c, &self.repo);
        let l = Loaded::load(repo::area(&mut self.c, &self.repo, public).as_mut(), &owner, &self.repo, &signers);
        if l.refused > 0 {
            eprintln!("commonty: {} record(s) did not check out and were left out", l.refused);
        }
        l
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
            std::fs::write(&file, text).map_err(|e| e.to_string())?;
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
        let (answers, l) = repo::push(
            &mut self.c,
            &self.git,
            &self.repo,
            &self.username,
            &updates,
            &self.listed,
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
