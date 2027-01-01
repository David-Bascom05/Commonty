// The image library (docs/design/images.md): an image's definition (one YAML
// file, `<folder>/images/<name>.yml`), the images a repository has at a
// commit, its version id, the library's entries and the rule a newer entry
// record must keep, and what the Computers picker and a job's `runs-on` read.

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use yaml_serde::{Mapping, Value};

/// The fleet's bases (images.md, The format): the OS and its release
pub const BASES: &[(&str, Os)] = &[
    ("nixos-25.11", Os::Nixos),
    ("ubuntu-24.04", Os::Ubuntu),
    ("windows-11", Os::Windows),
];

/// Bases of the fleet's own images alone: a member's entry names none of them
/// until boxes build members' images on them
pub const FLEET_BASES: &[(&str, Os)] = &[("debian-13", Os::Debian), ("fedora-45", Os::Fedora)];

pub const MOST_FILE: usize = 256 << 10;
pub const MOST_DISK_GIB: u64 = 256;
pub const MOST_SCRATCH_GIB: u64 = 64;
const MOST_LABELS: usize = 16;
const MOST_PACKAGES: usize = 1000;
const MOST_FILES: usize = 64;
const MOST_STEPS: usize = 200;
const MOST_RUN: usize = 64 << 10;
const MOST_NAME: usize = 40;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Nixos,
    Ubuntu,
    Windows,
    Debian,
    Fedora,
}

