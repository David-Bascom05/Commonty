// How requests reach the users Worker: HTTPS, or the Worker's own logic in
// this process (tests, and the end-to-end test that runs headless).

use commonty_accounts_worker::service::Service;
use std::sync::{Arc, Mutex};

pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
}

pub trait Transport: Send + Sync {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String>;
}

// https, or plain http to this machine only (tests, a local service)
pub fn safe_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://") {
        return Ok(());
    }
    let rest = url.strip_prefix("http://").ok_or("the users service is reached over https")?;
    let host = rest.split('/').next().unwrap_or_default();
    let host = match host.rsplit_once(':') {
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    if matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
        Ok(())
    } else {
        Err(format!("{url}: the users service is reached over https"))
    }
}

pub struct Http {
    base: String,
    agent: ureq::Agent,
}

impl Http {
    // `base`: https://users.commonty.org; anything else but this machine is
    // refused at the first call
    pub fn new(base: &str) -> Http {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .http_status_as_error(false)
            .build()
            .into();
        Http {
            base: base.trim_end_matches('/').to_string(),
            agent,
        }
    }
}

impl Transport for Http {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        safe_url(&self.base)?;
        let url = format!("{}{path}", self.base);
        let r = match method {
            "GET" => self.agent.get(&url).call(),
            "DELETE" => self.agent.delete(&url).call(),
            "PUT" => self.agent.put(&url).send(body),
            _ => self
                .agent
                .post(&url)
                .header("content-type", "application/json")
                .send(body),
        };
        let mut r = r.map_err(|e| crate::away::asking("the users service did not answer", &e))?;
        let status = r.status().as_u16();
        let body = r
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_vec()
            .map_err(|e| crate::away::asking("the users service's answer", &e))?;
        Ok(Answer { status, body })
    }
}

// The Worker's logic in this process, with a clock the caller moves.
#[derive(Clone)]
pub struct Local {
    pub service: Arc<Mutex<Service>>,
    pub now: Arc<Mutex<u64>>,
    stored: Arc<Mutex<std::collections::BTreeMap<String, String>>>,
}

impl Local {
    pub fn new(service: Service) -> Local {
        Local {
            service: Arc::new(Mutex::new(service)),
            now: Arc::new(Mutex::new(1_000_000)),
            stored: Default::default(),
        }
    }

    pub fn advance(&self, secs: u64) {
        *self.now.lock().unwrap_or_else(|e| e.into_inner()) += secs;
    }
}

impl Transport for Local {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        let (path, query) = match path.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (path, None),
        };
        let now = *self.now.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = self.service.lock().unwrap_or_else(|e| e.into_inner());
        let mut stored = self.stored.lock().unwrap_or_else(|e| e.into_inner());
        let mut tries = 0;
        let r = loop {
            let r = s.handle(method, path, query, body, now, &mut rand_core::OsRng);
            if r.need.is_empty() && r.list.is_none() { break r; }
            if tries >= 3 { return Err("local authority lazy load did not converge".into()); }
            tries += 1;
            for key in &r.need { s.supply(key, stored.get(key).cloned()); }
            // the guests' rows come with their values, as the Worker's glue reads them
            if r.list.as_deref() == Some(commonty_accounts_worker::guestbook::ROWS) {
                s.guestbook_rows(stored.iter().filter(|(k, _)| k.starts_with(commonty_accounts_worker::guestbook::ROWS)).map(|(k, v)| (k.clone(), v.clone())).collect());
            } else if let Some(prefix) = &r.list { s.supply_list(prefix, stored.keys().filter(|k| k.starts_with(prefix)).cloned().collect()); }
        };
        for (key, value) in &r.writes.put { stored.insert(key.clone(), value.clone()); }
        for key in &r.writes.delete { stored.remove(key); }
        Ok(Answer {
            status: r.status,
            body: r.body.into_bytes(),
        })
    }
}

impl<T: Transport + ?Sized> Transport for Arc<T> {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        (**self).call(method, path, body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // only this machine is reached without https, however the address is spelled
    #[test]
    fn what_looks_like_this_machine_and_is_not_is_refused() {
        for url in ["http://127.0.0.1:x@example.com", "http://localhost:80.example.com", "http://localhost:x", "http://[::1]:a/"] {
            assert!(safe_url(url).is_err(), "{url}");
        }
        assert!(safe_url("http://127.0.0.1:80/v1").is_ok());
    }

    #[test]
    fn each_method_is_sent_as_itself() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let http = Http::new(&format!("http://{}", listener.local_addr().unwrap()));
        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for stream in listener.incoming().take(4) {
                let mut r = BufReader::new(stream.unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                seen.push(line.split(' ').next().unwrap().to_string());
                let mut length = 0;
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h == "\r\n" {
                        break;
                    }
                    if let Some(n) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                }
                r.read_exact(&mut vec![0; length]).unwrap();
                r.get_mut().write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok").unwrap();
            }
            seen
        });
        for m in ["GET", "DELETE", "PUT", "POST"] {
            let a = http.call(m, "/v1/x", b"x").unwrap();
            assert_eq!((a.status, a.body.as_slice()), (200, &b"ok"[..]), "{m}");
        }
        assert_eq!(server.join().unwrap(), ["GET", "DELETE", "PUT", "POST"]);
    }

    #[test]
    fn https_or_this_machine() {
        assert!(safe_url("https://users.commonty.org").is_ok());
        assert!(safe_url("http://127.0.0.1:8080").is_ok());
        assert!(safe_url("http://localhost").is_ok());
        assert!(safe_url("http://users.commonty.org").is_err());
        assert!(safe_url("http://127.0.0.1.evil.org").is_err());
        assert!(safe_url("ftp://x").is_err());
        assert!(Http::new("http://example.org").call("GET", "/v1/info", b"").is_err());
    }
}

#[cfg(test)]
mod no_answer {
    use super::*;
    use std::time::{Duration, Instant};
    use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
    use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

    // a name that is never looked up: the resolver does not come back
    #[derive(Debug)]
    struct Never;
    impl Resolver for Never {
        fn resolve(&self, _: &ureq::http::Uri, _: &ureq::config::Config, _: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
            std::thread::sleep(Duration::from_secs(3600));
            Err(ureq::Error::HostNotFound)
        }
    }

    #[test]
    fn a_name_that_never_resolves_is_given_up_on_at_the_budget() {
        let config = ureq::Agent::config_builder().build();
        let http = Http {
            base: "https://users.invalid".into(),
            agent: ureq::Agent::with_parts(config, DefaultConnector::new(), Never),
        };
        let users = crate::Users::new(Box::new(http), [1; 32], vec![]);
        let began = Instant::now();
        let said = crate::budget::within(Duration::from_millis(400), Duration::from_millis(300), || users.info()).unwrap_err();
        assert!(said.contains("cannot be reached") && said.contains("no answer in time"), "{said}");
        assert!(began.elapsed() < Duration::from_secs(3));
    }
}
