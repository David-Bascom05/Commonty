// The site's page and its files, and what machines read of the site (docs/
// design/git-public.md): each address's own title and preview, a 404 where
// nothing is, Atom feeds, robots.txt and the sitemap. All a visitor or a
// repository wrote is escaped here: this is the only place where the box
// writes markup.

use crate::http::{err, from_view, now, repo_name, served};
use crate::public::thread_of;
use crate::scan::Shared;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, Method, StatusCode, Uri};
use axum::response::Response;
use commonty_git_core::collab::Kind;
use commonty_git_view::Repo;
use commonty_storage::kept::read;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::io;
use std::path::Path as FsPath;
use std::sync::Arc;

type App = Arc<Shared>;

// addresses in the sitemap, at most (the format's own limit)
const MOST_SITEMAP: usize = 50_000;
const FEED: usize = 30;

// the page's own policy: nothing from anywhere else, no frames, no forms
const PAGE_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn answer(code: StatusCode, body: impl Into<Body>, kind: &'static str, cache: &'static str) -> Response {
    let mut resp = Response::new(body.into());
    *resp.status_mut() = code;
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(PAGE_CSP));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    resp
}

// text as HTML and XML hold it, in an element or an attribute; characters
// XML has no place for are left out
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' | '\t' => out.push(c),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

