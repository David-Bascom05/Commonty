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

    /// Whether a card or an address may go there: https, or this computer
    /// itself. A name in the house is anybody's who has the network
    pub fn shut(&self) -> bool {
        let here = self.host == "localhost" || self.host.ends_with(".localhost") || self.host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback());
        self.https || here
    }

    /// As a browser writes it, and as [`Site::origin`] reads it
    pub fn address(&self) -> String {
        let port = if self.port == if self.https { 443 } else { 80 } { String::new() } else { format!(":{}", self.port) };
        format!("http{}://{}{port}", if self.https { "s" } else { "" }, self.host)
    }

    /// The page to open for a website as it is saved: its site, then the path
    /// kept with it, where the login form often is. What follows a `?` or `#`
    /// can hold something private, and is not told
    pub fn page(s: &str) -> Option<String> {
        let site = Site::saved(s)?.address();
        let rest = s.trim().split_once("://").map_or(s.trim(), |(_, r)| r);
        let path = rest.split(['?', '#']).next().and_then(|r| Some(&r[r.find('/')?..])).unwrap_or_default();
        let plain = path.len() <= 2000 && !path.chars().any(|c| c.is_control() || c.is_whitespace());
        Some(if plain && path.len() > 1 { format!("{site}{path}") } else { site })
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
            let v = fitting(r, page)?;
            Some((!v["near"].is_null(), r["favorite"] != true, name(r).to_lowercase(), v))
        })
        .collect();
    out.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    out.into_iter().map(|x| x.3).collect()
}

fn name(r: &Value) -> &str {
    r["name"].as_str().unwrap_or_default()
}

fn user(r: &Value) -> &str {
    r["login"]["username"].as_str().unwrap_or_default()
}

// how a login that fits `page` is told to the browser
fn fitting(r: &Value, page: &Site) -> Option<Value> {
    let near = match item(r, page)? {
        Fit::Here => None,
        Fit::Near(h) => Some(h),
    };
    Some(json!({ "id": r["id"], "name": name(r), "user": user(r), "near": near, "open": page.open(), "asks": asks(r), "code": codes(r).is_some(), "more": has_more(r) }))
}

// whether a login has a note or fields of its own to show
fn has_more(r: &Value) -> bool {
    r["notes"].as_str().is_some_and(|n| !n.trim().is_empty()) || own(r).next().is_some()
}

// a login's own fields that hold something, each with its place among all of
// them; one that stands for another (type 3) is that other
fn own(r: &Value) -> impl Iterator<Item = (usize, &Value)> {
    r["fields"].as_array().into_iter().flatten().enumerate().filter(|(_, f)| f["type"] != 3 && f["value"].as_str().is_some_and(|v| !v.is_empty()))
}

/// A login's note and its own fields, for a person who looks at them in the
/// popup. Of a hidden one only the name: the app copies it (`own_field`)
pub fn more(r: &Value, page: &Site) -> Result<Value, String> {
    may(r, page, true)?;
    told(r, false)?;
    let fields: Vec<Value> = own(r).map(|(at, f)| json!({ "at": at, "name": f["name"], "value": if f["type"] == 1 { &Value::Null } else { &f["value"] } })).collect();
    Ok(json!({ "notes": r["notes"], "fields": fields }))
}

/// One of a login's own fields, to be copied by the app
pub fn own_field(r: &Value, page: &Site, at: usize) -> Result<Value, String> {
    may(r, page, true)?;
    told(r, false)?;
    let (_, f) = own(r).find(|(i, _)| *i == at).ok_or("no such field")?;
    Ok(json!({ "value": f["value"] }))
}

/// The most logins one search answers with
pub const FOUND: usize = 8;

