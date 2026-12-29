// Actions a repository's workflows use (docs/design/ci.md, Actions), on the
// owner's device. The repository's action lock is a signed record beside its
// other records; a `uses:` is pinned on first use: a Commonty repository's
// commit, or GitHub's action copied into a repository of the member's own
// (`github--<owner>--<repo>`, public, as the action is) and pinned to the
// exact commit. Each pinned commit gets a tag in the copy (`commonty-pin/<id>`)
// so it stays there whatever GitHub does to its refs. Updates are looked for
// and shown; a pin moves only when the person takes one, by a newer lock
// naming the commit it replaces (proof 10).

use crate::app::Local;
use crate::device::Settings;
use crate::gitcli::Git;
use crate::record::Key;
use crate::repo::{self, area, locate, Fresh, Loaded};
use crate::signed::{self, Record};
use crate::storage::Storage;
use commonty_ci_workflow::actions::{self as rules, Lock, Pin, Resolver, Source, CORE, CORE_OWNER};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// what a copy's description starts with: only such a repository is
/// fetched into
const COPY: &str = "Copy of https://github.com/";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionLock {
    pub owner: Key,
    /// the lock as the device keeps it; the record's signature is what
    /// counts here, the lock is signed again when a job carries it
    pub lock: Lock,
}

impl Record for ActionLock {
    const DIR: &'static str = "actions";
    fn owner(&self) -> Key {
        self.owner
    }
    fn repo(&self) -> &str {
        &self.lock.repository
    }
    fn name(&self) -> String {
        "lock".into()
    }
    fn seq(&self) -> u64 {
        self.lock.seq
    }
    fn shape_ok(&self) -> bool {
        self.lock.account == self.owner && self.lock.seq > 0 && self.lock.pins.len() <= 1000 && self.lock.shape_ok()
    }
    fn objects(&self) -> Vec<(String, u64)> {
        vec![]
    }
    fn renamed(&self, to: &str) -> Self {
        let mut lock = self.lock.clone();
        lock.repository = to.into();
        lock.signer = [0; 32];
        lock.sig.clear();
        ActionLock { owner: self.owner, lock }
    }
}

/// The repository's action lock: the newest record, or an empty one
pub fn lock(c: &mut dyn Storage, repo: &str) -> Result<Lock, String> {
    let owner = c.owner();
    let signers = c.signers();
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let mut a = area(c, repo, public);
    let newest = signed::newest::<ActionLock>(a.as_mut(), &owner, repo, &signers);
    Ok(newest.into_values().next().map(|r| r.lock).unwrap_or_else(|| Lock::empty(owner, repo)))
}

/// Stores `next` as the repository's lock: only a visible change from the
/// one there (every pin kept, a moved one naming what it replaces)
pub fn save(c: &mut dyn Storage, repo: &str, next: &Lock, fresh: &Fresh) -> Result<(), String> {
    let old = lock(c, repo)?;
    if old.seq > 0 && !rules::visible_change(&old, next) {
        return Err("the action lock changed here since it was read: try again".into());
    }
    let (meta, public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let mut unsigned = next.clone();
    unsigned.signer = [0; 32];
    unsigned.sig.clear();
    let r = ActionLock { owner: c.owner(), lock: unsigned };
    if !r.shape_ok() || !commonty_git_core::name::same_repo(&r.lock.repository, repo) {
        return Err("not an action lock for this repository".into());
    }
    let key = c.device_key();
    signed::put(area(c, repo, public).as_mut(), &r, key.as_ref())
}

/// The lock signed by this device, for a job to carry
pub fn signed_for_job(c: &dyn Storage, lock: &Lock) -> Lock {
    let key = c.device_key();
    lock.clone().sign_by(key.public(), &|m| key.sign(m))
}

/// git talking to another site with nothing of the member's: no credential
/// helper, no asking anyone, no system or personal config (whose insteadOf
/// or helpers could hand it the member's GitHub login)
fn anonymous(mut c: std::process::Command) -> std::process::Command {
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    c.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "true")
        .env("SSH_ASKPASS", "true")
        .env_remove("GIT_SSH_COMMAND")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_CONFIG_COUNT")
        .args(["-c", "credential.helper=", "-c", "core.askPass=true"]);
    c
}

