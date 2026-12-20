// The walk's game servers, made up: david's Valheim running, sam's Minecraft
// he is invited to, and a new server that comes up a moment after Start
use serde_json::{json, Value};
use std::sync::Mutex;

struct Server {
    id: String,
    name: String,
    game: String,
    owner: Option<String>,
    state: &'static str,
    started: Option<std::time::Instant>,
    settings: Value,
    invited: Vec<Value>,
    chips: Vec<(String, u64)>,
    mods: Vec<Value>,
    worlds: Vec<Value>,
    console: Vec<String>,
    auto_stop: (bool, u64),
    backup_secs: u64,
    memory_mib: u64,
}

static WORLD: Mutex<Vec<Server>> = Mutex::new(Vec::new());

/// The walk's covers, made here so the walk never reaches Steam: a picture
/// for every store id, so the covers fade in over the games' name tiles.
pub fn cover(path: &str) -> Result<(Vec<u8>, &'static str, bool), String> {
    let id = crate::games_covers::store_id(path).ok_or("no such cover")?;
    let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='600' height='900'><rect width='600' height='900' fill='#{:06x}'/><text x='40' y='860' font-size='60' fill='#fff'>{id}</text></svg>", id.wrapping_mul(2654435761) & 0x7f7f7f);
    Ok((svg.into_bytes(), "image/svg+xml", true))
}
static INVITES: Mutex<u32> = Mutex::new(0);

fn server(id: &str, name: &str, game: &str, owner: Option<&str>, memory_mib: u64) -> Server {
    Server {
        id: id.into(),
        name: name.into(),
        game: game.into(),
        owner: owner.map(String::from),
        state: "running",
        started: None,
        settings: json!({ "SERVER_NAME": name, "WORLD": "Midgard" }),
        invited: vec![json!({ "id": "g-sam", "name": "Sam", "guest": true }), json!({ "id": "ana", "name": "ana", "guest": false })],
        chips: vec![("ana".into(), 2048)],
        mods: vec![json!({ "name": "Jotunn", "on": true, "version": "2.20.1" })],
        worlds: vec![json!({ "id": 3, "label": "Backup 3", "when": "today 18:05" }), json!({ "id": 2, "label": "Backup 2", "when": "today 17:50" })],
        console: vec!["Game server connected".into(), "Got connection SteamID 7656".into()],
        auto_stop: (true, 15 * 60),
        backup_secs: 15 * 60,
        memory_mib,
    }
}

fn seeded() -> std::sync::MutexGuard<'static, Vec<Server>> {
    let mut w = WORLD.lock().unwrap_or_else(|e| e.into_inner());
    if w.is_empty() {
        w.push(server("valheim1", "Midgard", "valheim-bepinex", None, 4096));
        w.push(server("mc-sam", "Sam's world", "minecraft", Some("sam"), 3072));
    }
    w
}

fn state(s: &Server) -> Value {
    let st = match (s.state, s.started) {
        ("starting", Some(t)) if t.elapsed().as_millis() > 1500 => "running",
        (st, _) => st,
    };
    let (label, tone) = match st {
        "running" => ("running", "ok"),
        "starting" => ("starting", "working"),
        "failed" => ("failed", "broken"),
        "asleep" => ("asleep", "off"),
        _ => ("stopped", "off"),
    };
    json!({ "state": st, "label": label, "tone": tone })
}

fn short(s: &Server) -> Value {
    json!({ "id": s.id, "name": s.name, "game": s.game, "owner": s.owner, "state": state(s) })
}

fn full(s: &Server) -> Value {
    let mine = s.owner.is_none();
    let total: u64 = s.chips.iter().map(|c| c.1).sum();
    json!({
        "id": s.id, "name": s.name, "game": s.game, "owner": s.owner, "state": state(s),
        "address": format!("{}.{}.internal", s.id, s.owner.as_deref().unwrap_or("david")),
        "port": if s.game == "minecraft" { 25565 } else { 2456 },
        "settings": s.settings, "autoStop": { "enabled": s.auto_stop.0, "afterSecs": s.auto_stop.1 }, "backupSecs": s.backup_secs,
        "online": if state(s)["state"] == "running" { json!(["ana"]) } else { json!([]) },
        "invited": s.invited, "worlds": s.worlds, "mods": s.mods,
        "needs": { "memory_mib": s.memory_mib }, "fits": total + 4096 >= s.memory_mib,
        "chips": { "total": { "memory_mib": total }, "list": if mine { json!(s.chips.iter().map(|c| json!({ "name": c.0, "memory_mib": c.1 })).collect::<Vec<_>>()) } else { Value::Null },
                   "mine": s.chips.iter().any(|c| c.0 == "david") },
        "can": { "startStop": mine, "settings": mine, "console": mine, "kick": mine, "invite": mine, "mods": mine, "worlds": mine, "chipIn": true },
    })
}

