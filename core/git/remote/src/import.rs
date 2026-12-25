// Importing a repository from GitHub (docs/design/git.md, Importing from
// GitHub): its branches and tags, issues, pull requests, comments, labels and
// releases, into a repository of the member's own, on their device, with
// their keys. It may be run again: what is new is added, what GitHub changed
// is taken, and what was changed here is left as it is.
//
// Everything read from GitHub is text a stranger wrote. It names nobody here
// (no mentions), approves nothing (a review is kept as a comment), and runs
// nothing (no workflow is raised by these pushes).

use crate::app::Local;
use crate::collabapp::{held, patch_id, set, write_at, Held};
use crate::device::Settings;
use crate::gitcli::Git;
use crate::releases;
use crate::repo::{self, area, locate, Fresh, Loaded};
use crate::storage::Storage;
use commonty_git_core::collab::{self, Body, Field, Head, Kind, Method, Place, Ref, MOST_TEXT, MOST_TITLE};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const FOOT: &str = "Imported from ";
// the most pages of one list, 100 to a page
const MOST_PAGES: usize = 1000;
// the most numbers GitHub left unused that are filled so later ones line up
const MOST_GAP: u64 = 100;
const MOST_ASSET: u64 = 2 << 30;

pub struct Source<'a> {
    pub owner: &'a str,
    pub repo: &'a str,
    /// a GitHub token, for a private repository or a higher limit; never kept
    pub token: Option<&'a str>,
}

#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub repo: String,
    pub public: bool,
    pub refs: usize,
    pub issues: usize,
    pub pulls: usize,
    pub comments: usize,
    pub releases: usize,
    pub updated: usize,
    /// changed here since it was imported, and left so
    pub kept: Vec<String>,
    /// not brought, and why
    pub notes: Vec<String>,
}

/// `owner/name`, or its address on GitHub.
pub fn parse(from: &str) -> Result<(String, String), String> {
    let rest = from.trim().trim_end_matches('/');
    let rest = rest.strip_prefix("https://github.com/").or_else(|| rest.strip_prefix("github.com/")).unwrap_or(rest);
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let ok = |s: &str| !s.is_empty() && s.len() <= 100 && !s.starts_with(['.', '-']) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    match rest.split_once('/') {
        Some((o, r)) if ok(o) && ok(r) => Ok((o.into(), r.into())),
        _ => Err("name a GitHub repository as owner/name".into()),
    }
}

// GitHub's API for one repository; the token goes nowhere else
struct Api<'a> {
    base: String,
    token: Option<&'a str>,
}

impl Api<'_> {
    fn call(&self, path: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
        let url = format!("{}{path}", self.base);
        crate::may_reach(&url)?;
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let mut q = agent.get(&url).header("User-Agent", "commonty").header("Accept", accept);
        if let Some(t) = self.token {
            q = q.header("Authorization", &format!("Bearer {t}"));
        }
        let r = q.call().map_err(|e| format!("GitHub: {e}"))?;
        match r.status().as_u16() {
            200 => Ok(r),
            403 | 429 => Err("GitHub refused: its limit of requests is used up, or the token may not read this. Run the same import again later and it continues".into()),
            404 => Err(format!("GitHub has no {path}, or the token may not read it")),
            s => Err(format!("GitHub answered {s} for {path}")),
        }
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        let mut r = self.call(path, "application/vnd.github+json")?;
        let body = r.body_mut().with_config().limit(64 << 20).read_to_string().map_err(|e| format!("GitHub: {e}"))?;
        serde_json::from_str(&body).map_err(|_| "GitHub answered something else".to_string())
    }

    fn all(&self, path: &str) -> Result<Vec<Value>, String> {
        let join = if path.contains('?') { '&' } else { '?' };
        let mut out = Vec::new();
        for page in 1..=MOST_PAGES {
            let Value::Array(a) = self.get(&format!("{path}{join}per_page=100&page={page}"))? else { return Err("GitHub answered something else".into()) };
            let n = a.len();
            out.extend(a);
            if n < 100 {
                return Ok(out);
            }
        }
        Err(format!("{path}: more than this imports"))
    }
}

fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

// text as records hold it: no control bytes, and nobody mentioned (the names
// on GitHub are other people's than the same names here)
pub fn quiet(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut before = ' ';
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_control() && c != '\n' && c != '\t' {
            continue;
        }
        out.push(c);
        if c == '@' && !before.is_alphanumeric() && chars.peek().is_some_and(|n| n.is_alphanumeric()) {
            out.push('\u{200b}');
        }
        before = c;
    }
    out
}