/// Whether GitHub says owner/repo is public, asked without signing in (a
/// private repository is "not found" to anyone signed out). Anything but a
/// clear yes is no: a copy is public, so only public code goes into one
pub fn github_public(api: &str, owner: &str, repo: &str) -> Result<(), String> {
    crate::may_reach(api)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build()
        .into();
    let mut r = agent
        .get(&format!("{api}/repos/{owner}/{repo}"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "commonty")
        .call()
        .map_err(|e| format!("GitHub cannot say whether {owner}/{repo} is public: {e}"))?;
    let status = r.status().as_u16();
    let body = r.body_mut().with_config().limit(1 << 20).read_to_string().unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    if status == 200 && v["private"] == false && v["visibility"].as_str().is_none_or(|w| w == "public") {
        Ok(())
    } else if status == 404 {
        Err(format!("{owner}/{repo} is not a public GitHub repository"))
    } else {
        Err(format!("GitHub cannot say whether {owner}/{repo} is public (it answered {status}); not copied"))
    }
}

fn hex40(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The commit `reference` names at `url`, by git's ls-remote: a tag first
/// (peeled), then a branch. None when the repository or the ref is not there
pub fn ls_remote(url: &str, reference: &str) -> Result<Option<String>, String> {
    let wanted: Vec<String> = if hex40(reference) {
        vec!["HEAD".into()]
    } else {
        vec![format!("refs/tags/{reference}"), format!("refs/tags/{reference}^{{}}"), format!("refs/heads/{reference}")]
    };
    let o = anonymous(Git::default().cmd())
        .args(["ls-remote", "--", url])
        .args(&wanted)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !o.status.success() {
        let why = String::from_utf8_lossy(&o.stderr).to_lowercase();
        if why.contains("not found") || why.contains("404") || why.contains("does not exist") || why.contains("does not appear to be a git repository") {
            return Ok(None);
        }
        return Err(format!("{url}: {}", why.trim()));
    }
    let listed: BTreeMap<String, String> = String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .filter(|(id, _)| hex40(id))
        .map(|(id, name)| (name.to_string(), id.to_string()))
        .collect();
    if hex40(reference) {
        // the repository is there; the commit is fetched by its id when used
        return Ok((!listed.is_empty()).then(|| reference.to_string()));
    }
    let tag = format!("refs/tags/{reference}");
    Ok(listed
        .get(&format!("{tag}^{{}}"))
        .or_else(|| listed.get(&tag))
        .or_else(|| listed.get(&format!("refs/heads/{reference}")))
        .cloned())
}

/// Resolving for one member's device: their own repositories from storage,
/// anyone's public ones from the site, GitHub's copied in
pub struct Device<'a> {
    pub c: &'a mut dyn Storage,
    pub local: &'a Local,
}

impl Device<'_> {
    fn site(&self) -> String {
        self.local.site.clone().unwrap_or_else(|| rules::SERVER.into())
    }

    /// GitHub's owner/repo fetched into its copy, the copy made first if
    /// there is none; the commit `reference` names, tagged in the copy so
    /// it stays. Branches and tags go across where they only move forward.
    pub fn copy(&mut self, owner: &str, name: &str, reference: &str) -> Result<(String, String), String> {
        let copy = rules::copy_name(owner, name).ok_or_else(|| format!("{owner}/{name}: no Commonty name fits a copy of it"))?;
        let url = format!("{}/{owner}/{name}.git", self.local.github);
        // the copy is public: only what GitHub shows anyone goes into it
        github_public(&self.local.github_api, owner, name)?;
        let fresh = Fresh::sync(self.c, Settings::seen(&self.local.dir, &copy)?);
        match locate(self.c, &copy).0 {
            Some((_, m)) if !m.description.starts_with(COPY) => {
                return Err(format!("{copy} is a repository of yours, not a copy of {owner}/{name}"));
            }
            Some(_) => {}
            None => {
                let m = repo::create(self.c, &copy, &self.local.username, &format!("{COPY}{owner}/{name}, for GitHub Actions"), true, &fresh)?;
                Settings::remember(&self.local.dir, &copy, m.seq)?;
            }
        }
        self.local.fill(self.c, &copy)?;
        let bare = self.local.bare(&copy);
        let git = Git::at(&bare);
        let fetched = anonymous(git.cmd())
            .args(["fetch", "--quiet", "--no-tags", "--", &url, "+refs/heads/*:refs/import/heads/*", "+refs/tags/*:refs/import/tags/*"])
            .output()
            .map_err(|e| format!("git: {e}"))?;
        let result = (|| {
            if !fetched.status.success() {
                return Err(format!("{url}: {}", String::from_utf8_lossy(&fetched.stderr).trim()));
            }
            let commit = if hex40(reference) {
                // only a commit the repository's own branches or tags reach:
                // GitHub serves a fork's commits by id under the upstream's
                // name too (an impostor commit)
                let have = git.cmd().args(["cat-file", "-e", &format!("{reference}^{{commit}}")]).status().is_ok_and(|s| s.success());
                let reached = git
                    .cmd()
                    .args(["for-each-ref", "--count=1", "--format=%(refname)", "--contains", reference, "refs/import/"])
                    .output()
                    .is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
                if !have || !reached {
                    return Err(format!("{owner}/{name}: no branch or tag of it holds commit {reference}"));
                }
                reference.to_string()
            } else {
                let peel = |r: String| {
                    git.cmd()
                        .args(["rev-parse", "--verify", "-q", &format!("{r}^{{commit}}")])
                        .output()
                        .ok()
                        .filter(|o| o.status.success())
                        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                };
                peel(format!("refs/import/tags/{reference}"))
                    .or_else(|| peel(format!("refs/import/heads/{reference}")))
                    .ok_or_else(|| format!("{owner}/{name} has no tag or branch {reference}"))?
            };
            self.push_copy(&copy, &git, &commit)?;
            Ok((format!("{}/{copy}", self.local.username), commit))
        })();
        // the fetched names are only for the push
        if let Ok(o) = git.cmd().args(["for-each-ref", "--format=delete %(refname)", "refs/import/"]).output() {
            use std::io::Write;
            if let Ok(mut child) = git.cmd().args(["update-ref", "--stdin"]).stdin(std::process::Stdio::piped()).spawn() {
                if let Some(mut i) = child.stdin.take() {
                    let _ = i.write_all(&o.stdout);
                }
                let _ = child.wait();
            }
        }
        result
    }

    fn push_copy(&mut self, copy: &str, git: &Git, commit: &str) -> Result<(), String> {
        let owner = self.c.owner();
        let signers = self.c.signers();
        let kept = self.local.kept(copy);
        let (_, public) = locate(self.c, copy);
        let l = Loaded::load(area(self.c, copy, public).as_mut(), &owner, copy, &signers).with_kept(&kept, &owner, copy, &signers);
        let listed: BTreeMap<String, String> = l.listing().into_iter().collect();
        let out = git
            .cmd()
            .args(["for-each-ref", "--format=%(objectname) %(refname)", "refs/import/"])
            .output()
            .map_err(|e| e.to_string())?;
        let pin = format!("refs/tags/commonty-pin/{commit}");
        let mut updates = vec![];
        if !listed.contains_key(&pin) {
            updates.push(repo::Update { src: Some(commit.into()), dst: pin.clone(), force: false });
        }
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let Some((id, name)) = line.split_once(' ') else { continue };
            let dst = match name.strip_prefix("refs/import/") {
                Some(rest) if rest.starts_with("heads/") || rest.starts_with("tags/") => format!("refs/{rest}"),
                _ => continue,
            };
            if dst.starts_with("refs/tags/commonty-pin/") || listed.get(&dst).is_some_and(|have| have == id) {
                continue;
            }
            updates.push(repo::Update { src: Some(id.into()), dst, force: false });
        }
        if updates.is_empty() {
            return Ok(());
        }
        let fresh = Fresh::sync(self.c, Settings::seen(&self.local.dir, copy)?);
        // nothing is forced or deleted: a ref GitHub moved backwards stays
        let (answers, _) = repo::push(self.c, git, copy, &self.local.username, &updates, &listed, &fresh, &kept, &|_, _: Option<u64>| false);
        for (dst, a) in answers {
            if dst == pin {
                a.map_err(|e| format!("{copy}: the pinned commit was not stored: {e}"))?;
            }
        }
        Ok(())
    }
}

