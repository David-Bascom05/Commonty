//! Satisfactory's mods from ficsit.app, whose API any application that is not
//! closed-source may use (its terms, read 2026-12-26). One GraphQL query, asked
//! as a GET, reads several mods at once with all their versions: each says the
//! game builds it runs on, the mods it requires (SML, the loader, is one of
//! them) and a file per target with its sha256. Only LinuxServer files count.
use crate::{enc, Error, File, Found};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const API: &str = "https://api.ficsit.app";
const TARGET: &str = "LinuxServer";
// a choice that has not settled by then never does
const ROUNDS: usize = 64;

/// A mod's name on ficsit.app, which is its folder's on the server too
pub fn reference_ok(r: &str) -> bool {
    !r.is_empty() && r.len() <= 128 && r.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A mod's page, for a player to install it from
pub fn page(reference: &str) -> String {
    format!("https://ficsit.app/mod/{}", enc(reference))
}

fn ask(query: &str, variables: &Value) -> String {
    format!("{API}/v2/query?query={}&variables={}", enc(query), enc(&variables.to_string()))
}

/// The words sought, or the best liked where there are none
pub fn search_url(q: &str) -> String {
    let by = if q.trim().is_empty() { "popularity" } else { "search" };
    ask(
        &format!("query($q:String){{getMods(filter:{{search:$q,limit:40,order_by:{by},order:desc}}){{mods{{mod_reference name short_description downloads versions(filter:{{limit:20}}){{game_version targets{{targetName}}}}}}}}}}"),
        &json!({ "q": q.trim() }),
    )
}

/// Those with a version for a server of that game build
pub fn search(answer: &Value, build: &str) -> Result<Vec<Found>, Error> {
    let mods = answer["data"]["getMods"]["mods"].as_array().ok_or(Error::Answer("no mods"))?;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    Ok(mods
        .iter()
        .filter(|m| reference_ok(m["mod_reference"].as_str().unwrap_or_default()))
        .filter(|m| m["versions"].as_array().is_some_and(|vs| vs.iter().any(|v| runs(v, build))))
        .map(|m| Found { project: text(&m["mod_reference"]), name: text(&m["name"]), summary: text(&m["short_description"]), downloads: m["downloads"].as_u64().unwrap_or(0) })
        .collect())
}

fn runs(v: &Value, build: &str) -> bool {
    v["targets"].as_array().is_some_and(|t| t.iter().any(|t| t["targetName"] == TARGET)) && fits(build, v["game_version"].as_str().unwrap_or_default())
}

pub fn mods_url(references: &[String]) -> String {
    ask(
        "query($r:[String!]){getMods(filter:{references:$r,limit:100}){mods{mod_reference name versions(filter:{limit:100}){version game_version stability dependencies{mod_reference condition optional} targets{targetName link hash size}}}}}",
        &json!({ "r": references }),
    )
}

/// What of a mod's versions matters here
#[derive(Clone, Debug)]
pub struct Mod {
    name: String,
    versions: Vec<Version>,
}

#[derive(Clone, Debug)]
struct Version {
    version: String,
    stability: u8,
    build: String,
    // the mod, what it must be, and whether it may be missing
    needs: Vec<(String, String, bool)>,
    // the server's file: its link, sha256 and size
    file: Option<(String, String, u64)>,
}

/// Mods by their names on ficsit.app
pub type Mods = BTreeMap<String, Mod>;

pub fn read(answer: &Value) -> Result<Mods, Error> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mods = answer["data"]["getMods"]["mods"].as_array().ok_or(Error::Answer("no mods"))?;
    let version = |v: &Value| Version {
        version: text(&v["version"]),
        stability: match v["stability"].as_str() {
            Some("release") => 2,
            Some("beta") => 1,
            _ => 0,
        },
        build: text(&v["game_version"]),
        needs: v["dependencies"].as_array().into_iter().flatten().map(|d| (text(&d["mod_reference"]), text(&d["condition"]), d["optional"] == true)).collect(),
        file: v["targets"].as_array().into_iter().flatten().find(|t| t["targetName"] == TARGET).map(|t| (text(&t["link"]), text(&t["hash"]), t["size"].as_u64().unwrap_or(u64::MAX))),
    };
    Ok(mods
        .iter()
        .map(|m| (text(&m["mod_reference"]), Mod { name: text(&m["name"]), versions: m["versions"].as_array().into_iter().flatten().map(version).collect() }))
        .filter(|(r, _)| reference_ok(r))
        .collect())
}

