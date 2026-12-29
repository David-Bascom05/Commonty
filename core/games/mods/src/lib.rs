//! Mods from Modrinth (Minecraft), Thunderstore (Valheim and other Unity
//! games), ficsit.app (Satisfactory) and Vintage Story's own site, as
//! games.md, Mods has them: search, the version that matches the
//! server's loader and game version, its dependencies, and the file,
//! fetched only from the source's own download hosts and checked against
//! the hash the source gives. None needs a key. Reading the answers is
//! pure (and tested on recorded answers); `fetch` is the one place that
//! goes on the network.
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod ficsit;
pub mod hangar;
pub mod named;
pub mod vintage;

pub const USER_AGENT: &str = concat!("commonty-games/", env!("CARGO_PKG_VERSION"), " (+https://commonty.org)");
const MODRINTH: &str = "https://api.modrinth.com/v2";
const THUNDERSTORE: &str = "https://thunderstore.io";
// a mod file is at most this
pub const MAX_FILE: u64 = 256 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    // Modrinth's project id, or Thunderstore's namespace/name
    pub project: String,
    pub name: String,
    pub summary: String,
    pub downloads: u64,
}

/// One file to put in the server's mod folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub project: String,
    pub name: String,
    pub version: String,
    pub file_name: String,
    pub url: String,
    // sha512 hex for Modrinth; none for Thunderstore, whose zips are checked by name and size
    pub sha512: Option<String>,
    // sha256 hex for ficsit.app
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Network(String),
    Answer(&'static str),
    NoMatchingVersion,
    /// no version of this mod for a server of this game version
    NoneFits(String),
    /// what is on the server needs another version of this one
    Clash(String),
    NotFromTheSource,
    HashMismatch,
    TooLarge,
    /// the source has nothing there
    NotThere,
    /// no Workshop item by that id, or a hidden one
    NoItem,
    /// a Workshop item of another game
    OtherGame,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Network(e) => write!(f, "the mod source did not answer: {e}"),
            Error::Answer(w) => write!(f, "the mod source's answer was not as expected: {w}"),
            Error::NoMatchingVersion => f.write_str("no version of this mod for this server's game version and loader"),
            Error::NoneFits(m) => write!(f, "{m} has no version for a server of this game version"),
            Error::Clash(m) => write!(f, "the mods on this server and this one need different versions of {m}"),
            Error::NotFromTheSource => f.write_str("a download from somewhere other than the mod source"),
            Error::HashMismatch => f.write_str("the file is not the one the mod source lists"),
            Error::TooLarge => f.write_str("the file is too large for a mod"),
            Error::NotThere => f.write_str("the mod source has nothing by that name"),
            Error::NoItem => f.write_str("Steam has no Workshop item by that id that everyone may see"),
            Error::OtherGame => f.write_str("that Workshop item is for another game"),
        }
    }
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

/// A download only from the source's own hosts, over https.
pub fn allowed_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    matches!(host, "cdn.modrinth.com" | "thunderstore.io" | "gcdn.thunderstore.io" | "api.ficsit.app" | "storage.ficsit.app" | "hangar.papermc.io" | "hangarcdn.papermc.io")
        // its site hands a file on to a host of its own whose name its code leaves out
        || (host.ends_with(".vintagestory.at") && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'))
}

/// A file name safe for the mod folder: the last part of the URL, decoded,
/// as `commonty-games-runner`'s mods take it.
pub fn file_name_of(url: &str) -> Option<String> {
    let last = url.split(['?', '#']).next()?.trim_end_matches('/').rsplit('/').next()?;
    let mut out = String::new();
    let b = last.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).ok()?, 16).ok()?;
            out.push(h as char);
            i += 3;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    let ok = !out.is_empty()
        && out.len() <= 128
        && !out.starts_with('.')
        && out.chars().all(|c| c.is_ascii_alphanumeric() || "._-+() ".contains(c));
    ok.then_some(out)
}

pub mod modrinth {
    use super::*;

    pub fn search_url(q: &str, loader: Option<&str>, game_version: Option<&str>, modpacks: bool) -> String {
        let mut facets = vec![format!("[\"project_type:{}\"]", if modpacks { "modpack" } else { "mod" })];
        if let Some(l) = loader {
            facets.push(format!("[\"categories:{l}\"]"));
        }
        if let Some(v) = game_version {
            facets.push(format!("[\"versions:{v}\"]"));
        }
        format!("{MODRINTH}/search?limit=20&query={}&facets={}", enc(q), enc(&format!("[{}]", facets.join(","))))
    }

