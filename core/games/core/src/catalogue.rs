//! The catalogue (games.md, The catalogue): every game a member can start, each
//! with its egg's recipe, made by `core/games/catalogue/resolve.py` into
//! `catalogue.json` beside this file and committed. A custom egg a member brings is read into the same shape and held
//! to the same checks, so nothing in one reaches a path or a shell unchecked.
use crate::idle::AutoStop;
use crate::spec::{AUTO_STOP_MAX, AUTO_STOP_MIN, BACKUP_EVERY, BACKUP_MAX, BACKUP_MIN};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The catalogue this tree carries.
pub const BUNDLED: &str = include_str!("catalogue.json");

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Catalogue {
    pub version: u32,
    pub eggs: BTreeMap<String, EggSource>,
    pub games: Vec<Game>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EggSource {
    pub repo: String,
    pub commit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Game {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub source: String,
    pub egg: String,
    pub steam: Steam,
    pub cover: bool,
    pub wine: bool,
    pub memory_mib: u32,
    pub cores: u32,
    pub disk_bytes: Option<u64>,
    pub recipe: Recipe,
    pub settings: Vec<Setting>,
    pub ports: BTreeMap<String, u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<String>,
    // folders the game saves its world in, under the server's folder
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub world: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mods: Option<Mods>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rcon: Option<Rcon>,
    #[serde(default)]
    pub commands: Commands,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whitelist: Option<Whitelist>,
    // ports a game opens by itself at SERVER_PORT plus an offset
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub implicit_ports: BTreeMap<String, u16>,
    // a new server's auto-stop and backup period, until its owner changes them
    #[serde(default)]
    pub auto_stop: AutoStop,
    #[serde(default = "backup_secs")]
    pub backup_secs: u64,
}

fn backup_secs() -> u64 {
    BACKUP_EVERY
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Steam {
    // the dedicated server's app, what SteamCMD installs
    pub app: Option<u32>,
    // the game's own store id, for its cover (fetched by the app from Steam)
    pub game: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Recipe {
    pub startup: String,
    pub ready: Option<String>,
    pub stop: String,
    #[serde(default)]
    pub files: serde_json::Value,
    #[serde(default)]
    pub install: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Setting {
    pub var: String,
    pub label: String,
    #[serde(default)]
    pub default: String,
    pub kind: Kind,
    #[serde(default)]
    pub help: String,
    pub editable: bool,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_len: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ours: Option<Ours>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Number,
    Bool,
    Password,
}

/// The four settings every game has, shown first.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Ours {
    Name,
    Password,
    Players,
    World,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Mods {
    pub source: ModSource,
    // where mods go, under the server's folder; none for mods named by id
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    // Modrinth's loader name (fabric, forge, neoforge, paper), or Thunderstore's community
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loader: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community: Option<String>,
    // the file that says which build of the game is installed: Unreal's
    // `.version`, JSON, the number in its `Changelist`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(default)]
    pub players: Playing,
    // how a mod lies in the folder, and what its files end in; none said: any
    #[serde(default)]
    pub kind: Lies,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ext: Vec<String>,
    // the game loads only the mods this file names
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<ModList>,
    // the game's own config names each mod: written before each start, for
    // mods put in as files
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tell: Vec<Tell>,
    // the order they are named in matters
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ordered: bool,
    // what the config calls a mod, where that isn't its file's or folder's name
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub called: Option<Called>,
    // where packs of what players see go; `folder` is for the others
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<String>,
    // what must be there for the game to load mods at all
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<Needs>,
    // the server fetches its mods itself, told which by id
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<ModIds>,
}

/// Where a mod says its own name: a file in it, and the place in that file, a
/// JSON pointer (`/0/name`) or the name of an XML element.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Called {
    pub file: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// A mod loader, fetched by the server from its makers when the first mod is
/// put in. All three are bash, run in the server's folder; `get` may call
/// `asset` (runner/src/loader.rs).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Needs {
    pub name: String,
    pub get: String,
    /// before each start with a mod on
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub start: String,
    /// once no mod is on: the game starts as if it had never been there
    pub stop: String,
    /// the game's environment while it is in use
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

/// Mods a game's server fetches itself, and how it is told which.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ModIds {
    pub site: Site,
    /// all of these say the same mods
    pub tell: Vec<Tell>,
    /// their order matters
    #[serde(default)]
    pub ordered: bool,
    /// the install script fetches them, each into this folder (`{id}` in it):
    /// it runs again when they change
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched: Option<String>,
}

/// Where an id is from.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Site {
    Steam,
    CurseForge,
    ModIo,
    /// Arma Reforger's own Workshop
    Reforger,
}

impl Site {
    /// Digits, or Reforger's sixteen hex: nothing a config file or a startup
    /// line could read as anything else
    pub fn is_id(self, s: &str) -> bool {
        match self {
            Site::Reforger => s.len() == 16 && s.bytes().all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b)),
            _ => (1..=20).contains(&s.len()) && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()),
        }
    }
}

