//! Fetching from other people's websites, over the device's own connection:
//! never the Commonty transport, a box or a service that sees who asks what. The
//! name is looked up here and every address the lookup gives is checked; the
//! connection is made to the addresses that passed, so there is no second lookup
//! to be answered differently (DNS rebinding). https alone, no proxy, no cookies,
//! and no redirect but by `begin`, which checks each
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

const MOST_REDIRECTS: usize = 3;
// the most one answer may take
const WAIT: Duration = Duration::from_secs(10);

/// One answer of the fetcher
pub struct Fetched {
    pub status: u16,
    /// the `Location` of a redirect
    pub location: Option<String>,
    pub body: Vec<u8>,
}

/// The device's own internet connection. The contract (`Web` keeps it): it resolves the name itself, refuses every address `public_ip`
/// refuses, connects to the address it checked (no second lookup), follows no
/// redirect, reads at most `max` bytes and one more, which shows there was more, and times out
pub trait Fetch: Send + Sync {
    fn get(&self, url: &str, max: usize) -> Result<Fetched, String>;
}

/// An address a website may be asked at: public ones only. Private,
/// loopback, link-local, shared (carrier-grade) and unique-local ranges,
/// multicast, and the documentation and benchmarking ranges are refused,
/// and so are IPv6 forms of those
pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => public_v6(a),
    }
}

fn public_v4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_unspecified()
        || a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_broadcast()
        || a.is_multicast()
        || a.is_documentation()
        || o[0] == 0
        // 100.64.0.0/10: shared address space, where Commonty's own network lives too
        || (o[0] == 100 && (o[1] & 0xc0) == 64)
        // 198.18.0.0/15: benchmarking
        || (o[0] == 198 && (o[1] & 0xfe) == 18)
        // 192.0.0.0/24: protocol assignments
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        // 240.0.0.0/4: reserved
        || o[0] >= 240)
}

fn public_v6(a: Ipv6Addr) -> bool {
    if let Some(v4) = a.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = a.segments();
    // 64:ff9b::/96 NAT64 and the 6to4 form carry an IPv4 address
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6].iter().all(|x| *x == 0) {
        let b = [(s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8];
        return public_v4(Ipv4Addr::from(b));
    }
    if s[0] == 0x2002 {
        let b = [(s[1] >> 8) as u8, s[1] as u8, (s[2] >> 8) as u8, s[2] as u8];
        return public_v4(Ipv4Addr::from(b));
    }
    !(a.is_unspecified()
        || a.is_loopback()
        || a.is_multicast()
        // fc00::/7 unique local, fe80::/10 link local, fec0::/10 site local
        || (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xffc0) == 0xfe80
        || (s[0] & 0xffc0) == 0xfec0
        // only 2000::/3 is given out: not ::/96, which carries an IPv4 address too
        || (s[0] & 0xe000) != 0x2000
        // 2001::/23 protocol assignments (Teredo carries an IPv4 address)
        || (s[0] == 0x2001 && s[1] < 0x0200)
        // 2001:db8::/32 and 3fff::/20 documentation
        || (s[0] == 0x2001 && s[1] == 0x0db8)
        || (s[0] == 0x3fff && s[1] < 0x1000))
}

/// A name a website is asked by: a registered-looking host name, never an
/// address, a single label, or a name for this machine or network
pub fn domain_ok(d: &str) -> bool {
    if d.is_empty() || d.len() > 253 || !d.contains('.') || d.ends_with('.') || d.starts_with('.') {
        return false;
    }
    if d.parse::<IpAddr>().is_ok() || d.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return false;
    }
    let lower = d.to_ascii_lowercase();
    for bad in [".local", ".localhost", ".internal", ".lan", ".home", ".corp", ".intranet", ".arpa", ".onion"] {
        if lower.ends_with(bad) {
            return false;
        }
    }
    d.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
}