/// The files that put `want` on a server that runs `build` and holds `held`
/// (mod and version): its newest version there, with the mods it requires,
/// each at the newest version that everything on the server allows. A mod
/// already there that fits stays as it is. What is required comes first.
pub fn choose(want: &str, held: &[(String, String)], build: &str, get: &mut dyn FnMut(&[String]) -> Result<Mods, Error>) -> Result<Vec<File>, Error> {
    if !reference_ok(want) {
        return Err(Error::Answer("a mod's name"));
    }
    let mut known: Mods = BTreeMap::new();
    let mut asked: BTreeSet<String> = BTreeSet::new();
    let on: BTreeMap<&str, &str> = held.iter().filter(|(r, _)| r != want).map(|(r, v)| (r.as_str(), v.as_str())).collect();
    let mut chosen: BTreeMap<String, Version> = BTreeMap::new();
    let mut need: BTreeSet<String> = [want.to_string()].into();
    for _ in 0..ROUNDS {
        let missing: Vec<String> = need.iter().cloned().chain(on.keys().map(|r| r.to_string())).filter(|r| reference_ok(r) && asked.insert(r.clone())).collect();
        for some in missing.chunks(50) {
            known.append(&mut get(some)?);
        }
        // what each must be, by every mod that is or will be there
        let mut must: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let there = on.iter().filter(|(r, _)| !chosen.contains_key(**r)).filter_map(|(r, v)| known.get(*r)?.versions.iter().find(|x| x.version == **v));
        for (r, c, _) in chosen.values().chain(there).flat_map(|v| &v.needs) {
            must.entry(r).or_default().push(c);
        }
        let mut next = BTreeMap::new();
        for r in &need {
            let must = must.get(r.as_str()).map(Vec::as_slice).unwrap_or_default();
            if on.get(r.as_str()).is_some_and(|v| must.iter().all(|c| fits(v, c))) {
                continue;
            }
            let m = known.get(r).ok_or_else(|| Error::NoneFits(r.clone()))?;
            let newest = |all: bool| {
                m.versions
                    .iter()
                    .filter(|v| v.file.is_some() && fits(build, &v.build) && (!all || must.iter().all(|c| fits(&v.version, c))))
                    .max_by(|a, b| (a.stability, number(&a.version)).cmp(&(b.stability, number(&b.version))))
            };
            let v = newest(true).ok_or_else(|| if newest(false).is_some() { Error::Clash(m.name.clone()) } else { Error::NoneFits(m.name.clone()) })?;
            next.insert(r.clone(), v.clone());
        }
        // what those require in turn, from the mod wanted on
        let mut then: BTreeSet<String> = [want.to_string()].into();
        let mut look = vec![want.to_string()];
        while let Some(r) = look.pop() {
            for (d, _, optional) in next.get(&r).map(|v| v.needs.as_slice()).unwrap_or_default() {
                if !optional && then.insert(d.clone()) {
                    look.push(d.clone());
                }
            }
        }
        next.retain(|r, _| then.contains(r));
        let same = |a: &BTreeMap<String, Version>, b: &BTreeMap<String, Version>| a.len() == b.len() && a.iter().all(|(r, v)| b.get(r).is_some_and(|w| w.version == v.version));
        if then == need && same(&next, &chosen) {
            let held = held.iter().find(|(r, _)| r == want).map(|(_, v)| v.as_str());
            let mut files = vec![];
            for (r, v) in chosen.iter().filter(|(r, _)| *r != want).chain(chosen.get_key_value(want).filter(|(_, v)| held != Some(v.version.as_str()))) {
                files.push(file(r, known.get(r).map_or(r.as_str(), |m| &m.name), v)?);
            }
            return Ok(files);
        }
        (chosen, need) = (next, then);
    }
    Err(Error::Clash(known.get(want).map_or(want.to_string(), |m| m.name.clone())))
}

fn file(reference: &str, name: &str, v: &Version) -> Result<File, Error> {
    let (link, hash, size) = v.file.as_ref().ok_or(Error::NoMatchingVersion)?;
    if !link.starts_with("/v1/version/") {
        return Err(Error::NotFromTheSource);
    }
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Answer("no hash of a file"));
    }
    if *size > crate::MAX_FILE {
        return Err(Error::TooLarge);
    }
    Ok(File { project: reference.into(), name: name.into(), version: v.version.clone(), file_name: format!("{reference}.zip"), url: format!("{API}{link}"), sha512: None, sha256: Some(hash.clone()) })
}

type Number = ([u64; 3], bool, String);

// a version's three numbers; one with a pre-release's words is before the
// one without
fn number(v: &str) -> Number {
    let v = v.trim().trim_start_matches(['v', '=']).split('+').next().unwrap_or_default();
    let (main, pre) = v.split_once('-').unwrap_or((v, ""));
    let mut n = [0; 3];
    for (i, p) in main.split('.').take(3).enumerate() {
        n[i] = p.parse().unwrap_or(0);
    }
    (n, pre.is_empty(), pre.into())
}

/// Whether a version is what a condition asks: `^1.2`, `~1.2`, `>=1 <2`,
/// `1.2.3`, `*`, and either side of `||`. One not understood is met by nothing.
pub fn fits(version: &str, condition: &str) -> bool {
    condition.split("||").any(|all| {
        let all = all.replace(',', " ");
        let mut words = all.split_whitespace();
        while let Some(w) = words.next() {
            // an operator may stand apart from its number
            let w = if w.bytes().all(|b| b"<>=^~".contains(&b)) { format!("{w}{}", words.next().unwrap_or_default()) } else { w.to_string() };
            if !one(version, &w) {
                return false;
            }
        }
        true
    })
}

fn one(version: &str, w: &str) -> bool {
    let cut = w.find(|c: char| !"<>=^~".contains(c)).unwrap_or(w.len());
    let (op, want) = w.split_at(cut);
    let main = want.trim_start_matches('v').split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = main.split('.').take_while(|p| !matches!(*p, "*" | "x" | "X")).collect();
    if parts.iter().any(|p| p.parse::<u64>().is_err()) {
        return false;
    }
    let (v, t) = (number(version), number(want));
    // a pre-release only for one that names a pre-release
    if !v.1 && t.1 {
        return false;
    }
    let below = |n: usize| {
        let mut top = t.0;
        top[n] += 1;
        top[n + 1..].fill(0);
        v.0 < top
    };
    match op {
        "" | "=" | "==" if parts.is_empty() => true,
        "" | "=" | "==" if parts.len() < 3 => v >= t && below(parts.len() - 1),
        "" | "=" | "==" => v == t,
        ">=" => v >= t,
        ">" => v > t,
        "<=" => v <= t,
        "<" => v < t,
        "~" => v >= t && below(usize::from(parts.len() > 1)),
        "^" => v >= t && below(t.0.iter().position(|n| *n != 0).unwrap_or(2).min(parts.len().max(1) - 1)),
        _ => false,
    }
}
