//! The few S3 commands CI needs, with a limited key: put, get, list and
//! delete by age (docs/design/build-cache.md). Without a key, requests go
//! unsigned: a box may let a bucket be read by anyone.

use crate::sigv4::{self, encode};
use crate::xml::{blocks, element, text};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A larger file goes up in parts of this size: under what one request
/// through a tunnel may carry.
pub const PART: usize = 64 << 20;

/// When to give up on a download, and what the file must be.
pub struct Want {
    /// The file's SHA-256, hex. Anything else is thrown away.
    pub sha256: Option<String>,
    /// To connect and be answered.
    pub connect: Duration,
    /// Bytes a second, held over each `window`; 0 for no floor.
    pub floor: u64,
    pub window: Duration,
    /// For the whole download.
    pub max: Duration,
}

impl Default for Want {
    fn default() -> Self {
        Want { sha256: None, connect: Duration::from_secs(5), floor: 10_000_000, window: Duration::from_secs(10), max: Duration::from_secs(240) }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Listed {
    pub key: String,
    pub size: u64,
    /// Seconds since 1970.
    pub modified: u64,
}

pub struct Remote {
    /// `http://host[:port]` or `https://...`, no slash after.
    endpoint: String,
    host: String,
    key: Option<(String, String)>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

struct Answer {
    body: Vec<u8>,
    etag: String,
}

impl Remote {
    pub fn new(endpoint: &str, key: Option<(String, String)>) -> Result<Remote, String> {
        let endpoint = endpoint.trim_end_matches('/');
        let host = endpoint
            .strip_prefix("https://")
            .or_else(|| endpoint.strip_prefix("http://"))
            .filter(|h| !h.is_empty() && !h.contains(['/', '@', '?', '#']))
            .ok_or("the endpoint is http(s)://host[:port]")?;
        Ok(Remote { endpoint: endpoint.into(), host: host.into(), key })
    }

    fn agent(connect: Duration, max: Duration) -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_connect(Some(connect))
            .timeout_recv_response(Some(connect.max(Duration::from_secs(60))))
            .timeout_global(Some(max))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into()
    }

    fn url_and_headers(&self, method: &str, path: &str, query: &[(String, String)], body: &[u8]) -> (String, Vec<(String, String)>) {
        let path = encode(path, true);
        let mut url = format!("{}{path}", self.endpoint);
        for (i, (k, v)) in query.iter().enumerate() {
            url.push(if i == 0 { '?' } else { '&' });
            url.push_str(&format!("{}={}", encode(k, false), encode(v, false)));
        }
        let headers = self.key.as_ref().map_or_else(Vec::new, |(id, secret)| {
            sigv4::sign(method, &self.host, &path, query, &sigv4::hash(body), id, secret, now())
        });
        (url, headers)
    }

    /// One request with its whole answer in memory: what is not a download.
    fn ask(&self, method: &str, path: &str, query: &[(&str, &str)], body: &[u8]) -> Result<Answer, String> {
        let query: Vec<(String, String)> = query.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let (url, headers) = self.url_and_headers(method, path, &query, body);
        let agent = Self::agent(Duration::from_secs(10), Duration::from_secs(900));
        let mut request = ureq::http::Request::builder().method(method).uri(&url);
        for (n, v) in &headers {
            request = request.header(n, v);
        }
        let request = request.body(body.to_vec()).map_err(|e| e.to_string())?;
        let mut answer = agent.run(request).map_err(|e| e.to_string())?;
        let status = answer.status().as_u16();
        let etag = answer.headers().get("etag").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let body = answer.body_mut().with_config().limit(64 << 20).read_to_vec().map_err(|e| e.to_string())?;
        if status >= 300 {
            let said = String::from_utf8_lossy(&body);
            return Err(match text(&said, "Code") {
                Some(code) => format!("{status} {code}: {}", text(&said, "Message").unwrap_or_default()),
                None => format!("the server answered {status}"),
            });
        }
        Ok(Answer { body, etag })
    }

    pub fn put(&self, bucket: &str, key: &str, file: &Path) -> Result<(), String> {
        let path = format!("/{bucket}/{key}");
        let mut input = std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let size = input.metadata().map_err(|e| e.to_string())?.len();
        let part = |input: &mut std::fs::File| -> Result<Vec<u8>, String> {
            let mut buf = Vec::new();
            Read::by_ref(input).take(PART as u64).read_to_end(&mut buf).map_err(|e| e.to_string())?;
            Ok(buf)
        };
        if size <= PART as u64 {
            return self.ask("PUT", &path, &[], &part(&mut input)?).map(drop);
        }
        let started = self.ask("POST", &path, &[("uploads", "")], &[])?;
        let id = text(&String::from_utf8_lossy(&started.body), "UploadId").ok_or("no upload was opened")?;
        let parts = (|| -> Result<(), String> {
            let mut done = String::new();
            for number in 1.. {
                let body = part(&mut input)?;
                if body.is_empty() {
                    break;
                }
                let n = number.to_string();
                let sent = self.ask("PUT", &path, &[("partNumber", &n), ("uploadId", &id)], &body)?;
                done.push_str(&format!("<Part>{}{}</Part>", element("PartNumber", &n), element("ETag", &sent.etag)));
            }
            let all = format!("<CompleteMultipartUpload>{done}</CompleteMultipartUpload>");
            self.ask("POST", &path, &[("uploadId", &id)], all.as_bytes()).map(drop)
        })();
        if parts.is_err() {
            let _ = self.ask("DELETE", &path, &[("uploadId", &id)], &[]);
        }
        parts
    }

    /// Downloads to `to`, which is there only if all of the file came, in
    /// time, and is the one wanted. It never tries twice.
    pub fn get(&self, bucket: &str, key: &str, to: &Path, want: &Want) -> Result<u64, String> {
        let (url, headers) = self.url_and_headers("GET", &format!("/{bucket}/{key}"), &[], &[]);
        let (send, receive) = mpsc::sync_channel::<Result<Vec<u8>, String>>(16);
        let (connect, max) = (want.connect, want.max);
        // a thread reads, so a stalled connection cannot hold the watching
        std::thread::spawn(move || {
            let read = || -> Result<(), String> {
                let mut request = Self::agent(connect, max).get(&url);
                for (n, v) in &headers {
                    request = request.header(n, v);
                }
                let mut answer = request.call().map_err(|e| e.to_string())?;
                if answer.status().as_u16() != 200 {
                    return Err(format!("the server answered {}", answer.status().as_u16()));
                }
                if send.send(Ok(Vec::new())).is_err() {
                    return Ok(());
                }
                let mut body = answer.body_mut().with_config().limit(u64::MAX).reader();
                let mut buf = vec![0; 1 << 16];
                loop {
                    let n = body.read(&mut buf).map_err(|e| e.to_string())?;
                    if n == 0 || send.send(Ok(buf[..n].to_vec())).is_err() {
                        return Ok(());
                    }
                }
            };
            if let Err(e) = read() {
                let _ = send.send(Err(e));
            }
        });
        let partial = to.with_extension("partial");
        let outcome = receive_into(receive, &partial, want);
        match outcome {
            Ok(size) => {
                std::fs::rename(&partial, to).map_err(|e| e.to_string())?;
                Ok(size)
            }
            Err(e) => {
                let _ = std::fs::remove_file(&partial);
                Err(e)
            }
        }
    }

    pub fn list(&self, bucket: &str, prefix: &str) -> Result<Vec<Listed>, String> {
        let mut found = Vec::new();
        let mut next: Option<String> = None;
        loop {
            let mut query = vec![("list-type", "2"), ("prefix", prefix)];
            if let Some(token) = &next {
                query.push(("continuation-token", token));
            }
            let answer = self.ask("GET", &format!("/{bucket}"), &query, &[])?;
            let xml = String::from_utf8(answer.body).map_err(|e| e.to_string())?;
            for one in blocks(&xml, "Contents") {
                found.push(Listed {
                    key: text(one, "Key").ok_or("a listed file has no name")?,
                    size: text(one, "Size").and_then(|s| s.parse().ok()).ok_or("a listed file has no size")?,
                    modified: text(one, "LastModified")
                        .and_then(|t| sigv4::amz_time(&format!("{}Z", t.split('.').next()?.replace(['-', ':'], ""))))
                        .ok_or("a listed file has no time")?,
                });
            }
            if text(&xml, "IsTruncated").as_deref() != Some("true") {
                return Ok(found);
            }
            next = Some(text(&xml, "NextContinuationToken").ok_or("a cut list says no more")?);
        }
    }

    /// Delete by age and size: what is older than `older`, then the oldest
    /// until what stays is at most `keep` bytes. Says what it deleted.
    pub fn prune(&self, bucket: &str, prefix: &str, older: Option<Duration>, keep: Option<u64>) -> Result<Vec<String>, String> {
        let gone = to_delete(self.list(bucket, prefix)?, now(), older, keep);
        for key in &gone {
            self.ask("DELETE", &format!("/{bucket}/{key}"), &[], &[])?;
        }
        Ok(gone)
    }
}

fn to_delete(mut all: Vec<Listed>, now: u64, older: Option<Duration>, keep: Option<u64>) -> Vec<String> {
    // newest first, the name settling a tie, so what stays is the newest
    all.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.key.cmp(&b.key)));
    let mut kept = 0u64;
    let mut full = false;
    let mut gone = Vec::new();
    for one in all {
        let old = older.is_some_and(|age| now.saturating_sub(one.modified) > age.as_secs());
        full |= keep.is_some_and(|most| kept.saturating_add(one.size) > most);
        if old || full {
            gone.push(one.key);
        } else {
            kept += one.size;
        }
    }
    gone
}

