//! A game server's settings as its box keeps them, and the spec the box
//! hands the server's runner at each start (games.md, Running a server;
//! compute.md, Interfaces for other services). The owner's app sends
//! `Settings`; the box checks them here, makes the server's environment once
//! (so a password made for it stays), and keeps both as `Kept`. A spec is
//! made from the kept settings and the catalogue, never from what the VM says.
use crate::catalogue::{self, Catalogue, Game, ModSource, Mods};
use crate::idle::AutoStop;
use crate::settings::{self, Env};
use crate::start;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// How often the runner copies the world out, unless the server says otherwise.
pub const BACKUP_EVERY: u64 = 15 * 60;
pub const AUTO_STOP_MIN: u64 = 60;
pub const AUTO_STOP_MAX: u64 = 24 * 3600;
pub const BACKUP_MIN: u64 = 5 * 60;
pub const BACKUP_MAX: u64 = 24 * 3600;

/// What the box hands the VM: the game's recipe, the server's settings, and
/// when it stops itself and backs its world up. A server's runner is as old
/// as the server: it is given this as `Told`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(from = "Told", into = "Told")]
pub struct Spec {
    pub game: Game,
    pub env: Env,
    pub update_on_start: bool,
    // the memory the VM was given, for the eggs' SERVER_MEMORY
    pub memory_mib: u32,
    pub auto_stop: AutoStop,
    pub backup_every_secs: u64,
    pub purpose: Purpose,
}

/// What the VM is up for. A runner of before this plays, whatever it is told
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    #[default]
    Play,
    /// from another box: the game installed and kept off, its world put in
    Arrive,
    /// to another box: the game kept off, its world taken out
    Leave,
}

/// A spec as it is written for a runner of any release. A runner refuses a
/// spec whole for one word in `game` it can't read, and its server does not
/// start; what is beside `game` it passes over. So `game` stays what every
/// released runner reads (tests/runner_v*.rs), and what came later goes beside
/// it, where a runner that can't read it goes without.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Told {
    game: Game,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mods: Option<Value>,
    // the start line and stop as they are, over the ones in `game`, which are
    // for a runner of before this (`start::before`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    own: Option<Own>,
    env: Env,
    #[serde(default)]
    update_on_start: bool,
    memory_mib: u32,
    #[serde(default)]
    auto_stop: AutoStop,
    #[serde(default = "backup_every")]
    backup_every_secs: u64,
    #[serde(default, skip_serializing_if = "is_play")]
    purpose: Purpose,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Own {
    startup: String,
    stop: String,
}

fn is_play(p: &Purpose) -> bool {
    *p == Purpose::Play
}

/// A game's mods as the runners of 0.46 to 0.48 know them
fn first_known(m: &Mods) -> Option<Mods> {
    matches!(m.source, ModSource::Modrinth | ModSource::Thunderstore | ModSource::Files).then(|| Mods {
        source: m.source,
        found: None,
        folder: m.folder.clone(),
        loader: m.loader.clone(),
        community: m.community.clone(),
        build: None,
        players: Default::default(),
        kind: Default::default(),
        ext: vec![],
        list: None,
        tell: vec![],
        ids: None,
    })
}

impl From<Spec> for Told {
    fn from(s: Spec) -> Told {
        let mods = s.game.mods.as_ref().and_then(|m| serde_json::to_value(m).ok());
        let mut game = Game { mods: s.game.mods.as_ref().and_then(first_known), ..s.game };
        let (startup, stop) = start::before(&game.recipe);
        let own = (startup != game.recipe.startup).then(|| Own { startup: std::mem::replace(&mut game.recipe.startup, startup), stop: std::mem::replace(&mut game.recipe.stop, stop) });
        Told { game, mods, own, env: s.env, update_on_start: s.update_on_start, memory_mib: s.memory_mib, auto_stop: s.auto_stop, backup_every_secs: s.backup_every_secs, purpose: s.purpose }
    }
}

