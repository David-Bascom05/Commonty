//! What a site's server is told of a request, and what of its answer reaches
//! the visitor. The server is the member's code: it may answer anything about
//! its own address, and nothing about the sites beside it or the edge.

use crate::serve::{at_the_edge, says, visitor, EDGE};
use commonty_buckets::public::{Answer, Request};

/// A request that is for the server of a deployment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passed {
    pub label: String,
    /// The deployment's id: a preview and what is live never share a server.
    pub deployment: String,
    pub preview: bool,
    /// The site's own headers for this path.
    pub headers: Vec<(String, String)>,
}

/// About one connection, not what is sent on it.
const HOP: [&str; 9] = ["connection", "keep-alive", "proxy-authenticate", "proxy-authorization", "proxy-connection", "te", "trailer", "transfer-encoding", "upgrade"];

/// Beyond those: what takes something from the sites beside it, or tells the
/// edge or the browser to go round the box.
const KEPT_BACK: [&str; 5] = ["set-cookie2", "clear-site-data", "alt-svc", "cdn-cache-control", "cloudflare-cdn-cache-control"];

fn is(name: &str, of: &[&str]) -> bool {
    of.iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// The names a `connection` header adds to `HOP`.
fn named(headers: &[(String, String)]) -> Vec<&str> {
    headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("connection")).flat_map(|(_, v)| v.split(',')).map(str::trim).collect()
}

/// The headers its server gets: the visitor's, and who they are and which
/// address they asked for as this box knows it, never as they say it.
pub fn asked(req: &Request) -> Vec<(String, String)> {
    let more = named(req.headers);
    let said = |n: &str| {
        let n = n.to_ascii_lowercase();
        n.starts_with("x-forwarded-") || n.starts_with("cf-") || is(&n, &["forwarded", "x-real-ip", "true-client-ip", "expect"])
    };
    let mut out: Vec<_> = req.headers.iter().filter(|(n, _)| !is(n, &HOP) && !is(n, &more) && !said(n)).cloned().collect();
    let who = visitor(req).to_canonical().to_string();
    for (n, v) in [("x-forwarded-for", who.as_str()), ("x-real-ip", &who), ("x-forwarded-host", req.host), ("x-forwarded-proto", "https")] {
        out.push((n.into(), v.into()));
    }
    out
}

/// A cookie for this address alone: one named for a wider domain would reach
/// every site beside it.
fn own(cookie: &str) -> String {
    let wide = |part: &str| part.split('=').next().is_some_and(|n| n.trim().eq_ignore_ascii_case("domain"));
    let mut parts = cookie.split(';');
    let first = parts.next().unwrap_or("");
    std::iter::once(first).chain(parts.filter(|p| !wide(p))).collect::<Vec<_>>().join(";")
}

/// The headers the visitor gets of the server's `headers`.
pub fn answered(p: &Passed, headers: &[(String, String)]) -> Vec<(String, String)> {
    let more = named(headers);
    let mut out: Vec<(String, String)> = Vec::new();
    for (n, v) in headers.iter().filter(|(n, _)| !is(n, &HOP) && !is(n, &more) && !is(n, &KEPT_BACK)) {
        out.push((n.to_ascii_lowercase(), if n.eq_ignore_ascii_case("set-cookie") { own(v) } else { v.clone() }));
    }
    for (n, v) in &p.headers {
        out.retain(|(o, _)| o != n);
        out.push((n.clone(), v.clone()));
    }
    let cookie = out.iter().any(|(n, _)| n == "set-cookie");
    let cache = out.iter().filter(|(n, _)| n == "cache-control").map(|(_, v)| v.as_str()).collect::<Vec<_>>().join(",");
    // a page made for one visitor is another's only if the server says so
    let shared = cache.split(',').any(|c| is(c.split('=').next().unwrap_or("").trim(), &["public", "s-maxage"]));
    let edge = if shared && !cookie { at_the_edge(&cache).map(|a| format!("public, max-age={}", a.min(EDGE))) } else { Some("no-store".into()) };
    out.extend(edge.map(|e| ("cloudflare-cdn-cache-control".into(), e)));
    // as on the site's files: no other site shares a page's process or domain
    out.retain(|(n, _)| n != "origin-agent-cluster");
    out.push(("origin-agent-cluster".into(), "?1".into()));
    if p.preview {
        out.retain(|(n, _)| n != "x-robots-tag");
        out.push(("x-robots-tag".into(), "noindex".into()));
    }
    out
}

/// Said as something that passes, so that nobody keeps it: the page is there,
/// only not now.
pub fn not_running() -> Answer {
    let mut a = says(503, "This site's server is not running");
    a.headers.push(("retry-after".into(), "60".into()));
    a
}