// a name as part of an address: anything but plain letters, digits and -._~
// as its bytes in hex
pub fn encoded(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

// one part of an address, decoded; None when it is not UTF-8
fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(x) => {
                out.push(x);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

// seconds since 1970 as feeds and sitemaps write a time (RFC 3339, UTC)
pub fn rfc3339(secs: i64) -> String {
    let secs = secs.clamp(0, 253_402_300_799);
    let (days, s) = (secs / 86_400, secs % 86_400);
    // the civil calendar from a day count, in eras of 400 years from March 0000
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

// ---- the site's files

// The page's files as this box serves them: the hash of all of them, which
// their addresses hold (so a browser and the edge keep them for good and a
// new version is a new address), and the modules the page starts with, named
// in its head so they load side by side and not one after another
#[derive(Default, Debug)]
pub struct Files {
    pub hash: String,
    modules: Vec<String>,
}

fn walk(dir: &FsPath, base: &str, out: &mut Vec<String>) -> io::Result<()> {
    let mut names = std::fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    names.sort_by_key(|e| e.file_name());
    for e in names {
        let name = format!("{base}{}", e.file_name().to_string_lossy());
        if e.path().is_dir() {
            walk(&e.path(), &format!("{name}/"), out)?;
        } else {
            out.push(name);
        }
    }
    Ok(())
}

impl Files {
    /// An error when one cannot be read: what they hold is their address,
    /// which browsers and the edge keep for good
    pub fn of(site: &FsPath) -> io::Result<Files> {
        let mut names = Vec::new();
        walk(site, "", &mut names)?;
        let mut h = blake3::Hasher::new();
        for n in &names {
            let b = std::fs::read(site.join(n))?;
            h.update(&(n.len() as u64).to_le_bytes()).update(n.as_bytes()).update(&(b.len() as u64).to_le_bytes()).update(&b);
        }
        // every module the first one imports, and what those import
        let mut modules = vec!["site/git.js".to_string()];
        let mut i = 0;
        while i < modules.len() {
            let text = read(&site.join(&modules[i]))?.unwrap_or_default();
            for m in imports(&modules[i], &String::from_utf8_lossy(&text)) {
                if !modules.contains(&m) {
                    modules.push(m);
                }
            }
            i += 1;
        }
        Ok(Files { hash: h.finalize().to_hex()[..16].to_string(), modules })
    }
}

// the files a module's import lines name, relative to it
fn imports(from: &str, text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| l.starts_with("import ") || l.starts_with("} from ") || (l.starts_with("export ") && l.contains(" from ")))
        .filter_map(|l| l.split('"').nth(1))
        .filter(|p| p.starts_with("./") || p.starts_with("../"))
        .map(|p| {
            let mut parts: Vec<&str> = from.split('/').collect();
            parts.pop();
            for s in p.split('/') {
                match s {
                    "." => {}
                    ".." => {
                        parts.pop();
                    }
                    s => parts.push(s),
                }
            }
            parts.join("/")
        })
        .collect()
}

// the page's files: plain names under the site, never outside it. Under the
// hash they have now (/_/v-<hash>/…) they never change; under another (a
// page from a box of another version) they are these, kept by no one
pub async fn site_file(State(app): State<App>, Path(file): Path<String>) -> Response {
    let Some(site) = app.site.clone() else {
        return err(StatusCode::NOT_FOUND, "nothing here");
    };
    let (kept, file) = match file.strip_prefix("v-").and_then(|r| r.split_once('/')) {
        Some((h, rest)) => (h == app.files.hash, rest),
        None => (false, file.as_str()),
    };
    let ok = file.len() < 512
        && file.split('/').all(|p| {
            !p.is_empty() && p != "." && p != ".." && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        });
    if !ok {
        return err(StatusCode::NOT_FOUND, "nothing here");
    }
    let kind = match file.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "json" => "application/json",
        _ => "application/octet-stream",
    };
    match std::fs::read(site.join(file)) {
        Ok(b) => answer(StatusCode::OK, b, kind, if kept { "public, max-age=31536000, immutable" } else { "no-cache" }),
        Err(_) => err(StatusCode::NOT_FOUND, "nothing here"),
    }
}

// ---- the page

// what an address shows, for its title and preview
#[derive(Default, Debug, PartialEq)]
struct Head {
    title: String,
    about: String,
    found: bool,
    // the repository whose feeds the page names, and whether to be listed
    repo: Option<String>,
    listed: bool,
}

const ABOUT: &str = "Public Git repositories from Commonty members: browse and clone them, no account needed.";

fn head(app: &Shared, segs: &[String]) -> Head {
    let page = |title: String, about: String, listed: bool| Head { title, about, found: true, repo: None, listed };
    let missing = || Head { title: "Not found".into(), ..Default::default() };
    match segs {
        [] => return page("Commonty Git: public repositories".into(), ABOUT.into(), true),
        [s] if s == "search" => return page("Search".into(), ABOUT.into(), false),
        [owner] => {
            let s = app.served.read().unwrap_or_else(|e| e.into_inner());
            let n = s.repos.range((owner.clone(), String::new())..).take_while(|(k, _)| k.0 == *owner).count();
            return match n {
                0 => missing(),
                1 => page(owner.clone(), format!("1 public repository by {owner} on Commonty."), true),
                n => page(owner.clone(), format!("{n} public repositories by {owner} on Commonty."), true),
            };
        }
        _ => {}
    }
    let Some(e) = app.entry(&segs[0], &segs[1]) else { return missing() };
    let name = format!("{}/{}", e.card.owner, e.card.name);
    let about = if e.card.description.is_empty() { format!("{name}, a public repository on Commonty.") } else { e.card.description.clone() };
    let rest: Vec<&str> = segs[2..].iter().map(String::as_str).collect();
    let path = || segs[3..].join("/");
    let short = |id: &str| id.chars().take(7).collect::<String>();
    let title = match rest[..] {
        [] => match e.card.description.is_empty() {
            true => name.clone(),
            false => format!("{name}: {}", e.card.description),
        },
        ["tree" | "blob" | "blame", _, ..] => format!("{} in {name}", path()),
        ["commit", id] => format!("Commit {} in {name}", short(id)),
        ["commits"] => format!("Commits in {name}"),
        ["branches"] => format!("Branches of {name}"),
        ["tags"] => format!("Tags of {name}"),
        ["releases"] => format!("Releases of {name}"),
        ["packages"] => format!("Packages of {name}"),
        ["actions"] => format!("Actions in {name}"),
        ["contributors"] => format!("Contributors to {name}"),
        ["issues"] => format!("Issues in {name}"),
        ["pulls"] => format!("Pull requests in {name}"),
        [kind @ ("issues" | "pull"), n] => match n.parse().ok().and_then(|n| thread_of(&e, n)) {
            Some(t) => {
                let word = if t.kind == Kind::Pull { "pull request" } else { "issue" };
                let _ = kind;
                // what the owner hid is no preview either
                let body = if t.hidden == 0 { &t.body[..] } else { b"" };
                let body: String = String::from_utf8_lossy(body).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
                return Head {
                    title: format!("{} · {word} #{n} in {name}", String::from_utf8_lossy(&t.title)),
                    about: if body.is_empty() { about } else { body },
                    found: true,
                    repo: Some(name),
                    listed: true,
                };
            }
            None => return missing(),
        },
        _ => return missing(),
    };
    // views by the thousand of the same files are not for search engines
    let listed = !matches!(rest[..], ["blame" | "commit" | "commits", ..]);
    Head { title, about, found: true, repo: Some(name), listed }
}

// Every other GET answers the page, which draws what its address names. An
// address with nothing public behind it answers 404 and the same page,
// whether it is private, deleted or was never there.
pub async fn page(State(app): State<App>, method: Method, uri: Uri) -> Response {
    let p = uri.path();
    let nothing = || err(StatusCode::NOT_FOUND, "nothing here");
    if (method != Method::GET && method != Method::HEAD) || p.starts_with("/api/") || p.contains(".git/") {
        return nothing();
    }
    // a clone address opened in a browser: the repository's page. Only plain
    // names, so this never sends anyone to another site
    if p.ends_with(".git") {
        let parts: Vec<&str> = p.split('/').collect();
        return match parts[..] {
            ["", o, r] if o.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) && !o.is_empty() && commonty_git_core::name::repo_ok(repo_name(r).as_bytes()) => {
                let mut resp = answer(StatusCode::FOUND, "", "text/plain; charset=utf-8", "no-cache");
                if let Ok(v) = HeaderValue::from_str(&format!("/{o}/{}", repo_name(r))) {
                    resp.headers_mut().insert(header::LOCATION, v);
                }
                resp
            }
            _ => nothing(),
        };
    }
    let html = match app.site.as_ref().map(|s| read(&s.join("site/git.html"))) {
        None | Some(Ok(None)) => return nothing(),
        Some(Ok(Some(b))) => String::from_utf8_lossy(&b).into_owned(),
        Some(Err(e)) => {
            eprintln!("git: the site's page: {e}");
            return err(StatusCode::INTERNAL_SERVER_ERROR, "the page could not be read");
        }
    };
    let segs: Option<Vec<String>> = p.split('/').filter(|s| !s.is_empty()).map(decode).collect();
    let h = segs.map(|s| head(&app, &s)).unwrap_or(Head { title: "Not found".into(), ..Default::default() });
    let at = format!("/_/v-{}/", app.files.hash);
    let mut tags = format!("<title>{}</title>\n", esc(&if p == "/" { h.title.clone() } else { format!("{} · Commonty Git", h.title) }));
    if h.found {
        tags += &format!(
            "  <meta name=\"description\" content=\"{about}\">\n  <link rel=\"canonical\" href=\"{url}\">\n  <meta property=\"og:site_name\" content=\"Commonty Git\">\n  <meta property=\"og:type\" content=\"website\">\n  <meta property=\"og:title\" content=\"{title}\">\n  <meta property=\"og:description\" content=\"{about}\">\n  <meta property=\"og:url\" content=\"{url}\">\n",
            about = esc(&h.about),
            title = esc(&h.title),
            url = esc(&format!("{}{p}", app.public_url)),
        );
    }
    if !h.listed {
        tags += "  <meta name=\"robots\" content=\"noindex\">\n";
    }
    if let Some(name) = &h.repo {
        for (file, what) in [("commits", "Commits"), ("releases", "Releases")] {
            tags += &format!("  <link rel=\"alternate\" type=\"application/atom+xml\" title=\"{what}\" href=\"/{}/{file}.atom\">\n", esc(name));
        }
    }
    for m in &app.files.modules {
        tags += &format!("  <link rel=\"modulepreload\" href=\"/_/{}\">\n", esc(m));
    }
    let html = html.replacen("<title>Git</title>", tags.trim_end(), 1).replace("\"/_/", &format!("\"{at}"));
    answer(if h.found { StatusCode::OK } else { StatusCode::NOT_FOUND }, html, "text/html; charset=utf-8", "no-cache")
}