/// One place that names a server's mods. Files are under the server's folder,
/// a setting in their path written `{{VAR}}`; what else stands in them stays.
/// `make` is what a file that is not there starts as; none: the game makes it
/// at its first start, and the mods wait for that.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "as", rename_all = "lowercase")]
pub enum Tell {
    /// a variable of the startup line or the install script
    Var { var: String, sep: String },
    /// `line` for each, `{id}` in it: under the first line that begins with
    /// `under`, or at the end; a `[section]` that is not there is added.
    /// `empty` is that block as one line and what closes it, for a block still
    /// empty. `mark` is what a mod's line is known by, its id if there is none
    Lines {
        file: String,
        line: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        under: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        empty: Option<(String, String)>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mark: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        make: Option<String>,
    },
    /// all in one line that begins with `key`
    Key {
        file: String,
        key: String,
        sep: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        make: Option<String>,
    },
    /// one line that must stand in the file while there are mods, under the
    /// line `under`, in place of one that begins with `key`. It stays after
    Set {
        file: String,
        line: String,
        under: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
    },
    /// a JSON array at `at` (dots between keys, or the whole file): of numbers,
    /// of objects with the id and the mod's name under these two keys, or of
    /// `entry`, in it `{id}`, `{version}` as the mod writes it, and `{number}`
    /// for the id as a number. `pack`: only for packs of this type
    Json {
        file: String,
        at: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        named: Option<(String, String)>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entry: Option<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pack: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        make: Option<String>,
    },
    /// Space Engineers' `<ModItem>`s
    Items { file: String },
    /// Project Zomboid's second list: the names each item says itself, in the
    /// `mod.info` files it brought to `at`; `log` says which game version runs
    Names { file: String, key: String, sep: String, at: String, log: String },
}

impl Tell {
    pub fn file(&self) -> Option<&str> {
        match self {
            Tell::Var { .. } => None,
            Tell::Lines { file, .. } | Tell::Key { file, .. } | Tell::Set { file, .. } | Tell::Json { file, .. } | Tell::Items { file } | Tell::Names { file, .. } => Some(file),
        }
    }
}

/// How a mod lies in its folder.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Lies {
    /// a folder of its own, or one file
    #[default]
    Package,
    /// loose files straight in it: one of the first ending, with those of the
    /// others that share its name
    Files,
    /// each file as it came, archives too
    Whole,
    /// Minecraft Bedrock's packs: each folder with a `manifest.json`, however
    /// many of them an archive has, and archives in it
    Packs,
}

/// The file in which a game names its mods.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ModList {
    pub file: String,
    pub form: ListForm,
    /// their order in it matters
    #[serde(default)]
    pub ordered: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ListForm {
    /// a file's name on each line
    Files,
    /// its name without the ending on each line
    Stems,
    /// the same in a JSON array
    Json,
}

/// What those who play need of a server's mods on their own computers.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Playing {
    /// the same mods, at the same versions
    Same,
    /// each mod's page says whether it is needed
    #[default]
    Some,
    /// nothing: they are the server's alone
    None,
    /// nothing by hand: the server sends them to who joins
    Sent,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ModSource {
    Modrinth,
    Thunderstore,
    // ficsit.app, Satisfactory's
    Ficsit,
    // files dropped or linked only
    Files,
    // named by id: the server fetches them itself
    Ids,
}

/// RCON as Valve's Source protocol, spoken by the runner on the VM's loopback.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rcon {
    pub port: u16,
    // the environment variable the egg reads the password from, if it has one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_var: Option<String>,
    // config files rewritten to turn RCON on, as the egg's own rewrites
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable: Option<serde_json::Value>,
    // hidden settings set to turn RCON on
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, String>,
}

