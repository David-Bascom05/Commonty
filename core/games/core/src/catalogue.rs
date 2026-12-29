//! The catalogue (games.md, The catalogue): every game a member can start, each
//! with its egg's recipe, made by `core/games/catalogue/resolve.py` into
//! `catalogue.json` beside this file and committed. A custom egg a member brings is read into the same shape and held
//! to the same checks, so nothing in one reaches a path or a shell unchecked.
use crate::idle::AutoStop;
use crate::spec::{AUTO_STOP_MAX, AUTO_STOP_MIN, BACKUP_EVERY, BACKUP_MAX, BACKUP_MIN};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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
    // folders the game saves its world in, under the server's folder: the
    // first is the world itself, without which there is no backup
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
    // where the app looks for them, for those that go in as files: apart from
    // `source`, whose names a server's older runner has to know
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<FoundAt>,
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
    // or only those named here, among what else the file says: `{id}` is the
    // name a mod has in the folder
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tell: Vec<Tell>,
    // the server fetches its mods itself, told which by id
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<ModIds>,
}

/// A game's own mod site the app can search.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum FoundAt {
    /// mods.vintagestory.at
    VintageStory,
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
    /// `under`, or at the end. `empty` is that block as one line and what
    /// closes it, for a block still empty
    Lines {
        file: String,
        line: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        under: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        empty: Option<(String, String)>,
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
    /// a JSON array at `at` (dots between keys): of numbers, or of objects
    /// with the id and the mod's name under these two keys
    Json {
        file: String,
        at: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        named: Option<(String, String)>,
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
            Tell::Lines { file, .. } | Tell::Key { file, .. } | Tell::Json { file, .. } | Tell::Items { file } | Tell::Names { file, .. } => Some(file),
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
    /// Minecraft Bedrock's add-ons: packs that say what they are
    Packs,
}

/// Said of an add-on that would take the place of one a person laid in the
/// server's folder themselves: the app asks them first
pub const NOT_OURS: &str = "is on this server already, and was not added here";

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

/// What is said in a game, as its `say` command can carry it: a quote would
/// end a quoted text, and Palworld shows nothing after the first space
pub fn sayable(template: &str, text: &str) -> String {
    if template.contains("\"{text}\"") {
        return text.replace('"', "'").replace('\\', "/");
    }
    if template == "Broadcast {text}" {
        return text.replace(' ', "_");
    }
    text.to_string()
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

/// The ports players need, by the names the eggs give them. A name in neither
/// list is closed to guests and fails a test here, so that a new game's port
/// is never open to them unread (games.md, How a guest's device reaches its
/// server).
pub const PLAYERS: &[&str] = &[
    "SERVER_PORT", "QUERY_PORT", "SERVER_QUERY_PORT", "STEAM_QUERY_PORT", "VR_QUERY_PORT", "QPORT", "STEAM_PORT", "STEAM_MASTER_PORT",
    "SERVER_STEAMPORT", "BEACON_PORT", "BLOBSYNC_PORT", "CUBEPORT", "DIRECT_CONNECTION_PORT", "PING_PORT", "QUEUE_PORT", "RELIABLE_PORT",
    "SERVER_COMM_PORT", "STARTING_PORT", "ENDING_PORT", "UPDATE_PORT",
    // Eco's own pages, which its game opens for elections and the economy
    "WEB_PORT",
];
/// Its admin's, the server's own way out, and what playing does without
pub const CLOSED: &[&str] = &[
    "RCON_PORT", "RCPORT", "VR_RCON_PORT", "TELNET_PORT", "ECHO_PORT", "WEB_ADMIN_PORT", "REMOTEAPI_PORT", "METRICS_PORT", "SHUTDOWN_PORT",
    "VAC_PORT", "SRCDS_CPORT", "APP_PORT", "TV_PORT",
];

/// What starts a server of the engine before Source: it takes its admin's
/// commands over UDP on the game's own port
const HLDS: &[&str] = &["hlds_run", "svends_run"];
const ADMIN_START: &str = "+rcon_password {{RCON_PASSWORD}}";

/// Long enough, letters and digits alone (its start line takes nothing else
/// whole), and no common one or a few characters over and over
fn is_strong(v: &str) -> bool {
    let kinds: BTreeSet<char> = v.chars().collect();
    v.len() >= 12 && v.chars().all(|c| c.is_ascii_alphanumeric()) && kinds.len() >= 6 && !crate::settings::is_common(v)
}

/// What starts a Source game's server, in its startup line
const SOURCE: &[&str] = &["srcds", "cs2"];

impl Game {
    /// The ports its guests reach, TCP and UDP. RCON and the like speak TCP:
    /// a number they share with the game's own stays open for UDP alone
    pub fn open_ports(&self) -> (Vec<u16>, Vec<u16>) {
        let server = self.ports.get("SERVER_PORT").copied().unwrap_or(0);
        let all = || self.ports.iter().map(|(k, p)| (k, *p)).chain(self.implicit_ports.iter().map(move |(k, off)| (k, server.saturating_add(*off))));
        let plays = |k: &str| PLAYERS.contains(&k);
        let udp: BTreeSet<u16> = all().filter(|(k, p)| plays(k) && *p != 0).map(|(_, p)| p).collect();
        let shut: BTreeSet<u16> = all().filter(|(k, _)| !plays(k)).map(|(_, p)| p).chain(self.rcon.as_ref().map(|r| r.port)).collect();
        // Source answers RCON over TCP on every port of its own, and is played over UDP
        let source = SOURCE.iter().any(|s| self.recipe.startup.contains(s));
        let tcp = if source { vec![] } else { udp.difference(&shut).copied().collect() };
        (tcp, udp.into_iter().collect())
    }

    /// Whether it takes its admin's commands where its players join
    pub fn admin_where_players_join(&self) -> bool {
        HLDS.iter().any(|h| self.recipe.startup.contains(h))
    }

    /// Why no guest may reach a server of this game with this environment,
    /// for its owner to read: only its admin password keeps a guest from its
    /// admin's commands, and it is not strong, or not known here
    pub fn guests_closed(&self, env: &BTreeMap<String, String>) -> Option<&'static str> {
        if !self.admin_where_players_join() || self.recipe.startup.contains(ADMIN_START) && env.get("RCON_PASSWORD").is_some_and(|p| is_strong(p)) {
            return None;
        }
        Some("Guests can't join yet. This game takes admin commands where players join, so it needs a strong admin password first: at least 12 letters and digits, under Settings.")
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
        let told = |t: &Tell| t.file().is_none_or(path) && match t {
            Tell::Var { var, .. } => is_var(var),
            Tell::Lines { line, .. } => line.contains("{id}"),
            Tell::Names { at, log, .. } => path(at) && at.contains("{id}") && path(log),
            _ => true,
        };
        let ids = |i: &ModIds| !i.tell.is_empty() && i.fetched.as_ref().is_none_or(|p| path(p) && p.contains("{id}")) && i.tell.iter().all(told);
        // files are named in a line, a key or a JSON list
        if !m.tell.iter().all(|t| told(t) && matches!(t, Tell::Lines { .. } | Tell::Key { .. } | Tell::Json { .. })) || (!m.tell.is_empty() && m.source != ModSource::Files) {
            return bad("the mods' names in its files");
        }
        if (m.source == ModSource::Ids) != m.ids.is_some() || !m.ids.as_ref().is_none_or(ids) {
            return bad("the mods' ids");
        }
        if (m.ids.is_none() && !is_inside(&m.folder)) || m.build.as_ref().is_some_and(|b| !is_inside(b)) {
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

    // what players are told fits the command that tells them, once or twice over
    #[test]
    fn what_is_said_fits_its_command() {
        let c = parse(BUNDLED).unwrap();
        let said = |id: &str, text: &str| {
            let t = c.game(id).unwrap().commands.say.clone().unwrap();
            let once = sayable(&t, text);
            assert_eq!(sayable(&t, &once), once);
            t.replace("{text}", &once)
        };
        assert_eq!(said("project-zomboid", "Off at 9: \"new\" map"), "servermsg \"Off at 9: 'new' map\"");
        assert_eq!(said("don-t-starve-together", "a\\\") quit("), "c_announce(\"a/') quit(\")");
        assert_eq!(said("palworld", "Restarts in 10 minutes"), "Broadcast Restarts_in_10_minutes");
        assert_eq!(said("rust", "Restarts in 10 minutes"), "say Restarts in 10 minutes");
        // a quote is only ever round the whole text
        for g in &c.games {
            if let Some(say) = &g.commands.say {
                assert!(say.contains("{text}") && (!say.contains('"') || say.contains("\"{text}\"")), "{}: {say}", g.id);
            }
        }
    }

    #[test]
    fn every_port_is_the_players_or_closed_to_guests() {
        let c = parse(BUNDLED).unwrap();
        assert!(PLAYERS.iter().all(|p| !CLOSED.contains(p)));
        for g in &c.games {
            for k in g.ports.keys().chain(g.implicit_ports.keys()) {
                assert!(PLAYERS.contains(&k.as_str()) || CLOSED.contains(&k.as_str()), "{}: is {k} for players (PLAYERS) or not (CLOSED)?", g.id);
            }
            let (tcp, udp) = g.open_ports();
            assert!(udp.contains(&g.ports["SERVER_PORT"]), "{}", g.id);
            for (k, p) in &g.ports {
                assert!(!CLOSED.contains(&k.as_str()) || !tcp.contains(p), "{}: {k}", g.id);
            }
            assert!(g.rcon.as_ref().is_none_or(|r| !tcp.contains(&r.port)), "{}", g.id);
        }
        // Valheim answers one above its own
        let (_, udp) = c.game("valheim").unwrap().open_ports();
        let at = c.game("valheim").unwrap().ports["SERVER_PORT"];
        assert!(udp.contains(&at) && udp.contains(&(at + 1)));
        let (tcp, _) = c.game("minecraft").unwrap().open_ports();
        assert_eq!(tcp, [25565]);
        // Source games: RCON is TCP on the game's own port
        for id in ["counter-strike-2", "counter-strike-source", "left-4-dead-2", "team-fortress-2-classic"] {
            assert_eq!(c.game(id).unwrap().open_ports(), (vec![], vec![27015]), "{id}");
        }
        // the engine before it takes them over UDP there: for guests only
        // with a password that is known, and strong
        let with = |p: &str| BTreeMap::from([("RCON_PASSWORD".to_string(), p.to_string())]);
        let mut found = vec![];
        for g in &c.games {
            if g.guests_closed(&BTreeMap::new()).is_some() {
                found.push(g.id.as_str());
                for weak in ["", "changeme", "short1", "aaaaaaaaaaaaaaaa", "abababababab", "with a space in it"] {
                    assert!(g.guests_closed(&with(weak)).is_some(), "{}: {weak:?}", g.id);
                }
                assert!(g.guests_closed(&with("k7Rm2xPq9TzL4c")).is_none(), "{}", g.id);
                // one is made for a new server
                let env = crate::settings::environment(g, &BTreeMap::new(), &mut {
                    let mut n = 7u8;
                    move |b: &mut [u8]| b.iter_mut().for_each(|x| { n = n.wrapping_mul(31).wrapping_add(17); *x = n; })
                }).unwrap();
                assert!(g.guests_closed(&env).is_none(), "{}: {:?}", g.id, env.get("RCON_PASSWORD"));
                // a member's own game of that engine that never says it to the game
                let mut own = g.clone();
                own.recipe.startup = own.recipe.startup.replace(ADMIN_START, "");
                assert!(own.guests_closed(&with("k7Rm2xPq9TzL4c")).is_some(), "{}", g.id);
            }
        }
        assert_eq!(found, ["custom-hlds-engine-game", "custom-rehlds-engine-game", "sven-co-op"]);
        assert!(c.games.iter().filter(|g| g.recipe.startup.contains("hlds") || g.recipe.startup.contains("svends")).count() == found.len());
        // a member's own game with a port of another name: closed
        let mut own = c.game("minecraft").unwrap().clone();
        own.ports.insert("MAP_PORT".into(), 8123);
        assert_eq!(own.open_ports().0, [25565]);
    }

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

    // each game's world, and what in its definition puts it there; None is
    // the game's own habit, which no definition says. A new game with world
    // folders is added here once its place is known
    #[test]
    fn every_games_world_is_where_its_definition_puts_it() {
        let java = Some("java ");
        let valheim = (".config/unity3d/IronGate/Valheim/worlds_local", None);
        let known: BTreeMap<&str, (&str, Option<&str>)> = [
            ("7-days-to-die", (".local/share/7DaysToDie/Saves", None)),
            ("ark-survival-ascended", ("ShooterGame/Saved", Some("./ShooterGame/Saved/Logs/ShooterGame.log"))),
            ("ark-survival-evolved", ("ShooterGame/Saved", Some("cd ShooterGame/Binaries/Linux"))),
            ("astroneer", ("Astro/Saved/SaveGames", Some("Astro/Saved/Config/WindowsServer/"))),
            ("enshrouded", ("savegame", None)),
            ("factorio", ("saves", Some("--start-server saves/{{SAVE_NAME}}.zip"))),
            ("minecraft", ("world", java)),
            ("minecraft-bedrock", ("worlds", Some("./bedrock_server"))),
            ("minecraft-fabric", ("world", java)),
            ("minecraft-forge", ("world", java)),
            ("minecraft-modpack", ("world", java)),
            ("minecraft-neoforge", ("world", java)),
            ("minecraft-paper", ("world", java)),
            ("palworld", ("Pal/Saved/SaveGames", Some("/home/container/Pal/Binaries/"))),
            ("portal-knights", ("dedicated_server/savedata", Some("\"basicServerData.saveFolderPath\":\"./savedata\""))),
            ("project-zomboid", (".cache/Saves", Some("-cachedir=/home/container/.cache "))),
            ("rust", ("server", Some("+server.identity \"rust\""))),
            ("rust-autowipe", ("server", Some("+server.identity \"rust\""))),
            ("rust-staging", ("server", Some("+server.identity \"rust\""))),
            ("satisfactory", (".config/Epic/FactoryGame/Saved/SaveGames", None)),
            ("terraria", ("saves/Worlds", Some("/home/container/saves/Worlds/"))),
            ("terraria-tmodloader", ("saves/Worlds", Some("-world ~/saves/Worlds/"))),
            ("terraria-tshock", ("saves/Worlds", Some("-world saves/Worlds/"))),
            ("the-lord-of-the-rings-return-to-moria", ("Moria/Saved/SaveGamesDedicated", Some("./Moria/Saved/Logs/Moria.log"))),
            ("v-rising", ("save-data/Saves", Some("-persistentDataPath save-data"))),
            ("v-rising-bepinex", ("save-data/Saves", Some("-persistentDataPath save-data "))),
            ("valheim", valheim),
            ("valheim-bepinex", valheim),
            ("valheim-plus-mod", valheim),
        ]
        .into();
        let c = bundled();
        let mut named: Vec<&Game> = c.games.iter().filter(|g| !g.world.is_empty()).collect();
        named.sort_by_key(|g| &g.id);
        assert_eq!(named.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), known.keys().copied().collect::<Vec<_>>());
        for g in named {
            let (world, says) = known[g.id.as_str()];
            assert_eq!(g.world[0], world, "{}", g.id);
            let told = format!("{} {}", g.recipe.startup, g.recipe.files);
            assert!(says.is_none_or(|s| told.contains(s)), "{}: {told}", g.id);
            // told to keep its things in one folder, all of the world is in it
            if let Some((_, dir)) = told.split_once("-cachedir=/home/container/") {
                let dir = dir.split(' ').next().unwrap();
                assert!(g.world.iter().all(|w| w.starts_with(&format!("{dir}/"))), "{}: {:?}", g.id, g.world);
            }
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
