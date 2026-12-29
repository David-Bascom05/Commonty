//! Passwords' website icons, over the device's own internet connection
//! (docs/design/passwords.md, Website icons): never the Commonty transport, a
//! box or Bitwarden's icon service. The name is looked up here and every
//! address the lookup gives is checked; the connection is made to the
//! addresses that passed, so there is no second lookup to be answered
//! differently (DNS rebinding). No proxy, no redirect (the icon logic follows
//! them itself, checking each), no cookies
use commonty_passwords::icons::{public_ip, Fetch, Fetched};
use std::time::Duration;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

/// The system's lookup, keeping only public addresses
#[derive(Debug, Default)]
struct PublicOnly(DefaultResolver);

impl Resolver for PublicOnly {
    fn resolve(&self, uri: &ureq::http::Uri, config: &ureq::config::Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let all = self.0.resolve(uri, config, timeout)?;
        let mut kept = self.empty();
        for a in all.iter().filter(|a| public_ip(a.ip())) {
            kept.push(*a);
        }
        // a name with even one private address among its answers is refused
        // whole: a mixed answer is how a rebinding starts
        if kept.is_empty() || kept.len() != all.len() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(kept)
    }
}

pub struct Web;

// no proxy, no redirect, no cookies, public addresses only
fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent("Mozilla/5.0 (compatible; Commonty)")
        .build();
    ureq::Agent::with_parts(config, ureq::unversioned::transport::DefaultConnector::default(), PublicOnly::default())
}

impl Fetch for Web {
    fn get(&self, url: &str, max: usize) -> Result<Fetched, String> {
        let mut resp = agent().get(url).call().map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let location = resp.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string);
        // one byte over the limit shows it was too big
        let body = if status == 200 { resp.body_mut().with_config().limit(max as u64 + 1).read_to_vec().map_err(|e| e.to_string())? } else { Vec::new() };
        Ok(Fetched { status, location, body })
    }
}

/// The service that knows the leaked passwords, given five characters of a
/// hash (core leaks.rs). Its answer is padded, so that its length says nothing
/// to whoever watches the line
pub fn leaks_with(prefix: &str) -> Result<String, String> {
    if prefix.len() != 5 || !prefix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("five characters of a hash, no more".into());
    }
    let mut resp = agent().get(format!("https://api.pwnedpasswords.com/range/{prefix}")).header("Add-Padding", "true").call().map_err(|e| e.to_string())?;
    match resp.status().as_u16() {
        200 => resp.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|e| e.to_string()),
        other => Err(format!("the service answered {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(host: &str) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let uri: ureq::http::Uri = format!("https://{host}/").parse().unwrap();
        let config = ureq::config::Config::default();
        PublicOnly::default().resolve(&uri, &config, NextTimeout { after: ureq::unversioned::transport::time::Duration::NotHappening, reason: ureq::Timeout::Resolve, per_read: None, per_write: None })
    }

    // the lookup itself keeps no private answer: names for this machine, and
    // addresses written out, never reach a connection
    #[test]
    fn private_answers_are_refused() {
        for h in ["localhost", "127.0.0.1", "10.1.2.3", "169.254.169.254", "[::1]", "192.168.0.1", "100.64.0.9"] {
            assert!(resolve(h).is_err(), "{h}");
        }
    }
}