// ---- feeds

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct At {
    #[serde(rename = "ref")]
    reference: Option<String>,
}

struct Item {
    url: String,
    title: String,
    time: i64,
    author: String,
    text: String,
}

fn feed(url: &str, page: &str, title: &str, items: &[Item]) -> Response {
    let updated = items.iter().map(|i| i.time).max().unwrap_or(0);
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<feed xmlns=\"http://www.w3.org/2005/Atom\">\n<id>{u}</id>\n<title>{t}</title>\n<updated>{w}</updated>\n<link rel=\"self\" type=\"application/atom+xml\" href=\"{u}\"/>\n<link href=\"{p}\"/>\n",
        u = esc(url),
        p = esc(page),
        t = esc(title),
        w = rfc3339(updated),
    );
    for i in items {
        out += &format!(
            "<entry>\n<id>{u}</id>\n<title>{t}</title>\n<updated>{w}</updated>\n<link href=\"{u}\"/>\n<author><name>{a}</name></author>\n<content type=\"text\">{c}</content>\n</entry>\n",
            u = esc(&i.url),
            t = esc(&i.title),
            w = rfc3339(i.time),
            a = esc(&i.author),
            c = esc(&i.text),
        );
    }
    out += "</feed>\n";
    answer(StatusCode::OK, out, "application/atom+xml; charset=utf-8", "no-cache")
}

