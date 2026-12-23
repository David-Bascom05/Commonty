//! Website icons (passwords.md, Website icons): the apps ask
//! `/icons/<domain>/icon.png`; the device fetches the site's icon itself,
//! only from public addresses, and keeps it 30 days (a failure a day) in the
//! app's data folder, never in storage

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};

/// The most an icon may be
pub const MOST_ICON: usize = 100 * 1024;
/// The most of a page read to find its icon link
pub const MOST_PAGE: usize = 256 * 1024;
const MOST_REDIRECTS: usize = 3;
const KEEP_MS: i64 = 30 * 24 * 3600 * 1000;
const KEEP_FAILURE_MS: i64 = 24 * 3600 * 1000;

/// One answer of the fetcher
pub struct Fetched {
    pub status: u16,
    /// the `Location` of a redirect
    pub location: Option<String>,
    pub body: Vec<u8>,
}

/// The device's own internet connection. The contract (checked by the app's
/// test): it resolves the name itself, refuses every address `public_ip`
/// refuses, connects to the address it checked (no second lookup), follows no
/// redirect, reads at most `max` bytes and times out
pub trait Fetch: Send + Sync {
    fn get(&self, url: &str, max: usize) -> Result<Fetched, String>;
}

/// An address an icon may be fetched from: public ones only. Private,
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
        // 2001:db8::/32 documentation
        || (s[0] == 0x2001 && s[1] == 0x0db8))
}

/// A name an icon is asked for: a registered-looking host name, never an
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

