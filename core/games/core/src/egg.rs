//! An egg a member brings (games.md, A server from an egg), read into the
//! shape of the catalogue's games and held to the same checks. By the rules
//! `core/games/catalogue/resolve.py` reads the catalogue's own eggs with: the
//! two change together. Nothing of an egg runs or is fetched here.
use crate::catalogue::{check_game, is_inside, is_var, Commands, Game, Kind, Ours, Recipe, Setting, Steam};
use crate::idle::AutoStop;
use crate::settings::{is_credential, is_user_secret};
use crate::spec::BACKUP_EVERY;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The largest egg read, and the largest server description made of one: the
/// catalogue's largest is 18 KB
pub const EGG_MOST: usize = 1 << 20;
const GAME_MOST: usize = 256 << 10;

/// What a member reads before a server is made of an egg. What an egg does
/// not say (memory, cores, further ports, the world's folder) is a likely
/// start in `game`, for them to change
#[derive(Clone, Debug, PartialEq)]
pub struct Egg {
    pub game: Game,
    /// as the egg names them, so anything
    pub author: String,
}

fn ours(var: &str) -> Option<Ours> {
    Some(match var {
        "SERVER_NAME" | "SRV_NAME" | "HOSTNAME" | "SERVERNAME" => Ours::Name,
        "PASSWORD" | "SERVER_PASSWORD" | "SRV_PASSWORD" | "SERVER_PW" => Ours::Password,
        "MAX_PLAYERS" | "MAXPLAYERS" | "MAX_SLOTS" | "SLOTS" | "SERVER_MAX_PLAYERS" => Ours::Players,
        "WORLD" | "WORLD_NAME" | "LEVEL_NAME" | "SAVE_NAME" | "MAP" | "SRCDS_MAP" => Ours::World,
        _ => return None,
    })
}

// what a person never sees: logins, branches, paths; they keep their defaults
const HIDE: &[&str] = &[
    "SRCDS_APPID", "SRCDS_BETAID", "SRCDS_BETAPASS", "VALIDATE", "LD_LIBRARY_PATH", "CONSOLE_FILTER", "STEAM_USER", "STEAM_PASS",
    "STEAM_AUTH", "WINETRICKS_RUN", "WINDOWS_INSTALL", "INSTALL_FLAGS", "ADDITIONAL_ARGS", "SERVER_JARFILE", "BOX64_DYNAREC_SAFEFLAGS",
    "RCON_ENABLED", "RCON_PASSWORD", "RCON_PASS", "ADMIN_PASSWORD",
];
const APP_VARS: &[&str] = &["SRCDS_APPID", "APP_ID", "APPID", "STEAM_APPID"];

// newest Java in a server's image (guest.nix)
const JAVA: u32 = 21;
// what an egg's image is named after and no server's image has
const NOT_HERE: &[(&str, &str)] = &[
    ("nodejs", "Node.js"), ("node", "Node.js"), ("bun", "Bun"), ("go", "Go"), ("golang", "Go"), ("elixir", "Elixir"), ("erlang", "Erlang"), ("php", "PHP"), ("ruby", "Ruby"),
    ("box64", "an ARM computer"), ("mariadb", "MariaDB"), ("postgres", "PostgreSQL"), ("mongodb", "MongoDB"), ("redis", "Redis"),
];

fn is_port(var: &str) -> bool {
    var.ends_with("PORT") || var.starts_with("PORT_") || var.contains("_PORT_")
}