/// `href` against the page it was found on: absolute https, scheme-relative,
/// root-relative or relative. Anything else (data:, javascript:, http:) is
/// None: only https is fetched
pub fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    let rest = base.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = path.split(['?', '#']).next().unwrap_or("");
    let url = if let Some(r) = href.strip_prefix("//") {
        format!("https://{r}")
    } else if href.starts_with("https://") {
        href.to_string()
    } else if href.contains(':') && href.split(['/', '?', '#']).next().is_some_and(|s| s.contains(':')) {
        return None;
    } else if href.starts_with('?') {
        format!("https://{host}/{path}{href}")
    } else if href.starts_with('/') {
        format!("https://{host}{href}")
    } else {
        let dir = path.rsplit_once('/').map(|x| x.0).unwrap_or("");
        format!("https://{host}/{}{}{href}", dir, if dir.is_empty() { "" } else { "/" })
    };
    host_of(&url).filter(|h| domain_ok(h)).map(|_| url)
}

/// The host name of an https URL, without a port or login
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let auth = rest.split(['/', '?', '#']).next()?;
    if auth.contains('@') || auth.contains('[') {
        return None;
    }
    let (host, port) = match auth.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (auth, None),
    };
    if let Some(p) = port {
        if p != "443" {
            return None;
        }
    }
    Some(host.to_ascii_lowercase())
}

/// Fetches `url`, following at most three redirects, each target checked as a
/// name again before it is asked for. The first `max` bytes, whether that is all
/// of it, and where it was
pub fn begin(f: &dyn Fetch, url: &str, max: usize) -> Option<(Vec<u8>, bool, String)> {
    let mut url = url.to_string();
    for _ in 0..=MOST_REDIRECTS {
        if !domain_ok(&host_of(&url)?) {
            return None;
        }
        let mut got = f.get(&url, max).ok()?;
        match got.status {
            200 => {
                let whole = got.body.len() <= max;
                got.body.truncate(max);
                return Some((got.body, whole, url));
            }
            301 | 302 | 303 | 307 | 308 => url = resolve(&url, got.location.as_deref()?)?,
            _ => return None,
        }
    }
    None
}

/// The same for what is of use only whole: nothing when it is more than `max`
pub fn get(f: &dyn Fetch, url: &str, max: usize) -> Option<(Vec<u8>, String)> {
    begin(f, url, max).filter(|(_, whole, _)| *whole).map(|(body, _, at)| (body, at))
}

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

/// The internet: each answer within ten seconds
#[derive(Default)]
pub struct Web {
    until: Option<Instant>,
    header: Option<(&'static str, &'static str)>,
}

impl Web {
    /// All that is asked through this one takes no longer than `whole` together
    pub fn within(whole: Duration) -> Web {
        Web { until: Some(Instant::now() + whole), header: None }
    }
    /// One header more with each question
    pub fn saying(self, name: &'static str, value: &'static str) -> Web {
        Web { header: Some((name, value)), ..self }
    }
}

