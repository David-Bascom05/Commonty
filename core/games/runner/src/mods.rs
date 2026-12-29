//! Mods in a server's mod folder (games.md, Mods): a file put in as it came
//! (a Modrinth jar, a dropped dll), or a package unpacked into a folder of its
//! own (Thunderstore's zips, Satisfactory's), each switched on and off by
//! moving it out of the folder the game loads from. All of it through the
//! confined folder; an archive's entry names are checked one by one, links in
//! it are left out, its size is capped, and it is unpacked beside the mods and
//! moved in whole.
use crate::confined::Folder;
use crate::{ids, packs};
use commonty_games_core::catalogue::{is_inside, Lies, ListForm, ModSource, Mods};
use std::io::{Read, Seek};

const OFF: &str = ".commonty/mods-off";
pub(crate) const NEW: &str = ".commonty/mods-new";
pub(crate) const OLD: &str = ".commonty/mods-old";
/// how it was before a change: there while the change is under way
const BEFORE: &str = ".commonty/mods-old/before.json";
// what was put in as files, in the order it loads
pub(crate) const RECORD: &str = ".commonty/mods.json";
const MAX_ENTRIES: usize = 10_000;
pub(crate) const MAX_UNPACKED: u64 = 1 << 30;
// what a mod says of itself, read whole
const MAX_SAYS: u64 = 1 << 20;
/// a mod file at most, as the app fetches them
pub const MAX_FILE: u64 = 256 << 20;
// Satisfactory's mods that say GameFeature go one folder deeper
const FEATURES: &str = "GameFeatures";

// an updated mod's old names, each with the one that took its place
const REPLACED: &str = ".commonty/mods-replaced.json";

/// said where the installed build can't be read
pub const NO_BUILD: &str = "this server's version of the game can't be read, so no mod was added and nothing on it changed. If it has never run, start it once";

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct Installed {
    pub name: String,
    pub on: bool,
    /// as the mod says it itself, where its kind does
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// what a mod named by its id is called, and the names it goes by in the
    /// game where it has several
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct Part {
    pub name: String,
    pub on: bool,
}

impl Installed {
    pub(crate) fn file(name: String, on: bool, version: Option<String>) -> Installed {
        Installed { name, on, version, title: None, parts: vec![] }
    }
}

pub fn is_mod_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with(['.', ' ']) && !s.ends_with(' ')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-+()[]',&!@#=~ ".contains(c))
}

fn off_dir(m: &Mods) -> String {
    format!("{OFF}/{}", m.folder.replace('/', "_"))
}

pub(crate) fn err(why: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string())
}

/// Put a mod in, switched on, as a file or a zip of it.
pub fn install(server: &Folder, m: &Mods, name: &str, bytes: &[u8]) -> std::io::Result<Put> {
    install_from(server, m, name, std::io::Cursor::new(bytes), false)
}

/// What one file brought: a zip may hold several mods, and files that are no
/// mod of this game
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct Put {
    pub installed: Vec<Installed>,
    pub left_out: usize,
}

// one mod as it lies unpacked, before it goes in
struct Staged {
    from: String,
    name: String,
    deeper: bool,
}

/// The same from a file. With `replace` it takes the place of one of its name,
/// on or off as that was, once all of it is there.
pub fn install_from<R: Read + Seek>(server: &Folder, m: &Mods, name: &str, file: R, replace: bool) -> std::io::Result<Put> {
    install_over(server, m, name, file, replace, false)
}

/// And with `over` that of one a person laid in the server's folder themselves
pub fn install_over<R: Read + Seek>(server: &Folder, m: &Mods, name: &str, file: R, replace: bool, over: bool) -> std::io::Result<Put> {
    install_instead(server, m, name, file, (replace, over), &[])
}

/// And one that takes the place of the mods named in `instead`, its older
/// versions under other names: they go in the one change that puts it in, and
/// it is on if one of them was
pub fn install_instead<R: Read + Seek>(server: &Folder, m: &Mods, name: &str, file: R, (replace, over): (bool, bool), instead: &[String]) -> std::io::Result<Put> {
    // what one cut off left half done is no measure of what is here
    undo(server)?;
    if !is_mod_name(name) {
        return Err(err("not a name a mod file can have"));
    }
    if m.ids.is_some() {
        return Err(err("this game fetches its mods itself: add one by its id"));
    }
    if !instead.is_empty() && (by_file(m) || m.kind == Lies::Packs) {
        return Err(err("a mod put in as a file takes the place of its own name alone"));
    }
    if m.kind == Lies::Packs {
        return packs::install(server, m, name, file, replace, over);
    }
    // a mod of one build can stop a server of another from starting: with the
    // build not known, nothing here is touched
    if m.source == ModSource::Ficsit && build(server, m).is_none() {
        return Err(err(NO_BUILD));
    }
    server.remove(NEW)?;
    let made = stage(server, m, name, file).and_then(|(staged, left_out)| {
        let mut ours = recorded(server);
        for s in &staged {
            if !is_mod_name(&s.name) {
                return Err(err("not a name a mod can have"));
            }
            let had = place(server, m, &s.name).is_some();
            if had && by_file(m) && !ours.contains(&s.name) {
                return Err(err(&format!("{} is the game's own", s.name)));
            }
            if had && !replace {
                return Err(err("a mod by that name is already in"));
            }
        }
        if !instead.is_empty() {
            return Ok(Put { installed: put_instead(server, m, staged, instead)?, left_out });
        }
        let mut installed = Vec::new();
        for s in staged {
            // recorded first: a mod is never in the folder without a name to take it out by
            if by_file(m) && !ours.contains(&s.name) {
                ours.push(s.name.clone());
                record(server, &ours)?;
            }
            installed.push(put(server, m, s)?);
        }
        tell_game(server, m, None)?;
        Ok(Put { installed, left_out })
    });
    let _ = server.remove(NEW);
    made
}