fn cut(s: &str, most: usize) -> &str {
    let mut n = s.len().min(most);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

fn title_of(s: &str) -> String {
    let one: String = quiet(s).replace(['\n', '\t'], " ");
    let t = cut(one.trim(), MOST_TITLE).trim_end();
    if t.is_empty() {
        "(no title)".into()
    } else {
        t.into()
    }
}

fn h8(b: &[u8]) -> String {
    blake3::hash(b).to_hex()[..8].to_string()
}

// The line under everything imported: where it came from and whose it was,
// and what it was when written (`stamp`), by which a later import tells what
// was changed here from what GitHub changed.
fn footed(text: &str, url: &str, who: &str, date: &str, stamp: &str) -> String {
    let text = quiet(text);
    let text = cut(text.trim_end(), MOST_TEXT - 1024);
    format!("{text}\n\n{FOOT}{url} · by {who} · {date} · as {stamp}")
}

/// (text, url, stamp) of something this imports, or nothing.
fn unfooted(s: &[u8]) -> Option<(&str, &str, &str)> {
    let s = std::str::from_utf8(s).ok()?;
    let (text, line) = s.rsplit_once("\n\n")?;
    let line = line.strip_prefix(FOOT)?;
    if line.contains('\n') {
        return None;
    }
    let (url, rest) = line.split_once(" · ")?;
    let (_, stamp) = rest.rsplit_once(" · as ")?;
    Some((text, url, stamp))
}

// a footed text's own hash is the first part of its stamp: only a version
// the importer wrote has it, so it is what "unchanged here" is measured from
fn own(s: &[u8]) -> Option<(&str, &str)> {
    let (text, url, stamp) = unfooted(s)?;
    (stamp.split('.').next()? == h8(text.as_bytes())).then_some((url, stamp))
}

fn stamp(text: &str) -> String {
    // of the text exactly as `footed` will hold it
    let q = quiet(text);
    h8(cut(q.trim_end(), MOST_TEXT - 1024).as_bytes())
}

// What is here already, by the address on GitHub it came from. Only the
// member's own records count: anyone may write the same line in theirs.
#[derive(Default)]
struct Here {
    // url -> thread
    threads: BTreeMap<String, u64>,
    // url -> the comment or line comment
    said: BTreeMap<String, Ref>,
    // by url: the newest version the importer itself wrote: its stamp
    wrote: BTreeMap<String, (u64, String)>,
}

fn here(h: &Held, me: &crate::record::Key) -> Here {
    let mut out = Here::default();
    let mut note = |url: &str, seq: u64, stamp: &str| {
        if out.wrote.get(url).is_none_or(|(s, _)| *s <= seq) {
            out.wrote.insert(url.into(), (seq, stamp.into()));
        }
    };
    let mut threads = BTreeMap::new();
    let mut said = BTreeMap::new();
    for r in h.recs.iter().filter(|r| r.author == *me) {
        match &r.body {
            Body::Open(o) => {
                if let Some((url, s)) = own(&o.body) {
                    threads.insert(url.to_string(), o.number);
                    note(url, 0, s);
                }
            }
            Body::Comment { text, .. } | Body::Line { text, .. } => {
                if let Some((url, s)) = own(text) {
                    said.insert(url.to_string(), r.at);
                    note(url, 0, s);
                }
            }
            Body::Set(s) if matches!(s.field, Field::Body | Field::Edit) => {
                if let Some((url, st)) = own(&s.value) {
                    note(url, s.seq, st);
                }
            }
            _ => {}
        }
    }
    out.threads = threads;
    out.said = said;
    out
}

fn date(v: &Value, k: &str) -> String {
    cut(str_of(v, k), 10).to_string()
}

fn who(v: &Value) -> String {
    let l = v["user"]["login"].as_str().unwrap_or("someone");
    cut(&quiet(l), 64).replace(['\n', '\t', '·'], "")
}

// seconds since 1970 of GitHub's "2026-01-02T03:04:05Z"
fn seconds(s: &str) -> Option<u64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    u64::try_from(days * 86_400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?).ok()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()).collect()
}

fn hex40(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

// git talking to GitHub: nothing asked at a terminal, no credential helper,
// the token in the environment (not on the command line) for that host only,
// and no redirect to take it elsewhere
fn remote_git(git: &Git, local: &Local, token: Option<&str>) -> std::process::Command {
    let mut cmd = git.cmd();
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("GIT_ASKPASS", "true").env_remove("GIT_CONFIG_PARAMETERS").env_remove("GIT_TRACE_CURL");
    let mut config = vec![("credential.helper".to_string(), String::new()), ("http.followRedirects".into(), "false".into())];
    if let Some(t) = token {
        use base64::Engine;
        let basic = base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{t}"));
        config.push((format!("http.{}/.extraHeader", local.github), format!("Authorization: Basic {basic}")));
    }
    cmd.env("GIT_CONFIG_COUNT", config.len().to_string());
    for (i, (k, v)) in config.iter().enumerate() {
        cmd.env(format!("GIT_CONFIG_KEY_{i}"), k).env(format!("GIT_CONFIG_VALUE_{i}"), v);
    }
    cmd
}

#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mirrored {
    /// refs GitHub took
    pub sent: Vec<String>,
    /// refs left as GitHub has them, and why
    pub left: Vec<String>,
}

