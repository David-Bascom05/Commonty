//! Git on this device (docs/design/git.md, API): the window's `git` command.
//! The member's own repositories are this device's copies, bare git
//! repositories in the app's data folder (`git/<owner>/<repo>.git`), read by
//! asking git (gitread.rs); other members' public repositories are read
//! from the site's API, by the app for the window. Nothing here is reached
//! while the app is locked
use crate::device::Device;
use crate::gitread::{git, git_at, language_of, Repo};
use commonty_app_core::git::{self as rules, Git};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// Hits a page of search answers (git.md, API)
pub const PAGE: usize = 20;
/// Most bytes the site's answer may be
const MOST_ANSWER: u64 = 16 << 20;

/// One member's repositories on this device
pub struct Repos {
    pub root: PathBuf,
    pub owner: String,
    /// the site, for clone addresses and the public API: https://git.<domain>
    pub site: String,
}

fn ref_or_id(at: &Option<String>) -> Result<Option<&str>, String> {
    match at.as_deref() {
        None | Some("") => Ok(None),
        Some(r) if rules::ref_ok(r) => Ok(Some(r)),
        Some(r) => Err(format!("{r} is not a branch, tag or commit")),
    }
}

fn path_of(p: &Option<String>) -> Result<Option<&str>, String> {
    match p.as_deref() {
        None | Some("") => Ok(None),
        Some(p) if rules::path_ok(p) => Ok(Some(p)),
        Some(p) => Err(format!("{p} is not a path in a repository")),
    }
}

fn mtime(p: &Path) -> u64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// one line of words, as long as a description may be
fn one_line(s: &str) -> String {
    let mut out: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    while out.len() > rules::MOST_DESCRIPTION {
        out.pop();
    }
    out
}

/// A search query: its words ("quoted phrases" whole) and its narrowing
/// words (`owner:`, `repo:`, `path:`, `lang:`, `topic:`)
#[derive(Debug, Default, PartialEq)]
pub struct Query {
    pub words: Vec<String>,
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub path: Option<String>,
    pub lang: Option<String>,
    pub topic: Option<String>,
}

impl Query {
    pub fn parse(q: &str) -> Query {
        let mut out = Query::default();
        let mut tokens = Vec::new();
        let mut cur = String::new();
        let mut quoted = false;
        for c in q.chars() {
            if c == '"' {
                quoted = !quoted;
                if !quoted && !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            } else if c.is_whitespace() && !quoted {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            } else {
                cur.push(c);
            }
        }
        if !cur.is_empty() {
            tokens.push(cur);
        }
        for t in tokens {
            let narrow = |k: &str| t.strip_prefix(k).filter(|v| !v.is_empty()).map(str::to_string);
            if let Some(v) = narrow("owner:") {
                out.owner = Some(v);
            } else if let Some(v) = narrow("repo:") {
                out.repo = Some(v);
            } else if let Some(v) = narrow("path:") {
                out.path = Some(v);
            } else if let Some(v) = narrow("lang:") {
                out.lang = Some(v);
            } else if let Some(v) = narrow("topic:") {
                out.topic = Some(v);
            } else if out.words.len() < 16 {
                out.words.push(t.to_lowercase());
            }
        }
        out
    }
}

fn facets(hits: &[Value]) -> Value {
    let mut owners: BTreeMap<String, u64> = BTreeMap::new();
    let mut languages: BTreeMap<String, u64> = BTreeMap::new();
    for h in hits {
        *owners.entry(h["owner"].as_str().unwrap_or_default().to_string()).or_default() += 1;
        let lang = h["language"].as_str().map(str::to_string).or_else(|| h["path"].as_str().and_then(language_of).map(str::to_string));
        if let Some(l) = lang {
            *languages.entry(l).or_default() += 1;
        }
    }
    json!({ "owners": owners, "languages": languages })
}

fn paged(hits: Vec<Value>, page: Option<u32>) -> Value {
    let page = page.unwrap_or(1).max(1) as usize;
    let f = facets(&hits);
    let total = hits.len();
    let shown: Vec<Value> = hits.into_iter().skip((page - 1) * PAGE).take(PAGE).collect();
    json!({ "total": total, "page": page, "hits": shown, "facets": f })
}

impl Repos {
    fn dir(&self, name: &str) -> Result<PathBuf, String> {
        if !rules::repo_ok(name) {
            return Err(format!("{name} is not a repository name: lowercase letters, digits, '.', '_' and '-'"));
        }
        Ok(self.root.join(&self.owner).join(format!("{name}.git")))
    }

