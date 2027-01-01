//! Git on this device (docs/design/git.md, API): the window's `git` command,
//! answered by `commonty_git::app`. The member's own repositories, private
//! ones included, are mirrored from storage into the app's data folder
//! (`git/`) and read there; other members' public ones are read from the
//! site by the app for the window. Nothing here is reached while locked
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_git::app::{Action, Local};
use serde_json::Value;

/// What the window sent, as the library's action: first only what the
/// pages send, every name, ref and path checked (core's git.rs), then read
/// again by the library
pub fn action(v: Value) -> Result<Action, String> {
    let window: commonty_app_core::git::Git = serde_json::from_value(v.clone()).map_err(|e| format!("not a git action: {e}"))?;
    window.check()?;
    serde_json::from_value(v).map_err(|e| format!("not a git action: {e}"))
}

pub use crate::local::{local, site};

// every git folder of this device: the member's own and each shared space's
fn git_dirs(device: &Device) -> Vec<std::path::PathBuf> {
    let mut dirs = vec![device.dir.join("git")];
    for record in std::fs::read_dir(device.dir.join("git-shared")).into_iter().flatten().filter_map(|e| e.ok()) {
        dirs.extend(std::fs::read_dir(record.path()).into_iter().flatten().filter_map(|e| e.ok()).map(|e| e.path()));
    }
    dirs
}

/// What the repositories' copies hold on this device, in bytes.
pub fn held(device: &Device) -> u64 {
    commonty_git::mirrors::held(&git_dirs(device))
}

/// The copies brought within what is left of the recently viewed budget
/// (Settings, cacheMb) after Photos', Movies', the map's and Games' covers, least recently
/// used first (commonty_git::mirrors)
pub fn trim(device: &Device) {
    let cap = device.settings().cache_mb.saturating_mul(1 << 20)
        .saturating_sub(commonty_app_device::hooks::held_except(device, &["git"]));
    commonty_git::mirrors::trim(&git_dirs(device), cap);
}


/// What writes to the member's repositories; phones only read. Every
/// action is named, so a new one must be placed here
pub fn changes(a: &Action) -> bool {
    match a {
        Action::Describe { .. }
        | Action::Create { .. }
        | Action::Rename { .. }
        | Action::Delete { .. }
        | Action::NewBranch { .. }
        | Action::DeleteBranch { .. }
        | Action::Visibility { .. }
        | Action::RunDelete { .. }
        // the workflows are read, and their jobs made, with git
        | Action::Workflows { .. }
        | Action::RunWorkflow { .. }
        | Action::ReleaseNew { .. }
        | Action::ReleaseDelete { .. }
        | Action::CacheDelete { .. }
        | Action::ActionUpdate { .. }
        | Action::ActionAdd { .. }
        | Action::PackageDelete { .. }
        // an image from Git is read from the repository's copy with git
        | Action::LibraryAdd { .. }
        | Action::LibraryUpdate { .. }
        // merging and opening a pull request need git beside the app
        | Action::NewPull { .. }
        | Action::Fork { .. }
        | Action::NewForkPull { .. }
        | Action::Merge { .. }
        | Action::Revise { .. }
        // the queue merges, and judges with git
        | Action::Queue { .. }
        | Action::QueuePass { .. }
        | Action::QueueSetting { .. } => true,
        // talking needs no git: a phone opens issues, comments and reviews
        Action::Issues { .. }
        | Action::Notifications { .. }
        | Action::NotificationsRead { .. }
        | Action::Watch { .. }
        // a star is a record too
        | Action::Star { .. }
        | Action::Stars { .. }
        | Action::Issue { .. }
        | Action::NewIssue { .. }
        | Action::Comment { .. }
        | Action::LineComment { .. }
        | Action::SetIssue { .. }
        | Action::Review { .. }
        // rules are records: written without git
        | Action::Rulesets { .. }
        | Action::RulesetSave { .. }
        | Action::RulesetDelete { .. }
        // a saved image and an entry's settings need no git
        | Action::LibrarySave { .. }
        | Action::LibraryChange { .. } => false,
        Action::Repos
        | Action::Repo { .. }
        | Action::Refresh { .. }
        | Action::Branches { .. }
        | Action::Tags { .. }
        | Action::Tree { .. }
        | Action::Blob { .. }
        | Action::Archive { .. }
        | Action::Bytes { .. }
        | Action::Commits { .. }
        | Action::Commit { .. }
        | Action::Readme { .. }
        | Action::Search { .. }
        | Action::SearchCode { .. }
        | Action::Last { .. }
        | Action::Paths { .. }
        | Action::About { .. }
        | Action::Activity
        | Action::Runs { .. }
        | Action::RunSave { .. }
        | Action::RunSummary { .. }
        | Action::Secrets { .. }
        | Action::SecretSet { .. }
        | Action::SecretDelete { .. }
        | Action::Environments { .. }
        | Action::EnvironmentSet { .. }
        | Action::EnvironmentDelete { .. }
        | Action::EnvironmentWaiting { .. }
        | Action::EnvironmentApprove { .. }
        | Action::OnFailure { .. }
        | Action::Unread { .. }
        | Action::SetAside { .. }
        | Action::Releases { .. }
        | Action::ReleaseSave { .. }
        | Action::Caches { .. }
        | Action::Actions { .. }
        | Action::ActionUpdates { .. }
        | Action::Packages { .. }
        | Action::PackageSave { .. }
        | Action::Images { .. }
        | Action::PullDiff { .. }
        | Action::Library
        | Action::LibraryPicker
        | Action::LibraryDefinition { .. }
        | Action::Public { .. }
        | Action::PublicSave { .. } => false,
    }
}