// the mods of a file, unpacked beside the mod folder, and how many of its
// files belong to none
fn stage<R: Read + Seek>(server: &Folder, m: &Mods, name: &str, mut file: R) -> std::io::Result<(Vec<Staged>, usize)> {
    let at = format!("{NEW}/mod");
    let mut head = [0u8; 4];
    let zipped = file.read_exact(&mut head).is_ok() && &head == b"PK\x03\x04";
    file.rewind()?;
    let is_zip = zipped && name.to_ascii_lowercase().ends_with(".zip");
    let one = |name: &str| (vec![Staged { from: at.clone(), name: name.to_string(), deeper: false }], 0);
    if m.source == ModSource::Ficsit {
        if !is_zip {
            return Err(err("not a mod of this game"));
        }
        unpack_from(server, &at, file, &mut { MAX_UNPACKED })?;
        let own = plugin_of(server, &at)?;
        let built = build(server, m).and_then(|b| b.parse::<u64>().ok()).unwrap_or(0);
        if let Some(asks) = own.asks.as_ref().filter(|a| !suits(built, a)) {
            return Err(err(&format!("{} is for game version {asks}, and this server runs {built}", own.name)));
        }
        return Ok((vec![Staged { from: at, name: own.name, deeper: own.feature }], 0));
    }
    if !is_zip || m.kind == Lies::Whole {
        if by_file(m) && m.ext.is_empty() {
            return Err(err("this game's mods are folders: put in the whole folder, or a zip of it"));
        }
        if !m.ext.is_empty() && !m.ext.iter().any(|e| ends(name, e)) {
            return Err(err(&format!("this game's mods end in {}", m.ext.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(", "))));
        }
        let mut out = server.create(&at)?;
        std::io::copy(&mut file, &mut out)?;
        out.sync_all()?;
        return Ok(one(name));
    }
    unpack_from(server, &at, file, &mut { MAX_UNPACKED })?;
    let stem = &name[..name.len() - 4];
    if !by_file(m) {
        return Ok(one(stem));
    }
    let files: Vec<String> = server.files_under(&at)?.into_iter().map(|(p, _)| p).collect();
    if m.kind == Lies::Files {
        let mut staged: Vec<Staged> = Vec::new();
        let mut left_out = 0;
        for p in &files {
            let own = p.rsplit('/').next().unwrap_or(p);
            if !m.ext.iter().any(|e| ends(own, e)) {
                left_out += usize::from(!is_paper(own));
            } else if staged.iter().any(|s| s.name.eq_ignore_ascii_case(own)) {
                return Err(err("two files of one name in it: put in the one you want by itself"));
            } else {
                staged.push(Staged { from: p.clone(), name: own.to_string(), deeper: false });
            }
        }
        if !staged.iter().any(|s| ends(&s.name, &m.ext[0])) {
            return Err(err(&format!("no .{} in it", m.ext[0])));
        }
        return Ok((staged, left_out));
    }
    // a package: the folder it was packed in is it; one packed with the game's
    // mod folder around it, or folders side by side, are each mod in them
    let mut root = at.clone();
    let mut own = stem.to_string();
    loop {
        let mut dirs = std::collections::BTreeSet::new();
        let mut loose = 0;
        for p in &files {
            let Some(rest) = p.strip_prefix(&format!("{root}/")) else { continue };
            match rest.split_once('/') {
                Some((d, _)) => { dirs.insert(d.to_string()); }
                None => loose += usize::from(!is_paper(rest)),
            }
        }
        if loose > 0 || dirs.is_empty() {
            return Ok((vec![Staged { from: root, name: own, deeper: false }], 0));
        }
        let first = dirs.first().cloned().unwrap_or_default();
        if dirs.len() > 1 {
            return Ok((dirs.into_iter().map(|d| Staged { from: format!("{root}/{d}"), name: d, deeper: false }).collect(), 0));
        }
        // only one folder: a mod, unless it is the game's own mod folder
        let around = m.folder.split('/').any(|f| f.eq_ignore_ascii_case(&first));
        root = format!("{root}/{first}");
        if !around {
            return Ok((vec![Staged { from: root, name: first, deeper: false }], 0));
        }
        own = stem.to_string();
    }
}

/// What a change of the mods is undone by
#[derive(serde::Serialize, serde::Deserialize)]
struct Before {
    /// where each old one was; it lies aside by its number
    old: Vec<String>,
    /// where the new ones go
    new: Vec<String>,
    /// the add-ons' list as it was; none: not one of a change of add-ons, or
    /// it could not be read
    list: Option<String>,
}

fn aside(i: usize) -> String {
    format!("{OLD}/{i}")
}

/// New mods in the place of old ones, whole or not at all: each `from`
/// renamed to its place, then `done` (the list written). What fails is undone
/// here, what a power cut stops at the runner's next start (`undo`)
pub(crate) fn swap(server: &Folder, old: &[String], new: &[(String, String)], list: Option<String>, done: impl FnOnce() -> std::io::Result<()>) -> std::io::Result<()> {
    undo(server)?;
    server.remove(OLD)?;
    let old: Vec<String> = old.iter().filter(|at| server.exists(at)).cloned().collect();
    let before = Before { old: old.clone(), new: new.iter().map(|(_, to)| to.clone()).collect(), list };
    server.write(BEFORE, &serde_json::to_vec(&before)?)?;
    let made = (|| {
        for (i, at) in old.iter().enumerate() {
            server.rename(at, &aside(i))?;
        }
        for (from, to) in new {
            server.rename(from, to)?;
        }
        done()?;
        // from here on the new ones are the server's
        server.remove(BEFORE)
    })();
    if made.is_err() {
        undo(server)?;
    } else {
        // what stays of the old is in nobody's way
        let _ = server.remove(OLD);
    }
    made
}

/// A change that did not come to its end, undone. True if there was one. It
/// may be cut off itself, and starts over
pub fn undo(server: &Folder) -> std::io::Result<bool> {
    let bytes = server.read(BEFORE)?;
    if bytes.is_empty() {
        return Ok(false);
    }
    let b: Before = serde_json::from_slice(&bytes)?;
    for to in b.new.iter().filter(|to| !b.old.contains(to)) {
        server.remove(to)?;
    }
    for (i, at) in b.old.iter().enumerate().filter(|(i, _)| server.exists(&aside(*i))) {
        server.remove(at)?;
        server.rename(&aside(i), at)?;
    }
    match b.list.as_deref() {
        Some("") => server.remove(packs::RECORD)?,
        Some(l) => server.write(packs::RECORD, l.as_bytes())?,
        None => {}
    }
    server.remove(BEFORE)?;
    let _ = server.remove(OLD);
    Ok(true)
}

fn goes(m: &Mods, s: &Staged, on: bool) -> String {
    let base = if on { m.folder.clone() } else { off_dir(m) };
    if s.deeper { format!("{base}/{FEATURES}/{}", s.name) } else { format!("{base}/{}", s.name) }
}

fn put_instead(server: &Folder, m: &Mods, staged: Vec<Staged>, instead: &[String]) -> std::io::Result<Vec<Installed>> {
    let had: Vec<(String, bool)> = instead.iter().filter(|n| is_mod_name(n)).filter_map(|n| place(server, m, n)).collect();
    let on = had.is_empty() || had.iter().any(|(_, on)| *on);
    let mut old: Vec<String> = had.into_iter().chain(staged.iter().filter_map(|s| place(server, m, &s.name))).map(|(at, _)| at).collect();
    old.sort();
    old.dedup();
    let new: Vec<(String, String)> = staged.iter().map(|s| (s.from.clone(), goes(m, s, on))).collect();
    let mut gone = replaced(server);
    gone.retain(|_, by| place(server, m, by).is_some() || instead.contains(by));
    if let Some(first) = staged.first() {
        gone.extend(instead.iter().filter(|n| **n != first.name).map(|n| (n.clone(), first.name.clone())));
    }
    swap(server, &old, &new, None, || server.write(REPLACED, &serde_json::to_vec(&gone)?))?;
    Ok(staged.into_iter().zip(new).map(|(s, (_, to))| {
        let version = version_of(server, m, &to, &s.name);
        Installed::file(s.name, on, version)
    }).collect())
}