/// The kind of image these first bytes are, as a content type; SVG is not one
pub fn sniff(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some("image/png")
    } else if b.starts_with(&[0, 0, 1, 0]) && b.len() > 6 {
        Some("image/x-icon")
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// The icon links of a page, best first: the `href`s of `<link rel="...icon...">`
pub fn icon_links(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut found: Vec<(u32, String)> = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find("<link") {
        let start = at + i;
        let end = lower[start..].find('>').map(|e| start + e).unwrap_or(lower.len());
        let tag = &html[start..end];
        let low = &lower[start..end];
        at = end.max(start + 5);
        let rel = attr(tag, low, "rel").unwrap_or_default().to_ascii_lowercase();
        if !rel.split_whitespace().any(|r| r == "icon" || r == "apple-touch-icon") {
            continue;
        }
        if let Some(href) = attr(tag, low, "href") {
            let rank = if rel.split_whitespace().any(|r| r == "apple-touch-icon") { 1 } else { 0 };
            found.push((rank, href));
        }
    }
    found.sort_by_key(|(r, _)| *r);
    found.into_iter().map(|(_, h)| h).take(4).collect()
}

fn attr(tag: &str, low: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = low[from..].find(name) {
        let s = from + i;
        from = s + name.len();
        let before = low[..s].chars().last();
        if !matches!(before, Some(c) if c.is_ascii_whitespace() || c == '"' || c == '\'') {
            continue;
        }
        let rest = tag[from..].trim_start();
        let rest = rest.strip_prefix('=')?.trim_start();
        let value = match rest.chars().next()? {
            q @ ('"' | '\'') => rest[1..].split(q).next()?.to_string(),
            _ => rest.split(|c: char| c.is_ascii_whitespace() || c == '>').next()?.to_string(),
        };
        return Some(value.trim().to_string());
    }
    None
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
/// name again before it is asked for
fn get(f: &dyn Fetch, url: &str, max: usize) -> Option<(Vec<u8>, String)> {
    let mut url = url.to_string();
    for _ in 0..=MOST_REDIRECTS {
        if !domain_ok(&host_of(&url)?) {
            return None;
        }
        let got = f.get(&url, max).ok()?;
        match got.status {
            200 => return (got.body.len() <= max).then_some((got.body, url)),
            301 | 302 | 303 | 307 | 308 => url = resolve(&url, got.location.as_deref()?)?,
            _ => return None,
        }
    }
    None
}

/// The icon of `domain`: its page's icon links, then `/favicon.ico`
pub fn fetch(f: &dyn Fetch, domain: &str) -> Option<(Vec<u8>, &'static str)> {
    if !domain_ok(domain) {
        return None;
    }
    let home = format!("https://{}/", domain.to_ascii_lowercase());
    let mut candidates = Vec::new();
    if let Some((body, at)) = get(f, &home, MOST_PAGE) {
        for h in icon_links(&String::from_utf8_lossy(&body)) {
            if let Some(u) = resolve(&at, &h) {
                candidates.push(u);
            }
        }
    }
    candidates.push(format!("https://{}/favicon.ico", domain.to_ascii_lowercase()));
    for c in candidates {
        if let Some((body, _)) = get(f, &c, MOST_ICON) {
            if let Some(kind) = sniff(&body) {
                return Some((body, kind));
            }
        }
    }
    None
}

/// What the cache holds for a name: the icon, or a remembered failure
pub enum Cached {
    Icon(Vec<u8>, &'static str),
    Failed,
    Nothing,
}

/// The cache folder: one file per name, its expiry first (8 bytes, ms), then
/// the icon (empty for a failure). The file name is a hash, never the name
pub struct Cache {
    dir: PathBuf,
}

impl Cache {
    pub fn new(app_data: &Path) -> Cache {
        Cache { dir: app_data.join("passwords-icons") }
    }

    fn file(&self, domain: &str) -> PathBuf {
        use sha2::Digest;
        let h = sha2::Sha256::digest(domain.to_ascii_lowercase().as_bytes());
        self.dir.join(h.iter().take(16).map(|b| format!("{b:02x}")).collect::<String>())
    }

    pub fn read(&self, domain: &str, now: i64) -> Cached {
        let Ok(b) = std::fs::read(self.file(domain)) else { return Cached::Nothing };
        let Some((exp, body)) = b.split_first_chunk::<8>() else { return Cached::Nothing };
        if i64::from_be_bytes(*exp) <= now {
            return Cached::Nothing;
        }
        if body.is_empty() {
            return Cached::Failed;
        }
        match sniff(body) {
            Some(kind) => Cached::Icon(body.to_vec(), kind),
            None => Cached::Nothing,
        }
    }

    pub fn write(&self, domain: &str, icon: Option<&[u8]>, now: i64) {
        let _ = std::fs::create_dir_all(&self.dir);
        let exp = now + if icon.is_some() { KEEP_MS } else { KEEP_FAILURE_MS };
        let mut b = exp.to_be_bytes().to_vec();
        b.extend_from_slice(icon.unwrap_or(&[]));
        let _ = std::fs::write(self.file(domain), b);
    }

    /// Forgets every icon (Passwords turned off, or icons turned off)
    pub fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0];

    #[derive(Default)]
    struct Fake {
        pages: HashMap<String, (u16, Option<String>, Vec<u8>)>,
        asked: Mutex<Vec<String>>,
    }

    impl Fake {
        fn page(mut self, url: &str, status: u16, location: Option<&str>, body: &[u8]) -> Fake {
            self.pages.insert(url.into(), (status, location.map(str::to_string), body.to_vec()));
            self
        }
    }

    impl Fetch for Fake {
        fn get(&self, url: &str, max: usize) -> Result<Fetched, String> {
            self.asked.lock().unwrap().push(url.to_string());
            match self.pages.get(url) {
                Some((s, l, b)) => Ok(Fetched { status: *s, location: l.clone(), body: b[..b.len().min(max + 1)].to_vec() }),
                None => Err("no route".into()),
            }
        }
    }

    #[test]
    fn only_public_addresses() {
        for bad in [
            "127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "100.127.255.1", "0.0.0.0", "224.0.0.1", "198.18.0.1",
            "::1", "::", "fe80::1", "fc00::1", "fd12::1", "::ffff:127.0.0.1", "::ffff:10.0.0.1", "64:ff9b::7f00:1", "2002:7f00:1::1", "2001:db8::1", "ff02::1",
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
    fn images_by_their_first_bytes() {
        assert_eq!(sniff(PNG), Some("image/png"));
        assert_eq!(sniff(&[0xff, 0xd8, 0xff, 0xe0, 0]), Some("image/jpeg"));
        assert_eq!(sniff(b"GIF89a....."), Some("image/gif"));
        assert_eq!(sniff(&[0, 0, 1, 0, 1, 0, 16, 16]), Some("image/x-icon"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff(b"<svg xmlns='http://www.w3.org/2000/svg'></svg>"), None);
        assert_eq!(sniff(b"<?xml version='1.0'?><svg/>"), None);
        assert_eq!(sniff(b"<html>"), None);
        assert_eq!(sniff(b""), None);
    }

    #[test]
    fn links_and_their_addresses() {
        let html = r#"<html><head><LINK REL="apple-touch-icon" href="/a.png"><link rel='shortcut icon' href='/fav.png?v=2'>
            <link rel=stylesheet href=/x.css><link rel="icon" href=//cdn.example.net/i.png></head>"#;
        assert_eq!(icon_links(html), ["/fav.png?v=2", "//cdn.example.net/i.png", "/a.png"]);
        assert_eq!(resolve("https://example.com/a/b.html", "/fav.png").as_deref(), Some("https://example.com/fav.png"));
        assert_eq!(resolve("https://example.com/a/b.html", "i.png").as_deref(), Some("https://example.com/a/i.png"));
        assert_eq!(resolve("https://example.com/", "i.png").as_deref(), Some("https://example.com/i.png"));
        assert_eq!(resolve("https://example.com/", "//cdn.example.net/i.png").as_deref(), Some("https://cdn.example.net/i.png"));
        for bad in ["data:image/png;base64,AAAA", "javascript:alert(1)", "http://example.com/i.png", "//127.0.0.1/i.png", "https://localhost/i.png", "https://example.com:8443/i.png", "https://u@example.com/i.png", "file:///etc/passwd"] {
            assert_eq!(resolve("https://example.com/", bad), None, "{bad}");
        }
    }

    #[test]
    fn finds_the_icon() {
        let f = Fake::default()
            .page("https://example.com/", 200, None, br#"<link rel="icon" href="/i.png">"#)
            .page("https://example.com/i.png", 200, None, PNG);
        assert_eq!(fetch(&f, "example.com").unwrap().1, "image/png");
        // no link: /favicon.ico
        let f = Fake::default().page("https://example.com/", 200, None, b"<html>").page("https://example.com/favicon.ico", 200, None, &[0, 0, 1, 0, 1, 0, 16, 16]);
        assert_eq!(fetch(&f, "Example.com").unwrap().1, "image/x-icon");
    }

    #[test]
    fn refusals() {
        // not an image (SVG, HTML) or too big
        let svg = Fake::default().page("https://e.com/", 200, None, br#"<link rel="icon" href="/i.svg">"#).page("https://e.com/i.svg", 200, None, b"<svg/>");
        assert!(fetch(&svg, "e.com").is_none());
        let mut big = PNG.to_vec();
        big.resize(MOST_ICON + 1, 0);
        let f = Fake::default().page("https://e.com/", 200, None, b"").page("https://e.com/favicon.ico", 200, None, &big);
        assert!(fetch(&f, "e.com").is_none());
        let mut ok = PNG.to_vec();
        ok.resize(MOST_ICON, 0);
        let f = Fake::default().page("https://e.com/favicon.ico", 200, None, &ok);
        assert!(fetch(&f, "e.com").is_some());
        // a name that is not a public name is never asked for
        let f = Fake::default();
        for d in ["localhost", "127.0.0.1", "10.0.0.5", "printer.local", "e.com/../x"] {
            assert!(fetch(&f, d).is_none());
        }
        assert!(f.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn redirects_are_checked_each_time() {
        // into the machine's own names: refused before it is asked
        for to in ["https://localhost/i.png", "https://127.0.0.1/i.png", "https://intranet.internal/i.png", "http://e.com/i.png", "https://e.com:8443/i.png"] {
            let f = Fake::default().page("https://e.com/favicon.ico", 302, Some(to), b"").page(to, 200, None, PNG).page("https://e.com/", 404, None, b"");
            assert!(fetch(&f, "e.com").is_none(), "{to}");
            assert!(!f.asked.lock().unwrap().iter().any(|u| u == to), "{to} asked");
        }
        // three redirects are followed, a fourth is not
        let chain = |n: usize| {
            let mut f = Fake::default().page("https://e.com/", 404, None, b"");
            let mut url = "https://e.com/favicon.ico".to_string();
            for i in 0..n {
                let next = format!("https://e.com/r{i}");
                f = f.page(&url, 301, Some(&next), b"");
                url = next;
            }
            f.page(&url, 200, None, PNG)
        };
        assert!(fetch(&chain(3), "e.com").is_some());
        assert!(fetch(&chain(4), "e.com").is_none());
    }

    #[test]
    fn cache_keeps_thirty_days_and_a_failure_a_day() {
        let d = tempfile::tempdir().unwrap();
        let c = Cache::new(d.path());
        assert!(matches!(c.read("e.com", 0), Cached::Nothing));
        c.write("e.com", Some(PNG), 1000);
        assert!(matches!(c.read("E.com", 1000 + KEEP_MS - 1), Cached::Icon(_, "image/png")));
        assert!(matches!(c.read("e.com", 1000 + KEEP_MS), Cached::Nothing));
        c.write("f.com", None, 1000);
        assert!(matches!(c.read("f.com", 1000 + KEEP_FAILURE_MS - 1), Cached::Failed));
        assert!(matches!(c.read("f.com", 1000 + KEEP_FAILURE_MS), Cached::Nothing));
        // a damaged or swapped file is no icon
        std::fs::write(c.file("g.com"), [&i64::MAX.to_be_bytes()[..], b"<script>"].concat()).unwrap();
        assert!(matches!(c.read("g.com", 0), Cached::Nothing));
        // no file is named after the site
        for e in std::fs::read_dir(d.path().join("passwords-icons")).unwrap() {
            assert!(!e.unwrap().file_name().to_string_lossy().contains("com"));
        }
        c.clear();
        assert!(matches!(c.read("e.com", 0), Cached::Nothing));
    }
}
