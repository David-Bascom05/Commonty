//! A site's own rules: redirects, headers, and what an unknown path gets.
//! They come from a repository, so nothing in one may end a header, set a
//! cookie, or lead somewhere the member did not write.

use commonty_buckets::sigv4::decode;
use serde::{Deserialize, Serialize};

pub const MOST_REDIRECTS: usize = 1_000;
pub const MOST_HEADERS: usize = 100;
const MOST_TEXT: usize = 2_048;

/// Headers a site may not set: cookies (one could be for every site beside
/// it, and clear-site-data takes theirs away), the ones that frame an answer,
/// those that send a browser elsewhere, and those that tell the edge alone
/// how long to keep a file.
const REFUSED: [&str; 17] = [
    "cdn-cache-control", "cloudflare-cdn-cache-control",
    "set-cookie", "set-cookie2", "clear-site-data", "content-length", "transfer-encoding", "content-encoding", "content-range", "connection",
    "keep-alive", "upgrade", "trailer", "te", "location", "alt-svc", "refresh",
];

/// `from` is a path, or a start followed by `/*`; `to` a path or an https
/// address, where a last `*` stands for what `/*` matched.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redirect {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub permanent: bool,
}

/// A header on every path `on` matches (as [`Redirect::from`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    pub on: String,
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    #[serde(default)]
    pub redirects: Vec<Redirect>,
    #[serde(default)]
    pub headers: Vec<Header>,
    /// The file an unknown path gets with 200: an app that routes in the page.
    #[serde(default)]
    pub fallback: Option<String>,
    /// Folders whose files carry their hash in their name, ending in `/`:
    /// kept by browsers for good.
    #[serde(default)]
    pub hashed: Vec<String>,
}

fn visible(s: &str) -> bool {
    s.len() <= MOST_TEXT && s.bytes().all(|b| (0x20..0x7f).contains(&b))
}

fn pattern_ok(p: &str) -> bool {
    let start = p.strip_suffix("/*").unwrap_or(p);
    visible(p) && p.starts_with('/') && !start.contains(['*', ' ', '\\'])
}

fn target_ok(to: &str) -> bool {
    let start = to.strip_suffix('*').unwrap_or(to);
    // `//host` and `/\host` leave the site while looking like a path
    let path = start.starts_with('/') && !start.starts_with("//");
    // the star only after the host, else a visitor's path could extend it
    let away = start.strip_prefix("https://").is_some_and(|r| {
        let host = r.split(['/', '?', '#']).next().unwrap_or("");
        !host.is_empty() && !host.contains('@') && (start == to || r.contains('/'))
    });
    visible(to) && !start.contains(['*', ' ', '\\']) && (path || away)
}

impl Header {
    fn ok(&self) -> bool {
        let name = self.name.to_ascii_lowercase();
        pattern_ok(&self.on)
            && !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !REFUSED.contains(&name.as_str())
            && visible(&self.value)
    }
}

/// What `/*` stands for in `path`, "" for a pattern without one; None when it
/// does not match.
fn matched<'a>(pattern: &str, path: &'a str) -> Option<&'a str> {
    match pattern.strip_suffix("/*") {
        Some(start) => path.strip_prefix(start)?.strip_prefix('/'),
        None => (pattern == path).then_some(""),
    }
}

/// The files in a built folder that write its rules, never served themselves.
pub const REDIRECTS: &str = "_redirects";
pub const HEADERS: &str = "_headers";

fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().map(|(n, l)| (n + 1, l)).filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
}

impl Rules {
    /// Takes `_redirects`: `/from /to [status]` on each line, where `/*` at
    /// the end of `from` is `:splat` in `to`. `/* /index.html 200` is an app
    /// that routes in the page. Without a status a redirect is temporary.
    pub fn read_redirects(&mut self, text: &str) -> Result<(), String> {
        for (n, line) in lines(text) {
            let no = |why: &str| Err(format!("{REDIRECTS}, line {n}: {why}"));
            let mut parts = line.split_whitespace().take_while(|p| !p.starts_with('#'));
            let (Some(from), Some(to), status, None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
                return no("write /from /to, and a status if you want one");
            };
            let permanent = match status {
                None | Some("302" | "307") => false,
                Some("301" | "308") => true,
                Some("200") => match to.strip_prefix('/').filter(|f| from == "/*" && name_ok(f)) {
                    Some(file) if self.fallback.is_none() => {
                        self.fallback = Some(file.into());
                        continue;
                    }
                    Some(_) => return no("only one page can answer for unknown addresses"),
                    None => return no("200 is only for /* and a page of this site"),
                },
                Some(_) => return no("the status is 301, 302, 307, 308 or 200"),
            };
            let to = match to.strip_suffix(":splat") {
                Some(start) if from.ends_with("/*") => format!("{start}*"),
                _ => to.to_string(),
            };
            if !pattern_ok(from) || from.contains("/:") {
                return no("from is a path here, and may end in /*");
            }
            if to.contains("/:") || !target_ok(&to) {
                return no("to is a path here or an https address, and may end in /:splat");
            }
            self.redirects.push(Redirect { from: from.into(), to, permanent });
            if self.redirects.len() > MOST_REDIRECTS {
                return no(&format!("a site has at most {MOST_REDIRECTS} redirects"));
            }
        }
        Ok(())
    }