/// What is answered before the client is asked for, so never waits while
/// a fresh look has it out on the network or the boxes are away: Git's home
/// from the list kept on the device, a repository's pages from its copy as
/// last mirrored (`Local::quick`); the fresh looks the window asks for
/// behind them bring both up to date. A change drops the kept list first
pub fn before_client(local: &Local, a: &Action) -> Option<Result<Value, String>> {
    if matches!(a, Action::Repos) {
        if let Some(cards) = local.kept_cards() {
            return Some(Ok(cards));
        }
    }
    if changes(a) {
        local.forget_cards();
        return None;
    }
    local.quick(a)
}

/// A fresh look asks for a sync behind it and answers from the device; what
/// the sync brings is told to the window, which asks again
pub fn wants_sync(a: &Action) -> bool {
    matches!(a, Action::Refresh { .. })
}

/// What writes: every change, and the ones a phone may make too
pub fn writes(a: &Action) -> bool {
    changes(a)
        || matches!(
            a,
            Action::NewIssue { .. }
                | Action::Comment { .. }
                | Action::LineComment { .. }
                | Action::SetIssue { .. }
                | Action::Review { .. }
                | Action::LibrarySave { .. }
                | Action::LibraryChange { .. }
                | Action::SecretSet { .. }
                | Action::SecretDelete { .. }
                | Action::OnFailure { choice: Some(_), .. }
                | Action::SetAside { .. }
                | Action::Star { on: Some(_), .. }
                | Action::Stars { show: Some(_), .. }
        )
}

/// A sync made for what is done only on a whole view (`Local::wants_whole`),
/// and whether it was whole; none, and no such view, where nothing asks for it
pub fn whole_for(d: &Device, local: &Local) -> Result<bool, String> {
    let owner = d.read_copy()?.owner();
    if local.wants_whole(&owner) { d.sync_whole() } else { Ok(false) }
}

/// The repository a write is of, and whether it writes a record of it
fn asks_first(a: &Action) -> Option<(&str, bool)> {
    Some(match a {
        Action::Create { repo, .. } | Action::Describe { repo, .. } | Action::Visibility { repo, .. } => (repo, true),
        Action::Rename { to, .. } => (to, true),
        Action::NewBranch { repo, .. }
        | Action::DeleteBranch { repo, .. }
        | Action::Delete { repo }
        | Action::NewIssue { repo, .. }
        | Action::Star { repo, .. }
        | Action::Merge { repo, .. }
        | Action::ReleaseNew { repo, .. }
        | Action::ReleaseSave { repo, .. }
        | Action::RunDelete { repo, .. }
        | Action::SetIssue { repo, .. } => (repo, false),
        _ => return None,
    })
}

// The repositories whose first copy is being fetched
#[derive(Default)]
struct Fetching(std::collections::BTreeSet<String>);
impl OfSitting for Fetching {
    const APP: &'static str = "git";
}

