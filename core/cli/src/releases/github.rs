//! Putting a release's files on GitHub without tripping its secondary rate
//! limit: a few at a time, spaced out, waiting as long as GitHub asks when it
//! answers 403 or 429, and keeping what an earlier try already uploaded. A
//! release stays a draft until every file is there and checked
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const API: &str = "https://api.github.com";

/// Between curl's answer and what it says about it
const MARK: &str = "\u{1f}commonty\u{1f}";

#[derive(Clone, Debug)]
pub struct Pace {
    /// Uploads at once
    pub workers: usize,
    /// Between the starts of two requests
    pub gap: Duration,
    /// The first wait after a rate limit that names no time; doubles each time
    pub limited: Duration,
    /// The first wait after a dropped connection or a 5xx; doubles each time
    pub failed: Duration,
    /// The most a doubling wait grows to
    pub longest: Duration,
    /// Tries of one request
    pub tries: u32,
}

impl Default for Pace {
    // GitHub's guidance: under 80 content-creating requests a minute, and at
    // least a minute's wait after a limit that names no time
    fn default() -> Self {
        Pace {
            workers: 3,
            gap: Duration::from_secs(1),
            limited: Duration::from_secs(60),
            failed: Duration::from_secs(5),
            longest: Duration::from_secs(900),
            tries: 10,
        }
    }
}

impl Pace {
    /// For a stand-in on this machine (the VM tests'): there is nobody to be
    /// polite to, and a release's twenty-odd questions cost a second each
    fn stand_in() -> Self {
        Pace {
            gap: Duration::ZERO,
            ..Pace::default()
        }
    }
}

pub struct Client {
    api: String,
    token: String,
    pace: Pace,
    /// When the next request may start: the pacing, and any wait GitHub asked for
    next: Mutex<Instant>,
}

struct Answer {
    /// 0: no answer at all
    status: u32,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Result<Value> {
        serde_json::from_slice(&self.body).context("GitHub's answer is not JSON")
    }

    fn says(&self) -> String {
        let text = serde_json::from_slice::<Value>(&self.body)
            .ok()
            .and_then(|v| v["message"].as_str().map(String::from))
            .unwrap_or_else(|| String::from_utf8_lossy(&self.body).into_owned());
        format!(
            "{}: {}",
            self.status,
            text.chars().take(300).collect::<String>()
        )
    }
}

enum Body<'a> {
    None,
    Json(Value),
    File(&'a Path),
}

/// Whether an answer is a rate limit, and how long it asks to wait if it says
fn limit(answer: &Answer, now: u64) -> Option<Option<Duration>> {
    if answer.status != 403 && answer.status != 429 {
        return None;
    }
    let header = |name: &str| answer.headers.get(name).map(|v| v.trim());
    if let Some(secs) = header("retry-after").and_then(|v| v.parse::<u64>().ok()) {
        return Some(Some(Duration::from_secs(secs)));
    }
    if header("x-ratelimit-remaining") == Some("0") {
        if let Some(reset) = header("x-ratelimit-reset").and_then(|v| v.parse::<u64>().ok()) {
            return Some(Some(Duration::from_secs(reset.saturating_sub(now) + 1)));
        }
    }
    let body = String::from_utf8_lossy(&answer.body).to_lowercase();
    (answer.status == 429 || body.contains("rate limit")).then_some(None)
}

fn doubled(first: Duration, n: u32, most: Duration) -> Duration {
    first.saturating_mul(1 << n.min(16)).min(most)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn encode(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Debug)]
struct Asset {
    id: u64,
    size: u64,
    state: String,
    /// sha256:<hex>, which GitHub gives for assets uploaded since mid-2025
    digest: Option<String>,
}

struct Local {
    path: PathBuf,
    name: String,
    size: u64,
    digest: String,
}

impl Local {
    fn read(path: &Path) -> Result<Local> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .context("a file name")?
            .to_string();
        let mut hash = Sha256::new();
        let mut file = std::fs::File::open(path).with_context(|| format!("{}", path.display()))?;
        let size = std::io::copy(&mut file, &mut hash)?;
        let digest = format!("sha256:{}", hex::encode(hash.finalize()));
        Ok(Local {
            path: path.to_path_buf(),
            name,
            size,
            digest,
        })
    }

    /// An upload of this very file: the size, and the content where GitHub says
    fn is(&self, asset: &Asset) -> bool {
        asset.state == "uploaded"
            && asset.size == self.size
            && asset.digest.as_ref().is_none_or(|d| *d == self.digest)
    }
}