    /// Takes `_headers`: a path, and under it, set in, `Name: value` lines.
    pub fn read_headers(&mut self, text: &str) -> Result<(), String> {
        let mut on = None;
        for (n, line) in lines(text) {
            let no = |why: &str| Err(format!("{HEADERS}, line {n}: {why}"));
            if !line.starts_with([' ', '\t']) {
                let path = line.trim_end();
                if !pattern_ok(path) || path.contains("/:") {
                    return no("a path here, which may end in /*");
                }
                on = Some(path);
                continue;
            }
            let (Some(on), Some((name, value))) = (on, line.split_once(':')) else {
                return no("write a path, and under it Name: value, set in");
            };
            let h = Header { on: on.into(), name: name.trim().into(), value: value.trim().into() };
            if !h.ok() {
                return no(&format!("a site cannot set {:?}", h.name));
            }
            self.headers.push(h);
            if self.headers.len() > MOST_HEADERS {
                return no(&format!("a site has at most {MOST_HEADERS} headers"));
            }
        }
        Ok(())
    }

    /// These, before what `site` says for every deployment.
    pub fn over(mut self, site: &Rules) -> Rules {
        self.redirects.extend(site.redirects.iter().cloned());
        self.headers.splice(0..0, site.headers.iter().cloned());
        self.hashed.extend(site.hashed.iter().cloned());
        self.fallback = self.fallback.or_else(|| site.fallback.clone());
        self
    }

    pub fn ok(&self) -> bool {
        self.redirects.len() <= MOST_REDIRECTS
            && self.headers.len() <= MOST_HEADERS
            && self.redirects.iter().all(|r| pattern_ok(&r.from) && target_ok(&r.to))
            && self.headers.iter().all(Header::ok)
            && self.fallback.as_deref().is_none_or(name_ok)
            && self.hashed.len() <= MOST_HEADERS
            && self.hashed.iter().all(|p| p.strip_suffix('/').is_some_and(name_ok))
    }

    /// Where `path` (as on the wire) is sent, and with which status.
    pub fn redirect(&self, path: &str) -> Option<(u16, String)> {
        self.redirects.iter().find_map(|r| {
            let rest = matched(&r.from, path)?;
            let to = match r.to.strip_suffix('*') {
                // `/old/*` to `/*` with `/old//evil.example` stays a path
                Some(start) => format!("{start}{}", rest.trim_start_matches(['/', '\\'])),
                None => r.to.clone(),
            };
            Some((if r.permanent { 308 } else { 307 }, to))
        })
    }

    pub fn headers<'a>(&'a self, path: &'a str) -> impl Iterator<Item = (String, String)> + 'a {
        self.headers
            .iter()
            .filter(move |h| matched(&h.on, path).is_some())
            .map(|h| (h.name.to_ascii_lowercase(), h.value.clone()))
    }

    /// Whether the file's name changes whenever its bytes do. A list of the
    /// newest build (`_nuxt/builds/latest.json`) lies among such files.
    pub fn never_changes(&self, name: &str) -> bool {
        !name.ends_with(".json") && self.hashed.iter().any(|p| name.starts_with(p.as_str()))
    }
}

/// A file's name in a site: relative, plain, and one way to write it.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 1_024
        && !name.contains('\\')
        && !name.chars().any(char::is_control)
        && name.split('/').all(|p| !matches!(p, "" | "." | ".."))
}

/// A path from the wire as a file's name, "" for the root, and whether it
/// ended in `/`.
pub fn name_of(path: &str) -> Option<(String, bool)> {
    let path = decode(path.strip_prefix('/')?)?;
    let (name, folder) = match path.strip_suffix('/') {
        Some(n) => (n.to_string(), true),
        None => (path, false),
    };
    (name.is_empty() && !folder || name_ok(&name)).then_some((name, folder))
}
