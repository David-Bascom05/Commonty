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
        // a connection that goes quiet is an error in half a minute, not a download that never ends: the bytes
        // received are kept, and asking again carries on from them
        let config = ureq::Agent::config_builder()
            .https_only(true)
            .user_agent("commonty")
            .max_redirects(5)
            .timeout_resolve(Some(std::time::Duration::from_secs(15)))
            .timeout_connect(Some(std::time::Duration::from_secs(20)))
            .timeout_per_read(Some(std::time::Duration::from_secs(30)))
            .build();
        Https { agent: config.into() }
    }
}

impl Fetch for Https {
    fn open(&self, url: &str, from: u64) -> std::io::Result<Box<dyn Read + Send>> {
        let mut req = self.agent.get(url);
        if from > 0 {
            req = req.header("Range", format!("bytes={from}-"));
        }
        let resp = req.call().map_err(|e| match e {
            // the list names a file that is not there (yet)
            ureq::Error::StatusCode(404 | 410) => std::io::Error::new(std::io::ErrorKind::NotFound, "the file is not there to download"),
            e => std::io::Error::other(e),
        })?;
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

/// Bytes that stop coming when `stop` is set (a pause, a lock): the read that finds it set fails as interrupted, and the
/// store keeps what it has received and carries on from it when asked again.
pub struct Stoppable {
    pub inner: Box<dyn Read + Send>,
    pub stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Read for Stoppable {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "stopped"));
        }
        self.inner.read(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::ModelFile;
    use crate::store::Store;
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn a_paused_download_keeps_what_came_and_only_the_rest_is_fetched_after() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path()).unwrap();
        let bytes: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let file = ModelFile { quant: "t".into(), url: "u".into(), sha256: hex::encode(Sha256::digest(&bytes)), size: bytes.len() as u64, projector: None };
        let source = FromFn(|_: &str| Ok(bytes.clone()));
        let stop = Arc::new(AtomicBool::new(false));
        // the person pauses when a million bytes are in
        let s2 = stop.clone();
        let mut first = Stoppable { inner: source.open("u", 0).unwrap(), stop: stop.clone() };
        let paused = store.receive(&file, &mut first, &mut |n| {
            if n >= 1_000_000 {
                s2.store(true, Ordering::Relaxed);
            }
        });
        assert!(paused.is_err(), "paused, not finished");
        let kept = store.partial_len(&file);
        assert!((1_000_000..bytes.len() as u64).contains(&kept), "what came is kept: {kept}");
        assert!(store.path(&file).is_none());
        // resumed: asked from where it stopped, and only the rest comes
        stop.store(false, Ordering::Relaxed);
        let mut rest = Stoppable { inner: source.open("u", kept).unwrap(), stop };
        let mut came = 0u64;
        store.receive(&file, &mut rest, &mut |n| came = n).unwrap();
        assert_eq!(came, bytes.len() as u64);
        assert!(store.checked(&file).is_ok(), "every byte checked as it came, the pieces and the whole");
    }
}