impl Device<'_> {
    /// In the member's own repository of that name, the commit `reference`
    /// names, if any; None when it is another's or there is no such one
    fn own(&mut self, owner: &str, repo: &str, reference: &str) -> Result<Option<Option<String>>, String> {
        // names are not case sensitive, here as on GitHub
        if !owner.eq_ignore_ascii_case(&self.local.username) || locate(self.c, repo).0.is_none() {
            return Ok(None);
        }
        self.local.mirror(self.c, repo)?;
        Ok(Some(if hex40(reference) {
            Some(reference.to_string())
        } else {
            let git = Git::at(&self.local.bare(repo));
            let peel = |r: String| {
                git.cmd()
                    .args(["rev-parse", "--verify", "-q", &format!("{r}^{{commit}}")])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            };
            peel(format!("refs/tags/{reference}")).or_else(|| peel(format!("refs/heads/{reference}")))
        }))
    }
}

/// Why owner/repo cannot be used, when it is a member's and not public at
/// `local`'s site: nobody outside is asked about it then. An error while it
/// cannot be told whether the owner is a member
pub fn hidden(local: &Local, owner: &str, repo: &str) -> Result<Option<String>, String> {
    let untold = || format!("whether {owner} is a member here cannot be told now, so {owner}/{repo} is not looked for");
    let names = local.names.as_ref().ok_or_else(untold)?;
    if names.key_of(&owner.to_ascii_lowercase()).is_none() {
        // a log that was read has this member's own name
        return names.key_of(&local.username).map(|_| None).ok_or_else(untold);
    }
    let site = local.site.as_deref().unwrap_or(rules::SERVER);
    let shown = ls_remote(&format!("{site}/{owner}/{repo}.git"), &"0".repeat(40))?.is_some();
    Ok((!shown).then(|| format!("{owner}/{repo}: this repository is private or does not exist (one on GitHub is written github.com/{owner}/{repo})")))
}