// Fetches a repository's first copy behind, once however many ask, and
// answers from what has come of it; None when it cannot, for the usual way
fn first_copy(device: &Device, me: &str, repo: &str, action: &Action) -> Option<Result<Value, String>> {
    let local = local(device, &device.dir.join("git"), me);
    let sitting = device.this_sitting()?;
    let going = local.beginning(repo);
    if sitting.memory(|Fetching(f)| f.insert(repo.to_string())) == Some(true) {
        let (me, repo) = (me.to_string(), repo.to_string());
        device.behind("git", move |sitting| {
            let _going = going;
            let d = sitting.device();
            let local = crate::git::local(d, &d.dir.join("git"), &me);
            let got = d.git_beside(|c| local.run(c, Action::Repo { repo: repo.clone() }));
            sitting.memory(|Fetching(f)| f.remove(&repo));
            match got {
                // the page again, now with what only the whole copy tells
                Ok(_) => d.tell_page("git"),
                Err(e) => eprintln!("git: {repo} not fetched: {e}"),
            }
        });
    } else {
        drop(going);
    }
    local.early(action)
}

// The front of a large repository, once (commonty_git's front.rs): made beside
// whatever has the client, which is held only to write it. When a sync has the
// client it is left for the next look
fn front(device: &Device, local: &commonty_git::app::Local, repo: &str) -> Result<(), String> {
    let Some(made) = device.git_beside(|c| local.front(c, repo))? else { return Ok(()) };
    device.git_behind(|c| local.keep_front(c, repo, &made)).unwrap_or(Ok(false)).map(|_| ())
}

// The first copies a fresh look left out, made behind its answer one after
// another; one opened meanwhile has its own (`first_copy`) and is passed over
fn copies_behind(device: &Device, me: &str) {
    // no repository is named so: the one turn there is
    const TURN: &str = "";
    let Some(sitting) = device.this_sitting() else { return };
    if local(device, &device.dir.join("git"), me).uncopied().is_empty() || sitting.memory(|Fetching(f)| f.insert(TURN.into())) != Some(true) {
        return;
    }
    let me = me.to_string();
    device.behind("git", move |sitting| {
        let d = sitting.device();
        let local = local(d, &d.dir.join("git"), &me);
        let mut copied = false;
        for repo in local.uncopied() {
            // a page opened from here on reads what has come of it
            let _going = local.beginning(&repo);
            match sitting.memory(|Fetching(f)| f.insert(repo.clone())) {
                Some(true) => {}
                Some(false) => continue,
                // locked
                None => return,
            }
            match d.git_beside(|c| local.run(c, Action::Repo { repo: repo.clone() })) {
                Ok(_) => copied = true,
                Err(e) => eprintln!("git: {repo} not fetched: {e}"),
            }
            sitting.memory(|Fetching(f)| f.remove(&repo));
        }
        sitting.memory(|Fetching(f)| f.remove(TURN));
        // the list again, now with all that their copies tell
        if copied {
            d.tell_page("git");
        }
    });
}

// The repositories being counted for their front pages
#[derive(Default)]
struct Counting(std::collections::BTreeSet<(String, Option<String>)>);
impl OfSitting for Counting {
    const APP: &'static str = "git";
}

// a page that showed what is kept and said it is counting: counted here, one
// count a repository, one after another, ended by a lock
fn count_behind(device: &Device, me: &str, action: &Action, answer: &Result<Value, String>) {
    let Ok(said) = answer else { return };
    let mut asked: Vec<(String, Option<String>)> = match action {
        Action::About { repo, reference } if said["counting"] == true => vec![(repo.clone(), reference.clone())],
        Action::Activity => said["repos"].as_array().into_iter().flatten().filter(|r| r["counting"] == true).filter_map(|r| Some((r["name"].as_str()?.to_string(), None))).collect(),
        _ => return,
    };
    let Some(sitting) = device.this_sitting() else { return };
    asked.retain(|a| sitting.memory(|Counting(going)| going.insert(a.clone())) == Some(true));
    if asked.is_empty() {
        return;
    }
    let me = me.to_string();
    device.behind("git", move |sitting| {
        let d = sitting.device();
        for a in asked {
            if let Err(e) = local(d, &d.dir.join("git"), &me).count_about(&a.0, a.1.as_deref()) {
                eprintln!("git: not counted: {e}");
            }
            sitting.memory(|Counting(going)| going.remove(&a));
        }
    });
}

