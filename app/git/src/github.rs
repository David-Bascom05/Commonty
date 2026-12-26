//! Repositories brought from GitHub (docs/design/git.md, Importing from
//! GitHub): what the New page asks, and the work behind it
//! (`commonty_git::import`), which goes on while the person does anything
//! else, ends with a lock and goes on after the next unlock. A token typed
//! for one is kept on this device only, sealed to its key like the keys of
//! programs, and never told to the window
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_git::app::Local;
use commonty_git::import::{self, Lend, Past, Progress, Report, Source, Step};
use commonty_git::storage::Storage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;
use zeroize::Zeroizing;

/// What the window asks
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    /// the imports of this account on this device, and how far each is
    List {},
    /// what a repository on GitHub has, before anything is brought
    Look {
        from: String,
        #[serde(default)]
        token: Zeroizing<String>,
    },
    Start {
        from: String,
        repo: String,
        public: bool,
        #[serde(default)]
        token: Zeroizing<String>,
    },
    /// the same import again, with the token kept or a new one
    Again {
        repo: String,
        #[serde(default)]
        token: Zeroizing<String>,
    },
    Stop { repo: String },
    /// the token and what is remembered of the import; the repository stays
    Forget { repo: String },
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Link {
    from: String,
    token: Zeroizing<String>,
    public: bool,
    // begun and not come to its end: gone on with after an unlock
    going: bool,
    past: Past,
    // when it last came to its end, what it brought, or why it did not
    at: u64,
    report: Option<Report>,
    error: Option<String>,
}

/// One import under way
#[derive(Default)]
struct Job {
    at: Progress,
    stop: bool,
}

/// The imports under way, by the repository they are into
#[derive(Default)]
pub struct Jobs(BTreeMap<String, Job>);
impl OfSitting for Jobs {
    const APP: &'static str = "git";
}

/// Where imports run: the device, or the walk's made-up world
pub trait Home: Clone + Send + 'static {
    /// what is kept of the account's imports, sealed
    fn kept(&self) -> Result<Option<Zeroizing<Vec<u8>>>, String>;
    fn keep(&self, bytes: &[u8]) -> Result<(), String>;
    fn local(&self) -> Result<Local, String>;
    fn jobs<R>(&self, f: impl FnOnce(&mut Jobs) -> R) -> Option<R>;
    fn read(&self, f: Step) -> Result<(), String>;
    /// one turn with the client; None while another has it
    fn turn(&self, f: Step) -> Option<Result<(), String>>;
    fn behind(&self, f: impl FnOnce() + Send + 'static);
    /// an import ended: the pages read again
    fn tell(&self);
}

// what is kept is read, changed and written again by one at a time
static ONE: Mutex<()> = Mutex::new(());

fn links<H: Home>(h: &H) -> Result<BTreeMap<String, Link>, String> {
    match h.kept()? {
        Some(b) => serde_json::from_slice(&b).map_err(|_| "what is kept of the imports is damaged".into()),
        None => Ok(BTreeMap::new()),
    }
}

fn change<H: Home, R>(h: &H, f: impl FnOnce(&mut BTreeMap<String, Link>) -> R) -> Result<R, String> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = links(h)?;
    let r = f(&mut all);
    h.keep(&Zeroizing::new(serde_json::to_vec(&all).map_err(|e| e.to_string())?))?;
    Ok(r)
}

fn token(t: &Zeroizing<String>) -> Result<Zeroizing<String>, String> {
    let t = Zeroizing::new(t.trim().to_string());
    if t.len() > 255 || !t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err("that is not a GitHub token".into());
    }
    Ok(t)
}

fn source<'a>((owner, repo): &'a (String, String), token: &'a str) -> Source<'a> {
    Source { owner, repo, token: Some(token).filter(|t| !t.is_empty()) }
}