/// The game's own commands, each with `{name}` for a player where it takes one.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Commands {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save: Option<String>,
    // a line the game prints once a save has finished
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kick: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ban: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Whitelist {
    pub on: String,
    pub add: String,
    pub remove: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Invalid(pub String);

impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub fn parse(json: &str) -> Result<Catalogue, Invalid> {
    let c: Catalogue = serde_json::from_str(json).map_err(|e| Invalid(format!("not a catalogue: {e}")))?;
    let mut ids = std::collections::BTreeSet::new();
    for g in &c.games {
        check_game(g)?;
        if !ids.insert(g.id.as_str()) {
            return Err(Invalid(format!("{} twice", g.id)));
        }
    }
    Ok(c)
}

pub fn bundled() -> Catalogue {
    parse(BUNDLED).expect("the bundled catalogue is checked by its test")
}

impl Catalogue {
    pub fn game(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
    }
}

/// An environment variable's name, as eggs use them (some are lower case).
pub fn is_var(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !s.as_bytes()[0].is_ascii_digit()
}

pub fn is_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// A path under the server's folder: relative, no `..`, no empty or odd parts.
pub fn is_inside(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 256
        && !p.starts_with('/')
        && p.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part.chars().all(|c| !c.is_control() && c != '\\')
        })
}

/// A game command template: one line, no control characters.
fn is_command(s: &str) -> bool {
    !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control)
}