/// The words of an image's name after its registry: `yolks:java_17` is yolks,
/// java, 17
fn words(image: &str) -> Vec<String> {
    let last = image.rsplit('/').next().unwrap_or_default();
    last.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// What an image has that a server here does not
fn missing(image: &str) -> Option<String> {
    let w = words(image);
    if let Some(i) = w.iter().position(|w| w == "java") {
        let v = w.get(i + 1)?.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok()?;
        return (v > JAVA).then(|| format!("Java {v}"));
    }
    NOT_HERE.iter().find(|(n, _)| w.iter().any(|w| w == n)).map(|(_, said)| said.to_string())
}

// a value as the shell would have it
fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => u8::from(*b).to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

// a part eggs write as JSON, or as JSON in a string; PHP's empty list is an
// empty object
fn object(v: Option<&Value>, what: &str) -> Result<Map<String, Value>, String> {
    let bad = || format!("{what} can't be read");
    let v = match v {
        Some(Value::String(s)) if s.trim().is_empty() => return Ok(Map::new()),
        Some(Value::String(s)) => serde_json::from_str(s).map_err(|_| bad())?,
        Some(v) => v.clone(),
        None => return Ok(Map::new()),
    };
    match v {
        Value::Object(o) => Ok(o),
        Value::Array(a) if a.is_empty() => Ok(Map::new()),
        Value::Null => Ok(Map::new()),
        _ => Err(bad()),
    }
}

fn setting(v: &Value) -> Setting {
    let var = text(v.get("env_variable"));
    let rules: Vec<String> = match v.get("rules") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(|r| r.trim().to_string()).collect(),
        r => text(r).split('|').map(|r| r.trim().to_string()).collect(),
    };
    let has = |names: &[&str]| rules.iter().any(|r| names.contains(&r.as_str()));
    let kind = if has(&["boolean", "bool"]) {
        Kind::Bool
    } else if has(&["integer", "numeric", "int"]) || rules.iter().any(|r| r.starts_with("digits")) {
        Kind::Number
    } else {
        Kind::Text
    };
    let label = text(v.get("name"));
    let mut s = Setting {
        label: if label.is_empty() { var.clone() } else { label },
        default: text(v.get("default_value")),
        kind,
        help: text(v.get("description")),
        editable: v.get("user_editable").is_none_or(|e| !matches!(text(Some(e)).as_str(), "" | "0" | "false")) && !HIDE.contains(&var.as_str()),
        required: has(&["required"]),
        choices: rules.iter().rev().find_map(|r| r.strip_prefix("in:")).map(|c| c.split(',').map(String::from).collect()),
        max_len: rules.iter().rev().find_map(|r| r.strip_prefix("max:")).filter(|_| kind != Kind::Number).and_then(|m| m.parse().ok()),
        ours: None,
        var,
    };
    if is_user_secret(&s) {
        // the member's to give: never the egg's
        s.default.clear();
    }
    if is_credential(&s) {
        s.kind = Kind::Password;
    }
    if s.var == "AUTO_UPDATE" {
        (s.label, s.default, s.kind) = ("Update on start".into(), "0".into(), Kind::Bool);
    }
    // a PASSWORD may be for telnet or rcon: then it keeps the egg's label
    let said = format!("{} {}", s.label, s.help).to_ascii_lowercase();
    s.ours = ours(&s.var).filter(|o| *o != Ours::Password || !["rcon", "telnet", "admin"].iter().any(|w| said.contains(w)));
    if let Some(o) = s.ours {
        s.label = match o { Ours::Name => "Server name", Ours::Password => "Password", Ours::Players => "Players", Ours::World => "World" }.into();
    }
    s
}

// each port the egg names, with its number, or the next free one
fn ports(vars: &BTreeMap<String, String>) -> BTreeMap<String, u16> {
    let given = |k: &str| vars.get(k).and_then(|v| v.trim().parse::<u16>().ok()).filter(|p| *p != 0);
    let server = given("SERVER_PORT").unwrap_or(27015);
    let mut out: BTreeMap<String, u16> = vars.keys().filter(|k| is_port(k)).filter_map(|k| Some((k.clone(), given(k)?))).collect();
    out.insert("SERVER_PORT".into(), server);
    let mut used: BTreeSet<u16> = out.values().copied().collect();
    for k in vars.keys().filter(|k| is_port(k)) {
        if out.contains_key(k) {
            continue;
        }
        if let Some(p) = (server..=u16::MAX).chain(1024..server).find(|p| !used.contains(p)) {
            used.insert(p);
            out.insert(k.clone(), p);
        }
    }
    out
}

