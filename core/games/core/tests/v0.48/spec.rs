//! A game server's settings as its box keeps them, and the spec the box
//! hands the server's runner at each start (games.md, Running a server;
//! compute.md, Interfaces for other services). The owner's app sends
//! `Settings`; the box checks them here, makes the server's environment once
//! (so a password made for it stays), and keeps both as `Kept`. A spec is
//! made from the kept settings and the catalogue, never from what the VM says.
use crate::catalogue::{self, Catalogue, Game};
use crate::idle::AutoStop;
use crate::settings::{self, Env};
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
/// when it stops itself and backs its world up.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Spec {
    pub game: Game,
    pub env: Env,
    #[serde(default)]
    pub update_on_start: bool,
    // the memory the VM was given, for the eggs' SERVER_MEMORY
    pub memory_mib: u32,
    #[serde(default)]
    pub auto_stop: AutoStop,
    #[serde(default = "backup_every")]
    pub backup_every_secs: u64,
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

fn game_of<'a>(catalogue: &'a Catalogue, choice: &'a Choice) -> Result<&'a Game, String> {
    match choice {
        Choice::Catalogue(id) => catalogue.game(id).ok_or_else(|| format!("no game {id:?} in the catalogue")),
        Choice::Custom(g) => {
            catalogue::check_game(g).map_err(|e| e.to_string())?;
            Ok(g)
        }
    }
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
    let env = match old {
        Some(k) if k.settings.game == new.game => {
            let mut env = k.env.clone();
            settings::apply(game, &mut env, &new.settings).map_err(|e| e.to_string())?;
            env
        }
        _ => settings::environment(game, &new.settings, random).map_err(|e| e.to_string())?,
    };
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

/// The spec for the server's next start.
pub fn spec(catalogue: &Catalogue, kept: &Kept, memory_mib: u32) -> Result<Spec, String> {
    let game = game_of(catalogue, &kept.settings.game)?.clone();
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
        .filter_map(|s| Some((s.var.as_str(), kept.env.get(&s.var)?.as_str())))
        .collect();
    let secrets: Vec<Value> = settings::secrets(game, &kept.env).into_iter().map(|(label, value)| json!({"label": label, "value": value})).collect();
    let (auto, every) = defaults(game);
    let s = &kept.settings;
    Ok(json!({
        "game": match &s.game { Choice::Catalogue(id) => json!({"catalogue": id}), Choice::Custom(g) => json!({"custom": g.id}) },
        "settings": values,
        "secrets": secrets,
        "update_on_start": s.update_on_start,
        "auto_stop": {"enabled": s.auto_stop.unwrap_or(auto.enabled), "after_secs": s.auto_stop_after_secs.unwrap_or(auto.after_secs)},
        "backup_every_secs": s.backup_every_secs.unwrap_or(every),
    }))
}