    pub fn search(answer: &Value) -> Result<Vec<Found>, Error> {
        let hits = answer["hits"].as_array().ok_or(Error::Answer("no hits"))?;
        Ok(hits
            .iter()
            .map(|h| Found { project: s(h, "project_id"), name: s(h, "title"), summary: s(h, "description"), downloads: h["downloads"].as_u64().unwrap_or(0) })
            .filter(|f| !f.project.is_empty())
            .collect())
    }

    pub fn versions_url(project: &str, loader: &str, game_version: &str) -> String {
        format!("{MODRINTH}/project/{}/version?loaders={}&game_versions={}", enc(project), enc(&format!("[\"{loader}\"]")), enc(&format!("[\"{game_version}\"]")))
    }

    /// A project, a modpack say: its versions' ids are listed oldest first
    pub fn project_url(project: &str) -> String {
        format!("{MODRINTH}/project/{}", enc(project))
    }

    pub fn version_url(version: &str) -> String {
        format!("{MODRINTH}/version/{}", enc(version))
    }

    /// What a version of a modpack runs on: its loader and Minecraft version
    pub fn runs_on(version: &Value) -> Result<(String, String), Error> {
        let all = |k: &str| version[k].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>();
        let loader = all("loaders").into_iter().find(|l| ["fabric", "forge", "neoforge", "quilt"].contains(l));
        let game = all("game_versions").last().copied();
        loader.zip(game).map(|(l, g)| (l.into(), g.into())).ok_or(Error::Answer("no loader or game version"))
    }

    /// The version a file is of, by its sha512
    pub fn file_url(sha512: &str) -> String {
        format!("{MODRINTH}/version_file/{}?algorithm=sha512", enc(sha512))
    }

    // the newest for the loader and game version, a release before a beta
    fn best<'a>(versions: &'a Value, loader: &str, game_version: &str) -> Option<(usize, &'a Value)> {
        let has = |v: &Value, k: &str, x: &str| v[k].as_array().is_some_and(|a| a.iter().any(|y| y == x));
        let fit = || versions.as_array().into_iter().flatten().enumerate().filter(|(_, v)| has(v, "loaders", loader) && has(v, "game_versions", game_version));
        fit().find(|(_, v)| v["version_type"] == "release").or_else(|| fit().next())
    }

    /// How the version by the id `held` stands to the one `pick` takes: older
    /// than it (or not for this loader and game version), it, or newer
    pub fn against(versions: &Value, loader: &str, game_version: &str, held: &str) -> std::cmp::Ordering {
        let at = versions.as_array().into_iter().flatten().position(|v| v["id"] == held);
        match (at, best(versions, loader, game_version)) {
            (Some(at), Some((n, _))) => n.cmp(&at),
            _ => std::cmp::Ordering::Less,
        }
    }

    /// The newest listed version for the loader and game version: its primary
    /// file, and the projects it requires.
    pub fn pick(project: &str, versions: &Value, loader: &str, game_version: &str) -> Result<(File, Vec<String>), Error> {
        versions.as_array().ok_or(Error::Answer("no versions"))?;
        let (_, v) = best(versions, loader, game_version).ok_or(Error::NoMatchingVersion)?;
        let files = v["files"].as_array().ok_or(Error::Answer("no files"))?;
        let f = files.iter().find(|f| f["primary"] == true).or(files.first()).ok_or(Error::Answer("no files"))?;
        let url = s(f, "url");
        if !allowed_url(&url) {
            return Err(Error::NotFromTheSource);
        }
        let file_name = file_name_of(&url).ok_or(Error::Answer("a file name"))?;
        let deps = v["dependencies"]
            .as_array()
            .map(|d| d.iter().filter(|d| d["dependency_type"] == "required").filter_map(|d| d["project_id"].as_str().map(String::from)).collect())
            .unwrap_or_default();
        Ok((
            File { project: project.into(), name: s(v, "name"), version: s(v, "version_number"), file_name, url, sha512: f["hashes"]["sha512"].as_str().map(String::from), sha256: None },
            deps,
        ))
    }
}

pub mod thunderstore {
    use super::*;

