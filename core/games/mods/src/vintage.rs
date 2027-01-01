//! Vintage Story's mods from the game's own mod site, mods.vintagestory.at,
//! by the API the game itself asks (its server is public:
//! github.com/anegostudios/vsmoddb, lib/api/v1, read 2026-12-29). It needs no
//! account and no key. A mod lists its releases, newest first, each with the
//! game versions it was made for and its file, but no hash: what a file is and
//! what it requires stands in its own modinfo.json.
use crate::{enc, Error, File, Found};
use serde_json::Value;

pub const API: &str = "https://mods.vintagestory.at/api/";

/// The words sought, or the most downloaded where there are none
pub fn search_url(q: &str) -> String {
    format!("{API}mods?text={}&orderby=downloads&orderdirection=desc&limit=40", enc(q.trim()))
}

/// Mods that do something on a server
pub fn search(answer: &Value) -> Result<Vec<Found>, Error> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    Ok(answer["mods"]
        .as_array()
        .ok_or(Error::Answer("no mods"))?
        .iter()
        .filter(|m| m["type"] == "mod" && m["side"] != "client")
        .filter_map(|m| Some(Found { project: m["modid"].as_u64()?.to_string(), name: text(&m["name"]), summary: text(&m["summary"]), downloads: m["downloads"].as_u64().unwrap_or(0) }))
        .collect())
}

/// A mod by its number there, or by the name its modinfo.json has; None for
/// what is neither
pub fn mod_url(project: &str) -> Option<String> {
    let ok = !project.is_empty() && project.len() <= 128 && project.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    ok.then(|| format!("{API}mod/{project}"))
}

// a version's numbers, and whether it is a finished one
fn number(v: &str) -> (Vec<u64>, bool) {
    let v = v.trim_start_matches('v');
    let (main, pre) = v.split_once('-').unwrap_or((v, ""));
    (main.split('.').map(|n| n.parse().unwrap_or(0)).collect(), pre.is_empty())
}