impl From<Told> for Spec {
    fn from(t: Told) -> Spec {
        let mut game = t.game;
        if let Some(own) = t.own {
            (game.recipe.startup, game.recipe.stop) = (own.startup, own.stop);
        }
        if let Some(mods) = t.mods {
            // of a newer box: mods this runner can't read are none here, and the game runs
            game.mods = serde_json::from_value(mods).ok();
            if catalogue::check_game(&game).is_err() {
                game.mods = None;
            }
        }
        Spec { game, env: t.env, update_on_start: t.update_on_start, memory_mib: t.memory_mib, auto_stop: t.auto_stop, backup_every_secs: t.backup_every_secs, purpose: t.purpose }
    }
}

fn backup_every() -> u64 {
    BACKUP_EVERY
}

/// The game a server runs: one of the catalogue's, or the owner's own egg.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Choice {
    Catalogue(String),
    Custom(Box<Game>),
}

/// A server's settings as its owner's app sends them.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub game: Choice,
    /// the settings form's values, by variable
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    #[serde(default)]
    pub update_on_start: bool,
    /// None: the game's default
    #[serde(default)]
    pub auto_stop: Option<bool>,
    #[serde(default)]
    pub auto_stop_after_secs: Option<u64>,
    #[serde(default)]
    pub backup_every_secs: Option<u64>,
}

/// What the box keeps: the settings and the environment made from them.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    pub settings: Settings,
    pub env: Env,
}

/// A game's own auto-stop and backup interval, when its server sets neither.
pub fn defaults(game: &Game) -> (AutoStop, u64) {
    (game.auto_stop, game.backup_secs)
}

pub fn game_of<'a>(catalogue: &'a Catalogue, choice: &'a Choice) -> Result<&'a Game, String> {
    match choice {
        Choice::Catalogue(id) => catalogue.game(id).ok_or_else(|| format!("no game {id:?} in the catalogue")),
        Choice::Custom(g) => {
            catalogue::check_game(g).map_err(|e| e.to_string())?;
            Ok(g)
        }
    }
}

/// A game that keeps each world in a folder of its name and plays the one a
/// setting names
pub struct Named {
    pub var: &'static str,
    // the folder of the worlds' folders
    pub worlds: &'static str,
    // which one is played, written by the runner; every backup has it
    pub mark: &'static str,
}

pub fn named_worlds(game: &Game) -> Option<Named> {
    named(&game.id)
}

fn named(id: &str) -> Option<Named> {
    (id == "project-zomboid").then_some(Named { var: "SERVER_NAME", worlds: ".cache/Saves/Multiplayer", mark: ".cache/Server/.commonty-world" })
}

/// The folder of the world its settings say a server plays
pub fn world_played(kept: &Kept) -> Option<String> {
    let Choice::Catalogue(id) = &kept.settings.game else { return None };
    let named = named(id)?;
    Some(format!("{}/{}/", named.worlds, kept.env.get(named.var)?))
}

// Zomboid's -servername is nowhere shown: it names the world's folder and the
// server's files. The form's name is kept beside it, so a new one leaves the
// world where it is
fn world_name(game: &Game) -> Option<&crate::catalogue::Setting> {
    let named = named_worlds(game)?;
    game.settings.iter().find(|s| s.var == named.var)
}