fn replaced(server: &Folder) -> std::collections::BTreeMap<String, String> {
    server.read(REPLACED).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

// whether a newer version of it, by another name, is here
fn updated(server: &Folder, m: &Mods, name: &str) -> bool {
    let gone = replaced(server);
    let mut at = name;
    for _ in 0..=gone.len() {
        let Some(by) = gone.get(at) else { return false };
        if place(server, m, by).is_some() {
            return true;
        }
        at = by;
    }
    false
}

/// The sha512 of each mod that is one file, by its name: what Modrinth knows
/// a version by
pub fn sums(server: &Folder, m: &Mods) -> std::io::Result<std::collections::BTreeMap<String, String>> {
    use sha2::Digest;
    let mut out = std::collections::BTreeMap::new();
    if m.source != ModSource::Modrinth {
        return Ok(out);
    }
    for x in list(server, m)? {
        let Some((at, _)) = place(server, m, &x.name).filter(|(at, _)| !server.is_dir(at)) else { continue };
        let mut sum = sha2::Sha512::new();
        std::io::copy(&mut server.open_file(&at, false)?, &mut sum)?;
        out.insert(x.name, sum.finalize().iter().map(|b| format!("{b:02x}")).collect());
    }
    Ok(out)
}

fn put(server: &Folder, m: &Mods, s: Staged) -> std::io::Result<Installed> {
    let had = place(server, m, &s.name);
    let on = had.as_ref().is_none_or(|(_, on)| *on);
    let to = goes(m, &s, on);
    let old: Vec<String> = had.into_iter().map(|(at, _)| at).collect();
    swap(server, &old, &[(s.from, to.clone())], None, || Ok(()))?;
    let version = version_of(server, m, &to, &s.name);
    Ok(Installed::file(s.name, on, version))
}

pub(crate) fn ends(name: &str, ext: &str) -> bool {
    name.to_ascii_lowercase().ends_with(&format!(".{ext}"))
}

// what comes with a mod for a person to read
fn is_paper(name: &str) -> bool {
    ["txt", "md", "pdf", "html", "url", "png", "jpg"].iter().any(|e| ends(name, e)) || name.eq_ignore_ascii_case("license")
}

// A game whose mods a person puts in as files: its folder may hold files of
// the game's own, so only what was put in here is listed, switched and removed
fn by_file(m: &Mods) -> bool {
    m.source == ModSource::Files
}

fn recorded(server: &Folder) -> Vec<String> {
    server.read(RECORD).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn record(server: &Folder, names: &[String]) -> std::io::Result<()> {
    server.write(RECORD, &serde_json::to_vec(names)?)
}

/// The names of those that are on
pub fn on(server: &Folder, m: &Mods) -> Vec<String> {
    recorded(server).into_iter().filter(|n| place(server, m, n).is_some_and(|(_, on)| on)).collect()
}

/// The game's own list of its mods, where it has one: ours that are on, in our
/// order, first; what else stands in it stays. `gone` is one just taken out
fn tell_game(server: &Folder, m: &Mods, gone: Option<&str>) -> std::io::Result<()> {
    let Some(l) = &m.list else { return Ok(()) };
    let said = |n: &String| match l.form {
        ListForm::Files => n.clone(),
        ListForm::Stems | ListForm::Json => n.rsplit_once('.').map_or(n.clone(), |(s, _)| s.to_string()),
    };
    let ours = recorded(server);
    let mut of_ours: Vec<String> = ours.iter().map(said).collect();
    of_ours.extend(gone.map(|g| said(&g.to_string())));
    let old = match server.read(&l.file) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let others: Vec<String> = match l.form {
        ListForm::Json if old.trim().is_empty() => vec![],
        ListForm::Json => serde_json::from_str(&old).map_err(|_| err("the game's list of mods can't be read"))?,
        _ => old.lines().map(|x| x.trim_end().to_string()).filter(|x| !x.is_empty()).collect(),
    };
    let on = ours.iter().filter(|n| place(server, m, n).is_some_and(|(_, on)| on)).filter(|n| m.ext.first().is_none_or(|e| ends(n, e)));
    let all: Vec<String> = on.map(said).chain(others.into_iter().filter(|x| !of_ours.contains(x))).collect();
    let text = match l.form {
        ListForm::Json => serde_json::to_string_pretty(&all)?,
        _ => all.iter().map(|x| format!("{x}\n")).collect(),
    };
    server.write(&l.file, text.as_bytes())
}

// each mod here, its parts and where each lies; not those the game fetches itself
type Lying = Vec<(String, Vec<(String, String)>)>;

fn lying(server: &Folder, m: &Mods) -> std::io::Result<Lying> {
    if m.ids.is_some() {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    for x in list(server, m)? {
        let at = parts(server, m, &x.name)?.into_iter().filter_map(|p| place(server, m, &p).map(|(at, _)| (p, at))).collect();
        out.push((x.name, at));
    }
    Ok(out)
}

fn files_at(server: &Folder, at: &str) -> std::io::Result<Vec<String>> {
    Ok(if server.is_dir(at) { server.files_under(at)?.into_iter().map(|f| f.0).collect() } else { vec![at.to_string()] })
}

/// The files of a server's mods, on or off, and what is kept about them: what
/// a backup takes of them
pub fn files(server: &Folder, m: &Mods) -> std::io::Result<Vec<String>> {
    if m.kind == Lies::Packs {
        return packs::files(server, m);
    }
    let mut all: Vec<String> = [RECORD, ids::RECORD, REPLACED].into_iter().filter(|p| server.exists(p)).map(str::to_string).collect();
    for (_, at) in lying(server, m)?.into_iter().flat_map(|x| x.1) {
        all.extend(files_at(server, &at)?);
    }
    Ok(all)
}

/// The same without what costs next to nothing: the ids of those the game
/// fetches itself
pub fn heavy(server: &Folder, m: &Mods) -> std::io::Result<Vec<String>> {
    Ok(files(server, m)?.into_iter().filter(|p| p != ids::RECORD && p != REPLACED).collect())
}

/// The mods of a backup that are not here any more, put in again as they were
/// then. One that is here stays as it is now, on or off, whatever its version:
/// an older one under another name does not come back beside it
pub fn put_back(server: &Folder, m: &Mods, saved: &Folder) -> std::io::Result<()> {
    if m.kind == Lies::Packs {
        return packs::put_back(server, m, saved);
    }
    for (name, its) in lying(saved, m)? {
        if place(server, m, &name).is_some() || updated(server, m, &name) {
            continue;
        }
        let mut all = recorded(server);
        for (part, at) in its {
            for f in files_at(saved, &at)? {
                server.write(&f, &saved.read(&f)?)?;
            }
            if !all.contains(&part) {
                all.push(part);
            }
        }
        if by_file(m) {
            record(server, &all)?;
        }
    }
    if by_file(m) {
        tell_game(server, m, None)?;
    }
    // on another box: what was updated there before it moved
    let (mut gone, came) = (replaced(server), replaced(saved));
    let before = gone.len();
    for (old, by) in came {
        gone.entry(old).or_insert(by);
    }
    if gone.len() > before {
        server.write(REPLACED, &serde_json::to_vec(&gone)?)?;
    }
    ids::put_back(server, saved)
}

/// Ours in the order the game is to load them
pub fn order(server: &Folder, m: &Mods, names: &[String]) -> std::io::Result<()> {
    if let Some(i) = &m.ids {
        return ids::order(server, i, names);
    }
    let mut ours = recorded(server);
    if m.list.as_ref().is_none_or(|l| !l.ordered) {
        return Err(err("this game's mods have no order"));
    }
    // one put in or taken out meanwhile keeps its place behind the rest
    ours.sort_by_key(|n| names.iter().position(|x| x == n).unwrap_or(usize::MAX));
    record(server, &ours)?;
    tell_game(server, m, None)
}

// where a mod is, and whether it is on
fn place(server: &Folder, m: &Mods, name: &str) -> Option<(String, bool)> {
    [(m.folder.clone(), true), (off_dir(m), false)]
        .into_iter()
        .flat_map(|(dir, on)| [(format!("{dir}/{name}"), on), (format!("{dir}/{FEATURES}/{name}"), on)])
        .find(|(p, _)| (m.source == ModSource::Ficsit || !p.contains(FEATURES)) && server.exists(p))
}

// a mod's files: itself, and those of its name with the kind's other endings
fn parts(server: &Folder, m: &Mods, name: &str) -> std::io::Result<Vec<String>> {
    if !is_mod_name(name) || (by_file(m) && !recorded(server).iter().any(|n| n == name)) {
        return Err(err("no mod by that name"));
    }
    let mut all = vec![name.to_string()];
    if m.kind == Lies::Files && ends(name, &m.ext[0]) {
        let stem = &name[..name.len() - m.ext[0].len() - 1];
        all.extend(recorded(server).into_iter().filter(|n| m.ext[1..].iter().any(|e| n.strip_prefix(stem).is_some_and(|r| r.eq_ignore_ascii_case(&format!(".{e}"))))));
    }
    Ok(all)
}

struct Plugin {
    name: String,
    feature: bool,
    /// the builds of the game it is for, where it says
    asks: Option<String>,
}

/// Satisfactory's mod as its own `.uplugin` has it: its folder must be named
/// as that file is, or the game does not load it
fn plugin_of(server: &Folder, dir: &str) -> std::io::Result<Plugin> {
    let mut found = server.files_under(dir)?.into_iter().filter_map(|(p, _)| {
        let name = p.strip_prefix(&format!("{dir}/"))?.strip_suffix(".uplugin")?;
        (!name.contains('/')).then(|| (name.to_string(), p.clone()))
    });
    let (Some((name, path)), None) = (found.next(), found.next()) else { return Err(err("not a mod of this game")) };
    let says = said(server, &path).ok_or_else(|| err("a mod that does not say what it is"))?;
    Ok(Plugin { name, feature: says["GameFeature"] == true, asks: says["GameVersion"].as_str().map(String::from) })
}

fn said(server: &Folder, path: &str) -> Option<serde_json::Value> {
    let bytes = server.read_small(path, MAX_SAYS).ok()?;
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

fn version_of(server: &Folder, m: &Mods, at: &str, name: &str) -> Option<String> {
    if m.source != ModSource::Ficsit {
        return None;
    }
    let says = said(server, &format!("{at}/{name}.uplugin"))?;
    ["SemVersion", "VersionName"].iter().find_map(|k| says[*k].as_str()).map(String::from)
}

/// An archive's files into a new folder, each entry's name checked, links left
/// out, the whole capped at `room`, which shrinks by it; a bad archive leaves
/// nothing behind. It is all on the disk by the time this returns.
pub(crate) fn unpack_from<R: Read + Seek>(server: &Folder, into: &str, archive: R, room: &mut u64) -> std::io::Result<()> {
    let mut z = zip::ZipArchive::new(archive).map_err(|e| err(&e.to_string()))?;
    if z.len() > MAX_ENTRIES {
        return Err(err("an archive with too many files"));
    }
    let written = (|| {
        let mut total = 0u64;
        for i in 0..z.len() {
            let mut e = z.by_index(i).map_err(|e| err(&e.to_string()))?;
            if e.is_dir() || e.is_symlink() {
                continue;
            }
            // the name as written, checked by our rule: no `..`, no absolute path
            let name = e.name().map_err(|x| err(&x.to_string()))?.replace('\\', "/");
            if !is_inside(&name) {
                return Err(err("an archive entry outside its folder"));
            }
            let mut out = server.create(&format!("{into}/{name}"))?;
            total += std::io::copy(&mut (&mut e).take(*room - total + 1), &mut out)?;
            if total > *room {
                return Err(err("an archive that unpacks too large"));
            }
        }
        *room -= total;
        if total == 0 {
            return Err(err("an archive with nothing in it"));
        }
        // together, once all are written: far quicker than one by one
        server.settle(into)
    })();
    if written.is_err() {
        let _ = server.remove(into);
    }
    written
}

pub fn list(server: &Folder, m: &Mods) -> std::io::Result<Vec<Installed>> {
    if let Some(i) = &m.ids {
        return ids::list(server, i);
    }
    if m.kind == Lies::Packs {
        return packs::list(server);
    }
    if by_file(m) {
        // those that go with another are not listed beside it
        let first = |n: &String| m.kind != Lies::Files || ends(n, &m.ext[0]);
        let is = |n: String| place(server, m, &n).map(|(_, on)| Installed::file(n, on, None));
        return Ok(recorded(server).into_iter().filter(first).filter_map(is).collect());
    }
    let mut out = Vec::new();
    for (dir, on) in [(m.folder.clone(), true), (off_dir(m), false)] {
        let mut names: Vec<(String, String)> = server
            .files_under(&dir)?
            .into_iter()
            .filter_map(|(p, _)| {
                let mut parts = p.strip_prefix(&format!("{dir}/"))?.split('/');
                let first = parts.next()?;
                Some(match parts.next() {
                    Some(second) if m.source == ModSource::Ficsit && first == FEATURES => (second.to_string(), format!("{dir}/{FEATURES}/{second}")),
                    _ => (first.to_string(), format!("{dir}/{first}")),
                })
            })
            .collect();
        names.sort();
        names.dedup();
        out.extend(names.into_iter().filter(|(n, _)| is_mod_name(n)).map(|(name, at)| {
            let version = version_of(server, m, &at, &name);
            Installed::file(name, on, version)
        }));
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

pub fn switch(server: &Folder, m: &Mods, name: &str, on: bool) -> std::io::Result<()> {
    if let Some(i) = &m.ids {
        return ids::switch(server, i, name, on);
    }
    if m.kind == Lies::Packs {
        return packs::switch(server, name, on);
    }
    for part in parts(server, m, name)? {
        let (at, is) = place(server, m, &part).ok_or_else(|| err("no mod by that name"))?;
        if is != on {
            let (from, to) = if on { (off_dir(m), m.folder.clone()) } else { (m.folder.clone(), off_dir(m)) };
            server.rename(&at, &at.replacen(&from, &to, 1))?;
        }
    }
    tell_game(server, m, None)
}

pub fn remove(server: &Folder, m: &Mods, name: &str) -> std::io::Result<()> {
    if m.ids.is_some() {
        return ids::remove(server, name);
    }
    if m.kind == Lies::Packs {
        return packs::remove(server, m, name);
    }
    // one already gone is no error; one of the game's own is
    let all = parts(server, m, name)?;
    for part in &all {
        while let Some((at, _)) = place(server, m, part) {
            server.remove(&at)?;
        }
    }
    if by_file(m) {
        let ours: Vec<String> = recorded(server).into_iter().filter(|n| !all.contains(n)).collect();
        record(server, &ours)?;
        tell_game(server, m, Some(name))?;
    }
    Ok(())
}

/// The build of the game that is installed: the number in `Changelist` of the
/// one file the catalogue names. ficsit.app's own manager reads the same
/// (ficsit-cli 0.7.1, cli/platforms.go and cli/installations.go). None for a
/// file that is not there, is no JSON or has no such number
pub fn build(server: &Folder, m: &Mods) -> Option<String> {
    let n = said(server, m.build.as_ref()?)?["Changelist"].as_u64()?;
    (n > 0).then(|| n.to_string())
}

/// Whether a build is what a mod's `GameVersion` asks: `>=416835 <463029`.
/// One not understood is met by nothing
fn suits(build: u64, asks: &str) -> bool {
    let op = |c: char| "<>=^~".contains(c);
    asks.split("||").any(|all| {
        let mut words = all.split_whitespace();
        while let Some(w) = words.next() {
            let w = if w.chars().all(op) { format!("{w}{}", words.next().unwrap_or_default()) } else { w.to_string() };
            let (op, n) = w.split_at(w.find(|c| !op(c)).unwrap_or(w.len()));
            let Ok(n) = n.split('.').next().unwrap_or_default().parse::<u64>() else { return false };
            let ok = match op {
                ">=" => build >= n,
                ">" => build > n,
                "<=" => build <= n,
                "<" => build < n,
                "" | "=" | "==" | "^" | "~" => build == n,
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn mods() -> Mods {
        Mods { source: ModSource::Thunderstore, found: None, folder: "BepInEx/plugins".into(), loader: None, community: Some("valheim".into()), build: None, players: Default::default(), kind: Default::default(), ext: vec![], list: None, tell: vec![], ids: None }
    }

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (n, b) in entries {
            w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    // a rename can be on the disk before the bytes it names: every file of a
    // new version, and every folder, is there before the old one is moved
    #[test]
    fn a_mod_is_on_the_disk_before_the_old_one_goes() {
        use crate::confined::DONE;
        let manifest = br#"{"header":{"uuid":"11111111-1111-4111-8111-111111111111","version":[1,0,0]},"modules":[{"type":"data"}]}"#;
        let pack = [("manifest.json", &manifest[..]), ("scripts/main.js", b"js")];
        let games = [
            ("satisfactory", "SML.zip", zip_of(&[("SML.uplugin", br#"{"SemVersion":"3.12.1"}"#), ("Binaries/Linux/libSML.so", b"so")])),
            ("minecraft-bedrock", "more.mcaddon", zip_of(&[("a/manifest.json", manifest), ("a/scripts/main.js", b"js")])),
            ("minecraft-bedrock", "inner.mcaddon", zip_of(&[("a.mcpack", &zip_of(&pack))])),
        ];
        for (game, name, file) in games {
            let tmp = tempfile::tempdir().unwrap();
            let s = Folder::open(tmp.path()).unwrap();
            let m = commonty_games_core::catalogue::bundled().game(game).unwrap().mods.clone().unwrap();
            if let Some(b) = &m.build {
                s.write(b, b"{\"Changelist\":520140}").unwrap();
            }
            install(&s, &m, name, &file).unwrap();
            DONE.with(|d| d.borrow_mut().clear());
            install_from(&s, &m, name, std::io::Cursor::new(&file), true).unwrap();
            let done = DONE.with(|d| d.borrow().clone());
            let first = done.iter().position(|(what, _)| *what == "renamed").expect("the old one is moved aside");
            let there: Vec<&str> = done[..first].iter().map(|(_, at)| at.as_str()).collect();
            let from = done[first..].iter().find(|(what, from)| *what == "renamed" && from.starts_with(NEW)).map(|(_, f)| f.as_str()).expect("the new one is put in its place");
            // its folder, the one in it, and both files
            let its = there.iter().filter(|at| **at == from || at.starts_with(&format!("{from}/"))).count();
            assert!(its >= 4, "{name}: {done:?}");
        }
    }

    #[test]
    fn install_switch_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        let m = mods();
        install(&s, &m, "Jotunn.zip", &zip_of(&[("manifest.json", b"{}"), ("plugins/Jotunn.dll", b"dll")])).unwrap();
        install(&s, &m, "Extra.dll", b"MZ").unwrap();
        assert!(install(&s, &m, "Extra.dll", b"MZ").is_err());
        assert_eq!(list(&s, &m).unwrap(), vec![Installed::file("Extra.dll".into(), true, None), Installed::file("Jotunn".into(), true, None)]);
        assert_eq!(s.read("BepInEx/plugins/Jotunn/plugins/Jotunn.dll").unwrap(), b"dll");
        switch(&s, &m, "Jotunn", false).unwrap();
        assert!(!s.exists("BepInEx/plugins/Jotunn"));
        assert!(list(&s, &m).unwrap().contains(&Installed::file("Jotunn".into(), false, None)));
        switch(&s, &m, "Jotunn", true).unwrap();
        remove(&s, &m, "Jotunn").unwrap();
        assert_eq!(list(&s, &m).unwrap().len(), 1);
        assert!(install(&s, &m, "../x.dll", b"MZ").is_err() && install(&s, &m, ".hidden", b"x").is_err());
    }

    #[test]
    fn zip_slip_and_links_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let server = tmp.path().join("server");
        let s = Folder::open(&server).unwrap();
        let m = mods();
        for bad in ["../../evil.dll", "/etc/evil", "a/../../b", "a\\..\\..\\b"] {
            assert!(install(&s, &m, "Bad.zip", &zip_of(&[("ok.txt", b"x"), (bad, b"x")])).is_err(), "{bad}");
            assert!(!s.exists("BepInEx/plugins/Bad"), "nothing of a bad archive is written");
        }
        // a link the game planted at the mod folder is not followed
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(server.join("BepInEx")).unwrap();
        std::os::unix::fs::symlink(&outside, server.join("BepInEx/plugins")).unwrap();
        assert!(install(&s, &m, "Good.dll", b"MZ").is_err());
        assert!(install(&s, &m, "Good.zip", &zip_of(&[("a.dll", b"x")])).is_err());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    fn satisfactory() -> Mods {
        Mods { source: ModSource::Ficsit, found: None, folder: "FactoryGame/Mods".into(), loader: None, community: None, build: Some("Engine/Binaries/Linux/FactoryServer-Linux-Shipping.version".into()), players: Default::default(), kind: Default::default(), ext: vec![], list: None, tell: vec![], ids: None }
    }

    #[test]
    fn a_satisfactory_mod_goes_where_its_own_file_says() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        let m = satisfactory();
        s.write(m.build.as_ref().unwrap(), b"{\"Changelist\":520140}").unwrap();
        let sml = |v: &str| zip_of(&[("SML.uplugin", format!("\u{feff}{{\"SemVersion\":\"{v}\"}}").as_bytes()), ("Binaries/Linux/libSML.so", v.as_bytes())]);
        // whatever it was sent as, its folder is its plugin's name
        assert_eq!(install(&s, &m, "other.zip", &sml("3.12.0")).unwrap(), Put { installed: vec![Installed::file("SML".into(), true, Some("3.12.0".into()))], left_out: 0 });
        assert!(s.exists("FactoryGame/Mods/SML/SML.uplugin"));
        let feature = zip_of(&[("Deep.uplugin", b"{\"VersionName\":\"1.0.0\",\"GameFeature\":true}")]);
        install(&s, &m, "Deep.zip", &feature).unwrap();
        assert!(s.exists("FactoryGame/Mods/GameFeatures/Deep/Deep.uplugin"));
        assert_eq!(list(&s, &m).unwrap().iter().map(|i| (i.name.as_str(), i.version.as_deref().unwrap(), i.on)).collect::<Vec<_>>(), [("Deep", "1.0.0", true), ("SML", "3.12.0", true)]);
        // one deeper goes off, on and away like the others
        switch(&s, &m, "Deep", false).unwrap();
        assert!(!s.exists("FactoryGame/Mods/GameFeatures/Deep"));
        switch(&s, &m, "Deep", true).unwrap();
        assert!(s.exists("FactoryGame/Mods/GameFeatures/Deep"));
        remove(&s, &m, "Deep").unwrap();
        // a newer one takes its place, on or off as it was, nothing of the old left
        assert!(install(&s, &m, "SML.zip", &sml("3.12.1")).is_err());
        switch(&s, &m, "SML", false).unwrap();
        install_from(&s, &m, "SML.zip", std::io::Cursor::new(sml("3.12.1")), true).unwrap();
        assert_eq!(list(&s, &m).unwrap(), [Installed::file("SML".into(), false, Some("3.12.1".into()))]);
        // a bad one leaves the one that was there, and nothing of its own
        for bad in [zip_of(&[("readme.txt", b"x")]), zip_of(&[("A.uplugin", b"{}"), ("B.uplugin", b"{}")]), zip_of(&[("SML.uplugin", b"not json")]), zip_of(&[("SML.uplugin", b"{}"), ("../../x", b"x")]), b"MZ".to_vec()] {
            assert!(install_from(&s, &m, "SML.zip", std::io::Cursor::new(bad), true).is_err());
        }
        assert_eq!(list(&s, &m).unwrap()[0].version.as_deref(), Some("3.12.1"));
        assert!(!s.exists(NEW) && !s.exists(OLD));
    }

    fn by_files(folder: &str, kind: Lies, ext: &[&str]) -> Mods {
        Mods { source: ModSource::Files, found: None, folder: folder.into(), loader: None, community: None, build: None, players: Default::default(), kind, ext: ext.iter().map(|e| e.to_string()).collect(), list: None, tell: vec![], ids: None }
    }

    fn names(s: &Folder, m: &Mods) -> Vec<String> {
        list(s, m).unwrap().into_iter().map(|i| i.name).collect()
    }

    #[test]
    fn a_package_is_the_folder_it_came_in() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        let m = by_files("Mods", Lies::Package, &["dll"]);
        s.write("Mods/0_Own/ModInfo.xml", b"the game's").unwrap();
        let add = |name: &str, entries: &[&str]| {
            let put = install(&s, &m, name, &zip_of(&entries.iter().map(|e| (*e, &b"x"[..])).collect::<Vec<_>>())).unwrap();
            put.installed.into_iter().map(|i| i.name).collect::<Vec<_>>()
        };
        assert_eq!(add("Better-1-2.zip", &["Better/ModInfo.xml", "Better/Config/a.xml", "README.txt"]), ["Better"]);
        assert_eq!(add("Bare.zip", &["ModInfo.xml", "Config/a.xml"]), ["Bare"]);
        assert_eq!(add("Two.zip", &["Mods/One/ModInfo.xml", "Mods/Other/ModInfo.xml"]), ["One", "Other"]);
        assert!(s.exists("Mods/Better/ModInfo.xml") && s.exists("Mods/Bare/ModInfo.xml") && s.exists("Mods/Other/ModInfo.xml"));
        assert_eq!(names(&s, &m), ["Better", "Bare", "One", "Other"]);
        // the game's own is not listed, replaced, switched or removed
        let own = zip_of(&[("0_Own/ModInfo.xml", b"x")]);
        assert!(install_from(&s, &m, "0_Own.zip", std::io::Cursor::new(own), true).is_err());
        assert!(switch(&s, &m, "0_Own", false).is_err() && remove(&s, &m, "0_Own").is_err());
        assert_eq!(s.read("Mods/0_Own/ModInfo.xml").unwrap(), b"the game's");
        assert!(install(&s, &m, "a.exe", b"MZ").unwrap_err().to_string().contains(".dll"));
    }

    #[test]
    fn loose_files_go_in_flat_with_those_of_their_name() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        let m = by_files("Paks/~mods", Lies::Files, &["pak", "ucas", "utoc"]);
        let zip = zip_of(&[("Big/Big.pak", b"p"), ("Big/Big.ucas", b"c"), ("Big/Big.utoc", b"t"), ("Big/notes.txt", b"x"), ("Big/run.lua", b"x")]);
        let put = install(&s, &m, "Big.zip", &zip).unwrap();
        assert_eq!((put.installed.len(), put.left_out), (3, 1));
        assert_eq!(names(&s, &m), ["Big.pak"]);
        switch(&s, &m, "Big.pak", false).unwrap();
        assert!(!s.exists("Paks/~mods/Big.pak") && !s.exists("Paks/~mods/Big.ucas") && !s.exists("Paks/~mods/Big.utoc"));
        assert!(!list(&s, &m).unwrap()[0].on);
        remove(&s, &m, "Big.pak").unwrap();
        assert!(names(&s, &m).is_empty() && s.files_under(OFF).unwrap().is_empty());
        assert!(install(&s, &m, "none.zip", &zip_of(&[("a.ucas", b"x")])).unwrap_err().to_string().contains("no .pak in it"));
        assert!(install(&s, &m, "twice.zip", &zip_of(&[("a/a.pak", b"x"), ("b/A.pak", b"y")])).is_err());
        // an archive that is itself the mod stays one
        let whole = by_files("mods", Lies::Whole, &["zip"]);
        install(&s, &whole, "flib_1.0.zip", &zip_of(&[("flib/info.json", b"{}")])).unwrap();
        assert!(s.read("mods/flib_1.0.zip").unwrap().starts_with(b"PK"));
    }

    #[test]
    fn the_games_own_list_names_them_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        let mut m = by_files("ConanSandbox/Mods", Lies::Files, &["pak"]);
        m.list = Some(commonty_games_core::catalogue::ModList { file: "ConanSandbox/Mods/modlist.txt".into(), form: ListForm::Files, ordered: true });
        let said = || String::from_utf8(s.read("ConanSandbox/Mods/modlist.txt").unwrap()).unwrap();
        s.write("ConanSandbox/Mods/modlist.txt", b"theirs.pak\r\n").unwrap();
        install(&s, &m, "a.pak", b"x").unwrap();
        install(&s, &m, "b.pak", b"x").unwrap();
        assert_eq!(said(), "a.pak\nb.pak\ntheirs.pak\n");
        order(&s, &m, &["b.pak".into(), "a.pak".into()]).unwrap();
        assert_eq!((said().as_str(), names(&s, &m)), ("b.pak\na.pak\ntheirs.pak\n", vec!["b.pak".to_string(), "a.pak".into()]));
        switch(&s, &m, "b.pak", false).unwrap();
        assert_eq!(said(), "a.pak\ntheirs.pak\n");
        remove(&s, &m, "a.pak").unwrap();
        assert_eq!(said(), "theirs.pak\n");
        // tModLoader's: names without their ending, as JSON
        m.folder = "mods".into();
        m.ext = vec!["tmod".into()];
        m.list = Some(commonty_games_core::catalogue::ModList { file: "mods/enabled.json".into(), form: ListForm::Json, ordered: false });
        install(&s, &m, "CalamityMod.tmod", b"x").unwrap();
        assert_eq!(serde_json::from_slice::<Vec<String>>(&s.read("mods/enabled.json").unwrap()).unwrap(), ["CalamityMod"]);
        assert!(order(&s, &m, &[]).is_err());
    }

    // an update: the old version goes in the change that puts the new one in,
    // cut off anywhere one of the two is there and never both, and a backup
    // from before it brings no old one back beside it
    #[test]
    fn an_update_takes_the_old_ones_place_whole_or_not_at_all() {
        use crate::confined::DONE;
        let pack = |v: &str| zip_of(&[("manifest.json", v.as_bytes()), ("plugins/Big.dll", v.as_bytes())]);
        let made = |on: bool| {
            let tmp = tempfile::tempdir().unwrap();
            let s = Folder::open(tmp.path()).unwrap();
            install(&s, &mods(), "A-Big-1.0.0.zip", &pack("1")).unwrap();
            install(&s, &mods(), "A-Other-1.0.0.zip", &pack("o")).unwrap();
            switch(&s, &mods(), "A-Big-1.0.0", on).unwrap();
            (tmp, s)
        };
        let update = |s: &Folder, bytes: &[u8]| install_instead(s, &mods(), "A-Big-1.1.0.zip", std::io::Cursor::new(bytes), (true, false), &["A-Big-1.0.0".to_string()]);
        for on in [true, false] {
            let (_t, s) = made(on);
            DONE.with(|d| d.borrow_mut().clear());
            update(&s, &pack("2")).unwrap();
            assert_eq!(list(&s, &mods()).unwrap(), [Installed::file("A-Big-1.1.0".into(), on, None), Installed::file("A-Other-1.0.0".into(), true, None)]);
            // all of the new one is on the disk before the old one is moved
            let done = DONE.with(|d| d.borrow().clone());
            let first = done.iter().position(|(what, _)| *what == "renamed").unwrap();
            assert!(done[..first].iter().filter(|(_, at)| at.starts_with(NEW)).count() >= 4, "{done:?}");
        }
        // one that is not whole leaves the old one
        let (_t, s) = made(true);
        let half = pack("2");
        assert!(update(&s, &half[..half.len() / 2]).is_err());
        assert_eq!(names(&s, &mods()), ["A-Big-1.0.0", "A-Other-1.0.0"]);
        // cut off after the old one was moved, and after the new one was too
        for new_in in [false, true] {
            let (_t, s) = made(true);
            let (old, new) = ("BepInEx/plugins/A-Big-1.0.0", "BepInEx/plugins/A-Big-1.1.0");
            s.write(BEFORE, &serde_json::to_vec(&Before { old: vec![old.into()], new: vec![new.into()], list: None }).unwrap()).unwrap();
            s.rename(old, &aside(0)).unwrap();
            if new_in {
                s.write(&format!("{new}/plugins/Big.dll"), b"2").unwrap();
            }
            assert!(undo(&s).unwrap());
            assert_eq!(names(&s, &mods()), ["A-Big-1.0.0", "A-Other-1.0.0"]);
        }
        // and the next one asked for finds the old one where it was: refused, it leaves it so
        let (_t, s) = made(true);
        let (old, new) = ("BepInEx/plugins/A-Big-1.0.0", "BepInEx/plugins/A-Big-1.1.0");
        s.write(BEFORE, &serde_json::to_vec(&Before { old: vec![old.into()], new: vec![new.into()], list: None }).unwrap()).unwrap();
        s.rename(old, &aside(0)).unwrap();
        assert!(install(&s, &mods(), "A-Big-1.0.0.zip", &pack("1")).unwrap_err().to_string().contains("already in"));
        assert_eq!(names(&s, &mods()), ["A-Big-1.0.0", "A-Other-1.0.0"]);
        // a backup from before two updates; what was taken out since does come back
        let (_t, saved) = made(true);
        let (_t2, s) = made(true);
        update(&s, &pack("2")).unwrap();
        install_instead(&s, &mods(), "A-Big-1.2.0.zip", std::io::Cursor::new(pack("3")), (true, false), &["A-Big-1.1.0".to_string()]).unwrap();
        remove(&s, &mods(), "A-Other-1.0.0").unwrap();
        put_back(&s, &mods(), &saved).unwrap();
        assert_eq!(names(&s, &mods()), ["A-Big-1.2.0", "A-Other-1.0.0"]);
        remove(&s, &mods(), "A-Big-1.2.0").unwrap();
        put_back(&s, &mods(), &saved).unwrap();
        assert_eq!(names(&s, &mods()), ["A-Big-1.0.0", "A-Other-1.0.0"]);
        // on another box too, once the server's own backup is there
        let (_t3, was) = made(true);
        update(&was, &pack("2")).unwrap();
        let (tmp, there) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (moved, there) = (Folder::open(tmp.path()).unwrap(), Folder::open(there.path()).unwrap());
        for f in files(&was, &mods()).unwrap() {
            moved.write(&f, &was.read(&f).unwrap()).unwrap();
        }
        put_back(&there, &mods(), &moved).unwrap();
        put_back(&there, &mods(), &saved).unwrap();
        assert_eq!(names(&there, &mods()), ["A-Big-1.1.0", "A-Other-1.0.0"]);
        // a mod of the game's folder that no one added is never an "older version"
        let files = by_files("Mods", Lies::Package, &["dll"]);
        assert!(install_instead(&s, &files, "x.dll", std::io::Cursor::new(b"MZ"), (true, false), &["0_Own".to_string()]).is_err());
    }

    #[test]
    fn a_jar_is_told_by_its_sha512() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        let m = commonty_games_core::catalogue::bundled().game("minecraft-fabric").unwrap().mods.clone().unwrap();
        install(&s, &m, "a.jar", b"abc").unwrap();
        switch(&s, &m, "a.jar", false).unwrap();
        let sums = sums(&s, &m).unwrap();
        assert!(sums["a.jar"].starts_with("ddaf35a193617abacc417349ae204131") && sums["a.jar"].len() == 128);
    }

    // every file under the server, with what is in it
    fn all(at: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut out = std::collections::BTreeMap::new();
        let mut todo = vec![at.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
                if e.is_dir() { todo.push(e) } else { let b = std::fs::read(&e).unwrap(); out.insert(e, b); }
            }
        }
        out
    }

    #[test]
    fn a_build_that_is_missing_or_wrong_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Folder::open(tmp.path()).unwrap();
        let m = satisfactory();
        let at = m.build.clone().unwrap();
        let sml = |asks: &str| zip_of(&[("SML.uplugin", format!("{{\"SemVersion\":\"3.12.1\",\"GameVersion\":\"{asks}\"}}").as_bytes()), ("Binaries/Linux/libSML.so", b"so")]);
        // a server's folder with a mod of its own and other programs' files
        s.write("FactoryGame/Mods/Own/Own.uplugin", b"{}").unwrap();
        s.write("Engine/Binaries/Linux/CrashReportClient.version", b"{\"Changelist\":7}").unwrap();
        let add = |file: Option<&[u8]>, asks: &str| {
            let _ = s.remove(&at);
            if let Some(b) = file { s.write(&at, b).unwrap(); }
            let before = all(tmp.path());
            let r = install(&s, &m, "SML.zip", &sml(asks)).map_err(|e| e.to_string());
            if r.is_err() { assert_eq!(all(tmp.path()), before); }
            r
        };
        let bad: [Option<&[u8]>; 8] = [None, Some(b""), Some(b"520140"), Some(b"not json"), Some(b"{}"), Some(b"{\"Changelist\":0}"), Some(b"{\"Changelist\":\"520140\"}"), Some(b"{\"Changelist\":-1}")];
        for file in bad {
            assert_eq!(add(file, ">=520140").unwrap_err(), NO_BUILD);
            assert_eq!(build(&s, &m), None);
        }
        // a build the mod is not for, and one it does not say in a way we know
        let is: Option<&[u8]> = Some(b"{\"MajorVersion\":5,\"Changelist\":463028,\"CompatibleChangelist\":1,\"BranchName\":\"x\"}");
        assert_eq!(add(is, ">=520140").unwrap_err(), "SML is for game version >=520140, and this server runs 463028");
        assert!(add(is, "soon").is_err() && add(is, ">=416835 <463028").is_err());
        assert_eq!(build(&s, &m).as_deref(), Some("463028"));
        assert!(add(is, ">= 416835 <463029").unwrap().installed[0].on);
        assert_eq!(build(&s, &mods()), None);
    }

    // By hand, on the real files the mods crate's own by-hand test left in
    // $MODS_OUT; with $SERVER, into a copy of a real server's folder
    #[test]
    #[ignore = "needs real mod files"]
    fn real_satisfactory_mods_go_in() {
        let tmp = tempfile::tempdir().unwrap();
        let at = std::env::var("SERVER").map(std::path::PathBuf::from).unwrap_or(tmp.path().to_path_buf());
        let s = Folder::open(&at).unwrap();
        let m = satisfactory();
        if std::env::var("SERVER").is_err() {
            s.write(m.build.as_ref().unwrap(), b"{\"Changelist\":520140}").unwrap();
        }
        println!("build {:?}", build(&s, &m));
        let mut files: Vec<_> = std::fs::read_dir(std::env::var("MODS_OUT").unwrap()).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        for f in &files {
            let name = f.file_name().unwrap().to_str().unwrap().split_once('-').unwrap().1.to_string();
            let put = install_from(&s, &m, &name, std::fs::File::open(f).unwrap(), true).unwrap();
            println!("{put:?}");
        }
        for (p, n) in s.files_under("FactoryGame/Mods").unwrap() { println!("{n:>9} {p}"); }
        let on = list(&s, &m).unwrap();
        assert!(on.len() >= files.len() && on.iter().all(|i| i.version.is_some()));
        // off, on and away again leaves none of it
        for i in on {
            switch(&s, &m, &i.name, false).unwrap();
            assert!(!s.exists(&format!("FactoryGame/Mods/{}", i.name)));
            switch(&s, &m, &i.name, true).unwrap();
            remove(&s, &m, &i.name).unwrap();
        }
        assert!(s.files_under("FactoryGame/Mods").unwrap().is_empty());
    }
}