/// An egg as Pterodactyl or Pelican writes it, in JSON. The reason, for a
/// person, if no server can be made of it
pub fn read(bytes: &[u8]) -> Result<Egg, String> {
    if bytes.len() > EGG_MOST {
        return Err("this file is too large for an egg".into());
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let d: Value = serde_json::from_slice(bytes).map_err(|_| "this is not an egg: it is not JSON")?;
    let startup = match (d.get("startup"), d.get("startup_commands")) {
        (Some(Value::String(s)), _) => s.clone(),
        (_, Some(Value::Object(o))) => o.values().next().map(|v| text(Some(v))).unwrap_or_default(),
        _ => String::new(),
    };
    let name = text(d.get("name")).trim().to_string();
    let (Some(Value::Array(vars)), false, false) = (d.get("variables"), startup.trim().is_empty(), name.is_empty()) else {
        return Err("this is not an egg: an egg has a name, a startup line and variables".into());
    };

    // one image is picked from those it names: one that can run here will do
    let images: Vec<String> = match (d.get("docker_images"), d.get("images"), d.get("image")) {
        (Some(Value::Object(o)), _, _) => o.values().map(|v| text(Some(v))).collect(),
        (_, Some(Value::Array(a)), _) => a.iter().map(|v| text(Some(v))).collect(),
        (_, _, i) => vec![text(i)],
    };
    let lacks: Vec<Option<String>> = images.iter().map(|i| missing(i)).collect();
    if let Some(Some(first)) = lacks.first().filter(|_| lacks.iter().all(Option::is_some)) {
        return Err(format!("this egg needs {first}, which a server here does not have"));
    }

    let mut values = BTreeMap::new();
    let mut settings: Vec<Setting> = vec![];
    for v in vars {
        let var = text(v.get("env_variable"));
        if !is_var(&var) {
            return Err(format!("the egg's variable {var:?} has a name no variable can have"));
        }
        // an egg may name a variable twice: the first stands
        if values.contains_key(&var) {
            continue;
        }
        if !is_port(&var) {
            settings.push(setting(v));
        }
        values.insert(var, text(v.get("default_value")));
    }

    let config = object(d.get("config"), "the egg's config")?;
    let files = object(config.get("files"), "the egg's list of config files")?;
    for f in files.keys() {
        // the server's folder is the root an egg's paths are read from
        if !is_inside(f.trim_start_matches("./").trim_start_matches('/')) {
            return Err(format!("the egg writes to {f:?}, which is outside the server's folder"));
        }
    }
    let ready = match object(config.get("startup"), "what the egg says of a server that is up")?.get("done") {
        Some(Value::Array(a)) => a.first().map(|v| text(Some(v))),
        v => v.map(|v| text(Some(v))),
    };
    let stop = text(config.get("stop"));
    let slug: String = name.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    let slug = slug.chars().take(50).collect::<String>();
    let game = Game {
        // no game of the catalogue's: what is known of those by their id is
        // not true of this one
        id: format!("own-{slug}").trim_end_matches('-').to_string(),
        name,
        description: text(d.get("description")).trim().to_string(),
        source: "own".into(),
        egg: text(d.get("uuid")),
        steam: Steam { app: APP_VARS.iter().find_map(|k| values.get(*k)).and_then(|v| v.trim().parse().ok()), game: None },
        cover: false,
        wine: images.iter().any(|i| ["wine", "proton"].iter().any(|w| i.to_ascii_lowercase().contains(w))),
        memory_mib: 4096,
        cores: 2,
        disk_bytes: None,
        recipe: Recipe {
            startup,
            ready: ready.filter(|r| !r.is_empty()),
            stop: if stop.is_empty() { "^C".into() } else { stop },
            files: Value::Object(files),
            install: text(d.pointer("/scripts/installation/script")),
        },
        settings,
        ports: ports(&values),
        join: None,
        world: vec![],
        mods: None,
        rcon: None,
        commands: Commands::default(),
        whitelist: None,
        implicit_ports: BTreeMap::new(),
        auto_stop: AutoStop::default(),
        backup_secs: BACKUP_EVERY,
    };
    check_game(&game).map_err(|e| format!("this egg can't be used: {e}"))?;
    if serde_json::to_vec(&game).map_or(true, |b| b.len() > GAME_MOST) {
        return Err("this egg's scripts are too long".into());
    }
    Ok(Egg { game, author: text(d.get("author")) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::bundled;
    use serde_json::json;

    fn egg(change: impl FnOnce(&mut Value)) -> Value {
        let mut e = json!({
            "meta": { "version": "PTDL_v2" }, "name": "My Game: Server", "author": "someone@example.org", "description": "A game\n",
            "docker_images": { "Debian": "ghcr.io/parkervcp/yolks:debian" }, "startup": "./game -port {{SERVER_PORT}} -name \"{{SERVER_NAME}}\"",
            "config": { "files": "{\"cfg/game.ini\": {\"parser\": \"ini\", \"find\": {\"port\": \"{{server.build.default.port}}\"}}}", "startup": "{\"done\": [\"Ready\", \"Up\"]}", "logs": "{}", "stop": "" },
            "scripts": { "installation": { "script": "echo hi", "container": "debian", "entrypoint": "bash" } },
            "variables": [
                { "name": "Name", "description": "shown to players", "env_variable": "SERVER_NAME", "default_value": "A server", "user_editable": true, "rules": "required|string|max:40" },
                { "name": "Query", "env_variable": "QUERY_PORT", "default_value": "", "user_editable": false, "rules": ["nullable"] },
                { "name": "Login token", "env_variable": "GSLT", "default_value": "abc", "user_editable": 1, "rules": "nullable|string" },
                { "name": "Mode", "env_variable": "MODE", "default_value": "easy", "user_editable": true, "rules": "required|in:easy,hard" },
                { "name": "Again", "env_variable": "MODE", "default_value": "hard", "user_editable": true, "rules": "" },
            ],
        });
        change(&mut e);
        e
    }
    fn reads(e: &Value) -> Result<Egg, String> {
        read(e.to_string().as_bytes())
    }

    #[test]
    fn an_egg_becomes_a_game() {
        let e = reads(&egg(|_| {})).unwrap();
        let g = &e.game;
        assert_eq!((e.author.as_str(), g.id.as_str(), g.name.as_str(), g.description.as_str()), ("someone@example.org", "own-my-game-server", "My Game: Server", "A game"));
        assert_eq!((g.recipe.ready.as_deref(), g.recipe.stop.as_str(), g.recipe.install.as_str(), g.wine), (Some("Ready"), "^C", "echo hi", false));
        assert_eq!(g.recipe.files["cfg/game.ini"]["parser"], "ini");
        assert_eq!(g.ports, BTreeMap::from([("SERVER_PORT".to_string(), 27015), ("QUERY_PORT".to_string(), 27016)]));
        let s = |v: &str| g.settings.iter().find(|s| s.var == v).unwrap();
        assert_eq!((s("SERVER_NAME").ours, s("SERVER_NAME").max_len, s("SERVER_NAME").required), (Some(Ours::Name), Some(40), true));
        assert_eq!((s("GSLT").kind, s("GSLT").default.as_str(), s("GSLT").editable), (Kind::Password, "", true));
        assert_eq!((s("MODE").default.as_str(), s("MODE").choices.clone().unwrap()), ("easy", vec!["easy".to_string(), "hard".to_string()]));
        assert_eq!(g.settings.len(), 3);
        let env = crate::settings::environment(g, &BTreeMap::new(), &mut |b| b.fill(3)).unwrap();
        assert_eq!((env["SERVER_NAME"].as_str(), env["QUERY_PORT"].as_str()), ("A server", "27016"));
    }

    // Pelican's own form, and what PHP makes of nothing
    #[test]
    fn the_forms_eggs_come_in() {
        let e = reads(&egg(|e| {
            e.as_object_mut().unwrap().remove("startup");
            e["startup_commands"] = json!({ "Default": "./game" });
            e["config"] = json!({ "files": [], "startup": { "done": "Up" }, "stop": "stop" });
            e["docker_images"] = json!({ "Wine": "ghcr.io/parkervcp/yolks:wine_latest", "Java 25": "x/yolks:java_25" });
        }))
        .unwrap();
        assert_eq!((e.game.recipe.startup.as_str(), e.game.recipe.ready.as_deref(), e.game.recipe.stop.as_str(), e.game.wine), ("./game", Some("Up"), "stop", true));
        assert_eq!(e.game.recipe.files, json!({}));
        let mut with_bom = b"\xef\xbb\xbf".to_vec();
        with_bom.extend(egg(|_| {}).to_string().bytes());
        assert!(read(&with_bom).is_ok());
    }

    #[test]
    fn what_cannot_be_a_server_is_refused_with_the_reason() {
        let no = |e: Value, why: &str| {
            let said = reads(&e).unwrap_err();
            assert!(said.contains(why), "{said}");
        };
        assert!(read(b"name: yaml").unwrap_err().contains("not JSON"));
        assert!(read(&vec![b' '; EGG_MOST + 1]).unwrap_err().contains("too large"));
        no(json!([]), "not an egg");
        no(egg(|e| e["startup"] = json!(" ")), "not an egg");
        no(egg(|e| e["variables"] = json!(null)), "not an egg");
        for path in ["../../etc/passwd", "/../x", "a/../../b", "./"] {
            no(egg(|e| e["config"]["files"] = json!({ path: { "parser": "file" } })), "outside the server's folder");
        }
        no(egg(|e| e["config"]["files"] = json!("{oops")), "config files can't be read");
        no(egg(|e| e["variables"][0]["env_variable"] = json!("A; rm -rf /")), "no variable can have");
        no(egg(|e| e["docker_images"] = json!({ "a": "ghcr.io/parkervcp/yolks:nodejs_18" })), "needs Node.js");
        no(egg(|e| e["docker_images"] = json!({ "a": "ghcr.io/parkervcp/yolks:java_25" })), "needs Java 25");
        no(egg(|e| e["scripts"]["installation"]["script"] = json!("x".repeat(GAME_MOST))), "too long");
        no(egg(|e| e["name"] = json!("n".repeat(101))), "its name");
        // the game Rust's image is no Rust compiler's, and Java 21 is here
        for ok in ["ghcr.io/parkervcp/games:rust", "ghcr.io/parkervcp/yolks:java_21", "ghcr.io/parkervcp/yolks:java_8j9", "ghcr.io/parkervcp/steamcmd:debian"] {
            assert!(reads(&egg(|e| e["docker_images"] = json!({ "a": ok }))).is_ok(), "{ok}");
        }
    }

    // an egg never takes a catalogue game's place, nor what is known of it
    #[test]
    fn an_egg_is_no_game_of_the_catalogue() {
        let e = reads(&egg(|e| e["name"] = json!("Project Zomboid"))).unwrap();
        assert!(bundled().game(&e.game.id).is_none() && crate::spec::named_worlds(&e.game).is_none());
        assert_eq!(reads(&egg(|e| e["name"] = json!("ゲーム"))).unwrap().game.id, "own");
    }

    #[test]
    fn ports_with_no_number_take_the_next_free_one() {
        let of = |l: &[(&str, &str)]| ports(&l.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
        let p = of(&[("SERVER_PORT", "65535"), ("A_PORT", ""), ("B_PORT", "70000"), ("C_PORT", "1024")]);
        assert_eq!((p["SERVER_PORT"], p["A_PORT"], p["B_PORT"], p["C_PORT"]), (65535, 1025, 1026, 1024));
    }

    // every game of the catalogue, written as an egg again: the reader finds
    // in it what the catalogue's own maker did
    #[test]
    fn the_catalogues_eggs_read_as_the_catalogue_has_them() {
        for g in bundled().games {
            let mut vars: Vec<Value> = g.settings.iter().map(|s| {
                let mut rules = vec![if s.required { "required" } else { "nullable" }.to_string()];
                rules.push(match s.kind { Kind::Number => "numeric", Kind::Bool => "boolean", _ => "string" }.into());
                rules.extend(s.choices.as_ref().map(|c| format!("in:{}", c.join(","))));
                rules.extend(s.max_len.map(|m| format!("max:{m}")));
                json!({ "name": s.label, "description": s.help, "env_variable": s.var, "default_value": s.default, "user_editable": s.editable, "rules": rules.join("|") })
            }).collect();
            vars.extend(g.ports.iter().map(|(k, p)| json!({ "name": k, "env_variable": k, "default_value": p.to_string(), "rules": "required" })));
            let e = json!({
                "name": g.name, "description": g.description, "variables": vars, "startup": g.recipe.startup,
                "docker_images": { "one": if g.wine { "ghcr.io/parkervcp/yolks:wine_latest" } else { "ghcr.io/parkervcp/steamcmd:debian" } },
                "config": { "files": g.recipe.files.to_string(), "startup": json!({ "done": g.recipe.ready }).to_string(), "stop": g.recipe.stop },
                "scripts": { "installation": { "script": g.recipe.install } },
            });
            let read = reads(&e).unwrap_or_else(|why| panic!("{}: {why}", g.id)).game;
            assert_eq!(read.recipe, g.recipe, "{}", g.id);
            assert_eq!((read.ports, read.wine, read.steam.app), (g.ports, g.wine, g.steam.app), "{}", g.id);
            assert_eq!(read.settings.len(), g.settings.len(), "{}", g.id);
            for (a, b) in read.settings.iter().zip(&g.settings) {
                // an admin password the maker adds itself (resolve.py) is no egg's
                let b = Setting { editable: b.editable && !HIDE.contains(&b.var.as_str()), ..b.clone() };
                assert_eq!(*a, b, "{}", g.id);
            }
        }
    }
}