/// The owner's new settings checked, and the environment made: from the
/// kept one when the game is the same (its passwords stay unless changed),
/// afresh otherwise. `random` fills a buffer with secure random bytes.
pub fn configure(catalogue: &Catalogue, old: Option<&Kept>, new: Settings, random: &mut dyn FnMut(&mut [u8])) -> Result<Kept, String> {
    let game = game_of(catalogue, &new.game)?;
    if let Some(s) = new.auto_stop_after_secs {
        if !(AUTO_STOP_MIN..=AUTO_STOP_MAX).contains(&s) {
            return Err("auto-stop waits between a minute and a day".into());
        }
    }
    if let Some(s) = new.backup_every_secs {
        if !(BACKUP_MIN..=BACKUP_MAX).contains(&s) {
            return Err("backups every five minutes to once a day".into());
        }
    }
    let mut env = match old {
        Some(k) if k.settings.game == new.game => {
            let mut env = k.env.clone();
            settings::apply(game, &mut env, &new.settings).map_err(|e| e.to_string())?;
            env
        }
        _ => settings::environment(game, &new.settings, random).map_err(|e| e.to_string())?,
    };
    if let Some(s) = world_name(game) {
        let was = old.filter(|k| k.settings.game == new.game).and_then(|k| k.env.get(&s.var));
        env.insert(s.var.clone(), was.unwrap_or(&s.default).clone());
    }
    // what is kept of the form: every value it shows, passwords only in env
    let mut chosen = old.filter(|k| k.settings.game == new.game).map(|k| k.settings.settings.clone()).unwrap_or_default();
    for (var, v) in &new.settings {
        let secret = game.settings.iter().any(|s| &s.var == var && (settings::is_credential(s) || settings::is_user_secret(s)));
        if !secret {
            chosen.insert(var.clone(), v.trim().to_string());
        }
    }
    Ok(Kept { settings: Settings { settings: chosen, ..new }, env })
}

// a setting the catalogue got after this server was made has no value here:
// a config file's line for it stays as its owner has it
fn leave_unset(game: &mut Game, env: &Env) {
    let unset: Vec<String> = game.settings.iter().filter(|s| !env.contains_key(&s.var)).map(|s| format!(".{}}}}}", s.var)).collect();
    for file in game.recipe.files.as_object_mut().into_iter().flat_map(|f| f.values_mut()) {
        if let Some(find) = file.get_mut("find").and_then(Value::as_object_mut) {
            find.retain(|_, v| !v.as_str().is_some_and(|v| unset.iter().any(|u| v.contains(u))));
        }
    }
}

/// The spec for the server's next start.
pub fn spec(catalogue: &Catalogue, kept: &Kept, memory_mib: u32) -> Result<Spec, String> {
    let mut game = game_of(catalogue, &kept.settings.game)?.clone();
    leave_unset(&mut game, &kept.env);
    let (auto, every) = defaults(&game);
    let s = &kept.settings;
    Ok(Spec {
        env: kept.env.clone(),
        update_on_start: s.update_on_start,
        memory_mib,
        auto_stop: AutoStop {
            enabled: s.auto_stop.unwrap_or(auto.enabled),
            after_secs: s.auto_stop_after_secs.unwrap_or(auto.after_secs),
        },
        backup_every_secs: s.backup_every_secs.unwrap_or(every),
        purpose: Purpose::Play,
        game,
    })
}

