//! Mods a game's server fetches itself, named by id: the id read out of what a
//! person pastes, and what Steam says of a Workshop item to who asks without a
//! key. Steam not answering keeps no mod out: it only goes in without its name.
use crate::{Error, USER_AGENT};
use commonty_games_core::catalogue::Site;
use serde_json::Value;

const ITEMS: &str = "https://api.steampowered.com/ISteamRemoteStorage/GetPublishedFileDetails/v1/";
const MOST: u64 = 4 << 20;

/// The id in an address of the mod's page, or the id by itself, with the name
/// where the address has it
pub fn read(site: Site, text: &str) -> Result<(String, String), &'static str> {
    let text = text.trim();
    if text.starts_with("http://") || text.starts_with("https://") {
        let (host, rest) = text.split_once("://").and_then(|(_, r)| r.split_once('/')).unwrap_or_default();
        let host = host.strip_prefix("www.").unwrap_or(host);
        let id = match site {
            Site::Steam if host == "steamcommunity.com" => rest.split_once('?').and_then(|(_, q)| q.split(['&', '#']).find_map(|p| p.strip_prefix("id="))).map(|id| (id, "")),
            Site::Reforger if host == "reforger.armaplatform.com" => {
                rest.strip_prefix("workshop/").map(|r| r.split(['/', '?', '#']).next().unwrap_or_default()).map(|r| r.split_once('-').unwrap_or((r, "")))
            }
            _ => None,
        };
        return match (id, site) {
            (Some((id, name)), _) if site.is_id(id) => Ok((id.into(), name.into())),
            (_, Site::Steam) => Err("not the address of a Steam Workshop page"),
            (_, Site::Reforger) => Err("not the address of an Arma Reforger Workshop page"),
            (_, Site::CurseForge) => Err("CurseForge's addresses don't have it: copy the project id, a number, from the mod's page"),
            (_, Site::ModIo) => Err("mod.io's addresses don't have it: copy the id, a number, from the mod's page"),
        };
    }
    let id = if site == Site::Reforger { text.to_ascii_uppercase() } else { text.to_string() };
    if site.is_id(&id) {
        Ok((id, String::new()))
    } else {
        Err(match site {
            Site::Reforger => "a mod's id is 16 letters and digits, as in its page's address",
            _ => "a mod's id is a number, as on its page",
        })
    }
}

/// A mod's page, where its id leads to one
pub fn page(site: Site, id: &str) -> Option<String> {
    match site {
        _ if !site.is_id(id) => None,
        Site::Steam => Some(format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}")),
        Site::Reforger => Some(format!("https://reforger.armaplatform.com/workshop/{id}")),
        Site::CurseForge | Site::ModIo => None,
    }
}

/// What Steam says of an item
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    /// the names it goes by in Project Zomboid, as its page lists them
    pub names: Vec<String>,
}

/// Steam's answer on one item, for the game with Steam's number `app`
pub fn item(answer: &Value, app: Option<u32>) -> Result<Item, Error> {
    let x = &answer["response"]["publishedfiledetails"][0];
    let result = x["result"].as_u64().ok_or(Error::Answer("no item"))?;
    if result != 1 {
        return Err(Error::NoItem);
    }
    if app.is_some_and(|a| x["consumer_app_id"].as_u64().is_some_and(|c| c != u64::from(a))) {
        return Err(Error::OtherGame);
    }
    let mut names: Vec<String> = vec![];
    for l in x["description"].as_str().unwrap_or_default().lines() {
        // Steam's own marks: [b]Mod ID:[/b] Name
        let mut plain = String::new();
        let mut mark = false;
        for c in l.chars() {
            match c {
                '[' => mark = true,
                ']' if mark => mark = false,
                c if !mark => plain.push(c),
                _ => {}
            }
        }
        let l = plain.trim();
        let Some(head) = l.get(..7).filter(|h| h.eq_ignore_ascii_case("mod id:")) else { continue };
        let name = l[head.len()..].trim().trim_start_matches('\\').to_string();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(Item { title: x["title"].as_str().unwrap_or_default().trim().to_string(), names })
}

/// Ask Steam for one item
pub fn ask(id: &str) -> Result<Vec<u8>, Error> {
    if !Site::Steam.is_id(id) {
        return Err(Error::Answer("no item"));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(10))).max_redirects(0).build().into();
    let r = agent.post(ITEMS).header("User-Agent", USER_AGENT).send_form([("itemcount", "1"), ("publishedfileids[0]", id)]).map_err(|e| Error::Network(e.to_string()))?;
    let mut body = Vec::new();
    use std::io::Read;
    r.into_body().into_reader().take(MOST).read_to_end(&mut body).map_err(|e| Error::Network(e.to_string()))?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_id_comes_out_of_what_is_pasted() {
        let ok = |s, t: &str| read(s, t).map(|(id, name)| format!("{id} {name}"));
        for t in ["2392709985", " 2392709985\n", "https://steamcommunity.com/sharedfiles/filedetails/?id=2392709985", "https://steamcommunity.com/workshop/filedetails/?l=german&id=2392709985&searchtext="] {
            assert_eq!(ok(Site::Steam, t), Ok("2392709985 ".into()), "{t}");
        }
        assert_eq!(ok(Site::Reforger, "https://reforger.armaplatform.com/workshop/5965550F24A0C152-WhereAmI"), Ok("5965550F24A0C152 WhereAmI".into()));
        assert_eq!(ok(Site::Reforger, "5965550f24a0c152"), Ok("5965550F24A0C152 ".into()));
        assert!(read(Site::Steam, "https://steamcommunity.com.example/x/?id=1").is_err());
        assert!(read(Site::Steam, "https://steamcommunity.com/app/108600").is_err());
        assert!(read(Site::CurseForge, "https://www.curseforge.com/ark-survival-ascended/mods/x").unwrap_err().contains("project id"));
        assert!(read(Site::ModIo, "1;2").unwrap_err().contains("a number"));
        assert_eq!(page(Site::Steam, "1&x"), None);
    }

    #[test]
    fn steam_says_what_an_item_is() {
        let of = |x: Value| json!({ "response": { "result": 1, "resultcount": 1, "publishedfiledetails": [x] } });
        let a = of(json!({ "publishedfileid": "1", "result": 1, "consumer_app_id": 108600, "title": "Tools ", "description": "Nice.\r\n\r\nWorkshop ID: 1\r\n[b]Mod ID:[/b] Alpha\r\nmod id: \\Beta\r\nMod ID: Alpha" }));
        assert_eq!(item(&a, Some(108600)).unwrap(), Item { title: "Tools".into(), names: vec!["Alpha".into(), "Beta".into()] });
        assert_eq!(item(&a, Some(1)), Err(Error::OtherGame));
        assert_eq!(item(&of(json!({ "publishedfileid": "1", "result": 9 })), None), Err(Error::NoItem));
        assert!(item(&json!({}), None).is_err());
    }
}
