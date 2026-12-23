//! A llama.cpp server (`llama-server`) over plain HTTP on localhost: POST
//! /completion with the grammar and the log-probabilities asked for. No HTTP
//! library: the benchmark talks to a server on the same machine, so it is a
//! socket, a request line and a body, with Content-Length or chunked replies.

use commonty_monty_score::backend::{Choice, Decider, Reply, Request};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub struct Server {
    pub host: String,
    pub port: u16,
    pub cache_prompt: bool,
    pub n_probs: usize,
    /// send the grammar (the protocol also runs without it)
    pub grammar: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Timed {
    pub wall_ms: f64,
    pub predicted_ms: f64,
    pub prompt_tokens: usize,
    pub output_tokens: usize,
    pub text: String,
    pub top: Vec<Choice>,
}

impl Server {
    pub fn parse(url: &str) -> Result<Server, String> {
        let rest = url.strip_prefix("http://").ok_or("only http:// (a server on this machine)")?;
        let hostport = rest.trim_end_matches('/');
        let (host, port) = hostport.rsplit_once(':').ok_or("host:port")?;
        if !(host == "127.0.0.1" || host == "localhost" || host == "[::1]") {
            // the prompt holds a member's screen: the benchmark never sends it off the machine
            return Err("the server must be on this machine (127.0.0.1)".into());
        }
        Ok(Server { host: host.into(), port: port.parse().map_err(|_| "bad port")?, cache_prompt: true, n_probs: 5, grammar: true })
    }

    fn post(&self, path: &str, body: &Value) -> Result<Vec<u8>, String> {
        let payload = body.to_string();
        let mut s = TcpStream::connect((self.host.as_str(), self.port)).map_err(|e| format!("connect: {e}"))?;
        s.set_read_timeout(Some(Duration::from_secs(600))).ok();
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.host,
            self.port,
            payload.len()
        );
        s.write_all(head.as_bytes()).and_then(|_| s.write_all(payload.as_bytes())).map_err(|e| e.to_string())?;
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).map_err(|e| e.to_string())?;
        split_response(&raw)
    }

    pub fn complete(&self, prompt: &str, grammar: &str, seed: u64, n_predict: usize) -> Result<Timed, String> {
        let t = Instant::now();
        let mut body = json!({
            "prompt": prompt, "temperature": 0, "seed": seed, "n_predict": n_predict,
            "cache_prompt": self.cache_prompt, "n_probs": self.n_probs, "stream": false,
            // the probabilities after the grammar: among the choices that may be written, the margin the check reads
            "post_sampling_probs": true
        });
        if self.grammar && !grammar.is_empty() {
            body["grammar"] = Value::String(grammar.to_string());
        }
        let raw = self.post("/completion", &body)?;
        let wall_ms = t.elapsed().as_secs_f64() * 1000.0;
        let v: Value = serde_json::from_slice(&raw).map_err(|e| format!("reply is not JSON: {e}"))?;
        parse_completion(&v, wall_ms)
    }
}

/// the body of an HTTP/1.1 reply, chunked or not; an error for a non-200
pub fn split_response(raw: &[u8]) -> Result<Vec<u8>, String> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no header end")?;
    let head = String::from_utf8_lossy(&raw[..end]).to_string();
    let body = &raw[end + 4..];
    let status = head.lines().next().unwrap_or("");
    if !status.contains(" 200") {
        let said: String = String::from_utf8_lossy(body).chars().take(300).collect();
        return Err(format!("server said: {status} {said}"));
    }
    if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        let mut out = Vec::new();
        let mut rest = body;
        loop {
            let nl = rest.windows(2).position(|w| w == b"\r\n").ok_or("bad chunk")?;
            let size = usize::from_str_radix(String::from_utf8_lossy(&rest[..nl]).trim(), 16).map_err(|_| "bad chunk size")?;
            rest = &rest[nl + 2..];
            if size == 0 {
                break;
            }
            if rest.len() < size + 2 {
                return Err("short chunk".into());
            }
            out.extend_from_slice(&rest[..size]);
            rest = &rest[size + 2..];
        }
        Ok(out)
    } else {
        Ok(body.to_vec())
    }
}

/// llama.cpp has written the per-token probabilities in three shapes over its
/// versions: `probs: [{tok_str, prob}]`, `top_logprobs: [{token, logprob}]` and,
/// with `post_sampling_probs`, `top_probs: [{token, prob}]`
pub fn parse_completion(v: &Value, wall_ms: f64) -> Result<Timed, String> {
    let text = v["content"].as_str().ok_or("no content")?.to_string();
    let t = &v["timings"];
    let mut top = Vec::new();
    for c in v["completion_probabilities"].as_array().cloned().unwrap_or_default() {
        let token = c["content"].as_str().or_else(|| c["token"].as_str()).unwrap_or("").to_string();
        let mut alts = Vec::new();
        for p in c["probs"].as_array().into_iter().chain(c["top_logprobs"].as_array()).chain(c["top_probs"].as_array()).flatten() {
            let name = p["tok_str"].as_str().or_else(|| p["token"].as_str()).unwrap_or("").to_string();
            let lp = match (p["logprob"].as_f64(), p["prob"].as_f64()) {
                (Some(l), _) => l,
                (None, Some(pr)) if pr > 0.0 => pr.ln(),
                _ => f64::NEG_INFINITY,
            };
            alts.push((name, lp));
        }
        top.push(Choice { token, top: alts });
    }
    Ok(Timed {
        wall_ms,
        predicted_ms: t["predicted_ms"].as_f64().unwrap_or(0.0),
        prompt_tokens: v["tokens_evaluated"].as_u64().unwrap_or(0) as usize,
        output_tokens: v["tokens_predicted"].as_u64().unwrap_or(0) as usize,
        text,
        top,
    })
}

impl Decider for Server {
    fn name(&self) -> String {
        format!("llama-server@{}:{}", self.host, self.port)
    }
    fn decide(&self, r: &Request) -> Result<Reply, String> {
        let t = self.complete(&r.prompt.full(), r.grammar, r.seed, 256)?;
        Ok(Reply { text: t.text, prompt_tokens: t.prompt_tokens, output_tokens: t.output_tokens, top: t.top })
    }
}
