//! Plugins for Paper from PaperMC's own site, hangar.papermc.io, by its public
//! API (its server is public: github.com/HangarMC/Hangar, backend, api/v1, read
//! 2026-12-29). What is read here needs no account and no key. Nothing calls
//! this yet: no answer of the site itself has been read with it.
use crate::{enc, Error, File, Found};
use serde_json::Value;

pub const API: &str = "https://hangar.papermc.io/api/v1/";
const PLATFORM: &str = "PAPER";
// the most the site gives at once
const LIMIT: u32 = 25;

/// The words sought among Paper's plugins, for a server of `game` where given
pub fn search_url(q: &str, game: Option<&str>) -> String {
    let version = game.map(|g| format!("&version={}", enc(g))).unwrap_or_default();
    let q = q.trim();
    let query = if q.is_empty() { String::new() } else { format!("&query={}", enc(q)) };
    format!("{API}projects?limit={LIMIT}&offset=0&sort=-downloads&platform={PLATFORM}{version}{query}")
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

pub fn search(answer: &Value) -> Result<Vec<Found>, Error> {
    let all = answer["result"].as_array().ok_or(Error::Answer("no projects"))?;
    Ok(all
        .iter()
        .filter(|p| p["visibility"] == "public")
        .filter_map(|p| Some(Found { project: p["namespace"]["slug"].as_str()?.to_string(), name: text(&p["name"]), summary: text(&p["description"]), downloads: p["stats"]["downloads"].as_u64().unwrap_or(0) }))
        .collect())
}

fn is_slug(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

/// A plugin's versions, newest first; None for what is no plugin's name there
pub fn versions_url(project: &str) -> Option<String> {
    is_slug(project).then(|| format!("{API}projects/{project}/versions?limit={LIMIT}&offset=0&platform={PLATFORM}"))
}

/// The newest version for a server of `game` (None: any), a finished one
/// before a trial, and the plugins it requires: their names there, or an
/// address of their own site
pub fn pick(project: &str, answer: &Value, game: Option<&str>) -> Result<(File, Vec<String>), Error> {
    let all = answer["result"].as_array().ok_or(Error::Answer("no versions"))?;
    let fits = |v: &&Value| {
        let made = v["platformDependencies"][PLATFORM].as_array();
        v["visibility"] == "public" && !v["downloads"][PLATFORM].is_null() && game.is_none_or(|g| made.is_some_and(|m| m.iter().any(|x| x == g)))
    };
    let trial = |v: &&Value| v["channel"]["flags"].as_array().is_some_and(|f| f.iter().any(|x| x == "UNSTABLE"));
    let v = all.iter().filter(fits).find(|v| !trial(v)).or_else(|| all.iter().find(fits)).ok_or_else(|| Error::NoneFits(project.into()))?;
    let d = &v["downloads"][PLATFORM];
    // one kept on its author's site has no file, and no sum, here
    let url = d["downloadUrl"].as_str().filter(|u| crate::allowed_url(u)).ok_or(Error::NotFromTheSource)?;
    let sum = d["fileInfo"]["sha256Hash"].as_str().filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).ok_or(Error::Answer("a file with no sum"))?;
    let name = text(&d["fileInfo"]["name"]);
    let safe = !name.starts_with('.') && name.len() <= 128 && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-+() ".contains(c));
    if !safe || !name.to_ascii_lowercase().ends_with(".jar") {
        return Err(Error::Answer("a file that is no plugin"));
    }
    let requires = v["pluginDependencies"][PLATFORM].as_array().into_iter().flatten().filter(|p| p["required"] == true).map(|p| p["externalUrl"].as_str().map_or_else(|| text(&p["name"]), str::to_string)).collect();
    let file = File { project: project.into(), name: project.into(), version: text(&v["name"]), file_name: name, url: url.into(), sha512: None, sha256: Some(sum.to_ascii_lowercase()) };
    Ok((file, requires))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn version(name: &str, games: &[&str], flags: &[&str]) -> Value {
        json!({ "id": 1, "name": name, "visibility": "public", "channel": { "name": "Release", "flags": flags },
            "downloads": { "PAPER": { "fileInfo": { "name": format!("Homes-{name}.jar"), "sizeBytes": 9, "sha256Hash": "AB".repeat(32) }, "externalUrl": null, "downloadUrl": format!("https://hangarcdn.papermc.io/plugins/ana/Homes/versions/{name}/PAPER/Homes-{name}.jar") } },
            "pluginDependencies": { "PAPER": [{ "name": "Vault", "projectId": null, "required": true, "externalUrl": "https://example.com/vault", "platform": "PAPER" }, { "name": "Maps", "projectId": 4, "required": false, "externalUrl": null, "platform": "PAPER" }, { "name": "Base", "projectId": 5, "required": true, "externalUrl": null, "platform": "PAPER" }] },
            "platformDependencies": { "PAPER": games } })
    }

    // answers in the shape the site's own code gives them
    #[test]
    fn a_plugins_version_is_the_newest_for_the_servers_game() {
        let said = json!({ "pagination": { "limit": 25, "offset": 0, "count": 3 }, "result": [version("3.0-b1", &["1.21.4"], &["UNSTABLE"]), version("2.1", &["1.21.3", "1.21.4"], &["PINNED"]), version("2.0", &["1.20.6"], &[])] });
        let of = |g| pick("Homes", &said, g).map(|(f, _)| f.version);
        assert_eq!((of(None).unwrap(), of(Some("1.21.4")).unwrap(), of(Some("1.20.6")).unwrap()), ("2.1".into(), "2.1".into(), "2.0".into()));
        assert_eq!(of(Some("1.19")).unwrap_err(), Error::NoneFits("Homes".into()));
        let (f, needs) = pick("Homes", &said, None).unwrap();
        assert_eq!((f.file_name.as_str(), f.sha256.unwrap()), ("Homes-2.1.jar", "ab".repeat(32)));
        assert_eq!(needs, ["https://example.com/vault", "Base"]);
        assert!(pick("Homes", &json!({ "message": "not found" }), None).is_err());
        let with = |at: &str, to: Value| {
            let mut one = json!({ "result": [version("1", &[], &[])] });
            *one.pointer_mut(&format!("/result/0/{at}")).unwrap() = to;
            pick("Homes", &one, None).map(|_| ())
        };
        assert_eq!(with("name", json!("1")), Ok(()));
        assert_eq!(with("downloads/PAPER/downloadUrl", Value::Null), Err(Error::NotFromTheSource), "kept elsewhere");
        assert_eq!(with("downloads/PAPER/downloadUrl", json!("https://papermc.io.example.com/a.jar")), Err(Error::NotFromTheSource));
        for name in ["../a.jar", "a.sh", ".a.jar"] {
            assert!(with("downloads/PAPER/fileInfo/name", json!(name)).is_err(), "{name}");
        }
        assert!(with("downloads/PAPER/fileInfo/sha256Hash", json!("")).is_err());
        assert!(with("visibility", json!("needsChanges")).is_err());
    }

    #[test]
    fn a_search_and_its_address() {
        let one = |slug: &str, seen: &str| json!({ "name": slug, "namespace": { "owner": "ana", "slug": slug }, "description": "Homes to go to", "stats": { "downloads": 7 }, "visibility": seen });
        let said = search(&json!({ "result": [one("Homes", "public"), one("Gone", "softDelete")] })).unwrap();
        assert_eq!(said.iter().map(|f| (f.project.as_str(), f.downloads)).collect::<Vec<_>>(), [("Homes", 7)]);
        assert!(search_url(" set home ", Some("1.21.4")).ends_with("&platform=PAPER&version=1.21.4&query=set%20home"));
        assert!(versions_url("Homes").is_some() && versions_url("../x").is_none() && versions_url("a/b").is_none() && versions_url("").is_none());
    }
}