struct Draft {
    id: u64,
    upload: String,
    draft: bool,
    /// published under GitHub's immutable releases: its files can never
    /// change, nor be added to
    immutable: bool,
}

/// Only a test's own server: plain http on 127.0.0.1, a port and nothing else
fn loopback(api: &str) -> bool {
    api.strip_prefix("http://127.0.0.1:")
        .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
}

impl Client {
    pub fn new(api: &str, token: &str, pace: Pace) -> Client {
        Client {
            api: api.trim_end_matches('/').to_string(),
            token: token.to_string(),
            pace,
            next: Mutex::new(Instant::now()),
        }
    }

    /// GitHub, with the token `gh` signs in with
    pub fn from_env() -> Result<Client> {
        // a VM test answers for GitHub on its own loopback address; the token
        // is never read for it, so it goes nowhere but api.github.com
        if let Ok(api) = std::env::var("COMMONTY_GITHUB_API") {
            if !loopback(&api) {
                bail!("COMMONTY_GITHUB_API may only name http://127.0.0.1:<port>");
            }
            return Ok(Client::new(&api, "", Pace::stand_in()));
        }
        let token = match std::env::var("GH_TOKEN").or_else(|_| std::env::var("GITHUB_TOKEN")) {
            Ok(t) if !t.is_empty() => t,
            _ => {
                let out = Command::new("gh")
                    .args(["auth", "token"])
                    .stderr(Stdio::inherit())
                    .output()
                    .context("running gh")?;
                if !out.status.success() {
                    bail!("sign in to GitHub with `gh auth login`");
                }
                String::from_utf8(out.stdout)?.trim().to_string()
            }
        };
        Ok(Client::new(API, &token, Pace::default()))
    }

    /// One answer of the REST API, at a path under the API's root
    pub fn get(&self, path: &str) -> Result<Value> {
        let url = format!("{}/{path}", self.api);
        self.expect("GET", &url, Body::None, &[200])?.json()
    }

    /// Every item of a paged list that GitHub wraps in an object under `key`
    /// (`workflow_runs`, `check_runs`)
    pub fn listed(&self, path: &str, key: &str) -> Result<Vec<Value>> {
        let mut all = Vec::new();
        let join = if path.contains('?') { '&' } else { '?' };
        for page in 1.. {
            let list = self.get(&format!("{path}{join}per_page=100&page={page}"))?[key]
                .as_array()
                .cloned()
                .with_context(|| format!("a list of {key}"))?;
            let more = list.len() == 100;
            all.extend(list);
            if !more {
                break;
            }
        }
        Ok(all)
    }

    fn turn(&self) {
        let start = {
            let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
            let start = (*next).max(Instant::now());
            *next = start + self.pace.gap;
            start
        };
        std::thread::sleep(start.saturating_duration_since(Instant::now()));
    }

    /// No request of any worker starts before `wait` is over
    fn hold(&self, wait: Duration) {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        *next = (*next).max(Instant::now() + wait);
    }