/// The logins with every word of `text` in their name, user name or websites,
/// without a secret: those that fit `page` first, as `list` tells them. Any
/// other is only told apart (`other`), with the website it opens: it can be
/// filled there, never on `page`
pub fn find<'a>(items: impl Iterator<Item = &'a Value>, page: Option<&Site>, text: &str) -> Vec<Value> {
    let text = text.trim().to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<(u8, bool, bool, String, Value)> = items
        .filter(|r| r["type"] == 1 && r["deletedDate"].is_null())
        .filter_map(|r| {
            let sites: Vec<Site> = r["login"]["uris"].as_array().into_iter().flatten().filter_map(|u| Site::saved(u["uri"].as_str()?)).collect();
            let of = [name(r).to_lowercase(), user(r).to_lowercase()].into_iter().chain(sites.iter().map(|s| s.host.clone())).collect::<Vec<_>>();
            if !words.iter().all(|w| of.iter().any(|o| o.contains(w))) {
                return None;
            }
            let (rank, v) = match page.and_then(|p| fitting(r, p)) {
                Some(v) => (u8::from(!v["near"].is_null()), v),
                None => (2, json!({ "id": r["id"], "name": name(r), "user": user(r), "other": true, "site": first_page(r), "asks": asks(r), "code": codes(r).is_some(), "more": has_more(r) })),
            };
            Some((rank, !of[0].starts_with(&text), r["favorite"] != true, of[0].clone(), v))
        })
        .collect();
    out.sort_by(|a, b| (a.0, a.1, a.2, &a.3).cmp(&(b.0, b.1, b.2, &b.3)));
    out.into_iter().take(FOUND).map(|x| x.4).collect()
}

/// The ids of those a search found beside the site's own
pub fn others(found: &[Value]) -> impl Iterator<Item = &str> + Clone {
    found.iter().filter(|l| l["other"] == true).filter_map(|l| l["id"].as_str())
}

// where a login of another site is opened
fn first_page(r: &Value) -> Option<String> {
    r["login"]["uris"].as_array()?.iter().find_map(|u| Site::page(u["uri"].as_str()?))
}

fn codes(r: &Value) -> Option<crate::codes::Codes> {
    crate::codes::Codes::read(r["login"]["totp"].as_str()?)
}

/// Whether there is a one-time code of this login for `page`
pub fn has_code(r: &Value, page: &Site, sure: bool) -> Result<(), String> {
    may(r, page, sure)?;
    codes(r).map(|_| ()).ok_or_else(|| "this login has no one-time codes".into())
}

/// One login's one-time code for `page` at a time (seconds since 1970), by
/// the same rules as its password; never the secret it is made from
pub fn code(r: &Value, page: &Site, sure: bool, proved: bool, secs: u64) -> Result<Value, String> {
    may(r, page, sure)?;
    told(r, proved)?;
    Ok(json!({ "code": codes(r).ok_or("this login has no one-time codes")?.at(secs) }))
}

/// One login's user name and password for `page`. `proved`: the PIN was given
/// for it just now, in the app
pub fn values(r: &Value, page: &Site, sure: bool, proved: bool) -> Result<Value, String> {
    may(r, page, sure)?;
    told(r, proved)?;
    Ok(json!({ "username": r["login"]["username"], "password": r["login"]["password"] }))
}

fn told(r: &Value, proved: bool) -> Result<(), String> {
    if asks(r) && !proved {
        return Err("this login asks for the PIN each time: open it in Commonty".into());
    }
    Ok(())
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

/// The login that a password pasted on `page` is kept for, where that is
/// another site: its name and its site, for a warning. None where a login of
/// this site has it too. One that asks for the PIN is never compared, as in
/// `known`: where this site has such a login it may be that one's, whatever was
/// pasted, and there is no warning. Nor is a password so short that many have it
pub fn elsewhere<'a>(items: impl Iterator<Item = &'a Value>, page: &Site, password: &str) -> Option<Value> {
    if password.chars().count() < 8 {
        return None;
    }
    // whose site it is, whatever the way there: http is another matter
    let plain = |s: &Site| Site { https: true, host: s.host.clone(), port: 443 };
    let here = plain(page);
    let mut other = None;
    for r in items.filter(|r| r["type"] == 1 && r["deletedDate"].is_null() && (asks(r) || r["login"]["password"] == password)) {
        let sites: Vec<Site> = r["login"]["uris"].as_array().into_iter().flatten().filter_map(|u| Site::saved(u["uri"].as_str()?)).collect();
        if sites.iter().any(|s| plain(s).fits(&here).is_some()) {
            return None;
        }
        if asks(r) {
            continue;
        }
        other = other.or(sites.first().map(|s| json!({ "name": name(r), "site": s.host })));
    }
    other
}