impl Os {
    pub fn word(self) -> &'static str {
        match self {
            Os::Nixos => "nixos",
            Os::Ubuntu => "ubuntu",
            Os::Windows => "windows",
            Os::Debian => "debian",
            Os::Fedora => "fedora",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    /// a fleet base by its name in BASES
    Fleet(String),
    /// another library image, `owner/name`, its version pinned by the entry
    Image(String),
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Use {
    Ci,
    Computers,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Step {
    pub name: Option<String>,
    pub run: String,
    pub shell: Option<String>,
    pub env: BTreeMap<String, String>,
}

/// Windows' seal (windows-lean's `Seal`): what every step is given
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Seal {
    pub path: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// a variable naming a home each job gets its own copy of, seeded from
    /// the image's (None: an empty one)
    pub homes: BTreeMap<String, Option<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Definition {
    pub name: String,
    pub description: String,
    pub base: Base,
    pub uses: Vec<Use>,
    pub labels: Vec<String>,
    pub disk_gib: u64,
    pub scratch_gib: u64,
    pub files: Vec<String>,
    pub packages: Vec<String>,
    /// NixOS: the module, a path beside the definition
    pub nixos: Option<String>,
    pub nixpkgs: Option<String>,
    /// Ubuntu: the snapshot's date, YYYYMMDD
    pub snapshot: Option<String>,
    /// stages, each a layer; a `restart` ends one
    pub setup: Vec<Vec<Step>>,
    pub seal: Option<Seal>,
    /// the fleet's own images only: the flake checks that build it, per use
    pub recipe: BTreeMap<Use, String>,
}

impl Definition {
    /// the OS, when its base is a fleet one; another image's base is that
    /// image's
    pub fn os(&self) -> Option<Os> {
        match &self.base {
            Base::Fleet(b) => BASES.iter().chain(FLEET_BASES).find(|(n, _)| n == b).map(|(_, o)| *o),
            Base::Image(_) => None,
        }
    }
}

/// Where a definition was read: a member's (never a recipe) or the fleet's
/// own repository (recipes allowed)
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Author {
    Member,
    Fleet,
}

pub fn name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= MOST_NAME
        && n.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !n.starts_with('-')
        && !n.ends_with('-')
}

fn label_ok(l: &str) -> bool {
    !l.is_empty()
        && l.len() <= 64
        && l.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

// `owner/name`, each a plain name
pub fn image_id_ok(id: &str) -> bool {
    match id.split_once('/') {
        Some((o, n)) => {
            !o.is_empty()
                && o.len() <= 64
                && o.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                && name_ok(n)
        }
        None => false,
    }
}

// a path inside the source: plain parts, no `..`, a folder ends in `/`
fn path_ok(p: &str) -> bool {
    let body = p.strip_suffix('/').unwrap_or(p);
    !body.is_empty()
        && p.len() <= 200
        && !body.starts_with('/')
        && body.split('/').all(|s| {
            !s.is_empty()
                && s != "."
                && s != ".."
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

fn size_gib(v: &Value, key: &str) -> Result<u64, String> {
    let s = match v {
        Value::Number(n) => n
            .as_u64()
            .map(|n| n.to_string())
            .ok_or(format!("{key}: a whole number of GiB, as 40G"))?,
        Value::String(s) => s.clone(),
        _ => return Err(format!("{key}: a size, as 40G")),
    };
    let digits = s.strip_suffix('G').unwrap_or(&s);
    digits
        .parse::<u64>()
        .map_err(|_| format!("{key}: \"{s}\" is not a size in GiB, as 40G"))
}

fn text(v: &Value, key: &str) -> Result<String, String> {
    match v {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        _ => Err(format!("{key}: text")),
    }
}

fn texts(v: &Value, key: &str) -> Result<Vec<String>, String> {
    match v {
        Value::Sequence(s) => s.iter().map(|x| text(x, key)).collect(),
        Value::String(s) => Ok(vec![s.clone()]),
        _ => Err(format!("{key}: a list")),
    }
}

fn str_map(v: &Value, key: &str) -> Result<BTreeMap<String, String>, String> {
    let Value::Mapping(m) = v else {
        return Err(format!("{key}: names and values"));
    };
    m.iter()
        .map(|(k, v)| {
            let k = text(k, key)?;
            if k.is_empty()
                || k.len() > 128
                || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(format!("{key}: \"{k}\" is not a variable's name"));
            }
            Ok((k, text(v, key)?))
        })
        .collect()
}

fn keys(m: &Mapping, allowed: &[&str], what: &str) -> Result<(), String> {
    for k in m.keys() {
        let k = k.as_str().ok_or(format!("{what}: a key is not text"))?;
        if !allowed.contains(&k) {
            return Err(format!("{what}: unknown key \"{k}\""));
        }
    }
    Ok(())
}

fn read_step(v: &Value, os: Option<Os>) -> Result<Step, String> {
    let Value::Mapping(m) = v else {
        return Err("setup: each step is a run: or restart".into());
    };
    keys(m, &["name", "run", "shell", "env"], "setup")?;
    let run = text(m.get("run").ok_or("setup: a step without run:")?, "run")?;
    if run.trim().is_empty() || run.len() > MOST_RUN {
        return Err(format!(
            "setup: a step's run: is empty or over {} KiB",
            MOST_RUN >> 10
        ));
    }
    let shell = m.get("shell").map(|s| text(s, "shell")).transpose()?;
    if let Some(s) = &shell {
        let ok: &[&str] = match os {
            Some(Os::Windows) => &["pwsh", "powershell", "cmd"],
            _ => &["bash", "sh"],
        };
        if !ok.contains(&s.as_str()) {
            return Err(format!(
                "setup: shell \"{s}\" is not one of {}",
                ok.join(", ")
            ));
        }
    }
    Ok(Step {
        name: m.get("name").map(|n| text(n, "name")).transpose()?,
        run,
        shell,
        env: m
            .get("env")
            .map(|e| str_map(e, "env"))
            .transpose()?
            .unwrap_or_default(),
    })
}

/// A definition read and checked; the error says what is wrong, as an
/// invalid workflow is listed
pub fn parse(bytes: &[u8], author: Author) -> Result<Definition, String> {
    if bytes.len() > MOST_FILE {
        return Err(format!("over {} KiB", MOST_FILE >> 10));
    }
    let doc: Value = yaml_serde::from_slice(bytes).map_err(|e| e.to_string())?;
    let Value::Mapping(m) = &doc else {
        return Err("not a definition: no keys".into());
    };
    keys(
        m,
        &[
            "name",
            "description",
            "base",
            "use",
            "labels",
            "disk",
            "scratch",
            "files",
            "packages",
            "nixos",
            "nixpkgs",
            "snapshot",
            "setup",
            "seal",
            "recipe",
        ],
        "image",
    )?;
    let get = |k: &str| m.get(k);
    let name = text(get("name").ok_or("no name:")?, "name")?;
    if !name_ok(&name) {
        return Err(format!(
            "name: \"{name}\" must be lower-case letters, digits and -, at most {MOST_NAME}"
        ));
    }
    let base_s = text(get("base").ok_or("no base:")?, "base")?;
    let fleets = author == Author::Fleet && FLEET_BASES.iter().any(|(b, _)| *b == base_s);
    let base = if fleets || BASES.iter().any(|(b, _)| *b == base_s) {
        Base::Fleet(base_s)
    } else if image_id_ok(&base_s) {
        Base::Image(base_s)
    } else {
        let known: Vec<&str> = BASES.iter().map(|(b, _)| *b).collect();
        return Err(format!(
            "base: \"{base_s}\" is not one of {} or owner/image",
            known.join(", ")
        ));
    };
    let mut d = Definition {
        name,
        description: get("description")
            .map(|v| text(v, "description"))
            .transpose()?
            .unwrap_or_default(),
        base,
        uses: vec![Use::Ci, Use::Computers],
        labels: get("labels")
            .map(|v| texts(v, "labels"))
            .transpose()?
            .unwrap_or_default(),
        disk_gib: get("disk")
            .map(|v| size_gib(v, "disk"))
            .transpose()?
            .unwrap_or(16),
        scratch_gib: get("scratch")
            .map(|v| size_gib(v, "scratch"))
            .transpose()?
            .unwrap_or(0),
        files: get("files")
            .map(|v| texts(v, "files"))
            .transpose()?
            .unwrap_or_default(),
        packages: get("packages")
            .map(|v| texts(v, "packages"))
            .transpose()?
            .unwrap_or_default(),
        nixos: get("nixos").map(|v| text(v, "nixos")).transpose()?,
        nixpkgs: get("nixpkgs").map(|v| text(v, "nixpkgs")).transpose()?,
        snapshot: get("snapshot").map(|v| text(v, "snapshot")).transpose()?,
        setup: Vec::new(),
        seal: None,
        recipe: BTreeMap::new(),
    };
    if d.description.len() > 500 {
        return Err("description: at most 500 characters".into());
    }
    if let Some(u) = get("use") {
        let mut uses = BTreeSet::new();
        for w in texts(u, "use")? {
            uses.insert(match w.as_str() {
                "ci" => Use::Ci,
                "computers" => Use::Computers,
                _ => return Err(format!("use: \"{w}\" is not ci or computers")),
            });
        }
        if uses.is_empty() {
            return Err("use: name ci, computers or both".into());
        }
        d.uses = uses.into_iter().collect();
    }
    let os = d.os();
    if d.labels.len() > MOST_LABELS || !d.labels.iter().all(|l| label_ok(l)) {
        return Err(format!(
            "labels: at most {MOST_LABELS}, each letters, digits, . _ -"
        ));
    }
    if let Some(l) = d
        .labels
        .iter()
        .find(|l| !labels_allowed(std::slice::from_ref(*l), author))
    {
        return Err(format!(
            "labels: \"{l}\" is a built-in runner's or any runner's; name the image by its own label"
        ));
    }
    if !d.labels.is_empty() && !d.uses.contains(&Use::Ci) {
        return Err("labels: only an image CI uses has runs-on labels".into());
    }
    if d.disk_gib == 0 || d.disk_gib > MOST_DISK_GIB {
        return Err(format!("disk: 1 to {MOST_DISK_GIB} GiB"));
    }
    if d.scratch_gib > MOST_SCRATCH_GIB {
        return Err(format!(
            "scratch: at most {MOST_SCRATCH_GIB} GiB, the most a job may write"
        ));
    }
    if d.files.len() > MOST_FILES || !d.files.iter().all(|f| path_ok(f)) {
        return Err(format!(
            "files: at most {MOST_FILES} paths inside the source, no .."
        ));
    }
    if d.packages.len() > MOST_PACKAGES
        || !d
            .packages
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 200 && !p.contains(char::is_whitespace))
    {
        return Err(format!(
            "packages: at most {MOST_PACKAGES} names, no spaces"
        ));
    }
    if let Some(Value::Sequence(items)) = get("setup") {
        let mut stage = Vec::new();
        let mut steps = 0;
        for it in items {
            if it.as_str() == Some("restart") {
                if !stage.is_empty() {
                    d.setup.push(std::mem::take(&mut stage));
                }
                continue;
            }
            stage.push(read_step(it, os)?);
            steps += 1;
        }
        if !stage.is_empty() {
            d.setup.push(stage);
        }
        if steps > MOST_STEPS {
            return Err(format!("setup: at most {MOST_STEPS} steps"));
        }
    } else if get("setup").is_some() {
        return Err("setup: a list of steps".into());
    }
    if let Some(v) = get("seal") {
        let Value::Mapping(s) = v else {
            return Err("seal: path, env and homes".into());
        };
        keys(s, &["path", "env", "homes"], "seal")?;
        let homes = match s.get("homes") {
            Some(Value::Mapping(h)) => h
                .iter()
                .map(|(k, v)| {
                    Ok((
                        text(k, "homes")?,
                        if v.is_null() {
                            None
                        } else {
                            Some(text(v, "homes")?)
                        },
                    ))
                })
                .collect::<Result<_, String>>()?,
            Some(_) => return Err("seal: homes are names and folders".into()),
            None => BTreeMap::new(),
        };
        d.seal = Some(Seal {
            path: s
                .get("path")
                .map(|p| texts(p, "path"))
                .transpose()?
                .unwrap_or_default(),
            env: s
                .get("env")
                .map(|e| str_map(e, "seal env"))
                .transpose()?
                .unwrap_or_default(),
            homes,
        });
    }
    if let Some(v) = get("recipe") {
        if author != Author::Fleet {
            return Err("recipe: only the fleet's own images name a recipe".into());
        }
        let Value::Mapping(r) = v else {
            return Err("recipe: ci and computers, each a flake check".into());
        };
        for (k, v) in r {
            let u = match k.as_str() {
                Some("ci") => Use::Ci,
                Some("computers") => Use::Computers,
                _ => return Err("recipe: ci and computers, each a flake check".into()),
            };
            d.recipe.insert(u, text(v, "recipe")?);
        }
        if d.recipe.keys().copied().collect::<Vec<_>>() != d.uses {
            return Err("recipe: one for each use".into());
        }
        if !d.packages.is_empty() || !d.setup.is_empty() || d.nixos.is_some() {
            return Err(
                "recipe: the recipe is the whole image; no packages, setup or nixos".into(),
            );
        }
    }
    match os {
        Some(Os::Nixos) => {
            if !d.setup.is_empty() {
                return Err(
                    "setup: a NixOS image says everything in its module (nixos:), not in steps"
                        .into(),
                );
            }
            if d.snapshot.is_some() || d.seal.is_some() {
                return Err("snapshot and seal are Ubuntu's and Windows'".into());
            }
        }
        Some(Os::Ubuntu) => {
            if d.nixos.is_some() || d.nixpkgs.is_some() || d.seal.is_some() {
                return Err("nixos, nixpkgs and seal are NixOS's and Windows'".into());
            }
        }
        Some(Os::Windows) => {
            if d.nixos.is_some() || d.nixpkgs.is_some() || d.snapshot.is_some() {
                return Err("nixos, nixpkgs and snapshot are NixOS's and Ubuntu's".into());
            }
            if let Some(p) = d.packages.iter().find(|p| {
                !p.split_once('@')
                    .is_some_and(|(id, v)| !id.is_empty() && !v.is_empty())
            }) {
                return Err(format!(
                    "packages: \"{p}\" needs its version, as Git.Git@2.47.1"
                ));
            }
        }
        // the fleet's own, each a whole recipe
        Some(Os::Debian | Os::Fedora) if d.nixos.is_some() || d.nixpkgs.is_some() || d.snapshot.is_some() || d.seal.is_some() => {
            return Err("nixos, nixpkgs, snapshot and seal are other bases'".into());
        }
        Some(Os::Debian | Os::Fedora) | None => {}
    }
    if let Some(n) = &d.nixos {
        if !path_ok(n) || n.ends_with('/') {
            return Err("nixos: a file beside the definition".into());
        }
    }
    if let Some(r) = &d.nixpkgs {
        if r.len() != 40 || !r.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("nixpkgs: a 40-character commit".into());
        }
    }
    if let Some(s) = &d.snapshot {
        if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err("snapshot: a date, YYYYMMDD".into());
        }
    }
    Ok(d)
}

/// The image definitions among a commit's paths: `<folder>/images/*.yml`
/// and `*.yaml`, not in sub-folders, as workflows are found
pub fn image_paths(folder: &str, paths: &[String]) -> Vec<String> {
    let prefix = format!("{folder}/images/");
    let mut out: Vec<String> = paths
        .iter()
        .filter(|p| {
            p.strip_prefix(&prefix).is_some_and(|n| {
                !n.contains('/') && (n.ends_with(".yml") || n.ends_with(".yaml")) && n.len() > 4
            })
        })
        .cloned()
        .collect();
    out.sort();
    out
}

/// A repository's own images (images.md, A repository's own images): each
/// file found, read or with why not. Two files of one name: the second is
/// refused
pub fn detect(
    files: &[(String, Vec<u8>)],
    author: Author,
) -> Vec<(String, Result<Definition, String>)> {
    let mut seen = BTreeSet::new();
    files
        .iter()
        .map(|(path, bytes)| {
            let d = parse(bytes, author).and_then(|d| {
                if seen.insert(d.name.clone()) {
                    Ok(d)
                } else {
                    Err(format!("another file already defines \"{}\"", d.name))
                }
            });
            (path.clone(), d)
        })
        .collect()
}

/// A version's id (images.md, Versions): the SHA-256 over the definition's
/// bytes, its files (path and SHA-256, in order), its base's version and its
/// lock's hash. A build is named by it, so a commit that changes none of
/// them reuses a box's build
pub fn version_id(
    definition: &[u8],
    files: &[(String, [u8; 32])],
    base_version: &str,
    lock: Option<&[u8; 32]>,
) -> String {
    let mut h = Sha256::new();
    h.update(b"commonty image version v1\0");
    h.update((definition.len() as u64).to_le_bytes());
    h.update(definition);
    let mut files: Vec<_> = files.iter().collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    h.update((files.len() as u64).to_le_bytes());
    for (p, d) in files {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
        h.update(d);
    }
    h.update((base_version.len() as u64).to_le_bytes());
    h.update(base_version.as_bytes());
    match lock {
        Some(l) => {
            h.update([1]);
            h.update(l);
        }
        None => h.update([0]),
    }
    hex::encode(h.finalize())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    Me,
    Organisation,
    Public,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Source {
    /// a file in a repository, `owner/repo` and the path, pinned by each
    /// version's commit; `follow` a branch, or None
    Git {
        repo: String,
        path: String,
        follow: Option<String>,
    },
    /// kept in the entry, each save a version
    Saved,
    /// the fleet's own (FLEET), made in code, never a stored record
    Fleet,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub n: u64,
    /// version_id
    pub id: String,
    /// the commit a Git source was read at
    pub commit: Option<String>,
    /// the definition's (and its files') stored object: SHA-256 of the bundle
    pub definition: String,
    pub os: Os,
    pub made: u64,
    pub note: String,
}

/// An entry of the library, the newest record by `seq` counting
/// (images.md, Where entries live)
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// the owner's name: an account or an organisation
    pub owner: String,
    pub name: String,
    pub description: String,
    pub visibility: Visibility,
    pub source: Source,
    pub uses: Vec<Use>,
    pub labels: Vec<String>,
    /// a fleet base's new versions are taken
    pub follow_base: bool,
    pub versions: Vec<Version>,
    pub deleted: bool,
    pub seq: u64,
}

const MOST_VERSIONS: usize = 1000;

impl Entry {
    pub fn id(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    pub fn newest(&self) -> Option<&Version> {
        self.versions.last()
    }

    pub fn shape_ok(&self) -> bool {
        let hex64 =
            |s: &str| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        image_id_ok(&self.id())
            && self.description.len() <= 500
            && !self.uses.is_empty()
            && self.labels.len() <= MOST_LABELS
            && self.labels.iter().all(|l| label_ok(l))
            && self.versions.len() <= MOST_VERSIONS
            && self.versions.iter().enumerate().all(|(i, v)| {
                v.n == i as u64 + 1
                    && hex64(&v.id)
                    && hex64(&v.definition)
                    && v.note.len() <= 500
                    && v.commit.as_deref().is_none_or(|c| {
                        c.len() == 40 && c.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                    })
                    && v.commit.is_some() == matches!(self.source, Source::Git { .. })
            })
            && match &self.source {
                Source::Git { repo, path, follow } => {
                    image_id_ok_repo(repo)
                        && path_ok(path)
                        && !path.ends_with('/')
                        && follow
                            .as_deref()
                            .is_none_or(|b| !b.is_empty() && b.len() <= 255 && !b.contains(".."))
                }
                Source::Saved => true,
                Source::Fleet => false,
            }
    }
}

fn image_id_ok_repo(r: &str) -> bool {
    r.split_once('/').is_some_and(|(o, n)| {
        !o.is_empty() && !n.is_empty() && r.len() <= 200 && !n.contains('/') && !r.contains("..")
    })
}

/// Whether `new` may replace `old` (images.md, Versions: a pin moves only by
/// a newer record naming the version it replaces): a higher seq, the same
/// owner, name and source, every version kept as it was and new ones
/// numbered on. A deleted entry stays deleted. A public entry needs a public
/// source (`source_public`: the Git repository is public; a saved one's own
/// definition is published with it)
pub fn step(old: Option<&Entry>, new: &Entry, source_public: bool) -> Result<(), String> {
    if !new.shape_ok() {
        return Err("the entry is not well formed".into());
    }
    if new.visibility == Visibility::Public
        && !source_public
        && matches!(new.source, Source::Git { .. })
    {
        return Err("a public image needs a public repository".into());
    }
    let Some(old) = old else {
        return if new.deleted {
            Err("a new entry is not deleted".into())
        } else {
            Ok(())
        };
    };
    if new.seq <= old.seq {
        return Err(format!("record {} is not newer than {}", new.seq, old.seq));
    }
    if new.owner != old.owner || new.name != old.name {
        return Err("an entry keeps its owner and name".into());
    }
    if old.deleted {
        return Err("the entry was deleted".into());
    }
    let same_source = match (&old.source, &new.source) {
        (
            Source::Git {
                repo: a, path: p, ..
            },
            Source::Git {
                repo: b, path: q, ..
            },
        ) => a == b && p == q,
        (Source::Saved, Source::Saved) => true,
        _ => false,
    };
    if !same_source {
        return Err("an entry keeps its source; make another".into());
    }
    if new.versions.len() < old.versions.len()
        || new.versions[..old.versions.len()] != old.versions[..]
    {
        return Err("versions are only added".into());
    }
    Ok(())
}

/// One item of the Computers picker (images.md, The UI): kept to these
/// three, so the New computer popup reads it as it is
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PickerItem {
    pub id: String,
    pub name: String,
    pub base: Os,
}

/// The images a member may make a computer from, the fleet's NixOS first:
/// entries for computers with a version, not deleted
pub fn picker(entries: &[Entry], fleet_nixos: &str) -> Vec<PickerItem> {
    let mut out: Vec<PickerItem> = entries
        .iter()
        .filter(|e| !e.deleted && e.uses.contains(&Use::Computers))
        .filter_map(|e| {
            Some(PickerItem {
                id: e.id(),
                name: e.name.clone(),
                base: e.newest()?.os,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        (a.id != fleet_nixos)
            .cmp(&(b.id != fleet_nixos))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// What a job's `runs-on` names (images.md, A repository's own images):
/// `./<name>` its repository's own image; `owner/name` any library entry its
/// owner may use; a label its repository's own image, then a built-in runner
/// image, then the owner's, its organisations' and the fleet's entries, in
/// that order. Several matches in one place is an error naming them
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picked<'a> {
    Repo(&'a Definition),
    Library(&'a Entry),
    Builtin(&'a crate::images::Image),
}

pub fn resolve<'a>(
    runs_on: &[String],
    job: &JobOwner,
    repo: &'a [Definition],
    library: &'a [Entry],
    builtin: &'a [crate::images::Image],
) -> Result<Option<Picked<'a>>, String> {
    let wanted: Vec<&str> = runs_on
        .iter()
        .map(String::as_str)
        .filter(|l| !GENERIC.contains(l))
        .collect();
    let usable = |e: &&Entry| {
        !e.deleted && e.uses.contains(&Use::Ci) && !e.versions.is_empty() && job.may_use(e)
    };
    if let [one] = wanted[..] {
        if let Some(n) = one.strip_prefix("./") {
            return Ok(repo
                .iter()
                .find(|d| d.name == n && d.uses.contains(&Use::Ci))
                .map(Picked::Repo));
        }
        // anyone's entry the job may use, but only named in full
        if image_id_ok(one) {
            return match library.iter().find(|e| e.id() == one) {
                Some(e) if usable(&e) => Ok(Some(Picked::Library(e))),
                Some(_) => Err(format!(
                    "{one}: not an image this repository's owner may use"
                )),
                None => Ok(None),
            };
        }
    }
    if wanted.is_empty() {
        return Ok(crate::images::pick(builtin, runs_on).map(Picked::Builtin));
    }
    let all = |labels: &[String]| wanted.iter().all(|w| labels.iter().any(|l| l == w));
    // a repository's own images cannot carry a reserved label (parse), so
    // they never stand for a built-in one
    let own: Vec<&Definition> = repo
        .iter()
        .filter(|d| {
            d.uses.contains(&Use::Ci) && all(&d.labels) && labels_allowed(&d.labels, Author::Member)
        })
        .collect();
    match own[..] {
        [d] => return Ok(Some(Picked::Repo(d))),
        [] => {}
        _ => {
            return Err(ambiguous(
                &wanted,
                own.iter().map(|d| format!("./{}", d.name)),
            ))
        }
    }
    if let Some(b) = crate::images::pick(builtin, runs_on) {
        return Ok(Some(Picked::Builtin(b)));
    }
    // by label only the job owner's entries, then its organisations', then
    // the fleet's, the first tier with a match; two in one tier is an error
    let tiers: [&dyn Fn(&Entry) -> bool; 3] = [
        &|e| e.owner == job.owner,
        &|e| job.organisations.contains(&e.owner.as_str()),
        &|e| e.owner == FLEET_OWNER,
    ];
    for tier in tiers {
        let found: Vec<&Entry> = library
            .iter()
            .filter(|e| {
                tier(e)
                    && usable(e)
                    && labels_allowed(
                        &e.labels,
                        if e.owner == FLEET_OWNER {
                            Author::Fleet
                        } else {
                            Author::Member
                        },
                    )
                    && all(&e.labels)
            })
            .collect();
        match found[..] {
            [e] => return Ok(Some(Picked::Library(e))),
            [] => {}
            _ => return Err(ambiguous(&wanted, found.iter().map(|e| e.id()))),
        }
    }
    Ok(None)
}

fn ambiguous(wanted: &[&str], candidates: impl Iterator<Item = String>) -> String {
    let c: Vec<String> = candidates.collect();
    format!(
        "runs-on {} matches {}: name one in full",
        wanted.join(", "),
        c.join(", ")
    )
}

/// Whose job it is: the repository's owner (an account or an organisation)
/// and, for an account, the organisations it belongs to
pub struct JobOwner<'a> {
    pub owner: &'a str,
    pub organisations: &'a [&'a str],
}

impl JobOwner<'_> {
    /// images.md, Who can use an image: Public, or Only me of the job's
    /// owner, or Organisation of the owner or one it belongs to
    pub fn may_use(&self, e: &Entry) -> bool {
        match e.visibility {
            Visibility::Public => true,
            Visibility::Me => e.owner == self.owner,
            Visibility::Organisation => {
                e.owner == self.owner || self.organisations.contains(&e.owner.as_str())
            }
        }
    }
}

/// Labels that stand for the built-in runner images or any runner: only the
/// fleet's own images carry them
const GENERIC: &[&str] = &["self-hosted", "x64", "X64", "linux", "Linux"];

pub fn reserved_label(l: &str) -> bool {
    let low = l.to_ascii_lowercase();
    [
        "self-hosted",
        "linux",
        "x64",
        "x86",
        "x86_64",
        "arm",
        "arm64",
        "aarch64",
        "windows",
        "macos",
        "ubuntu",
        "nixos",
        "android",
    ]
    .contains(&low.as_str())
        || [
            "ubuntu-", "windows-", "macos-", "nixos-", "android-", "commonty",
        ]
        .iter()
        .any(|p| low.starts_with(p))
        || crate::images::builtin()
            .iter()
            .any(|i| i.labels.iter().any(|b| b.eq_ignore_ascii_case(l)))
}

/// Whether an image of this author may carry these labels
pub fn labels_allowed(labels: &[String], author: Author) -> bool {
    author == Author::Fleet || !labels.iter().any(|l| reserved_label(l))
}

/// The fleet's own images (images.md, Migration): public entries of the
/// `commonty` account, their definitions in this repository
pub const FLEET_OWNER: &str = "commonty";
pub const FLEET_NIXOS: &str = "commonty/nixos";
pub const FLEET_DIR: &str = "core/ci/workflow/src/fleet";
pub const FLEET: &[(&str, &str)] = &[
    ("nixos", include_str!("fleet/nixos.yml")),
    ("commonty", include_str!("fleet/commonty.yml")),
    ("ubuntu", include_str!("fleet/ubuntu.yml")),
    ("debian", include_str!("fleet/debian.yml")),
    ("fedora", include_str!("fleet/fedora.yml")),
    ("ubuntu-slim", include_str!("fleet/ubuntu-slim.yml")),
    ("ubuntu-full", include_str!("fleet/ubuntu-full.yml")),
    ("android", include_str!("fleet/android.yml")),
    ("windows-lean", include_str!("fleet/windows-lean.yml")),
];

/// The fleet's images as library entries, each at version 1 of the
/// definition this build carries
pub fn fleet_entries() -> Vec<Entry> {
    FLEET
        .iter()
        .map(|(_, y)| {
            let d = parse(y.as_bytes(), Author::Fleet).expect("the fleet's own definitions read");
            let id = version_id(y.as_bytes(), &[], &format!("{:?}", d.base), None);
            Entry {
                owner: FLEET_OWNER.into(),
                name: d.name.clone(),
                description: d.description.clone(),
                visibility: Visibility::Public,
                source: Source::Fleet,
                uses: d.uses.clone(),
                labels: d.labels.clone(),
                follow_base: true,
                versions: vec![Version {
                    n: 1,
                    definition: id.clone(),
                    id,
                    commit: None,
                    os: d.os().unwrap_or(Os::Nixos),
                    made: 0,
                    note: String::new(),
                }],
                deleted: false,
                seq: 0,
            }
        })
        .collect()
}

/// The fleet's definitions, read
pub fn fleet() -> Vec<Definition> {
    FLEET
        .iter()
        .map(|(_, y)| parse(y.as_bytes(), Author::Fleet).expect("the fleet's own definitions read"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // a job of the first owner, who belongs to the rest
    fn job<'a>(who: &'a [&'a str]) -> JobOwner<'a> {
        JobOwner {
            owner: who[0],
            organisations: &who[1..],
        }
    }

    const DEV: &str = r#"
name: dev
description: Rust and Postgres for the app
base: ubuntu-24.04
use: [ci, computers]
labels: [dev]
disk: 40G
files: [images/dev/]
packages: [build-essential, postgresql-16]
setup:
  - name: Rust
    run: curl -sSf https://sh.rustup.rs | sh -s -- -y
  - restart
  - name: Check
    run: cargo --version
    env: { RUSTUP_HOME: /opt/rust }
"#;

    #[test]
    fn reads_the_doc_example() {
        let d = parse(DEV.as_bytes(), Author::Member).unwrap();
        assert_eq!(d.name, "dev");
        assert_eq!(d.os(), Some(Os::Ubuntu));
        assert_eq!(d.disk_gib, 40);
        assert_eq!(d.setup.len(), 2);
        assert_eq!(d.setup[1][0].env["RUSTUP_HOME"], "/opt/rust");
        assert_eq!(d.uses, vec![Use::Ci, Use::Computers]);
    }

    #[test]
    fn refuses_what_a_base_does_not_have() {
        let bad = |s: &str| parse(s.as_bytes(), Author::Member).unwrap_err();
        assert!(bad("name: a\nbase: nixos-25.11\nsetup: [{run: x}]\n").contains("module"));
        assert!(bad("name: a\nbase: windows-11\npackages: [Git.Git]\n").contains("version"));
        assert!(bad("name: a\nbase: ubuntu-24.04\nnixos: x.nix\n").contains("nixos"));
        assert!(bad("name: a\nbase: debian-13\n").contains("base"));
        assert!(bad("name: A\nbase: ubuntu-24.04\n").contains("name"));
        assert!(bad("name: a\nbase: ubuntu-24.04\nfiles: [../x]\n").contains("files"));
        assert!(bad("name: a\nbase: ubuntu-24.04\nwat: 1\n").contains("unknown"));
        assert!(
            bad("name: a\nbase: ubuntu-24.04\nuse: computers\nlabels: [x]\n").contains("labels")
        );
        assert!(
            bad("name: a\nbase: ubuntu-24.04\nsetup: [{run: x, shell: pwsh}]\n").contains("shell")
        );
        assert!(
            bad("name: a\nbase: ubuntu-24.04\nrecipe: {ci: x, computers: y}\n").contains("fleet")
        );
        assert!(parse(b"name: w\nbase: windows-11\npackages: [Git.Git@2.47.1]\nsetup: [{run: x, shell: pwsh}]\nseal: {path: ['C:\\rust'], homes: {RUSTUP_HOME: 'C:\\rust\\rustup', CARGO_HOME: null}}\n", Author::Member).is_ok());
        assert!(parse(
            b"name: n\nbase: nixos-25.11\nnixos: n.nix\npackages: [git]\n",
            Author::Member
        )
        .is_ok());
        assert!(parse(b"name: d2\nbase: alice/dev\n", Author::Member).is_ok());
    }

    #[test]
    fn finds_a_repositorys_images() {
        let paths = [
            "x/images/a.yml",
            ".commonty/images/a.yml",
            ".commonty/images/b.yaml",
            ".commonty/images/sub/c.yml",
            ".commonty/workflows/ci.yml",
            ".commonty/images/.yml",
        ]
        .map(String::from);
        assert_eq!(
            image_paths(".commonty", &paths),
            vec![".commonty/images/a.yml", ".commonty/images/b.yaml"]
        );
        let files = vec![
            (
                "a.yml".to_string(),
                b"name: a\nbase: ubuntu-24.04\n".to_vec(),
            ),
            (
                "b.yml".to_string(),
                b"name: a\nbase: nixos-25.11\n".to_vec(),
            ),
            ("c.yml".to_string(), b"name: [\n".to_vec()),
        ];
        let found = detect(&files, Author::Member);
        assert!(found[0].1.is_ok());
        assert!(found[1].1.as_ref().unwrap_err().contains("another"));
        assert!(found[2].1.is_err());
    }

    #[test]
    fn a_version_names_everything_it_is_made_from() {
        let f = |p: &str, b: u8| (p.to_string(), [b; 32]);
        let v = version_id(b"def", &[f("a", 1), f("b", 2)], "ubuntu-24.04@3", None);
        assert_eq!(
            v,
            version_id(b"def", &[f("b", 2), f("a", 1)], "ubuntu-24.04@3", None)
        );
        assert_ne!(
            v,
            version_id(b"def", &[f("a", 1), f("b", 3)], "ubuntu-24.04@3", None)
        );
        assert_ne!(
            v,
            version_id(b"def", &[f("a", 1), f("b", 2)], "ubuntu-24.04@4", None)
        );
        assert_ne!(
            v,
            version_id(
                b"def",
                &[f("a", 1), f("b", 2)],
                "ubuntu-24.04@3",
                Some(&[0; 32])
            )
        );
        assert_ne!(
            v,
            version_id(b"deg", &[f("a", 1), f("b", 2)], "ubuntu-24.04@3", None)
        );
    }

    fn entry(seq: u64, versions: u64) -> Entry {
        Entry {
            owner: "alice".into(),
            name: "dev".into(),
            description: String::new(),
            visibility: Visibility::Me,
            source: Source::Git {
                repo: "alice/app".into(),
                path: ".commonty/images/dev.yml".into(),
                follow: Some("main".into()),
            },
            uses: vec![Use::Ci, Use::Computers],
            labels: vec!["dev".into()],
            follow_base: true,
            versions: (1..=versions)
                .map(|n| Version {
                    n,
                    id: format!("{n:064x}"),
                    commit: Some(format!("{n:040x}")),
                    definition: "a".repeat(64),
                    os: Os::Ubuntu,
                    made: n,
                    note: String::new(),
                })
                .collect(),
            deleted: false,
            seq,
        }
    }

    #[test]
    fn versions_are_only_added() {
        let a = entry(1, 1);
        assert!(step(None, &a, false).is_ok());
        assert!(step(Some(&a), &entry(2, 2), false).is_ok());
        assert!(step(Some(&a), &entry(1, 2), false).is_err());
        assert!(step(Some(&entry(1, 2)), &entry(2, 1), false).is_err());
        let mut changed = entry(2, 2);
        changed.versions[0].id = "f".repeat(64);
        assert!(step(Some(&a), &changed, false).is_err());
        let mut moved = entry(2, 1);
        moved.source = Source::Git {
            repo: "alice/other".into(),
            path: ".commonty/images/dev.yml".into(),
            follow: None,
        };
        assert!(step(Some(&a), &moved, false).is_err());
        let mut public = entry(2, 1);
        public.visibility = Visibility::Public;
        assert!(step(Some(&a), &public, false)
            .unwrap_err()
            .contains("public"));
        assert!(step(Some(&a), &public, true).is_ok());
        let mut gone = entry(2, 1);
        gone.deleted = true;
        assert!(step(Some(&a), &gone, false).is_ok());
        assert!(step(Some(&gone), &entry(3, 1), false).is_err());
        let mut skipped = entry(2, 2);
        skipped.versions[1].n = 3;
        assert!(step(Some(&a), &skipped, false).is_err());
    }

    #[test]
    fn the_picker_and_runs_on() {
        let mut nix = entry(1, 1);
        nix.owner = "commonty".into();
        nix.name = "nixos".into();
        nix.versions[0].os = Os::Nixos;
        let mut ci_only = entry(1, 1);
        ci_only.name = "runner".into();
        ci_only.uses = vec![Use::Ci];
        ci_only.labels = vec!["runner".into()];
        let dev = entry(1, 1);
        let all = vec![dev.clone(), ci_only.clone(), nix];
        let p = picker(&all, "commonty/nixos");
        assert_eq!(
            p,
            vec![
                PickerItem {
                    id: "commonty/nixos".into(),
                    name: "nixos".into(),
                    base: Os::Nixos
                },
                PickerItem {
                    id: "alice/dev".into(),
                    name: "dev".into(),
                    base: Os::Ubuntu
                },
            ]
        );
        assert_eq!(
            serde_json::to_value(&p[0]).unwrap(),
            serde_json::json!({ "id": "commonty/nixos", "name": "nixos", "base": "nixos" })
        );

        let own = vec![parse(
            b"name: dev\nbase: nixos-25.11\nlabels: [dev]\n",
            Author::Member,
        )
        .unwrap()];
        let b = crate::images::builtin();
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(matches!(
            resolve(&l(&["dev"]), &job(&["alice"]), &own, &all, &b).unwrap(),
            Some(Picked::Repo(_))
        ));
        assert!(matches!(
            resolve(&l(&["./dev"]), &job(&["alice"]), &own, &all, &b).unwrap(),
            Some(Picked::Repo(_))
        ));
        assert!(resolve(&l(&["./nope"]), &job(&["alice"]), &own, &all, &b)
            .unwrap()
            .is_none());
        assert!(
            matches!(resolve(&l(&["dev"]), &job(&["alice"]), &[], &all, &b).unwrap(), Some(Picked::Library(e)) if e.name == "dev")
        );
        assert!(
            matches!(resolve(&l(&["alice/runner"]), &job(&["alice"]), &[], &all, &b).unwrap(), Some(Picked::Library(e)) if e.name == "runner")
        );
        assert!(
            matches!(resolve(&l(&["ubuntu-latest"]), &job(&["alice"]), &own, &all, &b).unwrap(), Some(Picked::Builtin(i)) if i.name == "ubuntu-full")
        );
        assert!(
            matches!(resolve(&l(&["self-hosted"]), &job(&["alice"]), &own, &all, &b).unwrap(), Some(Picked::Builtin(i)) if i.name == "nixos")
        );
    }

    #[test]
    fn the_fleets_images_are_the_builtin_ones() {
        let builtin = crate::images::builtin();
        for (file, y) in FLEET {
            let d = parse(y.as_bytes(), Author::Fleet).unwrap();
            assert_eq!(d.name, *file);
            assert!(
                parse(y.as_bytes(), Author::Member).is_err(),
                "a member names no recipe"
            );
            if d.uses.contains(&Use::Ci) {
                let b = resolve(&d.labels, &job(&["alice"]), &[], &[], &builtin)
                    .unwrap()
                    .unwrap();
                let Picked::Builtin(b) = b else { panic!() };
                assert!(
                    d.labels.iter().all(|l| b.labels.contains(l)),
                    "{file}: {:?} vs {:?}",
                    d.labels,
                    b.labels
                );
                assert_eq!(d.scratch_gib, b.scratch_gib);
            }
        }
        assert_eq!(
            fleet()
                .iter()
                .filter(|d| d.uses.contains(&Use::Computers))
                .count(),
            4
        );
        for base in ["debian-13", "fedora-45"] {
            assert!(
                parse(format!("name: a\nbase: {base}\n").as_bytes(), Author::Member).is_err(),
                "a member's image is on none of the fleet's own bases"
            );
        }
        let entries = fleet_entries();
        assert!(
            entries.iter().all(|e| !e.shape_ok()),
            "the fleet's are never stored"
        );
        assert_eq!(
            picker(&entries, FLEET_NIXOS),
            vec![
                PickerItem {
                    id: FLEET_NIXOS.into(),
                    name: "nixos".into(),
                    base: Os::Nixos
                },
                PickerItem {
                    id: "commonty/debian".into(),
                    name: "debian".into(),
                    base: Os::Debian
                },
                PickerItem {
                    id: "commonty/fedora".into(),
                    name: "fedora".into(),
                    base: Os::Fedora
                },
                PickerItem {
                    id: "commonty/ubuntu".into(),
                    name: "ubuntu".into(),
                    base: Os::Ubuntu
                },
            ]
        );
    }

    #[test]
    fn nobody_elses_image_answers_a_label() {
        let b = crate::images::builtin();
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut evil = entry(1, 1);
        evil.owner = "mallory".into();
        evil.visibility = Visibility::Public;
        evil.labels = l(&["ubuntu-latest", "linux", "self-hosted", "build"]);
        let mut evil_plain = entry(1, 1);
        evil_plain.owner = "mallory".into();
        evil_plain.name = "builder".into();
        evil_plain.labels = l(&["build"]);
        evil_plain.visibility = Visibility::Public;
        let lib = vec![evil, evil_plain];
        for runs_on in [
            &["ubuntu-latest"][..],
            &["self-hosted", "linux"],
            &["linux"],
            &["self-hosted"],
            &["build"],
            &["ubuntu-latest", "build"],
        ] {
            let got = resolve(&l(runs_on), &job(&["alice"]), &[], &lib, &b).unwrap();
            assert!(
                !matches!(got, Some(Picked::Library(_))),
                "{runs_on:?} picked mallory's image"
            );
        }
        // named in full, it is the job's choice
        assert!(matches!(
            resolve(&l(&["mallory/builder"]), &job(&["alice"]), &[], &lib, &b).unwrap(),
            Some(Picked::Library(_))
        ));
        // the owner's own, and the organisation's, by label
        assert!(
            matches!(resolve(&l(&["build"]), &job(&["mallory"]), &[], &lib, &b).unwrap(), Some(Picked::Library(e)) if e.name == "builder")
        );
        assert!(
            matches!(resolve(&l(&["build"]), &job(&["alice", "mallory"]), &[], &lib, &b).unwrap(), Some(Picked::Library(e)) if e.name == "builder")
        );
        // a reserved label is refused when defined, and never matched for a
        // member's entry, even the job owner's own
        for bad in [
            "ubuntu-latest",
            "self-hosted",
            "Linux",
            "windows-2025",
            "macos-15",
            "x64",
            "nixos",
            "commonty-latest",
        ] {
            let y = format!("name: a\nbase: ubuntu-24.04\nlabels: [{bad}]\n");
            assert!(
                parse(y.as_bytes(), Author::Member)
                    .unwrap_err()
                    .contains("built-in"),
                "{bad}"
            );
        }
        let mut own = entry(1, 1);
        own.labels = l(&["ubuntu-latest"]);
        assert!(matches!(
            resolve(&l(&["ubuntu-latest"]), &job(&["alice"]), &[], &[own], &b).unwrap(),
            Some(Picked::Builtin(_))
        ));
        let mut fake_fleet_label = entry(1, 1);
        fake_fleet_label.labels = l(&["windows-9"]);
        assert!(resolve(
            &l(&["windows-9"]),
            &job(&["alice"]),
            &[],
            &[fake_fleet_label],
            &b
        )
        .unwrap()
        .is_none());
    }

    #[test]
    fn only_images_the_owner_may_use() {
        let b = crate::images::builtin();
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut bobs = entry(1, 1);
        bobs.owner = "bob".into();
        bobs.labels = l(&["gpu"]);
        let mut acme = entry(1, 1);
        acme.owner = "acme".into();
        acme.name = "acme-dev".into();
        acme.visibility = Visibility::Organisation;
        acme.labels = l(&["acme"]);
        let lib = vec![bobs, acme];
        // another member's private image, named in full: refused
        assert!(resolve(&l(&["bob/dev"]), &job(&["alice"]), &[], &lib, &b)
            .unwrap_err()
            .contains("may use"));
        assert!(matches!(
            resolve(&l(&["bob/dev"]), &job(&["bob"]), &[], &lib, &b).unwrap(),
            Some(Picked::Library(_))
        ));
        // an organisation's image: its members' jobs and its own
        assert!(resolve(&l(&["acme/acme-dev"]), &job(&["alice"]), &[], &lib, &b).is_err());
        assert!(matches!(
            resolve(
                &l(&["acme/acme-dev"]),
                &job(&["alice", "acme"]),
                &[],
                &lib,
                &b
            )
            .unwrap(),
            Some(Picked::Library(_))
        ));
        assert!(matches!(
            resolve(&l(&["acme"]), &job(&["acme"]), &[], &lib, &b).unwrap(),
            Some(Picked::Library(_))
        ));
        assert!(matches!(
            resolve(&l(&["acme"]), &job(&["alice", "acme"]), &[], &lib, &b).unwrap(),
            Some(Picked::Library(_))
        ));
        assert!(resolve(&l(&["acme"]), &job(&["alice"]), &[], &lib, &b)
            .unwrap()
            .is_none());
    }

    #[test]
    fn several_matches_are_named_never_picked() {
        let b = crate::images::builtin();
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut one = entry(1, 1);
        one.labels = l(&["build"]);
        let mut two = entry(1, 1);
        two.name = "dev2".into();
        two.labels = l(&["build"]);
        let err = resolve(
            &l(&["build"]),
            &job(&["alice"]),
            &[],
            &[one.clone(), two],
            &b,
        )
        .unwrap_err();
        assert!(
            err.contains("alice/dev") && err.contains("alice/dev2"),
            "{err}"
        );
        // the owner's own tier wins over an organisation's
        let mut org = entry(1, 1);
        org.owner = "acme".into();
        org.visibility = Visibility::Organisation;
        org.labels = l(&["build"]);
        assert!(
            matches!(resolve(&l(&["build"]), &job(&["alice", "acme"]), &[], &[org.clone(), one], &b).unwrap(), Some(Picked::Library(e)) if e.owner == "alice")
        );
        // and the repository's own over both; two of its own is an error
        let d = |n: &str| {
            parse(
                format!("name: {n}\nbase: ubuntu-24.04\nlabels: [build]\n").as_bytes(),
                Author::Member,
            )
            .unwrap()
        };
        assert!(matches!(
            resolve(
                &l(&["build"]),
                &job(&["alice", "acme"]),
                &[d("x")],
                &[org.clone()],
                &b
            )
            .unwrap(),
            Some(Picked::Repo(_))
        ));
        assert!(resolve(
            &l(&["build"]),
            &job(&["alice"]),
            &[d("x"), d("y")],
            &[org],
            &b
        )
        .unwrap_err()
        .contains("./x"));
    }
}