impl Resolver for Device<'_> {
    fn commonty(&mut self, owner: &str, repo: &str, reference: &str) -> Result<Option<String>, String> {
        if let Some(commit) = self.own(owner, repo, reference)? {
            return commit.map(Some).ok_or_else(|| format!("your repository {repo} has no tag or branch {reference}"));
        }
        let found = ls_remote(&format!("{}/{owner}/{repo}.git", self.site()), reference)?;
        match found {
            None => hidden(self.local, owner, repo)?.map_or(Ok(None), Err),
            found => Ok(found),
        }
    }

    fn import(&mut self, owner: &str, repo: &str, reference: &str) -> Result<(String, String), String> {
        self.copy(owner, repo, reference)
    }
}

/// The lock with every `uses:` of the workflow files pinned, importing what
/// is new; the workflows whose actions could not be pinned, with why
pub fn for_workflows(c: &mut dyn Storage, local: &Local, repo: &str, files: &[(String, Vec<u8>)]) -> Result<(Lock, Vec<(String, String)>), String> {
    let old = lock(c, repo)?;
    let mut next = old.clone();
    let mut failed = Vec::new();
    {
        let mut d = Device { c: &mut *c, local };
        for (path, bytes) in files {
            let Ok(uses) = rules::all_of(bytes) else { continue };
            match rules::resolve(&next, &uses, &mut d) {
                Ok(l) => next = l,
                Err(e) => failed.push((path.clone(), format!("actions: {e}"))),
            }
        }
    }
    if next.seq != old.seq {
        let fresh = Fresh::sync(c, Settings::seen(&local.dir, repo)?);
        save(c, repo, &next, &fresh)?;
    }
    Ok((next, failed))
}