/// Sends a repository's branches and tags to a GitHub repository (git.md,
/// Mirroring to GitHub). Only forward: a ref is made, or a branch moved on
/// from a commit it holds; nothing is forced or deleted, so work done on
/// GitHub stays. A private repository goes only into a private one
pub fn mirror(c: &mut dyn Storage, local: &Local, repo: &str, to: Source) -> Result<Mirrored, String> {
    let api = Api { base: local.github_api.clone(), token: to.token };
    let about = api.get(&format!("/repos/{}/{}", to.owner, to.repo))?;
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    if !public && about["private"].as_bool() != Some(true) {
        return Err(format!("{repo} is private and {}/{} is not: not sent", to.owner, to.repo));
    }
    let (l, _) = local.fill(c, repo)?;
    let git = Git::at(&local.bare(repo));
    let url = format!("{}/{}/{}.git", local.github, to.owner, to.repo);
    let run = |args: &[&str]| -> Result<std::process::Output, String> {
        remote_git(&git, local, to.token).args(args).output().map_err(|e| format!("git: {e}"))
    };
    let o = run(&["ls-remote", "--refs", "--", &url])?;
    if !o.status.success() {
        return Err(format!("{url}: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    let theirs: BTreeMap<String, String> =
        String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split_once('\t')).map(|(id, name)| (name.to_string(), id.to_string())).collect();
    let mut report = Mirrored::default();
    let mut specs = Vec::new();
    for (name, id) in l.listing() {
        let branch = name.strip_prefix("refs/heads/");
        let tag = name.strip_prefix("refs/tags/");
        // what an import or the merge queue made for itself stays here
        if name.ends_with("^{}") || (branch.is_none() && tag.is_none()) || branch.is_some_and(|b| b.starts_with("queue/") || b.starts_with("pull/")) || tag.is_some_and(|t| t.starts_with("github-pull/") || t.starts_with("commonty-pin/")) {
            continue;
        }
        match theirs.get(&name) {
            Some(have) if *have == id => {}
            Some(have) if branch.is_some() && git.has(have) && git.is_ancestor(have, &id)? => specs.push(format!("{id}:{name}")),
            Some(_) => report.left.push(format!("{name}: GitHub has other work or a newer commit")),
            None => specs.push(format!("{id}:{name}")),
        }
    }
    if specs.is_empty() {
        return Ok(report);
    }
    // never --force: GitHub itself refuses anything that is not forward
    let mut args = vec!["push", "--porcelain", "--", url.as_str()];
    args.extend(specs.iter().map(String::as_str));
    let o = run(&args)?;
    let said = String::from_utf8_lossy(&o.stdout).into_owned();
    for line in said.lines() {
        let mut parts = line.split('\t');
        let (Some(flag), Some(refs)) = (parts.next(), parts.next()) else { continue };
        let name = refs.rsplit(':').next().unwrap_or(refs).to_string();
        if flag == "!" {
            report.left.push(format!("{name}: {}", parts.next().unwrap_or("refused")));
        } else {
            report.sent.push(name);
        }
    }
    if report.sent.is_empty() && !o.status.success() && report.left.is_empty() {
        return Err(format!("{url}: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(report)
}

struct Run<'a, 'b> {
    c: &'a mut dyn Storage,
    local: &'a Local,
    api: Api<'b>,
    // /repos/<owner>/<repo>, and the repository's address for footers
    path: String,
    web: String,
    repo: String,
    report: Report,
}

/// Imports `from` into the member's repository `into` (its GitHub name by
/// default). Private here unless `public` is asked for, and then only if
/// GitHub says it is public.
pub fn repository(c: &mut dyn Storage, local: &Local, from: Source, into: Option<&str>, public: bool) -> Result<Report, String> {
    let path = format!("/repos/{}/{}", from.owner, from.repo);
    let api = Api { base: local.github_api.clone(), token: from.token };
    let about = api.get(&path)?;
    if public && about["private"].as_bool() != Some(false) {
        return Err(format!("{}/{} is not public on GitHub, so it is not made public here", from.owner, from.repo));
    }
    let repo = into.unwrap_or(from.repo).to_string();
    let web = format!("https://github.com/{}/{}", from.owner, from.repo);
    let mut run = Run { c, local, api, path, web, repo, report: Report::default() };
    run.create(&about, public)?;
    run.code(&from, &about)?;
    run.talk()?;
    run.releases()?;
    Ok(run.report)
}

impl Run<'_, '_> {
    fn fresh(&mut self) -> Result<Fresh, String> {
        Ok(Fresh::sync(self.c, Settings::seen(&self.local.dir, &self.repo)?))
    }

    fn create(&mut self, about: &Value, public: bool) -> Result<(), String> {
        let private_there = about["private"].as_bool() != Some(false);
        let there = locate(self.c, &self.repo);
        let now_public = match &there.0 {
            Some(_) => {
                if there.1 && private_there {
                    return Err(format!("{} is public here and private on GitHub: not imported into it", self.repo));
                }
                there.1
            }
            None => {
                let d = format!("Imported from {}", self.web);
                let fresh = self.fresh()?;
                let m = repo::create(self.c, &self.repo, &self.local.username, &d, public, &fresh)?;
                Settings::remember(&self.local.dir, &self.repo, m.seq)?;
                public
            }
        };
        self.report.repo = format!("{}/{}", self.local.username, self.repo);
        self.report.public = now_public;
        Ok(())
    }

    // branches, tags and pull requests' commits, moved only forward: a ref
    // moved here stays. A pull request's own branch may be forced, if it is
    // still where the last import left it
    fn code(&mut self, from: &Source, about: &Value) -> Result<(), String> {
        let empty = self.listing()?.is_empty();
        self.local.fill(self.c, &self.repo)?;
        let git = Git::at(&self.local.bare(&self.repo));
        let url = format!("{}/{}/{}.git", self.local.github, from.owner, from.repo);
        crate::may_reach(&url).or_else(|e| if url.starts_with("file:") { Ok(()) } else { Err(e) })?;
        let mut cmd = remote_git(&git, self.local, from.token);
        let o = cmd
            .args(["fetch", "--quiet", "--no-tags", "--prune", "--", &url])
            .args(["+refs/heads/*:refs/import/heads/*", "+refs/tags/*:refs/import/tags/*", "+refs/pull/*/head:refs/import/pull/*"])
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if !o.status.success() {
            return Err(format!("{url}: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        let listed = self.listing()?;
        let theirs = self.fetched(&git)?;
        // a repository with other history is someone's work, not this one's
        if !empty && !listed.values().any(|have| theirs.values().any(|t| git.has(have) && (git.is_ancestor(have, t).unwrap_or(false) || git.is_ancestor(t, have).unwrap_or(false)))) {
            return Err(format!("{} holds other work: nothing of {} is in it. Import into a new repository", self.repo, self.web));
        }
        let mut updates = Vec::new();
        for (name, id) in &theirs {
            let Some(dst) = name.strip_prefix("refs/import/").filter(|n| n.starts_with("heads/") || n.starts_with("tags/")).map(|n| format!("refs/{n}")) else { continue };
            if listed.get(&dst).is_none_or(|have| have != id) {
                updates.push(repo::Update { src: Some(id.clone()), dst, force: false });
            }
        }
        self.push(&git, &listed, updates, &BTreeSet::new())?;
        if empty {
            let want = str_of(about, "default_branch");
            if want != "main" && commonty_git_core::name::branch_ok(want.as_bytes()) {
                let fresh = self.fresh()?;
                repo::describe(self.c, &self.repo, None, None, Some(want.into()), &fresh)?;
            }
        }
        Ok(())
    }

    fn listing(&mut self) -> Result<BTreeMap<String, String>, String> {
        let owner = self.c.owner();
        let signers = self.c.signers();
        let kept = self.local.kept(&self.repo);
        let (_, public) = locate(self.c, &self.repo);
        let l = Loaded::load(area(self.c, &self.repo, public).as_mut(), &owner, &self.repo, &signers).with_kept(&kept, &owner, &self.repo, &signers);
        Ok(l.listing().into_iter().filter(|(n, _)| n.starts_with("refs/") && !n.ends_with("^{}")).collect())
    }

    fn fetched(&self, git: &Git) -> Result<BTreeMap<String, String>, String> {
        let o = git.cmd().args(["for-each-ref", "--format=%(objectname) %(refname)", "refs/import/"]).output().map_err(|e| format!("git: {e}"))?;
        Ok(String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split_once(' ')).map(|(id, n)| (n.to_string(), id.to_string())).collect())
    }

    // pushed as the member's own push is, judged by the rules here; returns
    // the refs that did not move
    fn push(&mut self, git: &Git, listed: &BTreeMap<String, String>, updates: Vec<repo::Update>, forced: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
        let mut refused = BTreeSet::new();
        if updates.is_empty() {
            return Ok(refused);
        }
        let fresh = self.fresh()?;
        let kept = self.local.kept(&self.repo);
        let allow = |dst: &str, _: Option<u64>| forced.contains(dst);
        let (answers, _) = repo::push(self.c, git, &self.repo, &self.local.username, &updates, listed, &fresh, &kept, &allow);
        for (dst, a) in answers {
            match a {
                Ok(()) => self.report.refs += 1,
                Err(e) => {
                    self.report.kept.push(format!("{dst}: {e}"));
                    refused.insert(dst);
                }
            }
        }
        Ok(refused)
    }

    fn held(&mut self) -> Result<Held, String> {
        held(self.c, self.local, &self.local.username.clone(), &self.repo, true)?.ok_or_else(|| "this repository takes no issues".to_string())
    }

    // A batch is bounded in records and bytes. Comments are ordered by their
    // batch's time and then within it, so each batch of one write is a second
    // later than the one before (ending now)
    fn write(&mut self, h: &Held, records: &[Body]) -> Result<(), String> {
        let mut batches: Vec<Vec<Body>> = Vec::new();
        let mut size = 0;
        for r in records {
            let n = match r {
                Body::Comment { text, .. } | Body::Line { text, .. } => text.len(),
                Body::Set(s) => s.value.len(),
                Body::Open(o) => o.title.len() + o.body.len(),
                _ => 128,
            } + 256;
            match batches.last_mut() {
                Some(b) if b.len() < 200 && size + n <= 512 << 10 => b.push(r.clone()),
                _ => {
                    batches.push(vec![r.clone()]);
                    size = 0;
                }
            }
            size += n;
        }
        let first = repo::now().saturating_sub(batches.len().saturating_sub(1) as u64);
        for (k, b) in batches.iter().enumerate() {
            write_at(self.c, h, &self.repo, b, first + k as u64)?;
        }
        Ok(())
    }

    fn talk(&mut self) -> Result<(), String> {
        let path = self.path.clone();
        let issues = self.api.all(&format!("{path}/issues?state=all&sort=created&direction=asc"))?;
        let pulls: BTreeMap<u64, Value> = self
            .api
            .all(&format!("{path}/pulls?state=all&sort=created&direction=asc"))?
            .into_iter()
            .filter_map(|p| Some((p["number"].as_u64()?, p)))
            .collect();
        self.labels()?;
        self.threads(&issues, &pulls)?;
        self.said(&pulls)
    }

    fn labels(&mut self) -> Result<(), String> {
        let path = self.path.clone();
        let labels = self.api.all(&format!("{path}/labels"))?;
        if labels.is_empty() {
            return Ok(());
        }
        let h = self.held()?;
        let me = self.c.owner();
        let mut records = Vec::new();
        for l in labels {
            let name = label_name(str_of(&l, "name"));
            if name.is_empty() || h.fold.labels.iter().any(|l| l.name == name.as_bytes()) {
                continue;
            }
            let colour = str_of(&l, "color");
            let mut v = unhex(cut(colour, 6));
            v.resize(3, 0x88);
            v.extend(cut(&title_of(str_of(&l, "description")).replace("(no title)", ""), 100).bytes());
            records.push(set(&h, 0, Field::LabelDef, name.into_bytes(), v, &me)?);
        }
        self.write(&h, &records)
    }

    // issues and pull requests, in GitHub's order, so their numbers are
    // GitHub's where this repository's counter has given no others
    fn threads(&mut self, issues: &[Value], pulls: &BTreeMap<u64, Value>) -> Result<(), String> {
        if issues.is_empty() {
            return Ok(());
        }
        let h = self.held()?;
        let me = self.c.owner();
        let found = here(&h, &me);
        let counter = self.local.counter.clone().ok_or("this app cannot reach the number counter")?;
        let mut last = h.fold.threads.iter().map(|t| t.number).max().unwrap_or(0);
        for i in issues {
            let Some(number) = i["number"].as_u64() else { continue };
            let pull = pulls.get(&number);
            if i.get("pull_request").is_some() && pull.is_none() {
                continue;
            }
            let url = format!("{}/{}/{number}", self.web, if pull.is_some() { "pull" } else { "issues" });
            match found.threads.get(&url) {
                Some(n) => self.again(&h, &found, *n, &url, i, pull)?,
                None => {
                    while last + 1 < number && number - last - 1 <= MOST_GAP {
                        let op = crate::talk::numbered(counter.as_ref(), &h.rid, &me, Kind::Issue, &format!("Nothing on GitHub at #{}", last + 1), "", None)?;
                        last = op.number;
                        let gone = Body::Set(collab::Set { thread: op.number, field: Field::State, key: vec![], seq: 1, value: vec![2] });
                        self.write(&h, &[Body::Open(op), gone])?;
                    }
                    last = self.open(&h, &url, i, pull)?;
                    if last != number {
                        self.report.notes.push(format!("#{number} on GitHub is #{last} here"));
                    }
                }
            }
        }
        Ok(())
    }

    fn open(&mut self, h: &Held, url: &str, i: &Value, pull: Option<&Value>) -> Result<u64, String> {
        let me = self.c.owner();
        let counter = self.local.counter.clone().ok_or("this app cannot reach the number counter")?;
        let title = title_of(str_of(i, "title"));
        let text = str_of(i, "body");
        let labels = labels_of(i);
        let state = state_of(i);
        let mark = format!("{}.{}.{}.{}", stamp(text), h8(title.as_bytes()), state, h8(labels.join("\n").as_bytes()));
        let body = footed(text, url, &who(i), &date(i, "created_at"), &mark);
        let (kind, head, commits) = match pull {
            None => (Kind::Issue, None, None),
            Some(p) => {
                let (head, commits) = self.pull_head(p)?;
                (Kind::Pull, Some(head), commits)
            }
        };
        let op = crate::talk::numbered(counter.as_ref(), &h.rid, &me, kind, &title, &body, head)?;
        let n = op.number;
        let mut records = vec![Body::Open(op)];
        if let Some((head, base, patch)) = &commits {
            records.push(Body::Revision { thread: n, n: 1, head: head.clone(), base: base.clone(), patch: patch.clone() });
        }
        let first = |field, key: Vec<u8>, value: Vec<u8>| Body::Set(collab::Set { thread: n, field, key, seq: 1, value });
        for l in &labels {
            records.push(first(Field::Label, l.clone().into_bytes(), vec![1]));
        }
        match pull.filter(|p| p["merged_at"].is_string()) {
            Some(p) if commits.is_some() && hex40(str_of(p, "merge_commit_sha")) => {
                records.push(Body::Merged { thread: n, rev: 1, method: Method::Merge, commit: unhex(str_of(p, "merge_commit_sha")) });
            }
            _ if state != 0 => records.push(first(Field::State, vec![], vec![state])),
            _ => {}
        }
        if i["locked"].as_bool() == Some(true) {
            records.push(first(Field::Locked, vec![], vec![1]));
        }
        self.write(h, &records)?;
        if pull.is_some() {
            self.report.pulls += 1;
        } else {
            self.report.issues += 1;
        }
        Ok(n)
    }

    // a pull request's head: its branch if the branch is still at its commit,
    // else `pull/<n>` (kept as a branch while open, as a tag once closed and
    // no longer reached); and its first revision, when the commits are here
    #[allow(clippy::type_complexity)]
    fn pull_head(&mut self, p: &Value) -> Result<(Head, Option<(Vec<u8>, Vec<u8>, Vec<u8>)>), String> {
        let number = p["number"].as_u64().unwrap_or(0);
        let base_name = str_of(&p["base"], "ref");
        let sha = str_of(&p["head"], "sha");
        let named = str_of(&p["head"], "ref");
        let base_sha = str_of(&p["base"], "sha");
        let open = str_of(p, "state") == "open";
        let base = if commonty_git_core::name::branch_ok(base_name.as_bytes()) { base_name } else { "main" };
        let listed = self.listing()?;
        let git = Git::at(&self.local.bare(&self.repo));
        let same_repo = p["head"]["repo"]["full_name"].as_str() == p["base"]["repo"]["full_name"].as_str();
        let kept = same_repo && commonty_git_core::name::branch_ok(named.as_bytes()) && listed.get(&format!("refs/heads/{named}")).is_some_and(|t| t == sha);
        let branch = if kept { named.to_string() } else { format!("pull/{number}") };
        let head = Head { base: base.as_bytes().to_vec(), branch: branch.clone().into_bytes(), fork: None, draft: p["draft"].as_bool() == Some(true) };
        if !hex40(sha) || !git.has(sha) {
            self.report.notes.push(format!("#{number}: GitHub no longer has its commits"));
            return Ok((head, None));
        }
        if !kept {
            let reached = git.cmd().args(["for-each-ref", "--count=1", "--format=x", "--contains", sha, "refs/import/heads/", "refs/import/tags/"]).output().is_ok_and(|o| !o.stdout.is_empty());
            let dst = if open {
                Some(format!("refs/heads/pull/{number}"))
            } else {
                (!reached).then(|| format!("refs/tags/github-pull/{number}"))
            };
            if let Some(dst) = dst {
                if !listed.contains_key(&dst) {
                    self.push(&git, &listed, vec![repo::Update { src: Some(sha.into()), dst, force: false }], &BTreeSet::new())?;
                }
            }
        }
        let base_sha = if hex40(base_sha) && git.has(base_sha) { base_sha } else { sha };
        let patch = patch_id(&git, base_sha, sha).unwrap_or_else(|_| unhex(sha));
        Ok((head, Some((unhex(sha), unhex(base_sha), patch))))
    }

    // one imported before: what GitHub changed is taken where nothing changed
    // it here
    fn again(&mut self, h: &Held, found: &Here, n: u64, url: &str, i: &Value, pull: Option<&Value>) -> Result<(), String> {
        let Some(t) = h.fold.threads.iter().find(|t| t.number == n) else { return Ok(()) };
        let me = self.c.owner();
        let Some((_, mark)) = found.wrote.get(url) else { return Ok(()) };
        let mut was = mark.split('.');
        let (was_body, was_title, was_state, was_labels) = (was.next().unwrap_or(""), was.next().unwrap_or(""), was.next().and_then(|s| s.parse::<u8>().ok()).unwrap_or(0), was.next().unwrap_or(""));
        let title = title_of(str_of(i, "title"));
        let text = str_of(i, "body");
        let state = state_of(i);
        let labels = labels_of(i);
        let mut records = Vec::new();
        let now_text = unfooted(&t.body).map_or_else(|| String::from_utf8_lossy(&t.body).into_owned(), |(x, _, _)| x.to_string());
        let mut body_mark = was_body.to_string();
        let mut title_mark = was_title.to_string();
        let mut state_mark = was_state;
        let mut label_mark = was_labels.to_string();
        let mut body = now_text.clone();

        if stamp(text) != was_body {
            if h8(now_text.as_bytes()) == was_body {
                body = text.to_string();
                body_mark = stamp(text);
            } else {
                self.report.kept.push(format!("#{n}: its text was changed here"));
            }
        }
        if h8(title.as_bytes()) != was_title && t.title != title.as_bytes() {
            if h8(&t.title) == was_title {
                records.push(set(h, n, Field::Title, vec![], title.clone().into_bytes(), &me)?);
                title_mark = h8(title.as_bytes());
            } else {
                self.report.kept.push(format!("#{n}: its title was changed here"));
            }
        }
        // merged since: as GitHub has it, unless it was closed or merged here
        let merged = pull.filter(|p| p["merged_at"].is_string() && hex40(str_of(p, "merge_commit_sha")));
        if let Some(p) = merged.filter(|_| t.merged.is_none() && t.state == 0 && !t.revisions.is_empty()) {
            records.push(Body::Merged { thread: n, rev: t.revisions.len() as u64, method: Method::Merge, commit: unhex(str_of(p, "merge_commit_sha")) });
            state_mark = state;
        } else if state != was_state && state != t.state && merged.is_none() {
            if t.state == was_state && t.merged.is_none() {
                records.push(set(h, n, Field::State, vec![], vec![state], &me)?);
                state_mark = state;
            } else {
                self.report.kept.push(format!("#{n}: it was closed or reopened here"));
            }
        }
        let now_labels: Vec<String> = {
            let mut l: Vec<String> = t.labels.iter().map(|l| String::from_utf8_lossy(l).into_owned()).collect();
            l.sort();
            l
        };
        if h8(labels.join("\n").as_bytes()) != was_labels && labels != now_labels {
            if h8(now_labels.join("\n").as_bytes()) == was_labels {
                for l in labels.iter().filter(|l| !now_labels.contains(l)) {
                    records.push(set(h, n, Field::Label, l.clone().into_bytes(), vec![1], &me)?);
                }
                for l in now_labels.iter().filter(|l| !labels.contains(l)) {
                    records.push(set(h, n, Field::Label, l.clone().into_bytes(), vec![0], &me)?);
                }
                label_mark = h8(labels.join("\n").as_bytes());
            } else {
                self.report.kept.push(format!("#{n}: its labels were changed here"));
            }
        }
        if let Some(p) = pull.filter(|p| str_of(p, "state") == "open") {
            self.moved(t, p, &mut records)?;
        }
        let new_mark = format!("{body_mark}.{title_mark}.{state_mark}.{label_mark}");
        if new_mark != *mark {
            // a member's own text is never rewritten: the new marks wait in
            // the footer only while the text is still the importer's
            if h8(body.trim_end().as_bytes()) == body_mark || stamp(&body) == body_mark {
                records.push(set(h, n, Field::Body, vec![], footed(&body, url, &who(i), &date(i, "created_at"), &new_mark).into_bytes(), &me)?);
            }
        }
        if !records.is_empty() {
            self.report.updated += 1;
        }
        self.write(h, &records)
    }

    // an open pull request's commits moved on GitHub
    fn moved(&mut self, t: &collab::Thread, p: &Value, records: &mut Vec<Body>) -> Result<(), String> {
        let sha = str_of(&p["head"], "sha");
        let (Some(last), Some(head)) = (t.revisions.last(), t.head.as_ref()) else { return Ok(()) };
        let was: String = last.head.iter().map(|b| format!("{b:02x}")).collect();
        let git = Git::at(&self.local.bare(&self.repo));
        if t.state != 0 || t.merged.is_some() || was == sha || !hex40(sha) || !git.has(sha) {
            return Ok(());
        }
        let branch = String::from_utf8_lossy(&head.branch).into_owned();
        let dst = format!("refs/heads/{branch}");
        let listed = self.listing()?;
        match listed.get(&dst) {
            // already there: the branches' own push moved it
            Some(at) if at == sha => {}
            Some(at) if *at == was => {
                let force = !git.is_ancestor(at, sha)?;
                let forced = BTreeSet::from([dst.clone()]);
                let refused = self.push(&git, &listed, vec![repo::Update { src: Some(sha.into()), dst: dst.clone(), force }], &forced)?;
                if !refused.is_empty() {
                    return Ok(());
                }
            }
            _ => {
                self.report.kept.push(format!("#{}: its branch {branch} was changed here", t.number));
                return Ok(());
            }
        }
        let base_sha = str_of(&p["base"], "sha");
        let base_sha = if hex40(base_sha) && git.has(base_sha) { base_sha } else { sha };
        let patch = patch_id(&git, base_sha, sha).unwrap_or_else(|_| unhex(sha));
        records.push(Body::Revision { thread: t.number, n: t.revisions.len() as u64 + 1, head: unhex(sha), base: unhex(base_sha), patch });
        Ok(())
    }

    // comments, reviews and line comments
    fn said(&mut self, pulls: &BTreeMap<u64, Value>) -> Result<(), String> {
        let path = self.path.clone();
        let comments = self.api.all(&format!("{path}/issues/comments?sort=created&direction=asc"))?;
        let mut lines = self.api.all(&format!("{path}/pulls/comments?sort=created&direction=asc"))?;
        let mut reviews: Vec<(u64, Value)> = Vec::new();
        for n in pulls.keys() {
            reviews.extend(self.api.all(&format!("{path}/pulls/{n}/reviews"))?.into_iter().map(|r| (*n, r)));
        }
        if comments.is_empty() && lines.is_empty() && reviews.is_empty() {
            return Ok(());
        }
        let h = self.held()?;
        let me = self.c.owner();
        let found = here(&h, &me);
        // GitHub's number -> ours
        let ours: BTreeMap<u64, u64> = found
            .threads
            .iter()
            .filter_map(|(url, n)| Some((url.rsplit('/').next()?.parse().ok()?, *n)))
            .collect();
        let of = |v: &Value, k: &str| str_of(v, k).rsplit('/').next().and_then(|n| n.parse::<u64>().ok()).and_then(|n| ours.get(&n).map(|t| (n, *t)));
        let mut records = Vec::new();

        for c in &comments {
            let Some((g, n)) = of(c, "issue_url") else { continue };
            let kind = if pulls.contains_key(&g) { "pull" } else { "issues" };
            let url = format!("{}/{kind}/{g}#issuecomment-{}", self.web, c["id"].as_u64().unwrap_or(0));
            self.one(&h, &found, &url, c, "created_at", "", |text| Body::Comment { thread: n, text }, &mut records)?;
        }
        for (g, r) in &reviews {
            let Some(n) = ours.get(g).copied() else { continue };
            let said = match str_of(r, "state") {
                "APPROVED" => "Approved on GitHub.",
                "CHANGES_REQUESTED" => "Asked for changes on GitHub.",
                "COMMENTED" => "",
                _ => continue,
            };
            if said.is_empty() && str_of(r, "body").is_empty() {
                continue;
            }
            let url = format!("{}/pull/{g}#pullrequestreview-{}", self.web, r["id"].as_u64().unwrap_or(0));
            // a comment, not a review: it approves nothing here
            self.one(&h, &found, &url, r, "submitted_at", said, |text| Body::Comment { thread: n, text }, &mut records)?;
        }
        // first comments, then the replies, which name them
        lines.sort_by_key(|c| c["in_reply_to_id"].is_u64());
        let line_url = |web: &str, g: u64, id: u64| format!("{web}/pull/{g}#discussion_r{id}");
        let mut replies = Vec::new();
        for c in &lines {
            let Some((g, n)) = of(c, "pull_request_url") else { continue };
            let rev = h.fold.threads.iter().find(|t| t.number == n).map_or(0, |t| t.revisions.len() as u64);
            let url = line_url(&self.web, g, c["id"].as_u64().unwrap_or(0));
            if let Some(parent) = c["in_reply_to_id"].as_u64() {
                replies.push((g, n, rev, url, parent, c));
                continue;
            }
            let path = str_of(c, "path");
            let line = c["line"].as_u64().or_else(|| c["original_line"].as_u64()).and_then(|l| u32::try_from(l).ok()).filter(|l| *l > 0);
            let at = match line {
                Some(line) if rev > 0 && !path.is_empty() && path.len() < 4096 && !path.chars().any(char::is_control) => {
                    let start = c["start_line"].as_u64().and_then(|l| u32::try_from(l).ok()).filter(|s| *s <= line).unwrap_or(line);
                    Some(Place { path: path.as_bytes().to_vec(), line, start, new_side: str_of(c, "side") != "LEFT" })
                }
                _ => None,
            };
            let make = |text| match at {
                Some(at) => Body::Line { thread: n, rev, at: Some(at), reply: None, text },
                None => Body::Comment { thread: n, text },
            };
            self.one(&h, &found, &url, c, "created_at", "", make, &mut records)?;
        }
        self.in_order(&h, records)?;
        if replies.is_empty() {
            return Ok(());
        }
        // the first comments' records have names now
        let h = self.held()?;
        let found = here(&h, &me);
        let mut records = Vec::new();
        for (g, n, rev, url, parent, c) in replies {
            let first = found.said.get(&line_url(&self.web, g, parent)).copied();
            let make = |text| match first {
                Some(first) if rev > 0 => Body::Line { thread: n, rev, at: None, reply: Some(first), text },
                _ => Body::Comment { thread: n, text },
            };
            self.one(&h, &found, &url, c, "created_at", "", make, &mut records)?;
        }
        self.in_order(&h, records)
    }

    // each conversation in the order it was said
    fn in_order(&mut self, h: &Held, mut records: Vec<(String, Body)>) -> Result<(), String> {
        records.sort_by(|a, b| (a.1.thread(), &a.0).cmp(&(b.1.thread(), &b.0)));
        self.write(h, &records.into_iter().map(|(_, b)| b).collect::<Vec<_>>())
    }

    // a comment: written if new, edited if GitHub edited it and
    // nobody did here
    #[allow(clippy::too_many_arguments)]
    fn one(&mut self, h: &Held, found: &Here, url: &str, v: &Value, when: &str, said: &str, make: impl FnOnce(Vec<u8>) -> Body, records: &mut Vec<(String, Body)>) -> Result<(), String> {
        let text = str_of(v, "body");
        let text = match (said, text) {
            ("", t) => t.to_string(),
            (s, "") => s.to_string(),
            (s, t) => format!("{s}\n\n{t}"),
        };
        if text.is_empty() {
            return Ok(());
        }
        let mark = stamp(&text);
        let body = footed(&text, url, &who(v), &date(v, when), &mark).into_bytes();
        let Some(at) = found.said.get(url) else {
            records.push((str_of(v, when).to_string(), make(body)));
            self.report.comments += 1;
            return Ok(());
        };
        let was = found.wrote.get(url).map_or("", |(_, m)| m.as_str());
        if mark == was {
            return Ok(());
        }
        let now = h.fold.threads.iter().find_map(|t| {
            t.comments
                .iter()
                .find(|c| c.at == *at)
                .map(|c| (c.hidden, c.text.clone()))
        });
        match now {
            Some((0, now)) if unfooted(&now).is_some_and(|(x, _, _)| h8(x.as_bytes()) == was) => {
                let me = self.c.owner();
                records.push((str_of(v, when).to_string(), set(h, found.threads_of(h, *at), Field::Edit, collab::key_of(at), body, &me)?));
                self.report.updated += 1;
            }
            Some(_) => self.report.kept.push(format!("{url}: changed here")),
            None => {}
        }
        Ok(())
    }

    fn releases(&mut self) -> Result<(), String> {
        let path = self.path.clone();
        let mut there = self.api.all(&format!("{path}/releases"))?;
        there.reverse();
        if there.is_empty() {
            return Ok(());
        }
        let have: BTreeMap<String, releases::Release> = releases::list(self.c, &self.repo)?.into_iter().map(|r| (r.tag.clone(), r)).collect();
        let tags = self.listing()?;
        for r in there {
            let tag = str_of(&r, "tag_name").to_string();
            if r["draft"].as_bool() == Some(true) {
                continue;
            }
            if !tags.contains_key(&format!("refs/tags/{tag}")) {
                self.report.notes.push(format!("release {tag}: its tag is not here"));
                continue;
            }
            let url = format!("{}/releases/tag/{tag}", self.web);
            let text = str_of(&r, "body");
            let name = title_of(str_of(&r, "name")).replace("(no title)", &tag);
            let prerelease = r["prerelease"].as_bool() == Some(true);
            let files: Vec<&Value> = r["assets"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
            let listed: Vec<(&str, u64)> = files.iter().map(|a| (str_of(a, "name"), a["size"].as_u64().unwrap_or(0))).collect();
            let mark = format!("{}.{}", stamp(text), h8(format!("{name}\n{prerelease}\n{listed:?}").as_bytes()));
            if let Some(old) = have.get(&tag) {
                let Some((now, _, was)) = unfooted(old.notes.as_bytes()) else {
                    self.report.kept.push(format!("release {tag}: made here"));
                    continue;
                };
                if was == mark {
                    continue;
                }
                let was_parts = was.split_once('.').unwrap_or(("", ""));
                let held: Vec<(&str, u64)> = old.assets.iter().map(|a| (a.name.as_str(), a.size)).collect();
                if h8(now.as_bytes()) != was_parts.0 || h8(format!("{}\n{}\n{held:?}", old.name, old.prerelease).as_bytes()) != was_parts.1 {
                    self.report.kept.push(format!("release {tag}: changed here"));
                    continue;
                }
            }
            let mut assets = Vec::new();
            for a in &files {
                let Some(id) = a["id"].as_u64() else { continue };
                let size = a["size"].as_u64().unwrap_or(0);
                if size > MOST_ASSET {
                    self.report.notes.push(format!("release {tag}: {} is larger than this imports", str_of(a, "name")));
                    continue;
                }
                assets.push(self.asset(id, str_of(a, "name"), size)?);
            }
            let notes = footed(text, &url, &who_of_release(&r), &date(&r, "published_at"), &mark);
            let fresh = self.fresh()?;
            let new = releases::New {
                tag: tag.clone(),
                name,
                notes: cut(&notes, 125_000).to_string(),
                draft: false,
                prerelease,
                assets,
                now: seconds(str_of(&r, "published_at")).unwrap_or_else(repo::now),
            };
            releases::publish(self.c, &self.repo, new, &fresh)?;
            self.report.releases += 1;
        }
        Ok(())
    }

    // fetched by its number from the API this import speaks to (never from an
    // address the answer names, which would take the token with it)
    fn asset(&mut self, id: u64, name: &str, size: u64) -> Result<releases::Asset, String> {
        use std::io::Read;
        let mut r = self.api.call(&format!("{}/releases/assets/{id}", self.path), "application/octet-stream")?;
        let dir = self.local.dir.join("import");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join(format!("asset-{id}"));
        let done = (|| {
            let mut out = std::fs::File::create(&file).map_err(|e| e.to_string())?;
            let got = std::io::copy(&mut r.body_mut().with_config().limit(size + 1).reader().take(size + 1), &mut out).map_err(|e| format!("{name}: {e}"))?;
            if got != size {
                return Err(format!("{name}: GitHub gave {got} bytes of {size}"));
            }
            releases::upload(self.c, &self.repo, name, &file)
        })();
        let _ = std::fs::remove_file(&file);
        done
    }
}

impl Here {
    fn threads_of(&self, h: &Held, at: Ref) -> u64 {
        h.fold.threads.iter().find(|t| t.comments.iter().any(|c| c.at == at)).map_or(0, |t| t.number)
    }
}

fn who_of_release(r: &Value) -> String {
    let l = r["author"]["login"].as_str().unwrap_or("someone");
    cut(&quiet(l), 64).replace(['\n', '\t', '·'], "")
}

fn label_name(s: &str) -> String {
    cut(quiet(s).replace(['\n', '\t'], " ").trim(), 50).trim_end().to_string()
}

fn labels_of(i: &Value) -> Vec<String> {
    let mut l: Vec<String> = i["labels"].as_array().into_iter().flatten().map(|l| label_name(str_of(l, "name"))).filter(|n| !n.is_empty()).collect();
    l.sort();
    l.dedup();
    l
}

fn state_of(i: &Value) -> u8 {
    match (str_of(i, "state"), str_of(i, "state_reason")) {
        ("closed", "not_planned") => 2,
        ("closed", "duplicate") => 3,
        ("closed", _) => 1,
        _ => 0,
    }
}