impl Fetch for Web {
    fn get(&self, url: &str, max: usize) -> Result<Fetched, String> {
        let left = self.until.map_or(WAIT, |u| u.saturating_duration_since(Instant::now()).min(WAIT));
        if left.is_zero() {
            return Err("took too long".into());
        }
        let config = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .https_only(true)
            .timeout_global(Some(left))
            .user_agent("Mozilla/5.0 (compatible; Commonty)")
            .build();
        let agent = ureq::Agent::with_parts(config, ureq::unversioned::transport::DefaultConnector::default(), PublicOnly::default());
        let ask = agent.get(url);
        let mut resp = match self.header { Some((name, value)) => ask.header(name, value), None => ask }.call().map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let location = resp.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string);
        let mut body = Vec::new();
        if status == 200 {
            use std::io::Read;
            resp.body_mut().as_reader().take(max as u64 + 1).read_to_end(&mut body).map_err(|e| e.to_string())?;
        }
        Ok(Fetched { status, location, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn only_public_addresses() {
        for bad in [
            "127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "100.127.255.1", "0.0.0.0", "224.0.0.1", "198.18.0.1",
            "::1", "::", "fe80::1", "fc00::1", "fd12::1", "::ffff:127.0.0.1", "::ffff:10.0.0.1", "64:ff9b::7f00:1", "2002:7f00:1::1", "2001:db8::1", "ff02::1", "::127.0.0.1", "2001:0:7f00:1::", "3fff::1", "4000::1", "64:ff9b:1::a00:1",
        ] {
            assert!(!public_ip(bad.parse().unwrap()), "{bad}");
        }
        for good in ["8.8.8.8", "1.1.1.1", "93.184.216.34", "100.63.0.1", "2606:4700::1111", "::ffff:8.8.8.8"] {
            assert!(public_ip(good.parse().unwrap()), "{good}");
        }
    }

    #[test]
    fn names_are_names() {
        for good in ["example.com", "a.b.example.co.uk", "xn--bcher-kva.example"] {
            assert!(domain_ok(good), "{good}");
        }
        for bad in [
            "", "localhost", "printer", "127.0.0.1", "10.0.0.1", "[::1]", "::1", "1.2.3.4", "a..b", ".example.com", "example.com.", "x.local", "host.internal",
            "a b.com", "evil.com/x", "user@evil.com", "evil.com:8080", "-a.example.com", "ex_ample.com", "a.example.com\n",
        ] {
            assert!(!domain_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn addresses_against_the_page_they_stand_on() {
        assert_eq!(resolve("https://example.com/a/b?x=1", "?y=2").as_deref(), Some("https://example.com/a/b?y=2"));
        assert_eq!(resolve("https://example.com", "/c").as_deref(), Some("https://example.com/c"));
        for bad in ["http://example.com/", "https://10.0.0.1/", "//localhost/", "https://example.com:22/", "https://a@example.com/", "file:///etc/passwd"] {
            assert_eq!(resolve("https://example.com/", bad), None, "{bad}");
        }
    }

    // answers from a list; what was asked for is written down
    struct Fake(&'static [(&'static str, u16, Option<&'static str>, &'static [u8])], Mutex<Vec<String>>);
    impl Fetch for Fake {
        fn get(&self, url: &str, max: usize) -> Result<Fetched, String> {
            self.1.lock().unwrap().push(url.to_string());
            let (_, status, to, body) = self.0.iter().find(|p| p.0 == url).ok_or("no route")?;
            Ok(Fetched { status: *status, location: to.map(str::to_string), body: body[..body.len().min(max + 1)].to_vec() })
        }
    }

    #[test]
    fn a_redirect_is_checked_before_it_is_followed() {
        for to in ["https://127.0.0.1/", "https://localhost/", "http://example.com/", "https://printer.local/", "https://example.com:8443/", "//10.0.0.1/x"] {
            let f = Fake(&[], Mutex::default());
            let f = Fake(Box::leak(Box::new([("https://e.com/", 302, Some(to), &b""[..])])), f.1);
            assert!(begin(&f, "https://e.com/", 10).is_none(), "{to}");
            assert_eq!(*f.1.lock().unwrap(), ["https://e.com/"], "{to}");
        }
        // round and round: four are asked for and no more
        let f = Fake(&[("https://e.com/", 301, Some("/"), b"")], Mutex::default());
        assert!(begin(&f, "https://e.com/", 10).is_none());
        assert_eq!(f.1.lock().unwrap().len(), 4);
    }

    #[test]
    fn no_more_than_was_asked_for() {
        let f = Fake(&[("https://e.com/", 200, None, b"0123456789")], Mutex::default());
        assert_eq!(begin(&f, "https://e.com/", 4), Some((b"0123".to_vec(), false, "https://e.com/".into())));
        assert_eq!(get(&f, "https://e.com/", 4), None);
        assert_eq!(get(&f, "https://e.com/", 10), Some((b"0123456789".to_vec(), "https://e.com/".into())));
    }

    // the lookup itself keeps no private answer: names for this machine, and
    // addresses written out, never reach a connection
    #[test]
    fn private_answers_are_refused() {
        for h in ["localhost", "127.0.0.1", "10.1.2.3", "169.254.169.254", "[::1]", "192.168.0.1", "100.64.0.9"] {
            let uri: ureq::http::Uri = format!("https://{h}/").parse().unwrap();
            let config = ureq::config::Config::default();
            let found = PublicOnly::default().resolve(&uri, &config, NextTimeout { after: ureq::unversioned::transport::time::Duration::NotHappening, reason: ureq::Timeout::Resolve, per_read: None, per_write: None });
            assert!(found.is_err(), "{h}");
            assert!(Web::default().get(&format!("https://{h}/"), 10).is_err(), "{h}");
        }
        assert!(Web::default().get("http://example.com/", 10).is_err());
        assert!(Web::within(Duration::ZERO).get("https://example.com/", 10).is_err_and(|e| e == "took too long"));
    }
}
