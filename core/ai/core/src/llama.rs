//! The pinned llama.cpp server as a backend (docs/design/ai.md, What runs,
//! Keeping nothing). One `llama-server` process holds the model and its
//! slots; it listens on a unix socket in a runtime folder only the front
//! reaches, with a fixed set of flags: no logs, no prompt cache shared
//! across requests, no disk cache, no web page, no slots or metrics
//! endpoints, no network. Its environment is emptied, so no `LLAMA_ARG_*`
//! can turn a flag back on. The flags are checked against the pinned
//! version's `--help` by a test, so an upgrade that adds one is noticed.
//!
//! The front speaks to it with a small HTTP/1.1 client over that socket:
//! requests only our code made, answers bounded.
use commonty_ai_runtime::backend::{Backend, Described, Done, Error, Event, Finish, Flow, Job, LoadSpec, Usage};
use crate::oai;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Every option name the pinned `llama-server --help` lists
pub const PINNED_FLAGS: &str = include_str!("llama-flags.txt");

/// The only flags we ever pass
pub const OURS: &[&str] = &[
    "--model",
    "--mmproj",
    "--host",
    "--offline",
    "--log-disable",
    "--no-ui",
    "--no-slots",
    "--cache-ram",
    "--no-cache-idle-slots",
    "--no-kv-unified",
    "--parallel",
    "--ctx-size",
    "--cont-batching",
    "--n-gpu-layers",
    "--n-cpu-moe",
    "--jinja",
    "--no-ui-mcp-proxy",
    "--no-context-shift",
    "--embedding",
    "--threads",
    "--timeout",
];

/// Flags that keep or show what a request said: never passed
pub const NEVER: &[&str] = &[
    "--log-file",
    "--verbose",
    "--log-verbose",
    "--slot-save-path",
    "--metrics",
    "--props",
    "--slots",
    "--ui",
    "--webui",
    "--path",
    "--media-path",
    "--models-dir",
    "--models-preset",
    "--api-key-file",
    "--tools",
    "--port",
    "--reuse-port",
    "--ui-mcp-proxy",
    "--webui-mcp-proxy",
    "--cache-reuse",
];

#[derive(Debug, Clone)]
pub struct Config {
    pub binary: PathBuf,
    /// the socket's path; it must end in `.sock` (llama-server's rule)
    pub socket: PathBuf,
    pub threads: Option<u32>,
    /// an embedding model's process
    pub embedding: bool,
}

/// The process's arguments for a fit, every one from `OURS`
pub fn args(c: &Config, fit: &LoadSpec, model: &Path, projector: Option<&Path>) -> Vec<String> {
    let mut a: Vec<String> = vec!["--model".into(), model.display().to_string()];
    if let Some(p) = projector {
        a.extend(["--mmproj".into(), p.display().to_string()]);
    }
    a.extend(["--host".into(), c.socket.display().to_string()]);
    for f in ["--offline", "--log-disable", "--no-ui", "--no-slots", "--no-ui-mcp-proxy", "--no-cache-idle-slots", "--no-kv-unified", "--no-context-shift", "--cont-batching", "--jinja"] {
        a.push(f.into());
    }
    a.extend(["--cache-ram".into(), "0".into()]);
    let slots = fit.slots.max(1);
    a.extend(["--parallel".into(), slots.to_string()]);
    a.extend(["--ctx-size".into(), (u64::from(fit.context) * u64::from(slots)).to_string()]);
    let ngl = fit.gpu_layers.map_or("999".to_string(), |n| n.to_string());
    a.extend(["--n-gpu-layers".into(), ngl]);
    if fit.cpu_moe > 0 {
        a.extend(["--n-cpu-moe".into(), fit.cpu_moe.to_string()]);
    }
    if let Some(t) = (fit.threads != 0).then_some(fit.threads).or(c.threads) {
        a.extend(["--threads".into(), t.to_string()]);
    }
    if c.embedding {
        a.push("--embedding".into());
    }
    a.extend(["--timeout".into(), "600".into()]);
    a
}

/// The streamed lines of an answer, as events, until it ends or `out` says stop
fn pump(reader: &mut dyn BufRead, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error> {
    let mut stream = oai::Stream::default();
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => return Err(Error::Engine(format!("the model: {e}"))),
        }
        for e in stream.line(line.trim_end()).map_err(Error::Engine)? {
            if out(e) == Flow::Stop {
                // closing the connection stops the slot's generation
                return Ok(Done { usage: stream.usage, finish: Finish::Stopped });
            }
        }
        if stream.done {
            break;
        }
    }
    Ok(Done { usage: stream.usage, finish: stream.finish.unwrap_or(Finish::Stop) })
}

