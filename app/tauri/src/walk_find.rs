//! The one search's made-up answers: what the walk's own apps say, as their finders would (app/device/src/find.rs)
use crate::walk::answer;
use commonty_app_device::find::{Asked, Found, Hit, How, Line};
use serde_json::{json, Value};

pub(crate) const APPS: &[&str] = &["files", "mail", "photos", "pages", "people", "games"];

pub(crate) fn find(args: &Value) -> Result<Value, String> {
    let a: Asked = serde_json::from_value(args["asked"].clone()).map_err(|e| e.to_string())?;
    let most = a.most.unwrap_or(200);
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    let mut hits = match a.app.as_str() {
        _ if a.words.is_empty() && a.chips.is_empty() => vec![],
        "mail" => answer("mail", &json!({ "action": { "do": "list", "filter": { "text": a.words } } }))?["entries"].as_array().into_iter().flatten().map(|e| Hit {
            id: s(e, "id"), title: s(e, "subject"), under: if e["sent"] == true { format!("To {}", s(e, "to")) } else { s(e, "from") }, at: e["received"].as_i64(),
            how: How::Said, line: None, picture: None, open: ("mail".into(), json!({ "open": e["id"], "query": a.words })),
        }).collect(),
        "photos" if !a.space.is_empty() => {
            let l = answer("photos", &json!({ "action": { "do": "sharedFamily", "org": a.space } }))?;
            l["view"]["entries"].as_array().into_iter().flatten().filter(|e| s(e, "by").to_lowercase().contains(&a.words.to_lowercase())).map(|e| Hit {
                id: s(e, "id"), title: "8 July 2025".into(), under: format!("Added by {}", s(e, "by")), at: e["taken"].as_i64(), how: How::Named, line: None,
                picture: Some(format!("{}/t/{}-{}", s(&l, "album"), s(e, "id"), s(e, "tile"))), open: ("photos".into(), json!({ "shared": e["id"] })),
            }).collect()
        }
        "photos" => {
            let o = answer("photos", &json!({ "action": { "do": "open", "view": format!("search/{}", a.words) } }))?;
            o["first"]["entries"].as_array().into_iter().flatten().map(|e| Hit {
                id: s(e, "id"), title: "lake.jpg".into(), under: "24 November 2025".into(), at: e["taken"].as_i64(), how: How::Named, line: None,
                picture: (e["tile"] != false).then(|| s(e, "id")), open: ("photo".into(), json!({ "id": e["id"], "view": "timeline", "month": o["first"]["month"], "media": e["media"] })),
            }).collect()
        }
        "files" => {
            let all = answer("list_things", &json!({ "space": a.space }))?;
            let said = if a.space.is_empty() { answer("files", &json!({ "action": { "do": "search", "query": a.words } })).unwrap_or(Value::Null) /* the walk's Files says so in a shared space */ } else { Value::Null };
            let small = a.words.to_lowercase();
            let of = |t: &Value, how: How, said: Option<&Value>| {
                let name = s(t, "name");
                let (folder, title) = name.rsplit_once('/').unwrap_or(("", &name));
                Hit {
                    id: name.clone(), title: title.into(), under: folder.into(), at: t["time"].as_i64(), how, picture: None,
                    line: said.and_then(|l| serde_json::from_value::<Line>(l.clone()).ok()),
                    open: ("file".into(), json!({ "name": name, "namespace": t["namespace"], "found": said.map(|l| json!({ "query": a.words, "line": l["line"], "number": l["number"], "page": l["page"], "sheet": l["sheet"], "row": l["row"] })) })),
                }
            };
            let line = |t: &Value| said["hits"].as_array().and_then(|h| h.iter().find(|h| h["name"] == t["name"]));
            let (named, rest): (Vec<&Value>, Vec<&Value>) = all.as_array().into_iter().flatten().partition(|t| s(t, "name").to_lowercase().contains(&small));
            named.iter().map(|t| of(t, How::Named, line(t))).chain(rest.iter().filter_map(|t| line(t).map(|l| of(t, How::Said, Some(l))))).collect()
        }
        "pages" => answer("pages", &json!({ "action": { "do": "search", "query": a.words } }))?["hits"].as_array().into_iter().flatten().map(|h| Hit {
            id: s(h, "id"), title: s(h, "title"), under: String::new(), at: None, how: if s(h, "title").to_lowercase().contains(&a.words.to_lowercase()) { How::Named } else { How::Said },
            line: Some(Line { line: s(h, "snippet"), ..Line::default() }).filter(|l| !l.line.is_empty()), picture: None, open: ("pages".into(), json!({ "page": h["id"] })),
        }).collect(),
        "people" => {
            let small = a.words.trim_start_matches('@').to_lowercase();
            let friends = answer("people", &json!({ "action": { "do": "list" } }))?["friends"].as_array().cloned().unwrap_or_default();
            let hit = |p: &Value, is: &str| {
                let (name, shows) = (s(p, "name"), s(&p["face"], "name"));
                let (title, under) = if shows.is_empty() { (name.clone(), is.to_string()) } else { (shows, format!("{name} · {is}")) };
                Hit { id: s(p, "id"), title, under, at: None, how: How::Named, line: None, picture: None, open: ("friends".into(), json!({ "find": name })) }
            };
            let mut all: Vec<Hit> = friends.iter().filter(|p| format!("{} {}", s(&p["face"], "name"), s(p, "name")).to_lowercase().contains(&small)).map(|p| hit(p, "Your friend")).collect();
            if let Some(p) = answer("people", &json!({ "action": { "do": "find", "name": small } })).ok().filter(|p| all.iter().all(|h| h.id != s(p, "id"))) {
                all.push(hit(&p, "Add as a friend"));
            }
            all
        }
        "games" => {
            let l = answer("games", &json!({ "action": { "do": "servers" } }))?;
            let mine = l["mine"].as_array().into_iter().flatten().chain(l["invited"].as_array().into_iter().flatten());
            mine.filter(|g| s(g, "name").to_lowercase().contains(&a.words.to_lowercase())).map(|g| Hit {
                id: s(g, "id"), title: s(g, "name"), under: if g["owner"].is_null() { "Your server".into() } else { format!("{}'s server", s(g, "owner")) },
                at: None, how: How::Named, line: None, picture: None, open: ("gameServer".into(), json!({ "id": g["id"] })),
            }).collect()
        }
        _ => return Err("nothing is found in this app".into()),
    };
    let n = hits.len();
    hits.truncate(most);
    serde_json::to_value(Found { more: n > most, n: Some(n), hits, ..Found::default() }).map_err(|e| e.to_string())
}
