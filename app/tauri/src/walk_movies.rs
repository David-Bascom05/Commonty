// The walk's Movies library, made up: films and a show with two seasons,
// one episode part-way watched; every video is the walk's own sample file
// ("/walk/mv/<id>", walk::video), every picture one made once
use serde_json::{json, Value};

fn id(n: u32) -> String { format!("{n:032x}") }

fn place(at: u32, of: u32) -> Value { json!({ "at": at, "of": of, "when": 1_764_000_000, "device": "the app on Linux", "done": false, "started": at > 30 }) }

fn video(n: u32, title: u32, season: Option<u32>, episode: Option<u32>, name: &str, p: Value) -> Value {
    json!({ "id": id(n), "title": id(title), "season": season, "episode": episode, "size": 2_000_000, "name": name, "file": format!("{name}.mp4"),
        "overview": "", "runtime": 50, "still": if season.is_some() { Some(id(n)) } else { None }, "place": p })
}

fn title(n: u32, kind: &str, name: &str, year: u32, count: u32, art: bool) -> Value {
    json!({ "id": id(n), "kind": kind, "name": name, "year": year, "overview": "A made-up title for the walk.",
        "poster": art.then(|| id(n)), "backdrop": art.then(|| id(n + 1000)), "still": null, "count": count, "added": 1_764_000_000 - i64::from(n),
        "rating": null, "listed": false, "size": 2_000_000 })
}

const FILMS: [(u32, &str, u32); 8] = [(1, "Charade", 1963), (2, "Paris, Texas", 1984), (3, "Arrival", 2016), (4, "Heat", 1995),
    (5, "In the Mood for Love", 2000), (6, "Spirited Away", 2001), (7, "Rear Window", 1954), (8, "The Third Man", 1949)];
const SHOW: u32 = 50;

fn episodes() -> Vec<Value> {
    (1..=2).flat_map(|s| (1..=6).map(move |e| {
        let n = 100 + s * 10 + e;
        video(n, SHOW, Some(s), Some(e), &format!("Episode {e}"), if s == 2 && e == 4 { place(600, 3000) } else { Value::Null })
    })).collect()
}

fn library() -> Value {
    let mut titles = serde_json::Map::new();
    for (n, name, year) in FILMS { titles.insert(id(n), title(n, "film", name, year, 1, n % 3 != 0)); }
    titles.insert(id(SHOW), title(SHOW, "show", "Severance", 2022, 12, true));
    let film: serde_json::Map<String, Value> = FILMS.iter().map(|(n, name, _)| (id(*n), video(200 + n, *n, None, None, name, Value::Null))).collect();
    let ep = episodes().into_iter().find(|e| !e["place"].is_null()).unwrap_or_default();
    json!({ "token": "walk", "titles": titles, "continuing": [{ "title": id(SHOW), "video": ep.clone() }],
        "recent": FILMS.iter().map(|f| id(f.0)).collect::<Vec<_>>(), "shows": [id(SHOW)], "films": FILMS.iter().map(|f| id(f.0)).collect::<Vec<_>>(),
        "listed": [], "next": { id(SHOW): ep }, "film": film, "credit": true })
}

pub fn movies(action: &Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or("") {
        "open" | "refresh" => Ok(library()),
        "title" => {
            let l = library();
            let t = l["titles"][action["id"].as_str().unwrap_or("")].clone();
            if t.is_null() { return Err("no such title".into()); }
            if t["kind"] == "show" {
                Ok(json!({ "title": t, "seasons": [1, 2], "videos": episodes(), "next": id(124) }))
            } else {
                let v = l["film"][t["id"].as_str().unwrap_or("")].clone();
                Ok(json!({ "title": t, "seasons": [], "videos": [v.clone()], "next": v["id"] }))
            }
        }
        "importState" => Ok(json!({ "plan": [], "running": false, "done": 0, "total": 0, "bytes": 0, "of": 0, "current": "", "errors": [] })),
        _ => Ok(json!({ "ok": true })),
    }
}