pub async fn commits_feed(State(app): State<App>, Path((o, r)): Path<(String, String)>, Query(a): Query<At>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let base = format!("{}/{}/{}", app.public_url, e.card.owner, e.card.name);
    let name = format!("{}/{}", e.card.owner, e.card.name);
    let got = tokio::task::spawn_blocking(move || {
        let repo = Repo::open(&e.dir)?;
        let list = repo.commits(a.reference.as_deref(), &e.card.default_branch, "", Some(FEED), None)?;
        list.commits
            .into_iter()
            .map(|c| {
                let id = gix::ObjectId::from_hex(c.id.as_bytes()).map_err(|e| commonty_git_view::Error::Failed(e.to_string()))?;
                Ok((repo.commit(id)?.message, c))
            })
            .collect::<Result<Vec<_>, commonty_git_view::Error>>()
    })
    .await;
    match got {
        Ok(Ok(all)) => {
            let items: Vec<Item> = all
                .into_iter()
                .map(|(message, c)| Item { url: format!("{base}/commit/{}", c.id), title: c.summary, time: c.committer.time, author: c.author.name, text: message })
                .collect();
            feed(&format!("{base}/commits.atom"), &format!("{base}/commits"), &format!("Commits in {name}"), &items)
        }
        Ok(Err(x)) => from_view(x),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "the read failed"),
    }
}

pub async fn releases_feed(State(app): State<App>, Path((o, r)): Path<(String, String)>) -> Response {
    let e = match served(&app, &o, &r) {
        Ok(e) => e,
        Err(x) => return x,
    };
    let base = format!("{}/{}/{}", app.public_url, e.card.owner, e.card.name);
    let items: Vec<Item> = e
        .releases
        .iter()
        .take(FEED)
        .map(|r| Item {
            // its own address among the releases; a tag is plain ASCII
            url: format!("{base}/releases#{}", r.tag),
            title: if r.name.is_empty() { r.tag.clone() } else { r.name.clone() },
            time: r.created as i64,
            author: e.card.owner.clone(),
            text: r.notes.clone(),
        })
        .collect();
    feed(&format!("{base}/releases.atom"), &format!("{base}/releases"), &format!("Releases of {}/{}", e.card.owner, e.card.name), &items)
}

// ---- robots and the sitemap

pub async fn robots(State(app): State<App>) -> Response {
    let text = format!(
        "User-agent: *\nDisallow: /api/\nDisallow: /search\nDisallow: /*/*/archive/\nDisallow: /*/*/blame/\nDisallow: /*/*/commit/\n\nSitemap: {}/sitemap.xml\n",
        app.public_url
    );
    answer(StatusCode::OK, text, "text/plain; charset=utf-8", "no-cache")
}

pub async fn sitemap(State(app): State<App>) -> Response {
    let mut cards: Vec<(i64, String, String)> = {
        let s = app.served.read().unwrap_or_else(|e| e.into_inner());
        s.repos.values().map(|e| (e.card.updated, e.card.owner.clone(), e.card.name.clone())).collect()
    };
    cards.sort_by(|a, b| b.cmp(a));
    let owners: BTreeSet<&String> = cards.iter().map(|c| &c.1).collect();
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    let front = std::iter::once((String::from("/"), None));
    let people = owners.iter().map(|o| (format!("/{o}"), None));
    let repos = cards.iter().map(|(t, o, r)| (format!("/{o}/{r}"), Some((*t).min(now()))));
    for (path, time) in front.chain(repos).chain(people).take(MOST_SITEMAP) {
        out += &format!("<url><loc>{}</loc>{}</url>\n", esc(&format!("{}{path}", app.public_url)), time.map(|t| format!("<lastmod>{}</lastmod>", rfc3339(t))).unwrap_or_default());
    }
    out += "</urlset>\n";
    answer(StatusCode::OK, out, "application/xml; charset=utf-8", "no-cache")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_as_feeds_want_them() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_798_156_222), "2026-12-24T23:50:22Z");
        assert_eq!(rfc3339(-5), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn what_people_write_stays_text() {
        assert_eq!(esc("</title><script>\"'&\u{0}\u{1b}"), "&lt;/title&gt;&lt;script&gt;&quot;&#39;&amp;");
        assert_eq!(decode("a%2Fb%zz%"), Some("a/b%zz%".into()));
        assert_eq!(decode("%ff"), None);
    }

    // else a page half read would stand under its address for a year
    #[test]
    fn page_files_that_cannot_be_read_are_not_taken_up() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("site")).unwrap();
        std::fs::write(d.path().join("site/git.js"), "import \"./gone.js\";").unwrap();
        assert!(Files::of(d.path()).is_ok());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("nowhere", d.path().join("site/b.js")).unwrap();
            assert!(Files::of(d.path()).is_err());
        }
        assert!(Files::of(&d.path().join("none")).is_err());
    }

    #[test]
    fn a_modules_imports_are_found() {
        let t = "import \"../kit/a.js\";\nimport { b,\n  c,\n} from \"./b.js\";\nimport x from \"npm\";\nconst s = 1;";
        assert_eq!(imports("site/git.js", t), ["kit/a.js", "site/b.js"]);
    }
}