    fn once(&self, method: &str, url: &str, body: &Body) -> Result<Answer> {
        let mut curl = Command::new("curl");
        curl.args([
            "--silent",
            "--show-error",
            "--connect-timeout",
            "30",
            // a stalled upload is dropped and tried again
            "--speed-limit",
            "1024",
            "--speed-time",
            "120",
            "--request",
            method,
            // the token on stdin, never in a process list
            "--header",
            "@-",
            "--header",
            "Accept: application/vnd.github+json",
            "--header",
            "X-GitHub-Api-Version: 2022-11-28",
            "--header",
            "Expect:",
            "--write-out",
        ])
        .arg(format!("{MARK}%{{http_code}}{MARK}%{{header_json}}"));
        match body {
            Body::None => {}
            Body::Json(value) => {
                curl.args([
                    "--header",
                    "Content-Type: application/json",
                    "--data-binary",
                ])
                .arg(value.to_string());
            }
            Body::File(path) => {
                curl.args([
                    "--header",
                    "Content-Type: application/octet-stream",
                    "--upload-file",
                ])
                .arg(path);
            }
        }
        let mut child = curl
            .arg(url)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("running curl")?;
        let mut stdin = child.stdin.take().context("curl's input")?;
        if !self.token.is_empty() {
            writeln!(stdin, "Authorization: Bearer {}", self.token)?;
        }
        drop(stdin);
        let out = child.wait_with_output()?;
        let text = out.stdout;
        let Some(at) = first_at(&text, MARK.as_bytes()) else {
            // curl gave up before an answer
            return Ok(Answer {
                status: 0,
                headers: BTreeMap::new(),
                body: out.stderr,
            });
        };
        let body = text[..at].to_vec();
        let rest = String::from_utf8_lossy(&text[at + MARK.len()..]).into_owned();
        let (code, headers) = rest.split_once(MARK).unwrap_or((&rest, "{}"));
        let headers: BTreeMap<String, String> = serde_json::from_str::<Value>(headers)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(k, v)| {
                let v = match v {
                    Value::Array(list) => list.first()?.as_str()?.to_string(),
                    Value::String(s) => s,
                    _ => return None,
                };
                Some((k.to_lowercase(), v))
            })
            .collect();
        Ok(Answer {
            status: code.trim().parse().unwrap_or(0),
            headers,
            body,
        })
    }

    /// One request, paced, tried again after rate limits, dropped
    /// connections and GitHub's own failures
    fn call(&self, method: &str, url: &str, body: Body) -> Result<Answer> {
        let mut limited = 0;
        let mut failed = 0;
        let mut last = String::new();
        for _ in 0..self.pace.tries {
            self.turn();
            let answer = self.once(method, url, &body)?;
            if let Some(asked) = limit(&answer, now()) {
                let wait =
                    asked.unwrap_or_else(|| doubled(self.pace.limited, limited, self.pace.longest));
                limited += 1;
                eprintln!(
                    "GitHub's rate limit ({}): waiting {}s",
                    answer.status,
                    wait.as_secs_f32().ceil()
                );
                self.hold(wait);
                last = answer.says();
                continue;
            }
            if answer.status == 0 || answer.status >= 500 {
                let wait = doubled(self.pace.failed, failed, self.pace.longest);
                failed += 1;
                last = if answer.status == 0 {
                    String::from_utf8_lossy(&answer.body).trim().to_string()
                } else {
                    answer.says()
                };
                eprintln!(
                    "{method} failed ({last}): trying again in {}s",
                    wait.as_secs_f32().ceil()
                );
                std::thread::sleep(wait);
                continue;
            }
            return Ok(answer);
        }
        bail!(
            "{method} {url}: gave up after {} tries ({last})",
            self.pace.tries
        )
    }

    fn expect(&self, method: &str, url: &str, body: Body, ok: &[u32]) -> Result<Answer> {
        let answer = self.call(method, url, body)?;
        if !ok.contains(&answer.status) {
            bail!("{method} {url}: {}", answer.says());
        }
        Ok(answer)
    }

    fn pages(&self, url: &str) -> Result<Vec<Value>> {
        let mut all = Vec::new();
        for page in 1.. {
            let answer = self.expect(
                "GET",
                &format!("{url}?per_page=100&page={page}"),
                Body::None,
                &[200],
            )?;
            let list = answer.json()?.as_array().cloned().context("a list")?;
            let more = list.len() == 100;
            all.extend(list);
            if !more {
                break;
            }
        }
        Ok(all)
    }

    /// The release with this tag, drafts included
    fn find(&self, repo: &str, tag: &str) -> Result<Option<Value>> {
        Ok(self
            .pages(&format!("{}/repos/{repo}/releases", self.api))?
            .into_iter()
            .find(|r| r["tag_name"] == tag))
    }

    fn assets(&self, repo: &str, id: u64) -> Result<BTreeMap<String, Asset>> {
        self.pages(&format!("{}/repos/{repo}/releases/{id}/assets", self.api))?
            .into_iter()
            .map(|a| {
                Ok((
                    a["name"].as_str().context("a name")?.to_string(),
                    Asset {
                        id: a["id"].as_u64().context("an id")?,
                        size: a["size"].as_u64().context("a size")?,
                        state: a["state"].as_str().unwrap_or("uploaded").to_string(),
                        digest: a["digest"].as_str().map(String::from),
                    },
                ))
            })
            .collect()
    }

    fn draft(release: &Value) -> Result<Draft> {
        let upload = release["upload_url"]
            .as_str()
            .context("an upload address")?;
        Ok(Draft {
            id: release["id"].as_u64().context("an id")?,
            upload: upload.split('{').next().unwrap_or(upload).to_string(),
            draft: release["draft"].as_bool().unwrap_or(false),
            immutable: release["immutable"].as_bool().unwrap_or(false),
        })
    }

    fn remove(&self, repo: &str, asset: u64) -> Result<()> {
        let url = format!("{}/repos/{repo}/releases/assets/{asset}", self.api);
        self.expect("DELETE", &url, Body::None, &[204, 404])?;
        Ok(())
    }

    /// One file, replacing what holds its name unless it is this very file
    fn put(&self, repo: &str, release: &Draft, file: &Local, stale: Option<u64>) -> Result<()> {
        if let Some(id) = stale {
            self.remove(repo, id)?;
        }
        let url = format!("{}?name={}", release.upload, encode(&file.name));
        for _ in 0..3 {
            let answer = self.call("POST", &url, Body::File(&file.path))?;
            match answer.status {
                201 => return Ok(()),
                // a try whose answer was lost may have made it
                422 => match self.assets(repo, release.id)?.remove(&file.name) {
                    Some(asset) if file.is(&asset) => return Ok(()),
                    Some(asset) => self.remove(repo, asset.id)?,
                    None => bail!("uploading {}: {}", file.name, answer.says()),
                },
                _ => bail!("uploading {}: {}", file.name, answer.says()),
            }
        }
        bail!("uploading {}: GitHub keeps refusing it", file.name)
    }

    /// The files of one release, published, and the newest, only once every
    /// one of them is there. Run again after a failure, it uploads only what
    /// is missing
    pub fn publish(
        &self,
        repo: &str,
        tag: &str,
        rev: &str,
        title: &str,
        notes: &str,
        files: &[PathBuf],
    ) -> Result<()> {
        let files: Vec<Local> = files
            .iter()
            .map(|f| Local::read(f))
            .collect::<Result<_>>()?;
        let release = match self.find(repo, tag)? {
            Some(found) => Client::draft(&found)?,
            None => {
                let url = format!("{}/repos/{repo}/releases", self.api);
                let made = self.expect(
                    "POST",
                    &url,
                    Body::Json(json!({
                        "tag_name": tag, "target_commitish": rev, "name": title,
                        "body": notes, "draft": true,
                    })),
                    &[201],
                )?;
                Client::draft(&made.json()?)?
            }
        };
        let mut have = self.assets(repo, release.id)?;
        let mut todo = Vec::new();
        for file in &files {
            match have.remove(&file.name) {
                Some(asset) if file.is(&asset) => {}
                Some(asset) => todo.push((file, Some(asset.id))),
                None => todo.push((file, None)),
            }
        }
        // published, a release's files stay as they are (the repository has
        // immutable releases): nothing is replaced or added to it
        if !release.draft && !todo.is_empty() {
            let names: Vec<&str> = todo.iter().map(|(f, _)| f.name.as_str()).collect();
            bail!(
                "{tag} is published and its files cannot change: it does not have {} as they are here",
                names.join(", ")
            );
        }
        // a draft holds only this release's files: an earlier build's go
        if release.draft {
            for asset in have.values() {
                self.remove(repo, asset.id)?;
            }
        }
        println!(
            "uploading {} of {} files to {repo} {tag} ({} there already)",
            todo.len(),
            files.len(),
            files.len() - todo.len()
        );
        self.all(repo, &release, &todo)?;

        let have = self.assets(repo, release.id)?;
        let missing: Vec<&str> = files
            .iter()
            .filter(|f| !have.get(&f.name).is_some_and(|a| f.is(a)))
            .map(|f| f.name.as_str())
            .collect();
        if !missing.is_empty() {
            bail!(
                "{tag} is still a draft: GitHub does not have {}",
                missing.join(", ")
            );
        }
        if release.draft {
            let url = format!("{}/repos/{repo}/releases/{}", self.api, release.id);
            self.expect(
                "PATCH",
                &url,
                Body::Json(json!({
                    "draft": false, "make_latest": "true", "target_commitish": rev,
                })),
                &[200],
            )?;
        }
        Ok(())
    }

    fn all(&self, repo: &str, release: &Draft, todo: &[(&Local, Option<u64>)]) -> Result<()> {
        let queue = AtomicUsize::new(0);
        let done = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        let total: u64 = todo.iter().map(|(f, _)| f.size).sum();
        let sent = Mutex::new(0u64);
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..self.pace.workers.max(1))
                .map(|_| {
                    scope.spawn(|| -> Result<()> {
                        while !stop.load(Ordering::SeqCst) {
                            let n = queue.fetch_add(1, Ordering::SeqCst);
                            let Some((file, stale)) = todo.get(n) else {
                                break;
                            };
                            if let Err(e) = self.put(repo, release, file, *stale) {
                                stop.store(true, Ordering::SeqCst);
                                return Err(e);
                            }
                            let count = done.fetch_add(1, Ordering::SeqCst) + 1;
                            let bytes = {
                                let mut sent = sent.lock().unwrap_or_else(|e| e.into_inner());
                                *sent += file.size;
                                *sent
                            };
                            let left = started.elapsed().as_secs_f64() * (total - bytes) as f64
                                / bytes.max(1) as f64;
                            println!(
                                "[{count}/{}] {} ({} MB of {} MB, about {}s left)",
                                todo.len(),
                                file.name,
                                bytes / 1_000_000,
                                total / 1_000_000,
                                left.ceil()
                            );
                        }
                        Ok(())
                    })
                })
                .collect();
            let mut first = None;
            for worker in workers {
                let result = worker
                    .join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("an upload thread")));
                if let Err(e) = result {
                    first.get_or_insert(e);
                }
            }
            match first {
                Some(e) => Err(e.context(
                    "the release is still a draft: run the release again to upload the rest",
                )),
                None => Ok(()),
            }
        })
    }

    /// Into the release tagged `tag`, made the first time and never the
    /// newest. Each file goes up under another name and takes its own only
    /// then, so a reader misses it for one request at most
    pub fn replace(&self, repo: &str, tag: &str, files: &[PathBuf]) -> Result<()> {
        self.replace_titled(repo, tag, "Newest releases", "Signed files naming the newest release of each kind. Not a release.", files)
    }

    /// As `replace`, the release made the first time with this title and text
    pub fn replace_titled(&self, repo: &str, tag: &str, title: &str, text: &str, files: &[PathBuf]) -> Result<()> {
        let release = match self.find(repo, tag)? {
            Some(found) => Client::draft(&found)?,
            None => {
                let url = format!("{}/repos/{repo}/releases", self.api);
                let made = self.expect(
                    "POST",
                    &url,
                    Body::Json(json!({
                        "tag_name": tag, "name": title, "make_latest": "false",
                        "body": text,
                    })),
                    &[201],
                )?;
                Client::draft(&made.json()?)?
            }
        };
        // a rolling release (the index, the map) is changed in place: one
        // made or published while the repository has immutable releases can
        // never be again (docs/internal/releases.md, Immutable releases)
        if release.immutable {
            bail!("the {tag} release is immutable: its files cannot be replaced (docs/internal/releases.md, Immutable releases)");
        }
        for path in files {
            let file = Local::read(path)?;
            let name = file.name.clone();
            let new = format!("new-{name}");
            let mut have = self.assets(repo, release.id)?;
            let stale = have.remove(&new).map(|a| a.id);
            self.put(
                repo,
                &release,
                &Local {
                    name: new.clone(),
                    ..file
                },
                stale,
            )?;
            let fresh = self
                .assets(repo, release.id)?
                .remove(&new)
                .context("the uploaded file is gone")?;
            if let Some(old) = have.remove(&name) {
                self.remove(repo, old.id)?;
            }
            let url = format!("{}/repos/{repo}/releases/assets/{}", self.api, fresh.id);
            self.expect("PATCH", &url, Body::Json(json!({ "name": name })), &[200])?;
        }
        Ok(())
    }
}

fn first_at(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests;