/// One streamed chat on a llama-server's socket, its body already in the fixed
/// shape (a box's front makes it so): the box's engine
#[cfg(unix)]
pub fn chat(socket: &Path, body: &Value, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error> {
    let mut body = body.clone();
    body["stream"] = json!(true);
    body["stream_options"] = json!({ "include_usage": true });
    let bytes = serde_json::to_vec(&body).map_err(|e| Error::Engine(e.to_string()))?;
    let answer = http::exchange(socket, "POST", "/v1/chat/completions", Some(&bytes), Duration::from_secs(600)).map_err(|e| Error::Engine(format!("the model: {e}")))?;
    match answer.status {
        200 => {}
        400 => return Err(Error::TooLong),
        n => return Err(Error::Engine(format!("the model answered {n}"))),
    }
    let mut reader = answer.reader;
    pump(&mut reader, out)
}

/// A small HTTP/1.1 exchange over the unix socket
#[cfg(unix)]
mod http {
    use super::*;
    use std::os::unix::net::UnixStream;

    pub const MOST_HEAD: usize = 64 * 1024;
    pub const MOST_BODY: usize = 64 * 1024 * 1024;

    pub struct Answer {
        pub status: u16,
        pub reader: Box<dyn BufRead>,
    }

    pub fn exchange(socket: &Path, method: &str, path: &str, body: Option<&[u8]>, timeout: Duration) -> std::io::Result<Answer> {
        let mut s = UnixStream::connect(socket)?;
        s.set_read_timeout(Some(timeout))?;
        s.set_write_timeout(Some(timeout))?;
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
        if let Some(b) = body {
            req.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len()));
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes())?;
        if let Some(b) = body {
            s.write_all(b)?;
        }
        let mut r = BufReader::new(s);
        let mut head = 0usize;
        let mut line = String::new();
        r.read_line(&mut line)?;
        head += line.len();
        let status: u16 = line.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or_else(|| std::io::Error::other("not an HTTP answer"))?;
        let mut chunked = false;
        let mut length: Option<usize> = None;
        loop {
            line.clear();
            if r.read_line(&mut line)? == 0 {
                return Err(std::io::Error::other("the answer ended in its head"));
            }
            head += line.len();
            if head > MOST_HEAD {
                return Err(std::io::Error::other("an answer's head too long"));
            }
            let l = line.trim_end();
            if l.is_empty() {
                break;
            }
            if let Some((k, v)) = l.split_once(':') {
                let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
                if k == "transfer-encoding" && v.eq_ignore_ascii_case("chunked") {
                    chunked = true;
                } else if k == "content-length" {
                    length = v.parse().ok();
                }
            }
        }
        let reader: Box<dyn BufRead> = if chunked {
            Box::new(BufReader::new(Chunked { r, left: 0, done: false, total: 0 }))
        } else {
            Box::new(BufReader::new(r.take(length.unwrap_or(MOST_BODY).min(MOST_BODY) as u64)))
        };
        Ok(Answer { status, reader })
    }

    struct Chunked<R> {
        r: R,
        left: usize,
        done: bool,
        total: usize,
    }

    impl<R: BufRead> Read for Chunked<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.done {
                return Ok(0);
            }
            if self.left == 0 {
                let mut l = String::new();
                self.r.read_line(&mut l)?;
                if l.len() > 64 {
                    return Err(std::io::Error::other("a chunk's size line too long"));
                }
                let size = usize::from_str_radix(l.trim().split(';').next().unwrap_or(""), 16).map_err(|_| std::io::Error::other("a chunk's size"))?;
                if size == 0 {
                    self.done = true;
                    return Ok(0);
                }
                self.total += size;
                if self.total > MOST_BODY {
                    return Err(std::io::Error::other("an answer too long"));
                }
                self.left = size;
            }
            let want = buf.len().min(self.left);
            let n = self.r.read(&mut buf[..want])?;
            if n == 0 {
                return Err(std::io::Error::other("the answer ended in a chunk"));
            }
            self.left -= n;
            if self.left == 0 {
                let mut crlf = [0u8; 2];
                self.r.read_exact(&mut crlf)?;
            }
            Ok(n)
        }
    }
}

struct Running {
    child: Child,
    fit: LoadSpec,
    /// slots to run uncached next: another session used them before
    fresh: Vec<bool>,
}

pub struct LlamaServer {
    pub config: Config,
    running: Mutex<Option<Running>>,
}

impl LlamaServer {
    pub fn new(config: Config) -> LlamaServer {
        LlamaServer { config, running: Mutex::new(None) }
    }

