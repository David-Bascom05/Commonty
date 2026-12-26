//! Which logins fit a site, and one login's values for it
//! (docs/design/extension.md, Safety). The one rule for a match, used by the
//! app for the browser extension: the site is the browser's own record of
//! the frame's origin, and it is compared here, never in the page

use serde_json::{json, Value};

/// A site: scheme, host and port, as a browser writes an origin
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub https: bool,
    pub host: String,
    pub port: u16,
}

/// How a login fits: saved for this very site, or for another host of it
/// (one is inside the other), which the person is shown and presses again
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fit {
    Here,
    Near(String),
}

// a host as browsers write one: lowercase ASCII, an international name in
// its xn-- form. Any other is no site at all, so a saved name in other
// letters fits nothing rather than something like it
fn host_ok(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'))
}

fn host_port(s: &str, https: bool) -> Option<Site> {
    let (host, port) = match s.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => (h, p.parse().ok()?),
        Some(_) => return None,
        None => (s, if https { 443 } else { 80 }),
    };
    let host = host.to_ascii_lowercase();
    host_ok(&host).then_some(Site { https, host, port })
}

impl Site {
    /// A browser's origin (`https://example.com`), and nothing looser: no
    /// path, no name before an @, no other scheme
    pub fn origin(s: &str) -> Option<Site> {
        if let Some(r) = s.strip_prefix("https://") {
            host_port(r, true)
        } else {
            host_port(s.strip_prefix("http://")?, false)
        }
    }

    /// A website as saved in a login: an address, or a bare host, which is
    /// taken as https
    pub fn saved(s: &str) -> Option<Site> {
        let s = s.trim();
        let (https, rest) = match s.split_once("://") {
            Some((scheme, r)) if scheme.eq_ignore_ascii_case("https") => (true, r),
            Some((scheme, r)) if scheme.eq_ignore_ascii_case("http") => (false, r),
            Some(_) => return None,
            None => (true, s),
        };
        let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
        // `good.example\@evil.example` and `good.example@evil.example`: read
        // one way by some and another by others, so not read at all
        if host.contains(['@', '\\']) {
            return None;
        }
        host_port(host, https)
    }

    /// An address in the house: this computer, a private IPv4 address, or a
    /// name no public site can have
    fn in_the_house(&self) -> bool {
        if let Ok(ip) = self.host.parse::<std::net::Ipv4Addr>() {
            return ip.is_private() || ip.is_loopback() || ip.is_link_local();
        }
        let ends = [".localhost", ".local", ".lan", ".internal", ".home.arpa"];
        !self.numbers() && (!self.host.contains('.') || ends.iter().any(|e| self.host.ends_with(e)))
    }

    /// Whether what is sent to this site can be read on the way: http,
    /// outside the house. The person is told, and presses again
    pub fn open(&self) -> bool {
        !self.https && !self.in_the_house()
    }

    fn numbers(&self) -> bool {
        self.host.rsplit('.').next().is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit()))
    }

    // the same way in: https never opens to http; a login saved before a
    // site had https goes on at its https
    fn same_way(&self, page: &Site) -> bool {
        (self.https == page.https && self.port == page.port) || (!self.https && page.https && self.port == 80 && page.port == 443)
    }

    /// Whether a login saved for `self` fits `page`
    pub fn fits(&self, page: &Site) -> Option<Fit> {
        if !self.same_way(page) {
            return None;
        }
        let (a, b) = (self.host.as_str(), page.host.as_str());
        let bare = |h: &'_ str| h.strip_prefix("www.").filter(|r| r.contains('.')).unwrap_or(h).to_string();
        if a == b || (bare(a) == bare(b) && !self.numbers()) {
            return Some(Fit::Here);
        }
        let inside = |x: &str, y: &str| x.strip_suffix(y).is_some_and(|r| r.ends_with('.'));
        let (a, b) = (bare(a), bare(b));
        // both names of two parts at least, so never a whole ending
        let whole = a.contains('.') && b.contains('.') && !self.numbers() && !page.numbers();
        (whole && (inside(&a, &b) || inside(&b, &a))).then(|| Fit::Near(self.host.clone()))
    }
}

// Bitwarden's `match` of a website: 5 is never
const NEVER: i64 = 5;

/// How an item fits `page`: a login, not in the Trash, by the best of its websites
pub fn item(r: &Value, page: &Site) -> Option<Fit> {
    if r["type"] != 1 || !r["deletedDate"].is_null() {
        return None;
    }
    let mut near = None;
    for u in r["login"]["uris"].as_array().into_iter().flatten().filter(|u| u["match"].as_i64() != Some(NEVER)) {
        match u["uri"].as_str().and_then(Site::saved).and_then(|s| s.fits(page)) {
            Some(Fit::Here) => return Some(Fit::Here),
            Some(n) => near = near.or(Some(n)),
            None => {}
        }
    }
    near
}