/// Answers the window; what takes time goes on behind it
pub fn act<H: Home>(h: &H, action: Action) -> Result<Value, String> {
    let there = |repo: &str| h.local().map(|l| l.bare(repo));
    match action {
        Action::List {} => list(h),
        Action::Look { from, token: t } => {
            let (name, t) = (import::parse(&from)?, token(&t)?);
            serde_json::to_value(import::look(&h.local()?, source(&name, &t))?).map_err(|e| e.to_string())
        }
        Action::Start { from, repo, public, token: t } => {
            let ((owner, name), token) = (import::parse(&from)?, token(&t)?);
            if !commonty_app_core::git::repo_ok(&repo) {
                return Err(format!("{repo} is not a repository name"));
            }
            there(&repo)?;
            let fresh = Link { from: format!("{owner}/{name}"), token, public, going: true, ..Link::default() };
            let mine = change(h, |all| match all.iter().find(|(r, l)| r.eq_ignore_ascii_case(&repo) && l.going) {
                Some(_) => false,
                None => {
                    all.retain(|r, _| !r.eq_ignore_ascii_case(&repo));
                    all.insert(repo.clone(), fresh);
                    true
                }
            })?;
            if !mine {
                return Err(format!("{repo} is being imported already"));
            }
            begin(h, &repo);
            list(h)
        }
        Action::Again { repo, token: t } => {
            let t = token(&t)?;
            change(h, |all| {
                let l = all.get_mut(&repo).ok_or("no such import")?;
                if !t.is_empty() {
                    l.token = t;
                }
                (l.going, l.error) = (true, None);
                Ok::<_, String>(())
            })??;
            begin(h, &repo);
            list(h)
        }
        Action::Stop { repo } => {
            h.jobs(|Jobs(j)| j.get_mut(&repo).map(|j| j.stop = true));
            change(h, |all| all.get_mut(&repo).map(|l| l.going = false))?;
            list(h)
        }
        Action::Forget { repo } => {
            h.jobs(|Jobs(j)| j.get_mut(&repo).map(|j| j.stop = true));
            change(h, |all| all.remove(&repo))?;
            let _ = std::fs::remove_dir_all(import::scratch(&h.local()?, &repo));
            list(h)
        }
    }
}

fn list<H: Home>(h: &H) -> Result<Value, String> {
    let all = links(h)?;
    let at: BTreeMap<String, Progress> = h.jobs(|Jobs(j)| j.iter().map(|(r, j)| (r.clone(), j.at)).collect()).ok_or("locked")?;
    Ok(all
        .iter()
        .map(|(repo, l)| {
            json!({ "repo": repo, "from": l.from, "public": l.public, "going": l.going, "token": !l.token.is_empty(),
                "progress": at.get(repo).filter(|_| l.going), "at": l.at, "report": l.report, "error": l.error })
        })
        .collect())
}

/// The imports that a lock or the app's end stopped, gone on with
pub fn go_on<H: Home>(h: &H) {
    match links(h) {
        Ok(all) => all.iter().filter(|(_, l)| l.going).for_each(|(repo, _)| begin(h, repo)),
        Err(e) => eprintln!("git: the imports from GitHub are not read: {e}"),
    }
}

// one at a time into a repository, however often it is asked for
fn begin<H: Home>(h: &H, repo: &str) {
    let first = h.jobs(|Jobs(j)| match j.get_mut(repo) {
        // stopped a moment ago and wanted again: the one there goes on
        Some(job) => {
            job.stop = false;
            false
        }
        None => {
            j.insert(repo.to_string(), Job::default());
            true
        }
    });
    if first != Some(true) {
        return;
    }
    let (on, repo) = (h.clone(), repo.to_string());
    h.behind(move || {
        let done = work(&on, &repo);
        on.jobs(|Jobs(j)| j.remove(&repo));
        match done {
            Ok(()) => on.tell(),
            Err(e) => eprintln!("git: an import from GitHub: {e}"),
        }
    });
}

struct Turns<'a, H> {
    h: &'a H,
    repo: &'a str,
}