    #[cfg(unix)]
    fn healthy(&self) -> bool {
        http::exchange(&self.config.socket, "GET", "/health", None, Duration::from_secs(2)).is_ok_and(|a| a.status == 200)
    }

    #[cfg(not(unix))]
    fn healthy(&self) -> bool {
        false
    }
}

impl Drop for LlamaServer {
    fn drop(&mut self) {
        self.unload();
    }
}

impl Backend for LlamaServer {
    fn describe(&self) -> Described {
        let r = self.running.lock().unwrap_or_else(|e| e.into_inner());
        Described {
            engine: "llama.cpp".into(),
            version: "pinned".into(),
            model: r.as_ref().map(|r| r.fit.sha256.clone()),
            slots: r.as_ref().map_or(0, |r| r.fit.slots),
            context: r.as_ref().map_or(0, |r| r.fit.context),
        }
    }

    fn load(&self, fit: &LoadSpec, path: &Path, projector: Option<&Path>) -> Result<(), Error> {
        self.unload();
        if cfg!(not(unix)) {
            return Err(Error::Engine("the llama.cpp server runs on boxes and Linux and Mac computers".into()));
        }
        let _ = std::fs::remove_file(&self.config.socket);
        let child = Command::new(&self.config.binary)
            .args(args(&self.config, fit, path, projector))
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Error::Engine(format!("starting the model: {e}")))?;
        let mut running = Running { child, fit: fit.clone(), fresh: vec![false; fit.slots.max(1) as usize] };
        // a large model takes minutes to read; it says healthy once loaded
        let until = Instant::now() + Duration::from_secs(900);
        loop {
            if self.healthy() {
                break;
            }
            if let Ok(Some(status)) = running.child.try_wait() {
                return Err(Error::Engine(format!("the model stopped while loading ({status})")));
            }
            if Instant::now() > until {
                let _ = running.child.kill();
                let _ = running.child.wait();
                return Err(Error::Engine("the model did not load in 15 minutes".into()));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(running);
        Ok(())
    }

    fn unload(&self) {
        if let Some(mut r) = self.running.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = r.child.kill();
            let _ = r.child.wait();
        }
        let _ = std::fs::remove_file(&self.config.socket);
    }

    #[cfg(unix)]
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error> {
        let (body, path) = {
            let mut guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
            let r = guard.as_mut().ok_or(Error::NotLoaded)?;
            match job {
                Job::Generate { slot, .. } => {
                    let mut v = oai::job_request("model", job).ok_or(Error::Unsupported("chat"))?;
                    if let Some(s) = slot {
                        let i = *s as usize;
                        if i >= r.fresh.len() {
                            return Err(Error::Engine("no such slot".into()));
                        }
                        v["id_slot"] = json!(s);
                        // a slot another session used is evaluated from nothing
                        v["cache_prompt"] = json!(!std::mem::take(&mut r.fresh[i]));
                    } else {
                        v["cache_prompt"] = json!(false);
                    }
                    (v, "/v1/chat/completions")
                }
                Job::Embed { texts } => {
                    if !self.config.embedding {
                        return Err(Error::Unsupported("embeddings"));
                    }
                    (json!({ "input": texts, "model": "model" }), "/v1/embeddings")
                }
                Job::Speak { .. } => return Err(Error::Unsupported("speech")),
                Job::Transcribe { .. } => return Err(Error::Unsupported("transcription")),
            }
        };
        let bytes = serde_json::to_vec(&body).map_err(|e| Error::Engine(e.to_string()))?;
        let answer = http::exchange(&self.config.socket, "POST", path, Some(&bytes), Duration::from_secs(600)).map_err(|e| Error::Engine(format!("the model: {e}")))?;
        let mut reader = answer.reader;
        if answer.status == 400 {
            return Err(Error::TooLong);
        }
        if answer.status != 200 {
            return Err(Error::Engine(format!("the model answered {}", answer.status)));
        }
        if let Job::Embed { .. } = job {
            let mut text = String::new();
            reader.read_to_string(&mut text).map_err(|e| Error::Engine(e.to_string()))?;
            let v: Value = serde_json::from_str(&text).map_err(|e| Error::Engine(e.to_string()))?;
            for (i, d) in v["data"].as_array().into_iter().flatten().enumerate() {
                let vector = d["embedding"].as_array().into_iter().flatten().filter_map(Value::as_f64).map(|x| x as f32).collect();
                out(Event::Embedding { index: i, vector });
            }
            let prompt = v["usage"]["prompt_tokens"].as_u64().unwrap_or(0) as u32;
            return Ok(Done { usage: Usage { prompt, output: 0 }, finish: Finish::Stop });
        }
        pump(&mut reader, out)
    }