    fn open(&self, name: &str) -> Result<Repo, String> {
        let d = self.dir(name)?;
        if !d.join("HEAD").is_file() {
            return Err(format!("no repository {}/{name} on this device", self.owner));
        }
        Ok(Repo::at(&d))
    }

    fn names(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(self.root.join(&self.owner))
            .map(|d| {
                d.flatten()
                    .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".git")).map(str::to_string))
                    .filter(|n| rules::repo_ok(n) && self.root.join(&self.owner).join(format!("{n}.git")).join("HEAD").is_file())
                    .collect()
            })
            .unwrap_or_default();
        out.sort();
        out
    }

    fn config(&self, r: &Repo, key: &str) -> Option<String> {
        r.out(&["config", "--get", key]).ok().map(|b| String::from_utf8_lossy(&b).trim().to_string())
    }

    /// One repository, as git.md's Repo
    pub fn info(&self, name: &str) -> Result<Value, String> {
        let r = self.open(name)?;
        let description = std::fs::read_to_string(r.dir.join("description"))
            .map(|d| one_line(&d))
            .ok()
            .filter(|d| !d.starts_with("Unnamed repository;"))
            .unwrap_or_default();
        let public = self.config(&r, "commonty.public").as_deref() == Some("true");
        let topics: Vec<String> = self.config(&r, "commonty.topics").map(|t| t.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect()).unwrap_or_default();
        let branches = r.refs("refs/heads/")?;
        let tags = r.out(&["for-each-ref", "--format=x", "refs/tags/"]).map(|b| b.iter().filter(|c| **c == b'\n').count()).unwrap_or(0);
        let default = r.default_branch();
        let updated = branches.iter().filter_map(|b| b["commit"]["committer"]["time"].as_u64()).max().unwrap_or_else(|| mtime(&r.dir));
        let head = r.resolve(None).ok();
        Ok(json!({
            "owner": self.owner, "name": name, "description": description, "topics": topics,
            "defaultBranch": default, "public": public, "updated": updated,
            "branches": branches.len(), "tags": tags,
            "cloneUrl": format!("{}/{}/{name}.git", self.site, self.owner),
            "conflicts": branches.iter().filter(|b| !b["conflictOf"].is_null()).map(|b| b["name"].clone()).collect::<Vec<_>>(),
            "language": head.as_deref().and_then(|h| r.language(h)),
            "commits": head.as_deref().map(|h| r.count(h)).unwrap_or(0),
        }))
    }

    pub fn list(&self) -> Vec<Value> {
        self.names().iter().filter_map(|n| self.info(n).ok()).collect()
    }

    /// Everything but `Public`
    pub fn handle(&self, op: &Git) -> Result<Value, String> {
        Ok(match op {
            Git::Repos => json!(self.list()),
            Git::Repo { repo } => self.info(repo)?,
            Git::Branches { repo } => json!(self.open(repo)?.refs("refs/heads/")?),
            Git::Tags { repo } => json!(self.open(repo)?.refs("refs/tags/")?),
            Git::Tree { repo, at, path } => self.open(repo)?.tree(ref_or_id(at)?, path_of(path)?)?,
            Git::Blob { repo, at, path } => {
                if !rules::path_ok(path) {
                    return Err(format!("{path} is not a path in a repository"));
                }
                self.open(repo)?.blob(ref_or_id(at)?, path)?
            }
            Git::Readme { repo, at } => self.open(repo)?.readme(ref_or_id(at)?)?,
            Git::Commits { repo, at, path, limit, after } => {
                let after = match after.as_deref() {
                    Some(a) if !rules::id_ok(a) => return Err("not a commit id".into()),
                    a => a,
                };
                let limit = limit.unwrap_or(30).clamp(1, 100) as usize;
                self.open(repo)?.commits(ref_or_id(at)?, path_of(path)?, limit, after)?
            }
            Git::Commit { repo, id } => {
                if !rules::id_ok(id) && !rules::ref_ok(id) {
                    return Err("not a commit".into());
                }
                self.open(repo)?.commit(id)?
            }
            Git::Last { repo, at, path } => self.open(repo)?.last(ref_or_id(at)?, path_of(path)?)?,
            Git::Paths { repo, at } => json!(self.open(repo)?.paths(ref_or_id(at)?)?),
            Git::Search { q, page } => self.search(q, *page),
            Git::SearchCode { q, page, repo } => self.search_code(q, *page, repo.as_deref())?,
            Git::Describe { repo, description, topics, default_branch } => {
                let r = self.open(repo)?;
                if let Some(d) = description {
                    std::fs::write(r.dir.join("description"), format!("{}\n", one_line(d))).map_err(|e| e.to_string())?;
                }
                if let Some(t) = topics {
                    let ok: Vec<&String> = t.iter().filter(|t| !t.is_empty() && t.len() <= 50 && t.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')).collect();
                    if ok.len() != t.len() || t.len() > 20 {
                        return Err("topics are a-z, 0-9 and '-', at most 20".into());
                    }
                    let joined = t.join(",");
                    r.out(&["config", "commonty.topics", &joined])?;
                }
                if let Some(b) = default_branch {
                    if !rules::ref_ok(b) || r.out(&["rev-parse", "--verify", "--quiet", &format!("refs/heads/{b}")]).is_err() {
                        return Err(format!("no branch {b}"));
                    }
                    r.out(&["symbolic-ref", "HEAD", &format!("refs/heads/{b}")])?;
                }
                self.info(repo)?
            }
            Git::Visibility { repo, public } => {
                let r = self.open(repo)?;
                r.out(&["config", "commonty.public", if *public { "true" } else { "false" }])?;
                self.info(repo)?
            }
            Git::Create { repo, description, public } => self.create(repo, description, *public)?,
            Git::Rename { repo, to } => {
                let from = self.open(repo)?;
                let dest = self.dir(to)?;
                if dest.exists() {
                    return Err(format!("{}/{to} is taken", self.owner));
                }
                std::fs::rename(&from.dir, &dest).map_err(|e| format!("not renamed: {e}"))?;
                self.info(to)?
            }
            Git::Delete { repo } => {
                let r = self.open(repo)?;
                std::fs::remove_dir_all(&r.dir).map_err(|e| format!("not deleted: {e}"))?;
                Value::Null
            }
            Git::NewBranch { repo, name, from } => {
                let r = self.open(repo)?;
                if !rules::ref_ok(name) || name.contains('@') {
                    return Err(format!("{name} is not a branch name"));
                }
                let ok = git_at(&r.dir).args(["check-ref-format", "--branch", name]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
                if !ok {
                    return Err(format!("{name} is not a branch name"));
                }
                if !rules::ref_ok(from) {
                    return Err(format!("{from} is not a branch, tag or commit"));
                }
                let commit = r.resolve(Some(from))?;
                let none = "0".repeat(commit.len());
                r.out(&["update-ref", &format!("refs/heads/{name}"), &commit, &none]).map_err(|_| format!("there is a branch {name} already"))?;
                r.refs(&format!("refs/heads/{name}"))?.into_iter().find(|b| b["name"] == name.as_str()).ok_or("the branch was not made")?
            }
            Git::DeleteBranch { repo, name } => {
                let r = self.open(repo)?;
                if !rules::ref_ok(name) {
                    return Err(format!("{name} is not a branch name"));
                }
                if *name == r.default_branch() {
                    return Err("the default branch stays".into());
                }
                r.out(&["update-ref", "-d", &format!("refs/heads/{name}")])?;
                Value::Null
            }
            Git::Public { .. } => return Err("not here".into()),
        })
    }

    fn create(&self, name: &str, description: &str, public: bool) -> Result<Value, String> {
        let d = self.dir(name)?;
        if d.exists() {
            return Err(format!("{}/{name} is taken", self.owner));
        }
        std::fs::create_dir_all(d.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
        let o = git()
            .args(["init", "--bare", "--quiet", "--initial-branch=main", "--"])
            .arg(&d)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if !o.status.success() {
            return Err(format!("not made: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        std::fs::write(d.join("description"), format!("{}\n", one_line(description))).map_err(|e| e.to_string())?;
        let r = Repo::at(&d);
        r.out(&["config", "commonty.public", if public { "true" } else { "false" }])?;
        self.info(name)
    }

    fn search(&self, q: &str, page: Option<u32>) -> Value {
        let query = Query::parse(q);
        if query.owner.as_deref().is_some_and(|o| o != self.owner) {
            return paged(vec![], page);
        }
        let mut hits: Vec<(u64, Value)> = Vec::new();
        for mut r in self.list() {
            let name = r["name"].as_str().unwrap_or_default().to_lowercase();
            let about = format!("{} {}", r["description"].as_str().unwrap_or_default(), r["topics"]).to_lowercase();
            if query.repo.as_deref().is_some_and(|x| x != name) {
                continue;
            }
            if query.lang.as_deref().is_some_and(|l| !r["language"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(l))) {
                continue;
            }
            if query.topic.as_deref().is_some_and(|t| !r["topics"].as_array().is_some_and(|a| a.iter().any(|x| x == t))) {
                continue;
            }
            let mut score = 0;
            let all = query.words.iter().all(|w| {
                if name.contains(w.as_str()) {
                    score += 3;
                    true
                } else if about.contains(w.as_str()) {
                    score += 2;
                    true
                } else if self.owner.contains(w.as_str()) {
                    score += 1;
                    true
                } else {
                    false
                }
            });
            if all {
                r["score"] = json!(score);
                hits.push((score, r));
            }
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1["updated"].as_u64().cmp(&a.1["updated"].as_u64())));
        paged(hits.into_iter().map(|(_, v)| v).collect(), page)
    }

    fn search_code(&self, q: &str, page: Option<u32>, only: Option<&str>) -> Result<Value, String> {
        let query = Query::parse(q);
        if query.owner.as_deref().is_some_and(|o| o != self.owner) || query.words.is_empty() {
            return Ok(paged(vec![], page));
        }
        let mut hits = Vec::new();
        for name in self.names() {
            if only.is_some_and(|o| o != name) || query.repo.as_deref().is_some_and(|x| x != name) {
                continue;
            }
            let r = self.open(&name)?;
            let Ok(commit) = r.resolve(None) else { continue };
            let branch = r.default_branch();
            for (path, lines) in r.grep(&commit, &query.words, query.path.as_deref()) {
                if query.lang.as_deref().is_some_and(|l| !language_of(&path).is_some_and(|x| x.eq_ignore_ascii_case(l))) {
                    continue;
                }
                let in_name = query.words.iter().filter(|w| path.to_lowercase().contains(w.as_str())).count();
                hits.push(json!({ "owner": self.owner, "repo": name, "path": path, "ref": branch, "score": 1 + in_name, "lines": lines }));
            }
        }
        hits.sort_by(|a, b| b["score"].as_u64().cmp(&a["score"].as_u64()));
        Ok(paged(hits, page))
    }
}

/// A GET of the site's API for the window, checked to be one the pages use
pub fn public(site: &str, path: &str, query: &BTreeMap<String, String>) -> Result<Value, String> {
    if !rules::public_ok(path, query) {
        return Err("not something the site answers".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut req = agent.get(&format!("{site}/api/v1/{path}"));
    for (k, v) in query {
        req = req.query(k, v);
    }
    let mut answer = req.header("accept", "application/json").call().map_err(|e| format!("the site did not answer: {e}"))?;
    let status = answer.status().as_u16();
    let body = answer.body_mut().with_config().limit(MOST_ANSWER).read_to_vec().map_err(|e| format!("the site's answer: {e}"))?;
    let v: Value = serde_json::from_slice(&body).map_err(|_| format!("the site answered {status}, not JSON"))?;
    if status != 200 {
        return Err(v["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("the site answered {status}")));
    }
    Ok(v)
}

impl Device {
    /// The member's repositories on this device
    pub(crate) fn repos(&self) -> Result<Repos, String> {
        self.with_client(|_| Ok(()))?;
        let me = self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or("this device is not signed in to an account")?;
        Ok(Repos { root: self.dir.join("git"), owner: me, site: self.git_site() })
    }

    pub(crate) fn git_site(&self) -> String {
        format!("https://git.{}", self.cfg.domain)
    }

    pub fn git(&self, op: &Git) -> Result<Value, String> {
        let repos = self.repos()?;
        match op {
            Git::Public { path, query } => public(&repos.site, path, query),
            _ => repos.handle(op),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_split_into_words_and_narrowing() {
        let q = Query::parse(r#"names "the table" owner:ann lang:Rust path:src x"#);
        assert_eq!(q.words, vec!["names", "the table", "x"]);
        assert_eq!(q.owner.as_deref(), Some("ann"));
        assert_eq!(q.lang.as_deref(), Some("Rust"));
        assert_eq!(q.path.as_deref(), Some("src"));
        assert_eq!(Query::parse("owner:").words, vec!["owner:"]);
    }

    #[test]
    fn descriptions_are_one_line_and_short() {
        assert_eq!(one_line("a\n b\tc"), "a b c");
        assert_eq!(one_line(&"x".repeat(400)).len(), rules::MOST_DESCRIPTION);
    }
}
