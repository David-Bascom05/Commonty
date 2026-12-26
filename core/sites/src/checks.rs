//! A live site fetched as a visitor would and held against the deployment the
//! member signed (docs/design/sites.md, A box is not trusted).

use crate::record::Deployment;
use commonty_buckets::public::File;
use sha2::{Digest, Sha256};
use std::io::Read;

/// Which box gave an answer and which door passed it on, as the door says
/// (front.rs, `answerer`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct By {
    pub by: String,
    pub door: String,
}

/// Which boxes a wrong answer is laid to, by the right ones to the same
/// question. Nobody unless another box answered it rightly: what every box
/// gets wrong was changed on the way, and taking them all out would only take
/// the site down. The door too, when it passed on nothing right.
pub fn who(wrong: &By, right: &[By]) -> Vec<String> {
    if !right.iter().any(|r| r.by != wrong.by) {
        return vec![];
    }
    let mut out = vec![wrong.by.clone()];
    if wrong.door != wrong.by && !right.iter().any(|r| r.door == wrong.door || r.by == wrong.door) {
        out.push(wrong.door.clone());
    }
    out
}

/// What came back for one address.
pub struct Got {
    pub by: Option<By>,
    pub status: u16,
    pub kind: String,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Right,
    /// Nobody answered for the site: away, busy, suspended, or not told of it
    /// yet. Not a wrong answer.
    None,
    /// An answer the member never signed.
    Wrong,
}

/// The address of a file as a page would link to it.
fn address(name: &str) -> String {
    let mut out = String::from("/");
    for b in name.bytes() {
        match b {
            b if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) => out.push(b as char),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The front page and one file by `pick`, each as (address, file's name).
/// None of a file that a redirect stands before.
pub fn ask(d: &Deployment, pick: u64) -> Vec<(String, String)> {
    let mut out = vec![("/".to_string(), "index.html".to_string())];
    out.retain(|(_, f)| d.files.contains_key(f));
    let n = pick % (d.files.len().max(1) as u64);
    if let Some(name) = d.files.keys().nth(n as usize).filter(|n| *n != "index.html") {
        out.push((address(name), name.clone()));
    }
    out.retain(|(at, _)| d.rules.redirect(at).is_none());
    out
}

/// As [`ask`], for one file by its name.
pub fn ask_for(d: &Deployment, name: &str) -> Option<(String, String)> {
    let at = if name == "index.html" { "/".to_string() } else { address(name) };
    (d.files.contains_key(name) && d.rules.redirect(&at).is_none()).then(|| (at, name.into()))
}

/// Fetches `url` as a visitor would, at most a little more than `most` of it.
pub fn fetch(url: &str, most: u64) -> Result<Got, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .build()
        .into();
    let mut r = agent.get(url).call().map_err(|e| e.to_string())?;
    let kind = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let status = r.status().as_u16();
    // the first of each is the door's own
    let said = |h: &str| r.headers().get(h).and_then(|v| v.to_str().ok()).map(String::from);
    let by = said("commonty-box").zip(said("commonty-door")).map(|(by, door)| By { by, door });
    // one byte past the most a site's file may be: longer is wrong as it is
    let mut body = Vec::new();
    r.body_mut().as_reader().take(most + 1).read_to_end(&mut body).map_err(|e| e.to_string())?;
    Ok(Got { by, status, kind, body })
}

fn is(f: &File, body: &[u8]) -> bool {
    if f.size != body.len() as u64 {
        return false;
    }
    let mut rest = body;
    f.chunks.iter().all(|c| {
        let Some((one, after)) = usize::try_from(c.len).ok().and_then(|n| rest.split_at_checked(n)) else { return false };
        rest = after;
        hex::encode(Sha256::digest(one)) == c.hash
    }) && rest.is_empty()
}

/// Holds the answer for the file `name` against `kept`: what is live, and the
/// earlier ones a box that was away may still show.
pub fn verdict<'a>(name: &str, got: &Got, mut kept: impl Iterator<Item = &'a Deployment>) -> Verdict {
    match got.status {
        200 => {
            let kind = |f: &File| f.kind.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case(got.kind.split(';').next().unwrap_or("").trim());
            if kept.any(|d| d.files.get(name).is_some_and(|f| kind(f) && is(f, &got.body))) { Verdict::Right } else { Verdict::Wrong }
        }
        // a file is never answered by sending the visitor elsewhere
        300..=399 => Verdict::Wrong,
        _ => Verdict::None,
    }
}