pub fn games(action: &Value) -> Result<Value, String> {
    let mut w = seeded();
    let id = action["id"].as_str().unwrap_or_default().to_string();
    let find = |w: &mut Vec<Server>| -> Result<usize, String> { w.iter().position(|s| s.id == id).ok_or_else(|| "no such server".to_string()) };
    match action["do"].as_str().unwrap_or_default() {
        "servers" => Ok(json!({
            "mine": w.iter().filter(|s| s.owner.is_none()).map(short).collect::<Vec<_>>(),
            "invited": w.iter().filter(|s| s.owner.is_some()).map(short).collect::<Vec<_>>(),
        })),
        "server" => {
            let i = find(&mut w)?;
            Ok(full(&w[i]))
        }
        "create" => {
            let game = action["game"].as_str().unwrap_or_default();
            let name = action["settings"]["SERVER_NAME"].as_str().filter(|n| !n.is_empty()).unwrap_or(game).to_string();
            let mut s = server(&format!("{game}{}", w.len() + 1), &name, game, None, 2048);
            s.state = "starting";
            s.started = Some(std::time::Instant::now());
            s.invited.clear();
            s.chips.clear();
            s.mods.clear();
            s.worlds.clear();
            let out = short(&s);
            w.push(s);
            Ok(out)
        }
        "start" | "stop" => {
            let i = find(&mut w)?;
            let start = action["do"] == "start";
            w[i].state = if start { "starting" } else { "stopped" };
            w[i].started = start.then(std::time::Instant::now);
            Ok(json!({}))
        }
        "configure" => {
            let i = find(&mut w)?;
            if let Some(m) = action["settings"].as_object() {
                for (k, v) in m {
                    w[i].settings[k] = v.clone();
                }
            }
            let stop = &action["autoStop"];
            w[i].auto_stop = (stop["enabled"].as_bool().unwrap_or(true), stop["afterSecs"].as_u64().unwrap_or(15 * 60));
            w[i].backup_secs = action["backupSecs"].as_u64().unwrap_or(15 * 60);
            Ok(json!({}))
        }
        "invite" => {
            let mut n = INVITES.lock().unwrap_or_else(|e| e.into_inner());
            *n += 1;
            Ok(json!({ "link": format!("https://commonty.org/join#guest-{id}-{:04}", *n) }))
        }
        "revoke" => {
            let i = find(&mut w)?;
            let who = action["who"].as_str().unwrap_or_default().to_string();
            w[i].invited.retain(|p| p["id"] != who.as_str());
            Ok(json!({}))
        }
        "chipIn" => {
            let i = find(&mut w)?;
            w[i].chips.push(("david".into(), action["memoryMib"].as_u64().unwrap_or(1024)));
            Ok(json!({}))
        }
        "takeBack" => {
            let i = find(&mut w)?;
            w[i].chips.retain(|c| c.0 != "david");
            Ok(json!({}))
        }
        "backUp" => {
            let i = find(&mut w)?;
            let n = w[i].worlds.len() + 1;
            w[i].worlds.insert(0, json!({ "id": n, "label": format!("Backup {n}"), "when": "just now" }));
            Ok(json!({}))
        }
        "rollBack" => Ok(json!({})),
        "console" => {
            let i = find(&mut w)?;
            let after = action["after"].as_u64().unwrap_or(0) as usize;
            let lines: Vec<Value> = w[i].console.iter().enumerate().skip(after).map(|(n, l)| json!([n, l])).collect();
            Ok(json!({ "lines": lines, "next": w[i].console.len() }))
        }
        "command" => {
            let i = find(&mut w)?;
            let line = action["line"].as_str().unwrap_or_default().to_string();
            w[i].console.push(format!("> {line}"));
            Ok(json!({ "answer": "" }))
        }
        "kick" | "ban" => Ok(json!({ "answer": "" })),
        "modSearch" => Ok(json!([
            { "name": "BepInExPack Valheim", "version": "5.4.2202", "project": "denikson/BepInExPack_Valheim" },
            { "name": "ValheimPlus", "version": "0.9.13", "project": "valheimPlus/ValheimPlus" },
        ])),
        "modInstall" => {
            let i = find(&mut w)?;
            let m = &action["mod"];
            w[i].mods.push(json!({ "name": m["name"], "on": true, "version": m["version"] }));
            Ok(json!({ "restart": true }))
        }
        "modSwitch" => {
            let i = find(&mut w)?;
            let name = action["name"].clone();
            for m in w[i].mods.iter_mut().filter(|m| m["name"] == name) {
                m["on"] = action["on"].clone();
            }
            Ok(json!({ "restart": true }))
        }
        "modRemove" => {
            let i = find(&mut w)?;
            let name = action["name"].clone();
            w[i].mods.retain(|m| m["name"] != name);
            Ok(json!({}))
        }
        other => Err(format!("no games action {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_walks_servers_answer() {
        let l = games(&json!({ "do": "servers" })).unwrap();
        assert_eq!(l["mine"].as_array().unwrap().len(), 1);
        assert_eq!(l["invited"].as_array().unwrap().len(), 1);
        let s = games(&json!({ "do": "create", "game": "terraria", "settings": {} })).unwrap();
        assert_eq!(s["id"], "terraria3");
        let full = games(&json!({ "do": "server", "id": "terraria3" })).unwrap();
        assert_eq!(full["address"], "terraria3.david.internal");
        assert!(games(&json!({ "do": "console", "id": "valheim1", "after": 0 })).unwrap()["lines"].as_array().unwrap().len() == 2);
    }
}