/// One pin as the page shows it
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Pinned {
    /// `[github.com/]owner/repo@ref`, as workflows write it
    pub uses: String,
    /// "commonty", "github" or "core"
    pub source: String,
    /// where its code is on Commonty
    pub at: String,
    pub commit: String,
    pub replaces: Option<String>,
    /// the commit the ref names now, when it differs (updates only)
    pub latest: Option<String>,
}

fn pinned(k: &str, p: &Pin) -> Pinned {
    let (source, at) = match &p.source {
        Source::Commonty => ("commonty", format!("{}/{}", p.owner, p.repo)),
        Source::GitHub { copy } => ("github", copy.clone()),
        Source::Core(name) => ("core", format!("{CORE_OWNER}/{name}")),
    };
    Pinned { uses: k.into(), source: source.into(), at, commit: p.commit.clone(), replaces: p.replaces.clone(), latest: None }
}

pub fn list(c: &mut dyn Storage, repo: &str) -> Result<Vec<Pinned>, String> {
    Ok(lock(c, repo)?.pins.iter().map(|(k, p)| pinned(k, p)).collect())
}

/// The pins whose ref names another commit now, looked up, never taken
pub fn updates(c: &mut dyn Storage, local: &Local, repo: &str) -> Result<Vec<Pinned>, String> {
    let l = lock(c, repo)?;
    let mut d = Device { c, local };
    let mut out = Vec::new();
    for (k, p) in &l.pins {
        if hex40(&p.reference) {
            continue;
        }
        let latest = match &p.source {
            Source::Core(name) => d.commonty(CORE_OWNER, name, "main")?,
            // a ref that is gone from it is no update
            Source::Commonty => match d.own(&p.owner, &p.repo, &p.reference)? {
                Some(commit) => commit,
                None => d.commonty(&p.owner, &p.repo, &p.reference)?,
            },
            Source::GitHub { .. } => ls_remote(&format!("{}/{}/{}.git", d.local.github, p.owner, p.repo), &p.reference)?,
        };
        if let Some(latest) = latest.filter(|l| *l != p.commit) {
            out.push(Pinned { latest: Some(latest), ..pinned(k, p) });
        }
    }
    Ok(out)
}

/// Takes the update of one pin to `to`, the commit the person was shown:
/// copied in first for GitHub's, then a newer lock naming what it replaces
pub fn take(c: &mut dyn Storage, local: &Local, repo: &str, uses: &str, to: &str) -> Result<Pinned, String> {
    let l = lock(c, repo)?;
    let p = l.pins.get(uses).ok_or_else(|| format!("{uses} is not pinned in {repo}"))?.clone();
    let now = {
        let mut d = Device { c: &mut *c, local };
        match &p.source {
            Source::Core(name) => d.commonty(CORE_OWNER, name, "main")?,
            Source::Commonty => d.commonty(&p.owner, &p.repo, &p.reference)?,
            Source::GitHub { .. } => Some(d.copy(&p.owner, &p.repo, &p.reference)?.1),
        }
    };
    if now.as_deref() != Some(to) {
        return Err(format!("{uses} names {} now, not the commit shown: look again", now.as_deref().unwrap_or("nothing")));
    }
    let next = l.moved(uses, to)?;
    let fresh = Fresh::sync(c, Settings::seen(&local.dir, repo)?);
    save(c, repo, &next, &fresh)?;
    Ok(pinned(uses, &next.pins[uses]))
}