fn receive_into(from: mpsc::Receiver<Result<Vec<u8>, String>>, to: &Path, want: &Want) -> Result<u64, String> {
    let started = Instant::now();
    let answered = from.recv_timeout(want.connect).map_err(|_| "no answer in time")??;
    debug_assert!(answered.is_empty());
    let mut file = std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut hash = Sha256::new();
    let mut size = 0u64;
    let (mut since, mut got) = (Instant::now(), 0u64);
    loop {
        let left = want.max.checked_sub(started.elapsed()).ok_or("the download took too long")?;
        let wait = want.window.saturating_sub(since.elapsed()).min(left);
        match from.recv_timeout(wait) {
            Ok(chunk) => {
                let chunk = chunk?;
                file.write_all(&chunk).map_err(|e| e.to_string())?;
                hash.update(&chunk);
                size += chunk.len() as u64;
                got += chunk.len() as u64;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // the reader ended: all of it, as the server framed it
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if since.elapsed() >= want.window {
            if (got as f64) < want.floor as f64 * since.elapsed().as_secs_f64() {
                return Err("the download was too slow".into());
            }
            (since, got) = (Instant::now(), 0);
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    let is = hex::encode(hash.finalize());
    if want.sha256.as_ref().is_some_and(|w| !w.eq_ignore_ascii_case(&is)) {
        return Err(format!("not the file wanted: its SHA-256 is {is}"));
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(key: &str, size: u64, modified: u64) -> Listed {
        Listed { key: key.into(), size, modified }
    }

    #[test]
    fn the_oldest_go_first_by_age_and_then_by_size() {
        let day = 86_400;
        let all = || vec![one("old", 1, 0), one("new", 3, 20 * day), one("mid", 3, 19 * day)];
        let now = 20 * day;
        assert_eq!(to_delete(all(), now, Some(Duration::from_secs(14 * day)), None), ["old"]);
        assert_eq!(to_delete(all(), now, None, Some(4)), ["mid", "old"]);
        assert_eq!(to_delete(all(), now, None, Some(7)), Vec::<String>::new());
        assert_eq!(to_delete(all(), now, None, Some(0)), ["new", "mid", "old"]);
    }
}