/// "Ask for the PIN again" on an item: filled from outside the app only once
/// the person has given the PIN in Commonty's own window, for this one time
pub fn asks(r: &Value) -> bool {
    r["reprompt"].as_i64().unwrap_or(0) != 0
}

/// The logins that fit `page`, without a secret of them: this very site's
/// first, then favourites, then by name
pub fn list<'a>(items: impl Iterator<Item = &'a Value>, page: &Site) -> Vec<Value> {
    let mut out: Vec<(bool, bool, String, Value)> = items
        .filter_map(|r| {
            let fit = item(r, page)?;
            let near = match fit {
                Fit::Here => None,
                Fit::Near(h) => Some(h),
            };
            let name = r["name"].as_str().unwrap_or_default().to_string();
            let v = json!({ "id": r["id"], "name": name, "user": r["login"]["username"].as_str().unwrap_or_default(), "near": near, "open": page.open(), "asks": asks(r) });
            Some((near.is_some(), r["favorite"] != true, name.to_lowercase(), v))
        })
        .collect();
    out.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    out.into_iter().map(|x| x.3).collect()
}

/// One login's user name and password for `page`. `proved`: the PIN was given
/// for it just now, in the app
pub fn values(r: &Value, page: &Site, sure: bool, proved: bool) -> Result<Value, String> {
    may(r, page, sure)?;
    if asks(r) && !proved {
        return Err("this login asks for the PIN each time: open it in Commonty".into());
    }
    Ok(json!({ "username": r["login"]["username"], "password": r["login"]["password"] }))
}