impl<H: Home> Lend for Turns<'_, H> {
    fn read(&self, f: Step) -> Result<(), String> {
        self.h.read(f)
    }
    fn change(&self, f: Step) -> Result<(), String> {
        while self.stands() {
            if let Some(done) = self.h.turn(f) {
                return done;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err("locked".into())
    }
    fn stands(&self) -> bool {
        self.h.jobs(|Jobs(j)| j.get(self.repo).is_some_and(|j| !j.stop)) == Some(true)
    }
}

fn work<H: Home>(h: &H, repo: &str) -> Result<(), String> {
    let Some(link) = links(h)?.remove(repo) else { return Ok(()) };
    let local = h.local()?;
    let from = import::parse(&link.from)?;
    let turns = Turns { h, repo };
    let mut past = link.past.clone();
    let keep = |past: &Past| {
        if let Err(e) = change(h, |all| all.get_mut(repo).map(|l| l.past = past.clone())) {
            eprintln!("git: an import from GitHub is not noted: {e}");
        }
    };
    let say = |p: Progress| {
        h.jobs(|Jobs(j)| j.get_mut(repo).map(|j| j.at = p));
    };
    let done = import::repository(&turns, &local, source(&from, &link.token), repo, link.public, &mut past, &keep, &say);
    local.forget_cards();
    // locked or stopped: what came is there, and a lock's end goes on with it
    if done.is_err() && !turns.stands() {
        return Ok(());
    }
    change(h, |all| {
        let Some(l) = all.get_mut(repo) else { return };
        l.going = false;
        l.at = commonty_git::repo::now();
        match done {
            Ok(report) => (l.past, l.report, l.error) = (past, Some(report), None),
            Err(e) => l.error = Some(e),
        }
    })
}

/// This device's imports, for one sitting
#[derive(Clone)]
pub struct Here(Sitting);

impl Here {
    pub fn of(device: &Device) -> Result<Here, String> {
        device.this_sitting().map(Here).ok_or_else(|| "locked".into())
    }
}

const KEPT: &str = "git-github";

impl Home for Here {
    fn kept(&self) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        self.0.device().sealed(KEPT)
    }
    fn keep(&self, bytes: &[u8]) -> Result<(), String> {
        self.0.device().seal(KEPT, bytes)
    }
    fn local(&self) -> Result<Local, String> {
        let d = self.0.device();
        Ok(crate::local::counted(d, crate::local::local(d, &d.dir.join("git"), &d.username()?)))
    }
    fn jobs<R>(&self, f: impl FnOnce(&mut Jobs) -> R) -> Option<R> {
        self.0.memory(f)
    }
    fn read(&self, f: Step) -> Result<(), String> {
        self.0.device().git_beside(|c| f(c))
    }
    fn turn(&self, f: Step) -> Option<Result<(), String>> {
        let f = RefCell::new(f);
        self.0.device().order_ready();
        self.0.device().git_behind(|c: &mut dyn Storage| (f.borrow_mut())(c))
    }
    fn behind(&self, f: impl FnOnce() + Send + 'static) {
        self.0.device().behind("git", move |_| f());
    }
    fn tell(&self) {
        self.0.device().tell_page("git");
    }
}

/// The window's command
pub fn asked(device: &Device, action: Action) -> Result<Value, String> {
    device.unlocked_here()?;
    if cfg!(target_os = "android") {
        return Err("Git only reads on a phone".into());
    }
    act(&Here::of(device)?, action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_one_word_and_nothing_that_could_end_a_header() {
        for good in ["", "ghp_abc123", " github_pat_11A_x \n"] {
            assert!(token(&Zeroizing::new(good.into())).is_ok(), "{good:?}");
        }
        for bad in ["a b", "x\r\nHost: y", "é", "a:b", &"a".repeat(256)] {
            assert!(token(&Zeroizing::new(bad.into())).is_err(), "{bad:?}");
        }
    }
}