    pub fn search_url(community: &str, q: &str) -> String {
        format!("{THUNDERSTORE}/api/cyberstorm/listing/{}/?q={}&ordering=most-downloaded", enc(community), enc(q))
    }

    pub fn search(answer: &Value) -> Result<Vec<Found>, Error> {
        let r = answer["results"].as_array().ok_or(Error::Answer("no results"))?;
        Ok(r.iter()
            .filter(|p| p["is_deprecated"] != true && p["is_nsfw"] != true)
            .map(|p| Found {
                project: format!("{}/{}", s(p, "namespace"), s(p, "name")),
                name: s(p, "name"),
                summary: s(p, "description"),
                downloads: p["download_count"].as_u64().unwrap_or(0),
            })
            .collect())
    }

    pub fn package_url(project: &str) -> Option<String> {
        let (ns, name) = project.split_once('/')?;
        let ok = |x: &str| !x.is_empty() && x.len() <= 128 && x.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-');
        (ok(ns) && ok(name)).then(|| format!("{THUNDERSTORE}/api/experimental/package/{ns}/{name}/"))
    }

    /// The loader a player of this game needs beside the mods, for the games
    /// whose server runs nothing but it and what the mod folder holds
    pub fn loader(game: &str) -> Option<&'static str> {
        match game {
            "valheim-bepinex" => Some("denikson/BepInExPack_Valheim"),
            "v-rising-bepinex" => Some("BepInEx/BepInExPack_V_Rising"),
            _ => None,
        }
    }

    /// A package and version as its zip is named, `Author-Name-1.2.3`: as
    /// `Author/Name` and the version's three numbers
    pub fn named(stem: &str) -> Option<(String, [u32; 3])> {
        let mut p = stem.split('-');
        let (ns, name, version) = (p.next()?, p.next()?, p.next()?);
        let word = |x: &str| !x.is_empty() && x.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let v = numbers(version)?;
        (p.next().is_none() && word(ns) && word(name)).then_some((format!("{ns}/{name}"), v))
    }

    /// A version's three numbers
    pub fn numbers(version: &str) -> Option<[u32; 3]> {
        version.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>()?.try_into().ok()
    }

    /// What a profile's file says inside, as r2modman reads it (YAML)
    pub fn profile(name: &str, mods: &[(String, [u32; 3])]) -> String {
        let mut out = format!("profileName: {}\nmods:\n", Value::from(name));
        for (project, [a, b, c]) in mods {
            out += &format!("  - name: {}\n    version:\n      major: {a}\n      minor: {b}\n      patch: {c}\n    enabled: true\n", project.replace('/', "-"));
        }
        out
    }

    /// The code in Thunderstore's answer to a profile given to it
    pub fn code(answer: &[u8]) -> Result<String, Error> {
        let v: Value = serde_json::from_slice(answer).map_err(|_| Error::Answer("no code"))?;
        let key = s(&v, "key");
        let ok = (8..=64).contains(&key.len()) && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if ok { Ok(key) } else { Err(Error::Answer("no code")) }
    }

    /// A profile (its zip in base64) given to Thunderstore, which keeps it for
    /// whoever has the code it answers
    pub fn share(zip_b64: &str) -> Result<Vec<u8>, Error> {
        use std::io::Read;
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(60))).max_redirects(0).build().into();
        let r = agent
            .post(format!("{THUNDERSTORE}/api/experimental/legacyprofile/create/"))
            .header("User-Agent", USER_AGENT)
            .header("Content-Type", "application/octet-stream")
            .send(format!("#r2modman\n{zip_b64}"))
            .map_err(|e| Error::Network(e.to_string()))?;
        let mut body = vec![];
        r.into_body().into_reader().take(4096).read_to_end(&mut body).map_err(|e| Error::Network(e.to_string()))?;
        Ok(body)
    }

    /// The latest version, and its dependencies as `namespace/name` (the
    /// BepInEx pack the game's egg installs itself is left to it).
    pub fn pick(answer: &Value) -> Result<(File, Vec<String>), Error> {
        let l = &answer["latest"];
        let url = s(l, "download_url");
        if !allowed_url(&url) {
            return Err(Error::NotFromTheSource);
        }
        let project = format!("{}/{}", s(answer, "namespace"), s(answer, "name"));
        let version = s(l, "version_number");
        let deps = l["dependencies"]
            .as_array()
            .map(|d| {
                d.iter()
                    .filter_map(Value::as_str)
                    .filter_map(|full| {
                        let mut p = full.splitn(3, '-');
                        let (ns, name) = (p.next()?, p.next()?);
                        (!name.starts_with("BepInExPack")).then(|| format!("{ns}/{name}"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok((
            File { file_name: format!("{}-{}.zip", s(answer, "full_name"), version), project, name: s(answer, "name"), version, url, sha512: None, sha256: None },
            deps,
        ))
    }
}

/// One project read: its file and the projects it requires.
pub type Picked = Result<(File, Vec<String>), Error>;

/// Every file a mod needs: its own and its required dependencies', each once,
/// in an order where dependencies come first. `pick` reads one project.
pub fn with_dependencies(first: &str, pick: &mut dyn FnMut(&str) -> Picked) -> Result<Vec<File>, Error> {
    let mut out: Vec<File> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    fn walk(p: &str, pick: &mut dyn FnMut(&str) -> Picked, seen: &mut std::collections::BTreeSet<String>, out: &mut Vec<File>, depth: usize) -> Result<(), Error> {
        if depth > 16 || !seen.insert(p.to_string()) {
            return Ok(());
        }
        let (file, deps) = pick(p)?;
        for d in deps {
            walk(&d, pick, seen, out, depth + 1)?;
        }
        out.push(file);
        Ok(())
    }
    walk(first, pick, &mut seen, &mut out, 0)?;
    Ok(out)
}

/// The sha256 of a file, in hex
pub fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The bytes, checked: from the source's hosts, not over MAX_FILE, and
/// matching the hash the source lists where it lists one.
pub fn check(file: &File, bytes: &[u8]) -> Result<(), Error> {
    if !allowed_url(&file.url) {
        return Err(Error::NotFromTheSource);
    }
    if bytes.len() as u64 > MAX_FILE {
        return Err(Error::TooLarge);
    }
    use sha2::Digest;
    let hex = |d: &[u8]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let same = |want: &Option<String>, got: &dyn Fn() -> String| want.as_ref().is_none_or(|w| got().eq_ignore_ascii_case(w));
    if !same(&file.sha512, &|| hex(&sha2::Sha512::digest(bytes))) || !same(&file.sha256, &|| sha256(bytes)) {
        return Err(Error::HashMismatch);
    }
    Ok(())
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Where an answer that says "over there" sends us: only to a source's own
/// download hosts
fn onward(from: &str, to: &str) -> Result<String, Error> {
    let to = match to.strip_prefix('/') {
        Some(_) if !to.starts_with("//") => {
            let host = from.strip_prefix("https://").and_then(|r| r.split('/').next()).unwrap_or_default();
            format!("https://{host}{to}")
        }
        _ => to.to_string(),
    };
    if allowed_url(&to) { Ok(to) } else { Err(Error::NotFromTheSource) }
}

/// GET a JSON answer, or a file's bytes, from one of the sources.
pub fn fetch(url: &str) -> Result<Vec<u8>, Error> {
    let api = url.starts_with(MODRINTH) || url.starts_with(&format!("{THUNDERSTORE}/api/")) || url.starts_with(&format!("{}/v2/query?", ficsit::API)) || url.starts_with(vintage::API);
    if !api && !allowed_url(url) {
        return Err(Error::NotFromTheSource);
    }
    // a file may be large and a line slow
    let secs = if api { 60 } else { 600 };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(secs)))
        .max_redirects(0)
        .max_redirects_will_error(false)
        .build()
        .into();
    let mut at = url.to_string();
    for _ in 0..4 {
        let r = agent.get(&at).header("User-Agent", USER_AGENT).call().map_err(|e| match e {
            ureq::Error::StatusCode(404) => Error::NotThere,
            e => Error::Network(e.to_string()),
        })?;
        if r.status().is_redirection() {
            let to = r.headers().get("location").and_then(|l| l.to_str().ok()).ok_or(Error::Answer("a redirect to nowhere"))?;
            at = onward(&at, to)?;
            continue;
        }
        let mut body = Vec::new();
        use std::io::Read;
        r.into_body().into_reader().take(MAX_FILE + 1).read_to_end(&mut body).map_err(|e| Error::Network(e.to_string()))?;
        if body.len() as u64 > MAX_FILE {
            return Err(Error::TooLarge);
        }
        return Ok(body);
    }
    Err(Error::Answer("too many redirects"))
}

#[cfg(test)]
mod tests;
