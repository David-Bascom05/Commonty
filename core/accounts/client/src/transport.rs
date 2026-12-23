// How requests reach the users Worker: HTTPS here; the Worker's own logic in
// this process is commonty-accounts-local (tests).

use std::sync::Arc;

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
        let mut r = r.map_err(|e| format!("the users service did not answer: {e}"))?;
        let status = r.status().as_u16();
        let body = r
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_vec()
            .map_err(|e| format!("the users service's answer: {e}"))?;
        Ok(Answer { status, body })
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