/// Pins one `uses:` now, before any workflow runs it
pub fn add(c: &mut dyn Storage, local: &Local, repo: &str, uses: &str) -> Result<Pinned, String> {
    let rules::Uses::Remote { github, owner, repo: name, reference, .. } = rules::parse(uses)? else {
        return Err(format!("{uses}: only another repository's action is pinned"));
    };
    let k = rules::key(github, &owner, &name, &reference);
    let (l, failed) = for_workflows(c, local, repo, &[("uses".into(), format!("steps: [{{uses: {k}}}]").into_bytes())])?;
    if let Some((_, why)) = failed.into_iter().next() {
        return Err(why);
    }
    l.pins.get(&k).map(|p| pinned(&k, p)).ok_or_else(|| format!("{k} was not pinned"))
}

/// GitHub's actions answered by Commonty's own (the page lists them)
pub fn core() -> Vec<(String, String)> {
    CORE.iter().map(|(o, r, c)| (format!("{o}/{r}"), format!("{CORE_OWNER}/{c}"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_record_renames_unsigned() {
        let l = Lock::empty([3; 32], "tool")
            .with(false, Pin { owner: "a".into(), repo: "b".into(), reference: "v1".into(), source: Source::Commonty, commit: "1".repeat(40), replaces: None })
            .unwrap();
        let r = ActionLock { owner: [3; 32], lock: l };
        assert!(r.shape_ok());
        let moved = r.renamed("other");
        assert_eq!(moved.repo(), "other");
        assert!(moved.shape_ok() && moved.lock.sig.is_empty());
        let mut wrong = r.clone();
        wrong.lock.account = [4; 32];
        assert!(!wrong.shape_ok());
        let mut bad_key = r.clone();
        let p = bad_key.lock.pins.remove("a/b@v1").unwrap();
        bad_key.lock.pins.insert("x/y@v1".into(), p);
        assert!(!bad_key.shape_ok());
    }

    #[test]
    fn talks_to_github_signed_out() {
        let c = anonymous(Git::default().cmd());
        let envs: BTreeMap<String, Option<String>> = c
            .get_envs()
            .map(|(k, v)| (k.to_string_lossy().into(), v.map(|v| v.to_string_lossy().into())))
            .collect();
        assert_eq!(envs["GIT_CONFIG_NOSYSTEM"].as_deref(), Some("1"));
        assert!(envs["GIT_CONFIG_GLOBAL"].is_some());
        assert_eq!(envs["GIT_TERMINAL_PROMPT"].as_deref(), Some("0"));
        assert_eq!(envs["GIT_CONFIG_PARAMETERS"], None);
        let args: Vec<String> = c.get_args().map(|a| a.to_string_lossy().into()).collect();
        assert!(args.windows(2).any(|w| w == ["-c", "credential.helper="]));
        // nobody answers: not confirmed public, so no
        assert!(github_public("http://127.0.0.1:9", "a", "b").is_err());
    }

    #[test]
    fn ls_remote_of_a_local_repository() {
        let dir = std::env::temp_dir().join(format!("commonty-actions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| {
            let o = std::process::Command::new("git")
                .current_dir(&dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "init.defaultBranch=main"])
                .args(args)
                .output()
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        g(&["init", "-q"]);
        g(&["commit", "-q", "--allow-empty", "-m", "one"]);
        let one = g(&["rev-parse", "HEAD"]);
        g(&["tag", "-a", "v1", "-m", "v1"]);
        g(&["commit", "-q", "--allow-empty", "-m", "two"]);
        let two = g(&["rev-parse", "HEAD"]);
        let url = dir.to_string_lossy().to_string();
        // an annotated tag is its commit; a branch its tip
        assert_eq!(ls_remote(&url, "v1").unwrap(), Some(one.clone()));
        assert_eq!(ls_remote(&url, "main").unwrap(), Some(two));
        assert_eq!(ls_remote(&url, "v9").unwrap(), None);
        assert_eq!(ls_remote(&url, &one).unwrap(), Some(one));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