/// The kept settings as the app shows them: the form's values apart from the
/// server's credentials, which only its owner sees (access::Action::Secrets).
pub fn shown(catalogue: &Catalogue, kept: &Kept) -> Result<Value, String> {
    let game = game_of(catalogue, &kept.settings.game)?;
    let secret_vars: Vec<&str> = game
        .settings
        .iter()
        .filter(|s| settings::is_credential(s) || settings::is_user_secret(s))
        .map(|s| s.var.as_str())
        .chain(game.rcon.as_ref().and_then(|r| r.password_var.as_deref()))
        .collect();
    let values: BTreeMap<&str, &str> = game
        .settings
        .iter()
        .filter(|s| s.editable && !secret_vars.contains(&s.var.as_str()))
        .filter_map(|s| {
            let named = world_name(game).filter(|w| w.var == s.var).and_then(|w| kept.settings.settings.get(&w.var));
            Some((s.var.as_str(), named.or_else(|| kept.env.get(&s.var))?.as_str()))
        })
        .collect();
    let secrets: Vec<Value> = settings::secrets(game, &kept.env).into_iter().map(|(label, value)| json!({"label": label, "value": value})).collect();
    let (auto, every) = defaults(game);
    let s = &kept.settings;
    let mut shown = json!({
        "game": match &s.game { Choice::Catalogue(id) => json!({"catalogue": id}), Choice::Custom(g) => json!({"custom": g.id}) },
        "settings": values,
        "secrets": secrets,
        "update_on_start": s.update_on_start,
        "auto_stop": {"enabled": s.auto_stop.unwrap_or(auto.enabled), "after_secs": s.auto_stop_after_secs.unwrap_or(auto.after_secs)},
        "backup_every_secs": s.backup_every_secs.unwrap_or(every),
        // newer than this server, and as its own files have them (`leave_unset`)
        "unset": game.settings.iter().filter(|s| s.editable && !secret_vars.contains(&s.var.as_str()) && !kept.env.contains_key(&s.var)).map(|s| s.var.as_str()).collect::<Vec<_>>(),
    });
    if let Some(why) = game.guests_closed(&kept.env) {
        shown["guests_closed"] = json!(why);
    }
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::bundled;

    fn rng() -> impl FnMut(&mut [u8]) {
        let mut n = 7u8;
        move |b: &mut [u8]| {
            for x in b {
                n = n.wrapping_mul(31).wrapping_add(17);
                *x = n;
            }
        }
    }

    fn mc(settings: &[(&str, &str)]) -> Settings {
        Settings {
            game: Choice::Catalogue("minecraft".into()),
            settings: settings.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            update_on_start: false,
            auto_stop: None,
            auto_stop_after_secs: None,
            backup_every_secs: None,
        }
    }

    #[test]
    fn a_new_name_leaves_a_zomboid_world_where_it_is() {
        let c = bundled();
        let named = |n: &str| Settings {
            game: Choice::Catalogue("project-zomboid".into()),
            settings: [("SERVER_NAME".to_string(), n.to_string())].into(),
            update_on_start: false,
            auto_stop: None,
            auto_stop_after_secs: None,
            backup_every_secs: None,
        };
        let shows = |k: &Kept| shown(&c, k).unwrap()["settings"]["SERVER_NAME"].clone();
        // new servers all keep it under one name, so a world moves between them
        let k = configure(&c, None, named("Knox"), &mut rng()).unwrap();
        assert_eq!((k.env["SERVER_NAME"].as_str(), shows(&k)), ("Pelican", json!("Knox")));
        let k = configure(&c, Some(&k), named("Louisville"), &mut rng()).unwrap();
        assert_eq!((k.env["SERVER_NAME"].as_str(), shows(&k)), ("Pelican", json!("Louisville")));
        // one of before plays on in the folder its name made
        let before = Kept { env: [("SERVER_NAME".to_string(), "Old".to_string())].into(), ..k };
        let k = configure(&c, Some(&before), named("New"), &mut rng()).unwrap();
        assert_eq!((k.env["SERVER_NAME"].as_str(), shows(&k)), ("Old", json!("New")));
        assert_eq!(spec(&c, &k, 6144).unwrap().env["SERVER_NAME"], "Old");
    }

    #[test]
    fn a_spec_from_the_catalogue_and_the_settings() {
        let c = bundled();
        let k = configure(&c, None, mc(&[]), &mut rng()).unwrap();
        let s = spec(&c, &k, 2048).unwrap();
        assert_eq!(s.game, *c.game("minecraft").unwrap());
        assert_eq!(s.memory_mib, 2048);
        assert_eq!(s.auto_stop, AutoStop::default());
        assert_eq!(s.backup_every_secs, BACKUP_EVERY);
        assert_eq!(s.env.get("SERVER_PORT").map(String::as_str), Some("25565"));
        let k = configure(&c, None, Settings { auto_stop: Some(false), auto_stop_after_secs: Some(600), backup_every_secs: Some(3600), update_on_start: true, ..mc(&[]) }, &mut rng()).unwrap();
        let s = spec(&c, &k, 1024).unwrap();
        assert_eq!(s.auto_stop, AutoStop { enabled: false, after_secs: 600 });
        assert_eq!(s.backup_every_secs, 3600);
        assert!(s.update_on_start);
        // the spec as the runner reads it, and one from before these fields
        let mut v = serde_json::to_value(&s).unwrap();
        assert_eq!(serde_json::from_value::<Spec>(v.clone()).unwrap(), s);
        v.as_object_mut().unwrap().remove("auto_stop");
        v.as_object_mut().unwrap().remove("backup_every_secs");
        let old: Spec = serde_json::from_value(v).unwrap();
        assert_eq!((old.auto_stop, old.backup_every_secs), (AutoStop::default(), BACKUP_EVERY));
    }

    #[test]
    fn a_server_left_alone_takes_its_games_defaults() {
        let c = bundled();
        let ark = Settings { game: Choice::Catalogue("ark-survival-evolved".into()), ..mc(&[]) };
        let k = configure(&c, None, ark, &mut rng()).unwrap();
        assert_eq!(spec(&c, &k, 16384).unwrap().auto_stop, AutoStop { enabled: true, after_secs: 1800 });
        assert_eq!(shown(&c, &k).unwrap()["auto_stop"]["after_secs"], 1800);
        let k = configure(&c, None, Settings { auto_stop_after_secs: Some(600), ..k.settings }, &mut rng()).unwrap();
        assert_eq!(spec(&c, &k, 16384).unwrap().auto_stop.after_secs, 600);
    }

    #[test]
    fn settings_are_checked() {
        let c = bundled();
        assert!(configure(&c, None, Settings { game: Choice::Catalogue("no-such-game".into()), ..mc(&[]) }, &mut rng()).is_err());
        assert!(configure(&c, None, Settings { auto_stop_after_secs: Some(10), ..mc(&[]) }, &mut rng()).is_err());
        assert!(configure(&c, None, Settings { auto_stop_after_secs: Some(AUTO_STOP_MAX + 1), ..mc(&[]) }, &mut rng()).is_err());
        assert!(configure(&c, None, Settings { backup_every_secs: Some(60), ..mc(&[]) }, &mut rng()).is_err());
        assert!(configure(&c, None, mc(&[("NOT_A_SETTING", "x")]), &mut rng()).is_err());
        let mut bad = c.game("minecraft").unwrap().clone();
        bad.world = vec!["../etc".into()];
        assert!(configure(&c, None, Settings { game: Choice::Custom(Box::new(bad)), ..mc(&[]) }, &mut rng()).is_err());
        let mut own = c.game("terraria").unwrap().clone();
        own.id = "my-terraria".into();
        let k = configure(&c, None, Settings { game: Choice::Custom(Box::new(own)), ..mc(&[]) }, &mut rng()).unwrap();
        assert_eq!(spec(&c, &k, 1024).unwrap().game.id, "my-terraria");
        // nothing unknown is taken
        assert!(serde_json::from_value::<Settings>(json!({"game": {"catalogue": "minecraft"}, "command": "rm -rf /"})).is_err());
    }

    #[test]
    fn a_setting_newer_than_the_server_leaves_its_config_line_alone() {
        let c = bundled();
        let new = serde_json::from_value(json!({"game": {"catalogue": "sven-co-op"}, "settings": {}, "update_on_start": false})).unwrap();
        let mut k = configure(&c, None, new, &mut rng()).unwrap();
        let line = |k: &Kept| spec(&c, k, 1024).unwrap().game.recipe.files["svencoop/server.cfg"]["find"].clone();
        assert!(line(&k)["rcon_password"].is_string() && line(&k)["hostname"].is_string());
        assert!(shown(&c, &k).unwrap()["guests_closed"].is_null());
        k.env.remove("RCON_PASSWORD");
        assert!(line(&k)["rcon_password"].is_null() && line(&k)["hostname"].is_string());
        assert!(shown(&c, &k).unwrap()["guests_closed"].is_string());
    }

    // Minecraft's world settings: a new server has them all; one from before
    // them keeps the lines of its own file until its owner picks one
    #[test]
    fn a_minecraft_worlds_settings_are_the_owners_from_the_first_they_pick() {
        let c = bundled();
        let vars = ["DIFFICULTY", "GAMEMODE", "MAX_PLAYERS", "VIEW_DISTANCE", "WHITELIST"];
        let games: Vec<_> = c.games.iter().filter(|g| g.id == "minecraft" || g.id.starts_with("minecraft-")).collect();
        assert_eq!(games.len(), 7);
        for g in games {
            let new = |v: &[(&str, &str)]| Settings { game: Choice::Catalogue(g.id.clone()), ..mc(v) };
            let lines = |k: &Kept| spec(&c, k, 1024).unwrap().game.recipe.files["server.properties"]["find"].clone();
            let list = if g.id == "minecraft-bedrock" { "allow-list" } else { "white-list" };
            let mut k = configure(&c, None, new(&[("DIFFICULTY", "hard")]), &mut rng()).unwrap();
            for line in ["difficulty", "gamemode", "max-players", "view-distance", list] {
                assert!(lines(&k)[line].is_string(), "{}: {line}", g.id);
            }
            assert_eq!(k.env["DIFFICULTY"], "hard");
            assert_eq!(shown(&c, &k).unwrap()["unset"], json!([]));
            for bad in [("DIFFICULTY", "harder"), ("VIEW_DISTANCE", "900"), ("WHITELIST", "maybe"), ("MAX_PLAYERS", "many")] {
                assert!(configure(&c, None, new(&[bad]), &mut rng()).is_err(), "{bad:?}");
            }
            for v in vars {
                k.env.remove(v);
                k.settings.settings.remove(v);
            }
            assert_eq!(shown(&c, &k).unwrap()["unset"].as_array().unwrap().len(), vars.len());
            let k = configure(&c, Some(&k), new(&[("GAMEMODE", "creative")]), &mut rng()).unwrap();
            assert!(lines(&k)["gamemode"].is_string() && lines(&k)["server-port"].is_string());
            assert!(["difficulty", "max-players", "view-distance", list].iter().all(|l| lines(&k)[*l].is_null()), "{}", g.id);
        }
    }

    #[test]
    fn a_made_password_stays_across_changes_and_is_shown_apart() {
        let c = bundled();
        let g = c.game("minecraft").unwrap();
        let rcon = g.rcon.as_ref().and_then(|r| r.password_var.clone()).expect("minecraft has an RCON password");
        let k = configure(&c, None, mc(&[]), &mut rng()).unwrap();
        let made = k.env[&rcon].clone();
        assert_eq!(made.len(), 20);
        let editable = g.settings.iter().find(|s| s.editable && s.kind == crate::catalogue::Kind::Text && !settings::is_credential(s)).unwrap();
        let k2 = configure(&c, Some(&k), mc(&[(&editable.var, "changed")]), &mut |b: &mut [u8]| b.fill(0)).unwrap();
        assert_eq!(k2.env[&rcon], made, "the same game keeps what was made for it");
        assert_eq!(k2.env[&editable.var], "changed");
        let shown = shown(&c, &k2).unwrap();
        assert_eq!(shown["settings"][&editable.var], "changed");
        assert!(shown["settings"].get(&rcon).is_none());
        assert!(shown["secrets"].as_array().unwrap().iter().any(|s| s["value"] == made.as_str()));
        // another game starts afresh
        let k3 = configure(&c, Some(&k2), Settings { game: Choice::Catalogue("terraria".into()), ..mc(&[]) }, &mut rng()).unwrap();
        assert!(k3.settings.settings.is_empty(), "nothing of the other game's form is kept");
    }

    #[test]
    fn a_spec_is_read_back_as_it_was_and_mods_of_a_later_release_cost_only_the_mods() {
        let c = bundled();
        for g in &c.games {
            let s = Spec { game: g.clone(), env: Env::new(), update_on_start: true, memory_mib: 4096, auto_stop: AutoStop::default(), backup_every_secs: 900, purpose: Purpose::Leave };
            let v = serde_json::to_value(&s).unwrap();
            assert_eq!(serde_json::from_value::<Spec>(v.clone()).unwrap(), s, "{}", g.id);
            for later in [json!({"source": "a-later-site"}), json!({"source": "files", "folder": "../out"}), json!(7)] {
                let mut v = v.clone();
                v["mods"] = later;
                let got: Spec = serde_json::from_value(v).unwrap();
                assert_eq!(got, Spec { game: Game { mods: None, ..g.clone() }, ..s.clone() });
            }
        }
    }
}