// The stars given before the member chose to show or hide their list, each
// read from the site and written again: one after another, the client let go
// between them. What the site did not answer for stays for the next fresh look.
// While the list is hidden each look also asks the site which stars it shows,
// and goes through those: right after the choice again and again, `choice`,
// until it shows none, as the site takes a while to see a change and names only
// so many at once
fn stars_follow(d: &Device, me: &str, choice: bool) {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = match ONE.try_lock() {
        Ok(one) => one,
        // a fresh look waits for nobody: another is at it
        Err(std::sync::TryLockError::WouldBlock) if !choice => return,
        _ => ONE.lock().unwrap_or_else(|e| e.into_inner()),
    };
    let mut local = local(d, &d.dir.join("git"), me);
    let mut named = false;
    let mut done = std::collections::BTreeSet::new();
    for pause in [2, 5, 10, 20, 40, 0] {
        // none once locked
        let Some(Ok(hidden)) = d.git_behind(|c| Ok(commonty_git::stars::hidden(c))) else { return };
        let mut shows = false;
        if hidden && local.site.is_some() {
            match commonty_git::stars::shown(&local) {
                Ok(l) => {
                    shows = !l.is_empty();
                    let new: Vec<_> = l.into_iter().filter(|r| !done.contains(r)).collect();
                    if let Err(e) = commonty_git::stars::also(&local, &new) {
                        eprintln!("git: the stars the site shows are not gone through: {e}");
                    }
                }
                Err(e) => eprintln!("git: the site did not say which stars it shows: {e}"),
            }
        }
        let left = match commonty_git::stars::left(&local) {
            Ok(l) => l,
            Err(e) => return eprintln!("git: which stars do not say yet whether the list shows: {e}"),
        };
        if !left.is_empty() && !named {
            named = true;
            if let Ok(users) = d.users() {
                local = local.with_names(std::sync::Arc::new(NamesLog { users, state: std::sync::OnceLock::new() }));
            }
        }
        for (owner, repo) in left {
            match d.git_behind(|c| commonty_git::stars::go_on(c, &local, &owner, &repo)) {
                Some(Ok(())) => {
                    done.insert((owner, repo));
                }
                Some(Err(e)) => eprintln!("git: the star of {owner}/{repo} does not say yet whether the list shows: {e}"),
                // locked meanwhile
                None => return,
            }
        }
        if !shows || !choice || pause == 0 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_secs(pause));
    }
}

/// What git.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait GitExt {
    fn git(&self, action: Action) -> Result<Value, String>;
    fn git_in(&self, space: Option<&str>, action: Action) -> Result<Value, String>;
    fn git_tidy(&self, me: &str, repo: Option<String>);
    fn order_git(&self);
    fn order_ready(&self);
}

impl GitExt for Device {
    fn git(&self, action: Action) -> Result<Value, String> {
        self.git_in(self.settings().space.as_deref(), action)
    }
    fn git_in(&self, space: Option<&str>, action: Action) -> Result<Value, String> {
        if cfg!(target_os = "android") && changes(&action) {
            return Err("Git only reads on a phone".into());
        }
        if let Some(record) = space {
            return self.shared_git_route(record, action);
        }
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("this device is not signed in to an account")?;
        let local = local(self, &self.dir.join("git"), &me);
        if let Action::Public { path, query } = &action {
            // the site's public reads need no key, so the device is not held
            // while the site answers, nor waited for; still only while unlocked
            self.unlocked_now()?;
            return local.public(path, query);
        }
        self.unlocked_now()?;
        if let Some(answer) = before_client(&local, &action) {
            count_behind(self, &me, &action, &answer);
            return answer;
        }
        // the first time a repository is opened here its copy is fetched
        // behind the page, which draws from what has come (commonty_git's early)
        if let Some(answer) = commonty_git::app::front(&action).filter(|r| local.cold(r)).and_then(|r| first_copy(self, &me, r, &action)) {
            return answer;
        }
        if changes(&action) {
            self.order_ready();
        }
        // the number counter, for a new issue or pull request: the users
        // Worker, asked by this device for its account
        let users = self.users().ok();
        let account = self.account_key().ok();
        let names_key = commonty_app_device::signin::Config::from_fleet().names_key;
        // whose another member's repository is, from the names log checked whole
        let names = users.clone().map(|u| std::sync::Arc::new(NamesLog { users: u, state: std::sync::OnceLock::new() }));
        let run = |c: &mut dyn commonty_git::storage::Storage| {
            let local = match (&users, account) {
                (Some(u), Some(a)) => {
                    let counter = Counter { users: u.clone(), account: a, device: c.device_key() };
                    crate::git::local(self, &self.dir.join("git"), &me).with_counter(std::sync::Arc::new(counter), names_key)
                }
                // no counter: nothing new is opened, but what others opened
                // still reads, checked against the counter's key
                _ => {
                    let mut l = crate::git::local(self, &self.dir.join("git"), &me);
                    l.names_key = names_key;
                    l
                }
            };
            let local = match &names {
                Some(n) => local.with_names(n.clone()),
                None => local,
            };
            local.run(c, action.clone())
        };
        let answer = if writes(&action) {
            // what it asks the users service first, nobody kept from the client
            commonty_app_device::net::promptly(|| {
                if let Some((repo, records)) = asks_first(&action) {
                    self.git_ahead(repo, records);
                }
                self.git_change(run)
            })
        } else {
            // beside whatever has the client: never waited for
            self.git_beside(run)
        };
        count_behind(self, &me, &action, &answer);
        if matches!(action, Action::Stars { show: Some(_), .. }) && answer.is_ok() {
            let me = me.clone();
            self.behind("git", move |sitting| stars_follow(sitting.device(), &me, true));
        }
        if let Action::Refresh { repo } = &action {
            self.sync_behind();
            self.git_tidy(&me, repo.clone());
            if repo.is_none() {
                copies_behind(self, &me);
            }
        }
        answer
    }