    #[cfg(not(unix))]
    fn run(&self, _: &Job, _: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error> {
        Err(Error::NotLoaded)
    }

    fn clear(&self, slot: u32) -> Result<(), Error> {
        let mut guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let r = guard.as_mut().ok_or(Error::NotLoaded)?;
        let f = r.fresh.get_mut(slot as usize).ok_or_else(|| Error::Engine("no such slot".into()))?;
        *f = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    use crate::fit::{Fit, Place};

    fn fit(place: Place, cpu_moe: u32) -> LoadSpec {
        LoadSpec::from(&Fit { model: "m".into(), quant: "Q4_K_M".into(), sha256: "0".repeat(64), context: 8192, slots: 4, place, cpu_moe, gpu_bytes: 0, host_bytes: 0, speed: 10.0 })
    }

    fn config() -> Config {
        Config { binary: "llama-server".into(), socket: "/run/commonty-ai/llama.sock".into(), threads: Some(8), embedding: false }
    }

    /// `--name` words in the option column: up to the gap before the
    /// description, which starts at column 40 unless the options run past it
    fn option_names(line: &str) -> Vec<String> {
        let cut = line.get(38..).and_then(|rest| rest.find("  ")).map_or(line.len(), |i| i + 38);
        let head: Vec<char> = line[..cut].chars().collect();
        let mut out = vec![];
        let mut i = 0;
        while i + 2 < head.len() {
            let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
            if head[i] == '-' && head[i + 1] == '-' && ok(head[i + 2]) {
                let mut j = i + 2;
                while j < head.len() && (ok(head[j]) || head[j] == '-') {
                    j += 1;
                }
                out.push(head[i..j].iter().collect());
                i = j;
            } else {
                i += 1;
            }
        }
        out
    }

    fn flags(a: &[String]) -> BTreeSet<&str> {
        a.iter().filter(|x| x.starts_with("--")).map(String::as_str).collect()
    }

    #[test]
    fn the_arguments_are_only_ours_and_none_that_keep_anything() {
        let pinned: BTreeSet<&str> = PINNED_FLAGS.lines().collect();
        for f in [fit(Place::Gpu, 0), fit(Place::GpuExpertsInRam, 12), fit(Place::Cpu, 0)] {
            let a = args(&Config { embedding: true, ..config() }, &f, Path::new("/m"), Some(Path::new("/p")));
            for flag in flags(&a) {
                assert!(OURS.contains(&flag), "{flag} is not one of ours");
                assert!(pinned.contains(flag), "{flag} is not in the pinned llama-server");
                assert!(!NEVER.contains(&flag), "{flag} keeps or shows requests");
            }
            let s = a.join(" ");
            assert!(s.contains("--cache-ram 0") && s.contains("--log-disable") && s.contains("--no-slots"));
            assert!(s.contains("--parallel 4") && s.contains("--ctx-size 32768"));
            assert!(s.contains("--host /run/commonty-ai/llama.sock"));
        }
        let a = args(&config(), &fit(Place::GpuExpertsInRam, 12), Path::new("/m"), None);
        assert!(a.join(" ").contains("--n-cpu-moe 12"));
        let a = args(&config(), &fit(Place::Cpu, 0), Path::new("/m"), None);
        assert!(a.join(" ").contains("--n-gpu-layers 0"));
    }

    #[test]
    fn every_flag_we_name_exists_in_the_pinned_version() {
        let pinned: BTreeSet<&str> = PINNED_FLAGS.lines().collect();
        for f in OURS.iter().chain(NEVER) {
            assert!(pinned.contains(f), "{f} is not in the pinned llama-server: update the lists");
        }
    }

    /// With the pinned binary at hand (the Nix check sets it), its `--help`
    /// lists exactly the flags this crate was written against: an upgrade
    /// that adds a logging or caching flag fails here until it is looked at
    #[test]
    fn the_pinned_binary_lists_exactly_the_recorded_flags() {
        let Ok(bin) = std::env::var("COMMONTY_LLAMA_SERVER") else { return };
        let out = Command::new(bin).arg("--help").env_clear().output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
        let mut seen = BTreeSet::new();
        for line in text.lines().filter(|l| l.starts_with('-')) {
            seen.extend(option_names(line));
        }
        let recorded: BTreeSet<String> = PINNED_FLAGS.lines().map(String::from).collect();
        let added: Vec<_> = seen.difference(&recorded).collect();
        let gone: Vec<_> = recorded.difference(&seen).collect();
        assert!(added.is_empty() && gone.is_empty(), "llama-server's flags changed: added {added:?}, gone {gone:?}");
    }
}