/// What a login just sent on `page` is to the vault, for the question to save
/// it: `same` (there already, or not to be changed from outside: nothing is
/// asked), `new`, or `changed` with the logins it may be the new password of.
/// A page that asks only for a new password sends no user name. A login that
/// asks for the PIN is never compared by its password: only that it is there, so
/// with a user name `same` does not say that this password is the one saved
pub fn known<'a>(items: impl Iterator<Item = &'a Value>, page: &Site, user: &str, password: &str) -> Value {
    let user = user.trim();
    let mut of = Vec::new();
    for r in items {
        let Some(fit) = item(r, page) else { continue };
        let (u, p) = (r["login"]["username"].as_str().unwrap_or_default(), r["login"]["password"].as_str().unwrap_or_default());
        let mine = user.is_empty() || u.eq_ignore_ascii_case(user);
        if asks(r) {
            if mine && !user.is_empty() {
                return json!({ "state": "same" });
            }
            continue;
        }
        if mine && p == password {
            return json!({ "state": "same" });
        }
        // a login kept without its user name may be this one's
        if fit == Fit::Here && (mine || u.is_empty()) {
            of.push(json!({ "id": r["id"], "name": r["name"], "user": u }));
        }
    }
    match of.is_empty() {
        true => json!({ "state": "new" }),
        false => json!({ "state": "changed", "logins": of }),
    }
}

/// A new login for `page`, as the app's own screen would save it
pub fn fresh(page: &Site, name: &str, user: &str, password: &str) -> Value {
    let name = if name.trim().is_empty() { page.host.strip_prefix("www.").unwrap_or(&page.host) } else { name };
    crate::import::login(name, &page.address(), user.trim(), password, "", "")
}

/// A login with the codes that its site's own page has just set up. One that
/// has codes already keeps them: without the old ones nobody may get in
pub fn with_codes(r: &Value, page: &Site, keep: &str) -> Result<Value, String> {
    may(r, page, true)?;
    if page.open() {
        return Err("this site is not encrypted: type the code's key in Commonty".into());
    }
    if asks(r) {
        return Err("this login asks for the PIN each time: change it in Commonty".into());
    }
    if r["login"]["totp"].as_str().is_some_and(|t| !t.trim().is_empty()) {
        return Err("this login has one-time codes already: change them in Commonty".into());
    }
    let mut r = r.clone();
    r["login"]["totp"] = keep.into();
    Ok(r)
}