    /// What a fresh look finishes at the boxes, behind its answer: one at a
    /// time, and a repository at most every half minute
    fn git_tidy(&self, me: &str, repo: Option<String>) {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let Some(sitting) = self.this_sitting() else { return };
        let due = sitting.memory(|Tidied(done)| {
            done.retain(|_, at| at.elapsed() < std::time::Duration::from_secs(30));
            let due = !done.contains_key(&repo);
            if due {
                done.insert(repo.clone(), std::time::Instant::now());
            }
            due
        });
        if due != Some(true) {
            return;
        }
        let me = me.to_string();
        self.behind("git", move |sitting| {
            let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let d = sitting.device();
            let local = local(d, &d.dir.join("git"), &me);
            let whole = whole_for(d, &local);
            let done = whole.and_then(|whole| {
                d.git_away(whole, |c| match &repo {
                    Some(r) => local.tidy(c, r),
                    None => local.order_all(c),
                })
                .unwrap_or(Ok(()))
            });
            if let Err(e) = done {
                eprintln!("git: not finished at the boxes: {e}");
            }
            if repo.is_none() {
                stars_follow(d, &me, false);
            }
            drop(one);
            // a phone only reads
            if let Some(r) = repo.as_ref().filter(|_| !cfg!(target_os = "android")) {
                if let Err(e) = front(d, &local, r) {
                    eprintln!("git: {r}: its front not kept: {e}");
                }
            }
        });
    }

    /// The way there before a change, should the unlock not have come to it
    /// yet: without one nothing is written in the clear (commonty_git::order)
    fn order_ready(&self) {
        if self.with_client(|c| Ok(commonty_git::order::is_set(&c.owner()))) == Ok(false) {
            self.order_git();
        }
    }

    /// Git's way to the users Worker's order of records, while unlocked (lock
    /// takes it away again)
    fn order_git(&self) {
        let Some(sitting) = self.this_sitting() else { return };
        let (Ok(users), Ok(account)) = (self.users(), self.account_key()) else { return };
        let Ok((device, owner)) = self.with_client(|c| Ok((c.device_key(), c.owner()))) else { return };
        commonty_git::order::set_for(&owner, std::sync::Arc::new(Ordering { users, account, device, placed: Default::default() }), || sitting.stands());
    }
}

// The repositories finished at the boxes lately, and when (`git_tidy`)
#[derive(Default)]
struct Tidied(std::collections::BTreeMap<Option<String>, std::time::Instant>);
impl OfSitting for Tidied {
    const APP: &'static str = "git";
}