/// Whether a login may be filled on `page`, looked at again before anything
/// is given; `sure`: the person was shown the other host, or that the site is
/// not encrypted, and pressed again
pub fn may(r: &Value, page: &Site, sure: bool) -> Result<(), String> {
    match item(r, page) {
        Some(Fit::Here) if sure || !page.open() => Ok(()),
        Some(Fit::Near(_)) if sure => Ok(()),
        Some(Fit::Here) => Err("this site is not encrypted: press again to fill it".into()),
        _ => Err("this login is not saved for this site".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(saved: &str, page: &str) -> Option<Fit> {
        Site::saved(saved)?.fits(&Site::origin(page).expect(page))
    }

    #[test]
    fn a_login_fits_the_site_it_was_saved_for() {
        for (s, p) in [
            ("https://example.com/login?next=a", "https://example.com"),
            ("example.com", "https://example.com"),
            ("https://Example.com", "https://example.com"),
            ("https://www.example.com", "https://example.com"),
            ("https://example.com", "https://www.example.com"),
            ("http://example.com/old", "https://example.com"),
            ("http://192.168.1.9:8080/", "http://192.168.1.9:8080"),
            ("localhost:3000", "https://localhost:3000"),
        ] {
            assert_eq!(fit(s, p), Some(Fit::Here), "{s} {p}");
        }
    }

    #[test]
    fn other_site_gets_nothing() {
        for (s, p) in [
            ("https://example.com", "https://evil.example"),
            ("https://example.com", "https://example.com.evil.example"),
            ("https://example.com", "https://notexample.com"),
            ("https://example.com", "https://example-com.example"),
            // never down to http, nor to another port
            ("https://example.com", "http://example.com"),
            ("https://example.com", "https://example.com:8443"),
            ("http://example.com:8080", "https://example.com"),
            // two sites under one ending
            ("https://a.github.io", "https://b.github.io"),
            ("https://192.168.1.9", "https://1.9"),
            ("https://com", "https://example.com"),
        ] {
            assert_eq!(fit(s, p), None, "{s} {p}");
        }
    }

    #[test]
    fn look_alike_is_not_offered() {
        // Cyrillic а for the Latin a: the browser says xn--…
        assert_eq!(fit("https://apple.example", "https://xn--pple-43d.example"), None);
        assert!(Site::saved("https://\u{430}pple.example").is_none());
        assert!(Site::origin("https://\u{430}pple.example").is_none());
        assert_eq!(fit("https://paypal.example", "https://paypa1.example"), None);
        // an address read two ways
        assert!(Site::saved("https://good.example@evil.example").is_none());
        assert!(Site::saved("https://evil.example\\@good.example/").is_none());
        assert!(Site::saved("javascript://example.com").is_none());
        for o in ["https://example.com/", "https://a@example.com", "https://", "null", "file://", "https://example..com", "https://EXA MPLE.com", "https://example.com:99999"] {
            assert!(Site::origin(o).is_none(), "{o}");
        }
    }

    #[test]
    fn another_host_of_the_site_is_marked_and_pressed_again() {
        assert_eq!(fit("https://example.com", "https://login.example.com"), Some(Fit::Near("example.com".into())));
        assert_eq!(fit("https://login.example.com", "https://www.example.com"), Some(Fit::Near("login.example.com".into())));
        assert_eq!(fit("https://a.example.com", "https://b.example.com"), None);
        let r = json!({ "id": "1", "type": 1, "name": "E", "login": { "username": "u", "password": "p", "uris": [{ "uri": "https://example.com" }] } });
        let page = Site::origin("https://login.example.com").unwrap();
        assert!(values(&r, &page, false, false).is_err());
        assert_eq!(values(&r, &page, true, false).unwrap(), json!({ "username": "u", "password": "p" }));
        assert!(values(&r, &Site::origin("https://evil.example").unwrap(), true, false).is_err(), "near is no way to another site");
    }

    #[test]
    fn the_list_says_no_secret_and_keeps_its_order() {
        let login = |id: &str, name: &str, uri: &str, more: Value| {
            let mut r = json!({ "id": id, "type": 1, "name": name, "deletedDate": null, "login": { "username": id, "password": "s3cret", "totp": "SEEDSEED", "uris": [{ "uri": uri, "match": null }] } });
            for (k, v) in more.as_object().unwrap() {
                r[k] = v.clone();
            }
            r
        };
        let items = [
            login("near", "A", "https://example.com", json!({})),
            login("b", "Bee", "https://app.example.com", json!({})),
            login("a", "ant", "https://app.example.com", json!({})),
            login("fav", "Zed", "https://app.example.com", json!({ "favorite": true })),
            login("gone", "Gone", "https://app.example.com", json!({ "deletedDate": "2026-01-01T00:00:00.000Z" })),
            login("asks", "Bank", "https://app.example.com", json!({ "reprompt": 1 })),
            login("other", "O", "https://other.example", json!({})),
            json!({ "id": "note", "type": 2, "name": "https://app.example.com" }),
            json!({ "id": "never", "type": 1, "name": "N", "login": { "uris": [{ "uri": "https://app.example.com", "match": 5 }] } }),
        ];
        let page = Site::origin("https://app.example.com").unwrap();
        let got = list(items.iter(), &page);
        assert_eq!(got.iter().map(|v| v["id"].as_str().unwrap()).collect::<Vec<_>>(), ["fav", "a", "asks", "b", "near"]);
        let text = Value::from(got.clone()).to_string();
        assert!(!text.contains("s3cret") && !text.contains("SEED"));
        assert_eq!(got[4]["near"], "example.com");
        assert!(values(&items[5], &page, false, false).unwrap_err().contains("PIN"));
        assert!(values(&items[4], &page, false, false).is_err(), "in the Trash");
    }

    #[test]
    fn an_unencrypted_site_is_pressed_twice_but_not_one_in_the_house() {
        let r = |uri: &str| json!({ "id": "1", "type": 1, "name": "E", "login": { "username": "u", "password": "p", "uris": [{ "uri": uri }] } });
        for (o, open) in [
            ("http://example.com", true), ("http://example.com:8080", true), ("http://8.8.8.8", true), ("http://172.32.0.1", true), ("http://local.example.com", true),
            ("http://10.example", true), ("http://notlocal", false), ("http://192.168.1.9:8080", false), ("http://10.0.0.1", false), ("http://172.16.4.1", false),
            ("http://127.0.0.1:3000", false), ("http://localhost:3000", false), ("http://printer.local", false), ("http://nas.home.arpa", false), ("https://example.com", false),
            // numbers a browser would have written as an address, or not at all
            ("http://1.9", true), ("http://999", true),
        ] {
            let page = Site::origin(o).unwrap();
            assert_eq!(page.open(), open, "{o}");
            assert_eq!(list([&r(o)].into_iter(), &page)[0]["open"], open, "{o}");
            assert_eq!(values(&r(o), &page, false, false).is_err(), open, "{o}");
            assert!(values(&r(o), &page, true, false).is_ok(), "{o}");
        }
    }

    #[test]
    fn a_login_that_asks_for_the_pin_is_filled_only_with_it() {
        let r = json!({ "id": "1", "type": 1, "name": "E", "reprompt": 1, "login": { "username": "u", "password": "p", "uris": [{ "uri": "https://example.com" }] } });
        let page = Site::origin("https://example.com").unwrap();
        assert!(values(&r, &page, true, false).unwrap_err().contains("PIN"));
        assert!(values(&r, &page, false, true).is_ok());
        assert!(values(&r, &Site::origin("https://evil.example").unwrap(), true, true).is_err(), "no PIN opens it to another site");
        assert!(values(&r, &Site::origin("https://login.example.com").unwrap(), false, true).is_err(), "nor skips the second press");
    }
}
