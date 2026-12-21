//! Where model bytes come from. The store checks every byte against the
//! model list's hash, so a source is never trusted: Hugging Face, another of
//! the member's devices, or a file in a test are the same to it.

use std::io::Read;

pub trait Fetch: Send + Sync {
    /// The file's bytes from offset `from` (the store resumes a download).
    fn open(&self, url: &str, from: u64) -> std::io::Result<Box<dyn Read + Send>>;
}

/// Plain HTTPS through rustls; no cookies, no headers beyond ureq's own
/// and a range for a resumed download.
pub struct Https {
    agent: ureq::Agent,
}

impl Default for Https {
    fn default() -> Self {
        let config = ureq::Agent::config_builder().https_only(true).user_agent("commonty").max_redirects(5).build();
        Https { agent: config.into() }
    }
}

impl Fetch for Https {
    fn open(&self, url: &str, from: u64) -> std::io::Result<Box<dyn Read + Send>> {
        let mut req = self.agent.get(url);
        if from > 0 {
            req = req.header("Range", format!("bytes={from}-"));
        }
        let resp = req.call().map_err(std::io::Error::other)?;
        let partial = resp.status().as_u16() == 206;
        let mut body: Box<dyn Read + Send> = Box::new(resp.into_body().into_reader());
        if from > 0 && !partial {
            // the server sent the whole file: skip what the store holds
            std::io::copy(&mut (&mut body).take(from), &mut std::io::sink())?;
        }
        Ok(body)
    }
}

/// Bytes from a closure (the whole file): tests, and the hand-over from
/// another own device.
pub struct FromFn<F>(pub F);

impl<F> Fetch for FromFn<F>
where
    F: Fn(&str) -> std::io::Result<Vec<u8>> + Send + Sync,
{
    fn open(&self, url: &str, from: u64) -> std::io::Result<Box<dyn Read + Send>> {
        let all = (self.0)(url)?;
        let from = (from as usize).min(all.len());
        Ok(Box::new(std::io::Cursor::new(all[from..].to_vec())))
    }
}