/// The order of repository records (docs/design/git.md, Public and private):
/// the users Worker, asked by this device for its account, and where the
/// controller places public Git
struct Ordering {
    users: std::sync::Arc<commonty_accounts::Users>,
    account: [u8; 32],
    device: std::sync::Arc<dyn commonty_storage::keys::DeviceKey>,
    // what the controller last said, asked at most once a minute
    placed: std::sync::Mutex<Option<(std::time::Instant, Option<Vec<String>>)>>,
}

impl commonty_git::order::Order for Ordering {
    fn current(&self, repo: &[u8; 32]) -> Result<(Option<commonty_git::order::Head>, bool), String> {
        self.users.git_current(&self.account, &Way(self.device.as_ref()), repo)
    }
    fn order(&self, repo: &[u8; 32], seq: u64, meta: &[u8; 32], public: bool) -> Result<commonty_git::order::Head, String> {
        self.users.git_order(&self.account, &Way(self.device.as_ref()), repo, seq, meta, public)
    }
    fn migrated(&self) -> Result<(), String> {
        self.users.git_migrated(&self.account, &Way(self.device.as_ref()))
    }
    fn placed(&self) -> Option<Vec<String>> {
        let mut kept = self.placed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, names)) = kept.as_ref().filter(|(at, _)| at.elapsed() < std::time::Duration::from_secs(60)) {
            return names.clone();
        }
        let names = self.ask_placed();
        *kept = Some((std::time::Instant::now(), names.clone()));
        names
    }
}

impl Ordering {
    fn ask_placed(&self) -> Option<Vec<String>> {
        let control = commonty_app_device::control::Control::from_fleet().ok()?;
        let subject = hex::encode(self.device.public());
        let sign = |m: &[u8]| self.device.sign(m);
        #[derive(serde::Deserialize)]
        struct Placed {
            boxes: Vec<String>,
        }
        match control.call(&sign, &subject, "git-placement", "null".into()) {
            Ok(a) => serde_json::from_str::<Placed>(&a).ok().map(|p| p.boxes),
            Err(e) => {
                eprintln!("git: where public Git is placed, not heard: {e}");
                None
            }
        }
    }
}



/// Issue and pull request numbers from the users Worker (docs/design/git.md,
/// Numbers), asked with this device's key for its account
pub(crate) struct Counter {
    pub(crate) users: std::sync::Arc<commonty_accounts::Users>,
    pub(crate) account: [u8; 32],
    pub(crate) device: std::sync::Arc<dyn commonty_storage::keys::DeviceKey>,
}

struct Way<'a>(&'a dyn commonty_storage::keys::DeviceKey);

impl commonty_accounts::Speaker for Way<'_> {
    fn public(&self) -> [u8; 32] {
        self.0.public()
    }
    fn sign(&self, bytes: &[u8]) -> [u8; 64] {
        self.0.sign(bytes)
    }
}

impl commonty_git::talk::Counter for Counter {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        self.users.git_number(&self.account, &Way(self.device.as_ref()), rid, subject)
    }
}

/// Usernames and their storage keys as the names log has them, checked
/// whole by the users client (a lying Worker cannot give a name to another
/// key): members only, each name its own, as the box serves them
/// (core/git/box/src/names.rs)
struct NamesLog {
    users: std::sync::Arc<commonty_accounts::Users>,
    state: std::sync::OnceLock<Option<std::collections::BTreeMap<String, [u8; 32]>>>,
}

impl NamesLog {
    fn roots(&self) -> Option<&std::collections::BTreeMap<String, [u8; 32]>> {
        self.state
            .get_or_init(|| {
                let st = self.users.state().map_err(|e| eprintln!("git: the names log: {e}")).ok()?;
                let mut roots = std::collections::BTreeMap::new();
                for a in &st.names.accounts {
                    let name = String::from_utf8_lossy(a.name.bytes()).into_owned();
                    if st.member_named(&name) != Some(a.key) {
                        continue;
                    }
                    if let Some(i) = commonty_accounts_core::signin::find(&st.signin, &a.key) {
                        roots.insert(name, st.signin.accounts[i].storage);
                    }
                }
                Some(roots)
            })
            .as_ref()
    }
}

impl commonty_git::collabapp::Names for NamesLog {
    fn key_of(&self, username: &str) -> Option<[u8; 32]> {
        self.roots()?.get(username).copied()
    }
    fn name_of(&self, key: &[u8; 32]) -> Option<String> {
        self.roots()?.iter().find(|(_, k)| *k == key).map(|(n, _)| n.clone())
    }
}
