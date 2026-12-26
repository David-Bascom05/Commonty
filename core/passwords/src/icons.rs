//! Website icons (passwords.md, Website icons): the apps ask
//! `/icons/<domain>/icon.png`; the device fetches the site's icon itself,
//! only from public addresses, and keeps it 30 days (a failure a day) in the
//! app's data folder, never in storage

use commonty_web::{get, resolve};
pub use commonty_web::{domain_ok, Fetch, Fetched};
use std::path::{Path, PathBuf};

/// The most an icon may be
pub const MOST_ICON: usize = 100 * 1024;
/// The most of a page read to find its icon link
pub const MOST_PAGE: usize = 256 * 1024;
const KEEP_MS: i64 = 30 * 24 * 3600 * 1000;
const KEEP_FAILURE_MS: i64 = 24 * 3600 * 1000;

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