// how well a release fits a server's game version: made for it, for one of
// the same 1.20, or not
fn fits(release: &Value, game: &str) -> u8 {
    let made: Vec<&str> = release["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let near = |v: &str| number(v).0.into_iter().take(2).collect::<Vec<_>>();
    match () {
        _ if made.contains(&game) => 2,
        _ if made.iter().any(|m| near(m) == near(game)) => 1,
        _ => 0,
    }
}

// a file's name as a server's runner takes one
fn named(file: &str) -> String {
    let out: String = file.chars().map(|c| if c.is_ascii_alphanumeric() || "._-+() ".contains(c) { c } else { '_' }).take(128).collect();
    out.trim_start_matches(['.', ' ']).to_string()
}

/// The newest release for a server of `game` (None: the game's newest), and
/// every file the mod ever had, with its version, newest first
#[allow(clippy::type_complexity)]
pub fn pick(answer: &Value, game: Option<&str>) -> Result<(File, Vec<(String, String)>), Error> {
    let m = &answer["mod"];
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let project = m["modid"].as_u64().ok_or(Error::NotThere)?.to_string();
    let mut all: Vec<&Value> = m["releases"].as_array().ok_or(Error::Answer("no releases"))?.iter().filter(|r| r["mainfile"].as_str().is_some_and(|u| !u.is_empty())).collect();
    all.sort_by_key(|r| std::cmp::Reverse(number(r["modversion"].as_str().unwrap_or_default()).0));
    let name = text(&m["name"]);
    let stand = |r: &Value| (game.map_or(1, |g| fits(r, g)), number(r["modversion"].as_str().unwrap_or_default()).1);
    let best = all.iter().filter(|r| stand(r).0 > 0).map(|r| stand(r)).max().ok_or_else(|| Error::NoneFits(name.clone()))?;
    let r = all.iter().find(|r| stand(r) == best).ok_or(Error::NoMatchingVersion)?;
    let (url, file_name) = (text(&r["mainfile"]), named(&text(&r["filename"])));
    if !crate::allowed_url(&url) {
        return Err(Error::NotFromTheSource);
    }
    let files = all.iter().map(|r| (named(&text(&r["filename"])), text(&r["modversion"]))).collect();
    Ok((File { project, name, version: text(&r["modversion"]), file_name, url, sha512: None, sha256: None }, files))
}

/// The mods a modinfo.json says it requires, but for the game's own parts.
/// Its keys are written in any case; one that does not read requires nothing
pub fn requires(modinfo: &[u8]) -> Vec<String> {
    let v: Value = serde_json::from_slice(modinfo.strip_prefix(b"\xef\xbb\xbf").unwrap_or(modinfo)).unwrap_or_default();
    let all = v.as_object().into_iter().flatten().find(|(k, _)| k.eq_ignore_ascii_case("dependencies")).and_then(|(_, d)| d.as_object());
    all.into_iter().flatten().map(|(k, _)| k.to_ascii_lowercase()).filter(|k| !["game", "survival", "creative"].contains(&k.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(id: u32, version: &str, tags: &[&str]) -> Value {
        json!({ "mainfile": format!("https://mods.vintagestory.at/download/{id}/carry+on_{version}.zip"), "filename": format!("carry on_{version}.zip"), "modidstr": "carryon", "modversion": version, "tags": tags })
    }

    // answers in the shape the site's own code gives them
    #[test]
    fn a_mods_release_is_the_newest_for_the_servers_game() {
        let said = json!({ "statuscode": "200", "mod": { "modid": 890, "name": "Carry On", "releases": [
            release(4, "1.10.0-rc.1", &["1.21.0"]), release(3, "1.9.0", &["1.21.0", "1.20.9"]), release(2, "1.8.2", &["1.20.4"]), release(1, "1.8.10", &["1.20.3"])] } });
        let of = |game| pick(&said, game).map(|(f, _)| f.version);
        assert_eq!(of(None).unwrap(), "1.9.0", "a finished one before a trial");
        assert_eq!(of(Some("1.20.4")).unwrap(), "1.8.2", "made for that very version");
        assert_eq!(of(Some("1.20.7")).unwrap(), "1.9.0");
        assert_eq!(of(Some("1.19.8")).unwrap_err(), Error::NoneFits("Carry On".into()));
        let (f, files) = pick(&said, None).unwrap();
        assert_eq!((f.project.as_str(), f.file_name.as_str(), files.len()), ("890", "carry on_1.9.0.zip", 4));
        assert_eq!(files.iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), ["1.10.0-rc.1", "1.9.0", "1.8.10", "1.8.2"]);
        assert_eq!(pick(&json!({ "statuscode": "404" }), None).unwrap_err(), Error::NotThere);
        let mut away = said.clone();
        away["mod"]["releases"] = json!([{ "mainfile": "https://example.com/a.zip", "filename": "a.zip", "modversion": "1.0.0", "tags": [] }]);
        assert_eq!(pick(&away, None).unwrap_err(), Error::NotFromTheSource);
        away["mod"]["releases"] = json!([{ "mainfile": "https://mods.vintagestory.at/download/1/a", "filename": "../it's.zip", "modversion": "1.0.0", "tags": [] }]);
        assert_eq!(pick(&away, None).unwrap().0.file_name, "_it_s.zip");
    }

    #[test]
    fn a_file_comes_only_from_the_games_own_domain() {
        for (url, ok) in [("https://mods.vintagestory.at/download/1/a.zip", true), ("https://files.vintagestory.at/a.zip", true), ("http://mods.vintagestory.at/a.zip", false),
            ("https://vintagestory.at.example.com/a.zip", false), ("https://notvintagestory.at/a.zip", false), ("https://x@example.com:1.vintagestory.at/a.zip", false), ("https://example.com\\.vintagestory.at/a.zip", false)] {
            assert_eq!(crate::allowed_url(url), ok, "{url}");
        }
    }

    #[test]
    fn a_search_leaves_out_what_no_server_runs() {
        let of = |id: u32, side: &str, kind: &str| json!({ "modid": id, "name": "x", "summary": null, "downloads": 5, "side": side, "type": kind });
        let said = json!({ "statuscode": "200", "mods": [of(1, "both", "mod"), of(2, "client", "mod"), of(3, "server", "mod"), of(4, "both", "externaltool")] });
        assert_eq!(search(&said).unwrap().iter().map(|f| f.project.as_str()).collect::<Vec<_>>(), ["1", "3"]);
        assert!(search_url("carry on").ends_with("mods?text=carry%20on&orderby=downloads&orderdirection=desc&limit=40"));
        assert!(mod_url("carryon").is_some() && mod_url("../x").is_none() && mod_url("").is_none());
    }

    #[test]
    fn what_a_mod_requires_is_read_from_its_own_file() {
        assert_eq!(requires(b"\xef\xbb\xbf{\"modid\":\"a\",\"Dependencies\":{\"game\":\"1.20.0\",\"survival\":\"\",\"CommonLib\":\"2.5.0\"}}"), ["commonlib"]);
        assert!(requires(b"{ not json").is_empty() && requires(b"{}").is_empty());
    }
}