pub fn check_game(g: &Game) -> Result<(), Invalid> {
    let bad = |why: &str| Err(Invalid(format!("{}: {why}", g.id)));
    if !is_id(&g.id) {
        return bad("not an id");
    }
    if g.name.trim().is_empty() || g.name.len() > 100 || g.name.chars().any(char::is_control) {
        return bad("its name");
    }
    if g.memory_mib < 128 || g.memory_mib > 256 * 1024 || g.cores == 0 || g.cores > 64 {
        return bad("its memory or cores");
    }
    if !(AUTO_STOP_MIN..=AUTO_STOP_MAX).contains(&g.auto_stop.after_secs) || !(BACKUP_MIN..=BACKUP_MAX).contains(&g.backup_secs) {
        return bad("its auto-stop delay or backup period");
    }
    if g.recipe.startup.trim().is_empty() {
        return bad("no startup line");
    }
    let mut vars = std::collections::BTreeSet::new();
    for s in &g.settings {
        if !is_var(&s.var) || !vars.insert(s.var.as_str()) {
            return bad("a setting's name");
        }
        if let Some(c) = &s.choices {
            if c.is_empty() {
                return bad("an empty choice list");
            }
        }
    }
    if !g.ports.contains_key("SERVER_PORT") {
        return bad("no SERVER_PORT");
    }
    for (k, p) in g.ports.iter().chain(g.implicit_ports.iter()) {
        if !is_var(k) || *p == 0 || vars.contains(k.as_str()) {
            return bad("a port");
        }
    }
    if g.world.iter().any(|w| !is_inside(w)) {
        return bad("a world folder");
    }
    if let Some(m) = &g.mods {
        let ending = |e: &String| !e.is_empty() && e.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.');
        if !m.ext.iter().all(ending) || (m.kind == Lies::Files && m.ext.is_empty()) || m.list.as_ref().is_some_and(|l| !is_inside(&l.file)) {
            return bad("the mods' files");
        }
        // a variable stands where a name would
        let path = |p: &str| is_inside(&p.replace("{{", "").replace("}}", "").replace("{id}", "0"));
        let tells = |all: &[Tell]| {
            all.iter().all(|t| t.file().is_none_or(path) && match t {
                Tell::Var { var, .. } => is_var(var),
                Tell::Lines { line, mark, .. } => line.contains("{id}") && mark.as_ref().is_none_or(|m| m.contains("{id}")),
                Tell::Names { at, log, .. } => path(at) && at.contains("{id}") && path(log),
                _ => true,
            })
        };
        let ids = |i: &ModIds| !i.tell.is_empty() && i.fetched.as_ref().is_none_or(|p| path(p) && p.contains("{id}")) && tells(&i.tell);
        if (m.source == ModSource::Ids) != m.ids.is_some() || !m.ids.as_ref().is_none_or(ids) {
            return bad("the mods' ids");
        }
        if !tells(&m.tell) || (m.source != ModSource::Files && !m.tell.is_empty()) || m.called.as_ref().is_some_and(|c| !is_inside(&c.file)) {
            return bad("what names the mods");
        }
        if m.needs.as_ref().is_some_and(|n| n.get.is_empty() || n.stop.is_empty() || !n.env.keys().all(|k| is_var(k))) {
            return bad("the mods' loader");
        }
        if (m.ids.is_none() && !path(&m.folder)) || m.resources.as_ref().is_some_and(|r| !path(r)) || m.build.as_ref().is_some_and(|b| !is_inside(b)) {
            return bad("the mods folder");
        }
    }
    let c = &g.commands;
    for cmd in [&c.save, &c.saved, &c.list, &c.kick, &c.ban, &c.say].into_iter().flatten() {
        if !is_command(cmd) {
            return bad("a command");
        }
    }
    if let Some(w) = &g.whitelist {
        if ![&w.on, &w.add, &w.remove].iter().all(|c| is_command(c)) {
            return bad("a whitelist command");
        }
    }
    if let Some(r) = &g.rcon {
        if r.port == 0 || r.password_var.as_deref().is_some_and(|v| !is_var(v)) || r.set.keys().any(|k| !is_var(k)) {
            return bad("its rcon");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_catalogue_holds() {
        let c = parse(BUNDLED).unwrap();
        assert!(c.games.len() > 100, "{} games", c.games.len());
        for id in ["minecraft", "terraria", "factorio", "valheim", "satisfactory", "palworld"] {
            assert!(c.game(id).is_some(), "{id} is missing");
        }
        assert!(c.games.iter().filter(|g| g.cover).count() > 80);
        assert!(c.games.iter().all(|g| g.cover <= g.steam.game.is_some()));
        assert!(c.games.iter().filter(|g| g.auto_stop == AutoStop::default() && g.backup_secs == BACKUP_EVERY).count() > 100);
    }

    // a world kept outside the folders backed up would be lost on a move
    #[test]
    fn terraria_keeps_its_world_where_it_is_backed_up() {
        for id in ["terraria-tmodloader", "terraria-tshock"] {
            let g = bundled().game(id).unwrap().clone();
            assert!(g.recipe.startup.contains(&format!("{}/{{{{WORLD_NAME}}}}.wld", g.world[0])), "{id}: {}", g.recipe.startup);
        }
    }

    #[test]
    fn an_older_catalogue_takes_the_defaults() {
        let mut v: serde_json::Value = serde_json::from_str(BUNDLED).unwrap();
        for g in v["games"].as_array_mut().unwrap() {
            let g = g.as_object_mut().unwrap();
            g.remove("auto_stop");
            g.remove("backup_secs");
        }
        let c = parse(&v.to_string()).unwrap();
        assert!(c.games.iter().all(|g| g.auto_stop == AutoStop::default() && g.backup_secs == BACKUP_EVERY));
    }

    #[test]
    fn periods_stay_sane() {
        let mut g = bundled().game("terraria").unwrap().clone();
        g.backup_secs = 5;
        assert!(check_game(&g).is_err());
        g.backup_secs = BACKUP_EVERY;
        g.auto_stop.after_secs = 365 * 24 * 3600;
        assert!(check_game(&g).is_err());
        g.auto_stop = AutoStop { enabled: false, after_secs: 600 };
        assert!(check_game(&g).is_ok());
    }

    #[test]
    fn paths_stay_inside() {
        for ok in ["world", "BepInEx/plugins", ".config/unity3d/IronGate/Valheim/worlds_local"] {
            assert!(is_inside(ok), "{ok}");
        }
        for bad in ["", "/etc", "../x", "a/../b", "a//b", "a/./b", "a\\b", "a/\n", "x/"] {
            assert!(!is_inside(bad), "{bad:?}");
        }
    }

    #[test]
    fn names() {
        assert!(is_var("SERVER_PORT") && is_var("srv_name") && !is_var("1A") && !is_var("A-B") && !is_var(""));
        assert!(is_id("valheim-plus") && !is_id("-a") && !is_id("A") && !is_id("a b"));
    }
}