/// A login with its new password; the one before goes on top of its older
/// ones, so a change made in a browser never loses one
pub fn changed(r: &Value, page: &Site, user: &str, password: &str, now: &str) -> Result<Value, String> {
    if item(r, page) != Some(Fit::Here) {
        return Err("this login is not saved for this site".into());
    }
    if asks(r) {
        return Err("this login asks for the PIN each time: change it in Commonty".into());
    }
    let mut r = r.clone();
    let old = r["login"]["password"].as_str().unwrap_or_default().to_string();
    if !old.is_empty() && old != password {
        let mut all = vec![json!({ "password": old, "lastUsedDate": now })];
        all.extend(r["passwordHistory"].as_array().cloned().unwrap_or_default());
        r["passwordHistory"] = all.into();
        r["login"]["passwordRevisionDate"] = now.into();
    }
    r["login"]["password"] = password.into();
    if r["login"]["username"].as_str().unwrap_or_default().is_empty() && !user.trim().is_empty() {
        r["login"]["username"] = user.trim().into();
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(id: &str, user: &str, pw: &str, more: Value) -> Value {
        let mut r = fresh(&Site::origin("https://shop.example").unwrap(), "Shop", user, pw);
        r["id"] = id.into();
        r.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        r
    }

    #[test]
    fn a_login_sent_is_new_changed_or_there_already() {
        let items = [made("a", "ana", "one", json!({})), made("b", "Bo@x.example", "two", json!({})), made("c", "cy", "three", json!({ "reprompt": 1 })), made("t", "tom", "four", json!({ "deletedDate": "2026-01-01T00:00:00.000Z" }))];
        let k = |o: &str, u: &str, p: &str| known(items.iter(), &Site::origin(o).unwrap(), u, p);
        let ids = |v: Value| v["logins"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(k("https://shop.example", "ana", "one")["state"], "same");
        assert_eq!(k("https://shop.example", " ANA", "one")["state"], "same");
        assert_eq!(ids(k("https://shop.example", "ana", "new")), ["a"]);
        assert_eq!(ids(k("https://www.shop.example", "bo@x.example", "new")), ["b"]);
        assert_eq!(k("https://shop.example", "dee", "one")["state"], "new", "another person's");
        assert_eq!(k("https://shop.example", "tom", "four")["state"], "new", "the Trash does not count");
        assert_eq!(k("https://shop.example", "cy", "new")["state"], "same", "one that asks for the PIN is changed in the app");
        assert_eq!(ids(k("https://shop.example", "", "new")), ["a", "b"], "a page with no user name");
        assert_eq!(k("https://login.shop.example", "ana", "one")["state"], "same", "known at the site's other host");
        assert_eq!(k("https://login.shop.example", "ana", "new")["state"], "new", "and never changed from there");
        assert_eq!(k("https://evil.example", "ana", "one")["state"], "new", "nothing said of another site");
        assert!(!k("https://shop.example", "ana", "new").to_string().contains("one"), "without a secret");
    }

    // a hidden field is a name alone until the app copies it; nothing for
    // another site, of one that asks for the PIN, or from the Trash
    #[test]
    fn a_note_and_own_fields_are_shown_and_a_hidden_one_is_not() {
        let own = json!({ "notes": "at the desk", "fields": [{ "name": "Member", "value": "L-1", "type": 0 }, { "name": "Empty", "value": "", "type": 0 }, { "name": "PIN", "value": "hush", "type": 1 }, { "name": "User", "value": "x", "type": 3 }] });
        let with = |k: &str, v: Value| {
            let mut o = own.clone();
            o[k] = v;
            made("a", "ana", "one", o)
        };
        let (r, here) = (made("a", "ana", "one", own.clone()), Site::origin("https://shop.example").unwrap());
        assert_eq!(more(&r, &here).unwrap(), json!({ "notes": "at the desk", "fields": [{ "at": 0, "name": "Member", "value": "L-1" }, { "at": 2, "name": "PIN", "value": null }] }));
        assert_eq!(own_field(&r, &here, 2).unwrap()["value"], "hush");
        assert!([1, 3, 4].iter().all(|at| own_field(&r, &here, *at).is_err()), "empty, another's, none");
        let told = list([&r].into_iter(), &here);
        assert_eq!(told[0]["more"], true);
        assert!(!json!(told).to_string().contains("L-1") && !json!(told).to_string().contains("desk"), "a list says only that there is more");
        assert_eq!(list([&made("b", "bo", "two", json!({ "notes": " ", "fields": null }))].into_iter(), &here)[0]["more"], false);
        for (r, page) in [(&r, "https://evil.example"), (&with("reprompt", 1.into()), "https://shop.example"), (&with("deletedDate", "2026-01-01T00:00:00.000Z".into()), "https://shop.example")] {
            let page = Site::origin(page).unwrap();
            assert!(more(r, &page).is_err() && own_field(r, &page, 0).is_err());
        }
    }

    #[test]
    fn codes_are_added_where_there_are_none_and_by_the_logins_own_site() {
        let at = |o: &str| Site::origin(o).unwrap();
        let r = made("a", "ana", "one", json!({}));
        assert_eq!(with_codes(&r, &at("https://shop.example"), "k").unwrap()["login"]["totp"], "k");
        assert_eq!(with_codes(&r, &at("https://login.shop.example"), "k").unwrap()["login"]["password"], "one");
        for o in ["https://evil.example", "http://shop.example"] {
            assert!(with_codes(&r, &at(o), "k").is_err(), "{o}");
        }
        let mut has = r.clone();
        has["login"]["totp"] = "GEZDGNBV".into();
        for r in [has, made("a", "ana", "one", json!({ "reprompt": 1 })), made("a", "ana", "one", json!({ "deletedDate": "2026-01-01T00:00:00.000Z" }))] {
            assert!(with_codes(&r, &at("https://shop.example"), "k").is_err());
        }
    }

    #[test]
    fn a_password_of_another_site_is_known_by_that_site() {
        let items = [
            made("a", "ana", "made-up-shop", json!({})),
            made("p", "pia", "made-up-pin", json!({ "reprompt": 1 })),
            made("t", "tom", "made-up-gone", json!({ "deletedDate": "2026-01-01T00:00:00.000Z" })),
            made("s", "sol", "short", json!({})),
            made("w", "wil", "made-up-none", json!({ "login": { "username": "wil", "password": "made-up-none", "uris": null } })),
        ];
        let at = |o: &str, p: &str| elsewhere(items.iter(), &Site::origin(o).unwrap(), p);
        for o in ["https://evil.example", "https://shop.example.evil.example", "http://shop-example.test"] {
            assert_eq!(at(o, "made-up-shop"), Some(json!({ "name": "Shop", "site": "shop.example" })), "{o}");
        }
        for o in ["https://shop.example", "https://login.shop.example", "http://shop.example"] {
            assert_eq!(at(o, "made-up-shop"), None, "{o}");
        }
        for p in ["made-up-pin", "made-up-gone", "short", "made-up-none", "made-up-sho", "made-up-shop ", ""] {
            assert_eq!(at("https://evil.example", p), None, "{p:?}");
        }
        // a site with a login that asks for the PIN: no warning, whether it has that password or not
        for pin in ["made-up-shop", "made-up-else"] {
            let mut r = made("q", "quy", pin, json!({ "reprompt": 1 }));
            r["login"]["uris"] = json!([{ "uri": "https://bank.example" }]);
            let with = [r, items[0].clone()];
            let at = |o: &str| elsewhere(with.iter(), &Site::origin(o).unwrap(), "made-up-shop").is_some();
            assert_eq!((at("https://bank.example"), at("https://evil.example")), (false, true), "{pin}");
        }
        // used on both: this is one of its sites
        let both = [items[0].clone(), { let mut r = items[0].clone(); r["login"]["uris"] = json!([{ "uri": "https://evil.example" }]); r }];
        assert_eq!(elsewhere(both.iter(), &Site::origin("https://evil.example").unwrap(), "made-up-shop"), None);
    }

    // whatever is sent as the password, the answer is the same: nobody can
    // try passwords on a login that asks for the PIN
    #[test]
    fn a_pin_logins_password_is_never_compared() {
        let items = [made("c", "cy", "three", json!({ "reprompt": 1 }))];
        for o in ["https://shop.example", "https://login.shop.example"] {
            for user in ["cy", "", "dee"] {
                let k = |p: &str| known(items.iter(), &Site::origin(o).unwrap(), user, p);
                assert_eq!(k("three"), k("another"), "{o} {user:?}");
                assert_eq!(k("three")["state"], if user == "cy" { "same" } else { "new" }, "{o} {user:?}");
            }
        }
    }

    #[test]
    fn a_change_keeps_the_password_before() {
        let page = Site::origin("https://shop.example").unwrap();
        let r = made("a", "", "one", json!({ "notes": "n", "passwordHistory": [{ "password": "zero", "lastUsedDate": "x" }] }));
        let c = changed(&r, &page, "ana", "two", "now").unwrap();
        assert_eq!((&c["login"]["password"], &c["login"]["username"], &c["notes"], &c["id"]), (&json!("two"), &json!("ana"), &json!("n"), &json!("a")));
        assert_eq!(c["passwordHistory"], json!([{ "password": "one", "lastUsedDate": "now" }, { "password": "zero", "lastUsedDate": "x" }]));
        assert_eq!(changed(&c, &page, "", "two", "later").unwrap()["passwordHistory"].as_array().unwrap().len(), 2, "the same again: nothing old");
        for o in ["https://evil.example", "https://login.shop.example", "http://shop.example"] {
            assert!(changed(&r, &Site::origin(o).unwrap(), "", "x", "now").is_err(), "{o}");
        }
        assert!(changed(&made("a", "ana", "one", json!({ "reprompt": 1 })), &page, "", "x", "now").is_err());
    }

    #[test]
    fn a_code_is_given_as_a_password_is_and_never_its_secret() {
        // the standard's own example (RFC 6238): "12345678901234567890"
        let kept = "GEZDGNBVGY3TQOJQ".repeat(2);
        let mut r = made("a", "ana", "one", json!({}));
        let page = Site::origin("https://shop.example").unwrap();
        assert!(code(&r, &page, false, false, 59).is_err(), "none kept");
        assert_eq!(list([&r].into_iter(), &page)[0]["code"], false);
        r["login"]["totp"] = kept.as_str().into();
        assert_eq!(code(&r, &page, false, false, 59).unwrap(), json!({ "code": "287082" }));
        let l = list([&r].into_iter(), &page);
        assert!(l[0]["code"] == true && !l[0].to_string().contains(&kept));
        assert!(!values(&r, &page, false, false).unwrap().to_string().contains(&kept));
        let sub = Site::origin("https://login.shop.example").unwrap();
        assert!(code(&r, &sub, false, false, 59).is_err() && code(&r, &sub, true, false, 59).is_ok());
        assert!(code(&r, &Site::origin("https://evil.example").unwrap(), true, false, 59).is_err());
        r["reprompt"] = 1.into();
        assert!(code(&r, &page, true, false, 59).is_err());
        assert!(code(&r, &page, false, true, 59).is_ok(), "after the PIN");
    }

    #[test]
    fn a_new_login_fits_where_it_was_made() {
        for o in ["https://shop.example", "http://192.168.1.9:8080", "https://www.a.example"] {
            let page = Site::origin(o).unwrap();
            assert_eq!(item(&fresh(&page, "", "ana", "one"), &page), Some(Fit::Here), "{o}");
        }
        assert_eq!(fresh(&Site::origin("https://www.a.example").unwrap(), " ", "", "p")["name"], "a.example");
    }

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
    fn a_login_opens_at_the_page_it_was_saved_for() {
        for (saved, page) in [
            ("https://bank.example/login?to=home", Some("https://bank.example/login")),
            (" Bank.example/sign-in ", Some("https://bank.example/sign-in")),
            ("https://bank.example/", Some("https://bank.example")),
            ("https://bank.example?a", Some("https://bank.example")),
            ("https://bank.example:8443/a#b", Some("https://bank.example:8443/a")),
            ("https://bank.example/a b", Some("https://bank.example")),
            // read one way by some and another by others: not opened
            ("https://bank.example\\@evil.example/", None),
            ("https://bank.example@evil.example/", None),
            ("javascript://bank.example/%0aalert(1)", None),
        ] {
            assert_eq!(Site::page(saved).as_deref(), page, "{saved}");
        }
    }

    #[test]
    fn a_search_says_no_secret_and_fills_nothing_elsewhere() {
        let bank = "https://bank.example:8443/in?x=1";
        let items = [
            made("lib", "ana", "s3cret", json!({ "name": "Library", "login": { "username": "ana", "password": "s3cret", "totp": "SEEDSEED", "uris": [{ "uri": "https://app.example.com" }] } })),
            made("bank", "4471", "s3cret", json!({ "name": "My bank", "notes": "hush", "login": { "username": "4471", "password": "s3cret", "uris": [{ "uri": "androidapp://x" }, { "uri": bank }] } })),
            made("bare", "ana", "s3cret", json!({ "name": "Bank card site", "login": { "username": "ana", "password": "s3cret" } })),
            made("gone", "ana", "s3cret", json!({ "name": "Bank, old", "deletedDate": "2026-01-01T00:00:00.000Z" })),
            json!({ "id": "note", "type": 2, "name": "Bank note", "notes": "hush" }),
        ];
        let page = Site::origin("https://app.example.com").unwrap();
        let find = |t: &str| find(items.iter(), Some(&page), t);
        let ids = |v: &[Value]| v.iter().map(|l| l["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(ids(&find("bank")), ["bare", "bank"], "a name that begins so first; logins only, none in the Trash");
        assert_eq!(ids(&find(" BANK 4471 ")), ["bank"], "every word, in any of them");
        assert_eq!(ids(&find("ana")), ["lib", "bare"], "what fits the site first");
        assert_eq!(ids(&find("bank.example")), ["bank"], "by its website");
        for t in ["", "  ", "s3cret", "hush", "SEED", "x=1", "nobody"] {
            assert!(find(t).is_empty(), "{t:?}");
        }
        let v = find("a");
        assert!(!Value::from(v.clone()).to_string().contains("s3cret") && !Value::from(v.clone()).to_string().contains("SEED"));
        assert_eq!(v[0], list(items.iter(), &page)[0], "one that fits is told as in the list");
        assert_eq!(find("4471")[0], json!({ "id": "bank", "name": "My bank", "user": "4471", "other": true, "site": "https://bank.example:8443/in", "asks": false, "code": false, "more": true }));
        assert_eq!(find("card")[0]["site"], Value::Null);
        assert!(values(&items[1], &page, true, true).is_err(), "found, and still not filled here");
        let many: Vec<Value> = (0..20).map(|n| made(&n.to_string(), "u", "p", json!({}))).collect();
        assert_eq!(super::find(many.iter(), None, "shop").len(), FOUND);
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
