//! A world's saves (games.md, Worlds): after the game has saved, its world
//! folders are copied out of the server's folder into a numbered save, which
//! the storage side takes from there with history; a save is put back over
//! the server's folder to roll back. Both sides are confined folders. The
//! box reads a save out as one zip archive, and puts one back as a new save,
//! a piece at a time (control.rs, backup-read and backup-write).
use crate::confined::Folder;
use crate::{exchange, mods, packs, shipped};
use commonty_games_core::catalogue::{Game, Lies};
use commonty_games_core::settings::Env;
use commonty_games_core::spec::named_worlds;
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, Write};

// what a game the catalogue knows no world folders for keeps out of a save,
// beside what its install put there (shipped.rs): what tools fetch as it runs
const NOT_WORLD: &[&str] = &["steamcmd", ".steam", "Steam", ".cache", "linux64", "Engine", ".local/share/Steam", "steamapps"];
// of Wine's own folder only what Windows itself is: a game may keep its world
// in AppData, Documents or Saved Games
const WINE: &str = ".wine";
const WINDOWS: &[&str] = &["windows", "Program Files", "Program Files (x86)", "ProgramData/Microsoft"];
// kept here: the newest ones, the newest of each of the last hours and the
// first and newest of each of the last days that have one, so that a server
// asleep for weeks loses none
const KEEP_NEWEST: usize = 3;
const KEEP_HOURS: usize = 6;
const KEEP_DAYS: usize = 7;
// an archive of a save, either way, at most
pub const ARCHIVE_MAX: u64 = 2 << 30;
// in a backup handed out without its mods: their names, source and versions
const LEFT_OUT: &str = ".commonty/mods-left-out.json";
const ENTRIES_MAX: usize = 100_000;

fn within(path: &str, at: &str) -> bool {
    path.strip_prefix(at).is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

// Wine's files that no game wrote: its registry and links beside drive_c, the
// system in it, and what each user's Temp holds
fn wines_own(path: &str) -> bool {
    let Some(rel) = path.strip_prefix(WINE).and_then(|r| r.strip_prefix('/')) else { return false };
    let Some(c) = rel.strip_prefix("drive_c/") else { return true };
    let user = c.strip_prefix("users/").and_then(|u| u.split_once('/')).map(|u| u.1);
    WINDOWS.iter().any(|w| within(c, w)) || user.is_some_and(|u| ["Temp", "AppData/Local/Temp", "AppData/Local/Microsoft", "AppData/Roaming/Microsoft"].iter().any(|t| within(u, t)))
}

/// The files of the world itself, with their sizes
fn world_files(game: &Game, server: &Folder) -> std::io::Result<Vec<(String, u64)>> {
    if game.world.is_empty() {
        let mut all = shipped::own(server)?;
        all.retain(|(path, _)| !NOT_WORLD.iter().any(|n| within(path, n)) && !wines_own(path) && !path.starts_with(".commonty"));
        return Ok(all);
    }
    let mut out = Vec::new();
    for w in &game.world {
        out.extend(server.files_under(w)?);
    }
    Ok(out)
}

/// Whether these files of `at`, a server or one save of it, hold a world of
/// the game's: one in the first folder it names, or any at all where it names
/// none. Its mods and its settings files are no world
fn holds_world(game: &Game, at: &Folder, files: &[(String, u64)]) -> std::io::Result<bool> {
    let beside = beside(game, at)?;
    let mut world = files.iter().map(|f| f.0.as_str()).filter(|p| !beside.contains(*p));
    if named_worlds(game).is_some() {
        return Ok(!names(game, world).is_empty());
    }
    Ok(match game.world.first() {
        Some(w) => world.any(|p| p != w && within(p, w)),
        None => world.next().is_some(),
    })
}

// the worlds among these files, where the game keeps each by its name
fn names<'a>(game: &Game, paths: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    let Some(named) = named_worlds(game) else { return Default::default() };
    paths.filter_map(|p| Some(p.strip_prefix(named.worlds)?.strip_prefix('/')?.split_once('/')?.0.to_string())).collect()
}

fn marked(folder: &Folder, path: &str) -> std::io::Result<Option<String>> {
    let name = String::from_utf8(folder.read(path)?).unwrap_or_default();
    Ok(Some(name).filter(|n| !n.is_empty() && n.chars().count() <= 256 && !n.contains('/') && !n.chars().any(char::is_control)))
}

/// The setting that names the world this server plays, and that name: the
/// one it has played or was put back with, else the only one there is, else
/// the settings' own
pub fn played(game: &Game, env: &Env, server: &Folder) -> std::io::Result<Option<(&'static str, String)>> {
    let Some(named) = named_worlds(game) else { return Ok(None) };
    let own = env.get(named.var).cloned().unwrap_or_default();
    let name = match marked(server, named.mark)? {
        Some(n) => n,
        None => {
            let there = names(game, server.files_under(named.worlds)?.iter().map(|f| f.0.as_str()));
            match there.first() {
                Some(only) if there.len() == 1 && !there.contains(&own) => only.clone(),
                _ => own,
            }
        }
    };
    Ok(Some((named.var, name)).filter(|(_, n)| !n.is_empty()))
}

/// The world played is written down, for the backups made of it
pub fn mark_played(game: &Game, env: &Env, server: &Folder) -> std::io::Result<()> {
    let (Some(named), Some((_, name))) = (named_worlds(game), played(game, env, server)?) else { return Ok(()) };
    if marked(server, named.mark)?.as_ref() == Some(&name) {
        return Ok(());
    }
    server.write(named.mark, name.as_bytes())
}

// which world of a save is to be played. One made before the mark says so
// only if it holds one world, or the one this server was given by name: a
// new server's name is the default, which says nothing of another's save
fn played_in(game: &Game, env: &Env, saves: &Folder, dir: &str, files: &[&str]) -> std::io::Result<Option<String>> {
    let Some(named) = named_worlds(game) else { return Ok(None) };
    let there = names(game, files.iter().copied());
    if let Some(n) = marked(saves, &format!("{dir}/{}", named.mark))?.filter(|n| there.contains(n)) {
        return Ok(Some(n));
    }
    let default = game.settings.iter().find(|s| s.var == named.var).map(|s| s.default.as_str());
    let own = env.get(named.var).map(String::as_str).filter(|n| Some(*n) != default && there.contains(*n));
    match (there.len(), own) {
        (1, _) => Ok(there.into_iter().next()),
        (_, Some(own)) => Ok(Some(own.to_string())),
        _ => Err(invalid(&format!("that backup holds several worlds ({}) and does not say which was played", there.into_iter().collect::<Vec<_>>().join(", ")))),
    }
}

// the files of save n by their paths in the server's folder
fn files_of(saves: &Folder, n: u64) -> std::io::Result<Vec<(String, u64)>> {
    let dir = dir_of(n);
    let files = saves.files_under(&dir)?.into_iter().map(|(p, size)| (p[dir.len() + 1..].to_string(), size));
    Ok(files.filter(|(p, _)| p != ".complete").collect())
}

/// Whether save n can be put back: whole, with a world in it, and one that
/// is known to be the one played
pub fn can_restore(game: &Game, env: &Env, saves: &Folder, n: u64) -> std::io::Result<()> {
    if !saves.exists(&format!("{}/.complete", dir_of(n))) {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no complete save by that number"));
    }
    let files = files_of(saves, n)?;
    let good = holds_world(game, &saves.sub(&dir_of(n))?, &files)?;
    let files: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
    if !good {
        return Err(invalid("that save has no world in it"));
    }
    played_in(game, env, saves, &dir_of(n), &files).map(|_| ())
}

/// The folders a backup leaves out though the server has files of its own in
/// them, for its owner to be told
pub fn left_out(game: &Game, server: &Folder) -> std::io::Result<Vec<&'static str>> {
    let unread = game.mods.as_ref().is_some_and(|m| m.kind == Lies::Packs) && !packs::readable(server);
    let mut out = if unread { vec!["behavior_packs", "resource_packs"] } else { vec![] };
    if !game.world.is_empty() {
        return Ok(out);
    }
    let own = shipped::own(server)?;
    out.extend(NOT_WORLD.iter().copied().filter(|n| own.iter().any(|(path, _)| within(path, n))));
    Ok(out)
}

/// The game's own settings files, as its recipe names them
fn settings(game: &Game) -> impl Iterator<Item = &str> {
    game.recipe.files.as_object().into_iter().flat_map(|o| o.keys()).map(|p| p.trim_start_matches('/')).filter(|p| commonty_games_core::catalogue::is_inside(p))
}

// Where a game keeps its numbered saves though the catalogue names no world
// folder for it. A roll back moves these aside whole, so that no newer save is
// left for the game to pick. Its backups go on holding everything the server
// has of its own: a folder named in the catalogue would be all they hold. So a
// wrong place here loses nothing, and leaves the roll back as it was.
// Known: Foundry's own page says a `save` folder, moved by the setting; hosts
// name `saves` beside Stationeers' server on Linux. Not known, as no real
// server was tried: which save either of the two starts with after a roll back
fn numbered_saves(game: &Game, env: &Env) -> Vec<String> {
    let of = |all: &[&str]| all.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    let mut all = match game.id.as_str() {
        "don-t-starve-together" => of(&["DoNotStarveTogether/config/server/Master/save", "DoNotStarveTogether/config/server/Caves/save"]),
        "stationeers" | "stationeers-bepinex" => of(&["saves"]),
        "foundry" => {
            let set = env.get("SAVE_PATH").or(game.settings.iter().find(|s| s.var == "SAVE_PATH").map(|s| &s.default));
            let inside = set.and_then(|s| s.strip_prefix("/home/container")).map(|s| s.trim_matches('/'));
            inside.map(|i| if i.is_empty() { "save".to_string() } else { format!("{i}/save") }).into_iter().collect()
        }
        _ => vec![],
    };
    all.retain(|p| commonty_games_core::catalogue::is_inside(p));
    all
}

// the folders that make way for a save of these files: those the catalogue
// names, else those of the numbered saves, where the save has some and nothing
// of the install lies there
fn making_way(game: &Game, env: &Env, server: &Folder, saved: &[(String, u64)]) -> std::io::Result<Vec<String>> {
    if !game.world.is_empty() {
        return Ok(game.world.clone());
    }
    let mut all = numbered_saves(game, env);
    if !saved.iter().any(|(p, _)| all.iter().any(|at| within(p, at))) {
        return Ok(vec![]);
    }
    let own: BTreeSet<String> = shipped::own(server)?.into_iter().map(|f| f.0).collect();
    all.retain(|at| server.is_dir(at));
    let mut out = Vec::new();
    for at in all {
        if server.files_under(&at)?.iter().all(|(p, _)| own.contains(p)) {
            out.push(at);
        }
    }
    Ok(out)
}

/// The mods and the settings files in `at`, a server or one save of it
fn beside(game: &Game, at: &Folder) -> std::io::Result<BTreeSet<String>> {
    let mut all: BTreeSet<String> = settings(game).chain([LEFT_OUT]).filter(|p| at.exists(p) && !at.is_dir(p)).map(str::to_string).collect();
    if let Some(m) = &game.mods {
        all.extend(mods::files(at, m)?);
    }
    Ok(all)
}

/// What a backup holds, with the sizes: the world, the mods and the game's
/// settings files, not the install
fn all_files(game: &Game, server: &Folder) -> std::io::Result<Vec<(String, u64)>> {
    let mut all: BTreeMap<String, u64> = world_files(game, server)?.into_iter().collect();
    for p in beside(game, server)? {
        let size = server.size(&p)?;
        all.insert(p, size);
    }
    Ok(all.into_iter().collect())
}

fn dir_of(n: u64) -> String {
    format!("{n:012}")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Copy the world into `saves/<n>`; returns n and the files copied. The
/// save is complete once `.complete` (its time) is in. Without the game's
/// world there is no save.
pub fn save(game: &Game, server: &Folder, saves: &Folder, n: u64) -> std::io::Result<(u64, usize)> {
    let files = all_files(game, server)?;
    if !holds_world(game, server, &files)? {
        let place = game.world.first().map_or("the server's folder", String::as_str);
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("no world found in {place}")));
    }
    let dir = dir_of(n);
    let copied = (|| {
        for (path, _) in &files {
            server.copy_to(path, saves, &format!("{dir}/{path}"))?;
        }
        saves.write(&format!("{dir}/.complete"), now().to_string().as_bytes())
    })();
    if let Err(e) = copied {
        // half of one takes the room the next needs
        let _ = saves.remove(&dir);
        return Err(e);
    }
    Ok((n, files.len()))
}

/// Save n is let go when the good one before it holds the same files, byte
/// for byte, whenever each was made: returns the one that stays, so that a
/// world nobody changes leaves the older ones be. Good is marked complete,
/// which is written once every file is on the disk, with a world in it
pub fn once(game: &Game, saves: &Folder, n: u64) -> std::io::Result<u64> {
    let Some(before) = backups(game, saves)?.iter().map(|b| b.save).filter(|s| *s < n).max() else { return Ok(n) };
    let mut files = files_of(saves, n)?;
    if files != files_of(saves, before)? {
        return Ok(n);
    }
    // the small ones first: they tell two worlds apart before the mods are read
    files.sort_by_key(|f| f.1);
    for (path, _) in &files {
        if saves.read(&format!("{}/{path}", dir_of(n)))? != saves.read(&format!("{}/{path}", dir_of(before)))? {
            return Ok(n);
        }
    }
    let_go(saves, n)?;
    Ok(before)
}

// its mark first: cut short, what is left of it is no save
fn let_go(saves: &Folder, n: u64) -> std::io::Result<()> {
    saves.remove(&format!("{}/.complete", dir_of(n)))?;
    saves.remove(&dir_of(n))
}

fn numbered(saves: &Folder) -> std::io::Result<Vec<String>> {
    let mut kept: Vec<String> = saves.top()?.into_iter().filter(|d| d.len() == 12 && d.bytes().all(|b| b.is_ascii_digit())).collect();
    kept.sort();
    Ok(kept)
}

/// What stays here of the saves, `also` with them (one being put back); an
/// unfinished one goes, one without a world counts for nothing. They share
/// the server's disk: room for the next one stays free, and a tenth of the
/// disk where letting some go is enough for that. The older of the two
/// closest in time goes first, the last one of another day after them, never
/// the newest nor the first of its day; none for room that would not do.
pub fn prune(game: &Game, saves: &Folder, also: Option<u64>) -> std::io::Result<()> {
    prune_on(game, saves, also, saves.space()?)
}

// on a disk of so much free, of so much
fn prune_on(game: &Game, saves: &Folder, also: Option<u64>, disk: (u64, u64)) -> std::io::Result<()> {
    clear_unfinished(saves)?;
    let all = backups(game, saves)?;
    let Some(newest) = all.last() else { return Ok(()) };
    for n in for_room(&all, disk, newest.bytes, also).unwrap_or_else(|| to_go(&all, u64::MAX, also)) {
        let_go(saves, n)?;
    }
    Ok(())
}

// what a save or a removal cut short left
fn clear_unfinished(saves: &Folder) -> std::io::Result<()> {
    for d in numbered(saves)? {
        if !saves.exists(&format!("{d}/.complete")) {
            saves.remove(&d)?;
        }
    }
    Ok(())
}

// as they lie on the disk: whole blocks, and their folders
fn blocks<'a>(files: impl IntoIterator<Item = (&'a str, u64)>) -> u64 {
    let mut folders = BTreeSet::new();
    let sum: u64 = files.into_iter().map(|(p, size)| {
        folders.extend(p.match_indices('/').map(|(i, _)| p[..i].to_string()));
        size.div_ceil(4096) * 4096
    }).sum();
    sum + folders.len() as u64 * 4096
}

// the files of save n that take their place in the server's folder, and its
// mods' that are not here any more
type Coming = (Vec<(String, u64)>, Vec<(String, u64)>);

fn coming(game: &Game, server: &Folder, saves: &Folder, n: u64, anew: bool) -> std::io::Result<Coming> {
    let saved = saves.sub(&dir_of(n))?;
    let of_mods: BTreeSet<String> = game.mods.as_ref().map(|m| mods::files(&saved, m)).transpose()?.unwrap_or_default().into_iter().collect();
    let (mut world, mut back) = (Vec::new(), Vec::new());
    for (path, size) in files_of(saves, n)? {
        let inside = game.world.iter().any(|w| within(&path, w));
        if path == LEFT_OUT {
            continue;
        } else if of_mods.contains(&path) && !inside {
            if !server.exists(&path) {
                back.push((path, size));
            }
        } else if inside || anew || game.world.is_empty() || !server.exists(&path) {
            // beside the world folders the catalogue names, what is here now is
            // in no backup made today: it stays, whatever an older one holds
            world.push((path, size));
        }
    }
    Ok((world, back))
}

// how much more of the disk the server takes with save n put back: what it
// has stays until the game has started with the other
fn growth(game: &Game, server: &Folder, saves: &Folder, n: u64) -> std::io::Result<u64> {
    let (world, back) = coming(game, server, saves, n, false)?;
    Ok(blocks(world.iter().chain(&back).map(|f| (f.0.as_str(), f.1))))
}

/// Whether save n can be put back in full: it reads to its end, and the disk
/// has room for it. Asked before anything of the server is touched
pub fn fits(game: &Game, server: &Folder, saves: &Folder, n: u64) -> std::io::Result<()> {
    let (more, free) = (growth(game, server, saves, n)?, saves.space()?.0);
    if more > free {
        let lacks = larger(more - free);
        return Err(std::io::Error::new(std::io::ErrorKind::StorageFull, format!("this server's disk is too small to put that backup back: make it at least {lacks} GB larger")));
    }
    if !reads(saves, n) {
        return Err(invalid("that backup can't be read to its end, so it was not put back"));
    }
    Ok(())
}

/// Room made for a backup of the server as it is, `also` staying (one about
/// to be put back, which gets its room too). Some: there is none, and that save, of so many files,
/// holds the same already.
/// Where none can be made nothing goes, and the error says what the disk lacks
pub fn make_room(game: &Game, server: &Folder, saves: &Folder, also: Option<u64>) -> std::io::Result<Option<(u64, usize)>> {
    clear_unfinished(saves)?;
    make_room_on(game, server, saves, also, saves.space()?, now())
}

fn make_room_on(game: &Game, server: &Folder, saves: &Folder, also: Option<u64>, disk: (u64, u64), now: u64) -> std::io::Result<Option<(u64, usize)>> {
    let files = all_files(game, server)?;
    if !holds_world(game, server, &files)? {
        // there will be no backup, so nothing goes for it: save says why
        return Ok(None);
    }
    // and the mark
    let blocks = |files: &[(String, u64)]| blocks(files.iter().map(|f| (f.0.as_str(), f.1))) + 4096;
    let mut all = backups(game, saves)?;
    for b in &mut all {
        b.bytes = blocks(&files_of(saves, b.save)?);
    }
    let more = also.map_or(Ok(0), |n| growth(game, server, saves, n))?;
    let next = blocks(&files) + more;
    let gone = match plan(&all, disk, next, also, now) {
        Plan::Go(gone) => gone,
        Plan::Swap(..) | Plan::Lacks(_) if more <= disk.0 && all.last().is_some_and(|b| holds(server, saves, b.save, &files).unwrap_or(false)) => return Ok(Some((all[all.len() - 1].save, files.len()))),
        Plan::Swap(stay, other) => {
            let stay = if reads(saves, stay) {
                stay
            } else if also.is_none() && reads(saves, other) {
                other
            } else {
                return Err(invalid("the backups here can't be read, so none was let go for a new one"));
            };
            all.iter().map(|b| b.save).filter(|n| *n != stay).collect()
        }
        Plan::Lacks(bytes) => return Err(too_small(bytes)),
    };
    for n in gone {
        let_go(saves, n)?;
    }
    Ok(None)
}

// of a disk that grows, a quarter goes to the system beside the server's
fn larger(lacks: u64) -> u64 {
    (lacks.saturating_mul(4) / 3).div_ceil(1 << 30).max(1)
}

fn too_small(lacks: u64) -> std::io::Error {
    let more = larger(lacks);
    std::io::Error::new(std::io::ErrorKind::StorageFull, format!("this server's disk is too small for backups: make it at least {more} GB larger"))
}

// whether save n is these files of the server, byte for byte
fn holds(server: &Folder, saves: &Folder, n: u64, files: &[(String, u64)]) -> std::io::Result<bool> {
    if files_of(saves, n)? != files {
        return Ok(false);
    }
    for (path, _) in files {
        if server.read(path)? != saves.read(&format!("{}/{path}", dir_of(n)))? {
            return Ok(false);
        }
    }
    Ok(true)
}

// whether every file of save n still reads to its end
fn reads(saves: &Folder, n: u64) -> bool {
    let whole = |(path, size): &(String, u64)| {
        let mut f = saves.open_file(&format!("{}/{path}", dir_of(n)), false)?;
        std::io::copy(&mut f, &mut std::io::sink()).map(|read| read == *size)
    };
    files_of(saves, n).is_ok_and(|files| files.iter().all(|f| whole(f).unwrap_or(false)))
}

#[derive(Debug, PartialEq)]
enum Plan {
    // these go, two stay at least where there were two
    Go(Vec<u64>),
    // the first stays alone while the new one is written, the second if the
    // first can't be read
    Swap(u64, u64),
    // so many bytes are missing for one beside a new one
    Lacks(u64),
}

// what makes room for one of `next` bytes. Where only two fit, the new one
// takes the newer one's place, so that a world broken since does not push out
// the one that was good for longer; the older one goes once the newer is a day
// old, so that the newest is never much older than that, and once it is a week
// old itself, so that the two are never far apart
fn plan(all: &[Backup], disk: (u64, u64), next: u64, also: Option<u64>, now: u64) -> Plan {
    let free = disk.0;
    if free >= next {
        return Plan::Go(vec![]);
    }
    if let Some(gone) = for_room(all, disk, next, also) {
        return Plan::Go(gone);
    }
    let had: u64 = all.iter().map(|b| b.bytes).sum();
    let Some((newer, before)) = all.split_last() else { return Plan::Lacks(next - free) };
    let lacks = |stays: u64| (next + stays).saturating_sub(had + free);
    let Some(last) = before.last() else { return Plan::Lacks(lacks(newer.bytes)) };
    let first = |day: u64| all.iter().find(|b| b.at / 86400 == day).filter(|b| b.save != newer.save);
    let older = first(newer.at / 86400).or(first(last.at / 86400)).unwrap_or(last);
    let (stay, other) = match also {
        // the one put back is the newest: the older is not given up for that
        Some(n) if n == newer.save => return Plan::Lacks(next - free),
        Some(n) => (all.iter().find(|b| b.save == n).unwrap_or(older), newer),
        None if now.saturating_sub(newer.at) >= 86400 || now.saturating_sub(older.at) >= 7 * 86400 => (newer, older),
        None => (older, newer),
    };
    match lacks(stay.bytes) {
        0 => Plan::Swap(stay.save, other.save),
        bytes => Plan::Lacks(bytes),
    }
}

// which go so that one of `next` bytes fits with a tenth of the disk free,
// else so that it fits at all; none when it cannot, or with one left of more
fn for_room(all: &[Backup], (free, disk): (u64, u64), next: u64, also: Option<u64>) -> Option<Vec<u64>> {
    let had: u64 = all.iter().map(|b| b.bytes).sum();
    [next.saturating_add(disk / 10), next].into_iter().find_map(|room| {
        let most = (had + free).checked_sub(room)?;
        let gone = to_go(all, most, also);
        let left: u64 = all.iter().filter(|b| !gone.contains(&b.save)).map(|b| b.bytes).sum();
        (left <= most && all.len() - gone.len() >= all.len().min(2)).then_some(gone)
    })
}

fn first_of(all: &[Backup], day: u64) -> Option<u64> {
    all.iter().find(|b| b.at / 86400 == day).map(|b| b.save)
}

// which of `all` (oldest first) go, those that stay taking `most` bytes
fn to_go(all: &[Backup], most: u64, also: Option<u64>) -> Vec<u64> {
    let (mut hours, mut days) = (BTreeSet::new(), BTreeSet::new());
    let mut kept: Vec<&Backup> = Vec::new();
    for (i, b) in all.iter().rev().enumerate() {
        let hour = hours.len() < KEEP_HOURS && hours.insert(b.at / 3600);
        let day = days.len() < KEEP_DAYS && days.insert(b.at / 86400);
        let first = days.contains(&(b.at / 86400)) && first_of(all, b.at / 86400) == Some(b.save);
        if i < KEEP_NEWEST || hour || day || first || also == Some(b.save) {
            kept.insert(0, b);
        }
    }
    while kept.iter().map(|b| b.bytes).sum::<u64>() > most {
        let today = kept[kept.len() - 1].at / 86400;
        let other_days = kept.iter().filter(|b| b.at / 86400 != today).count();
        let stays = |b: &Backup| also == Some(b.save) || first_of(all, today) == Some(b.save);
        let last_other = |b: &Backup| other_days == 1 && b.at / 86400 != today;
        let closest = (0..kept.len() - 1).filter(|i| !stays(kept[*i])).min_by_key(|i| (last_other(kept[*i]), kept[i + 1].at.abs_diff(kept[*i].at)));
        let Some(i) = closest else { break };
        kept.remove(i);
    }
    all.iter().map(|b| b.save).filter(|n| kept.iter().all(|k| k.save != *n)).collect()
}

/// One save kept in the VM.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Backup {
    pub save: u64,
    // when it was made, seconds since 1970 (0: not known)
    pub at: u64,
    pub bytes: u64,
    pub files: usize,
    // its mods' files are not in it as it is handed out, too large with them
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub without_mods: bool,
}

/// The complete saves here, oldest first; one without a world is none.
pub fn backups(game: &Game, saves: &Folder) -> std::io::Result<Vec<Backup>> {
    let mut out = Vec::new();
    for d in numbered(saves)? {
        let mark = format!("{d}/.complete");
        if !saves.exists(&mark) {
            continue;
        }
        let at = String::from_utf8_lossy(&saves.read(&mark)?).trim().parse().unwrap_or(0);
        let save = d.parse().unwrap_or(0);
        let files = files_of(saves, save)?;
        if !holds_world(game, &saves.sub(&d)?, &files)? {
            continue;
        }
        out.push(Backup { save, at, bytes: files.iter().map(|f| f.1).sum(), files: files.len(), without_mods: saves.exists(&format!("{d}/{LEFT_OUT}")) });
    }
    Ok(out)
}

/// The same as they are handed out: `bytes` and `files` are the copy's
pub fn handed_out(game: &Game, saves: &Folder) -> std::io::Result<Vec<Backup>> {
    let mut all = backups(game, saves)?;
    for b in all.iter_mut().filter(|b| b.bytes > ARCHIVE_MAX) {
        if let Some(files) = without_mods(game, saves, b.save)? {
            (b.bytes, b.files, b.without_mods) = (files.iter().map(|f| f.1).sum(), files.len(), true);
        }
    }
    Ok(all)
}

// save n's files but its mods', where it is too large with them and not
// without; a mod in a world folder is the world's
fn without_mods(game: &Game, saves: &Folder, n: u64) -> std::io::Result<Option<Vec<(String, u64)>>> {
    let mut files = files_of(saves, n)?;
    let size = |f: &[(String, u64)]| f.iter().map(|f| f.1).sum::<u64>();
    let Some(m) = game.mods.as_ref().filter(|_| size(&files) > ARCHIVE_MAX) else { return Ok(None) };
    let heavy: BTreeSet<String> = mods::heavy(&saves.sub(&dir_of(n))?, m)?.into_iter().collect();
    files.retain(|(p, _)| !heavy.contains(p) || game.world.iter().any(|w| within(p, w)));
    Ok((size(&files) <= ARCHIVE_MAX).then_some(files))
}

fn invalid(why: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string())
}

/// Save n as a zip archive written to `out`: its files by their paths in
/// the server's folder. Too large with its mods, it goes without their files
/// and with a list of them.
pub fn archive<W: Write + Seek>(game: &Game, saves: &Folder, n: u64, out: W) -> std::io::Result<u64> {
    let dir = dir_of(n);
    if !saves.exists(&format!("{dir}/.complete")) {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no complete save by that number"));
    }
    let light = without_mods(game, saves, n)?;
    let left_out = match (&light, &game.mods) {
        (Some(_), Some(m)) => Some(mods::list(&saves.sub(&dir)?, m)?.into_iter().map(|x| json!({"name": x.name, "source": m.source, "version": x.version, "on": x.on})).collect::<Vec<_>>()),
        _ => None,
    };
    let files = light.map_or_else(|| files_of(saves, n), Ok)?;
    if files.iter().map(|f| f.1).sum::<u64>() > ARCHIVE_MAX {
        return Err(invalid("a save too large to take out whole"));
    }
    let mut z = zip::ZipWriter::new(out);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    for (rel, _) in &files {
        // the list of another's, of a backup that came in without its mods
        if left_out.is_some() && rel == LEFT_OUT {
            continue;
        }
        z.start_file(rel, opts).map_err(|e| invalid(&e.to_string()))?;
        let mut f = saves.open_file(&format!("{dir}/{rel}"), false)?;
        std::io::copy(&mut f, &mut z)?;
    }
    if let Some(l) = left_out {
        z.start_file(LEFT_OUT, opts).map_err(|e| invalid(&e.to_string()))?;
        z.write_all(&serde_json::to_vec(&l)?)?;
    }
    let mut out = z.finish().map_err(|e| invalid(&e.to_string()))?;
    out.seek(std::io::SeekFrom::End(0))
}

/// A zip archive put in as save n, each entry's name checked and links left
/// out, the whole capped; a bad archive, or one without a world, leaves no
/// save behind.
pub fn put<R: Read + Seek>(game: &Game, saves: &Folder, n: u64, archive: R) -> std::io::Result<usize> {
    let dir = dir_of(n);
    if saves.exists(&dir) {
        return Err(invalid("a save by that number is here already"));
    }
    let written = (|| {
        let mut z = zip::ZipArchive::new(archive).map_err(|e| invalid(&e.to_string()))?;
        if z.len() > ENTRIES_MAX {
            return Err(invalid("an archive with too many files"));
        }
        let mut total = 0u64;
        let mut files = Vec::new();
        for i in 0..z.len() {
            let mut e = z.by_index(i).map_err(|e| invalid(&e.to_string()))?;
            if e.is_dir() || e.is_symlink() {
                continue;
            }
            let name = e.name().map_err(|x| invalid(&x.to_string()))?.replace('\\', "/");
            if !commonty_games_core::catalogue::is_inside(&name) || name == ".complete" {
                return Err(invalid("an archive entry outside its folder"));
            }
            let mut f = saves.create(&format!("{dir}/{name}"))?;
            total += std::io::copy(&mut (&mut e).take(ARCHIVE_MAX - total + 1), &mut f)?;
            if total > ARCHIVE_MAX {
                return Err(invalid("an archive that unpacks too large"));
            }
            files.push((name, 0));
        }
        if !holds_world(game, &saves.sub(&dir)?, &files)? {
            return Err(invalid("that backup has no world in it"));
        }
        saves.write(&format!("{dir}/.complete"), now().to_string().as_bytes())?;
        Ok(files.len())
    })();
    if written.is_err() {
        let _ = saves.remove(&dir);
    }
    written
}

/// What a save put back came to
pub struct Restored {
    pub files: usize,
    // where the folders of a server without a world yet were kept
    pub aside: Vec<String>,
}

/// Save n put back and settled at once, for a server that no game is started
/// on to prove it
pub fn restore(game: &Game, env: &Env, server: &Folder, saves: &Folder, n: u64) -> std::io::Result<Restored> {
    let r = put_in(game, env, server, saves, n, false)?;
    exchange::settle(server)?;
    Ok(r)
}

/// `restore` on a server made anew on another box: the save's settings files
/// take the place of the install's own, and what the install laid in the
/// world's folders goes
pub fn restore_whole(game: &Game, env: &Env, server: &Folder, saves: &Folder, n: u64) -> std::io::Result<usize> {
    let r = put_in(game, env, server, saves, n, true)?;
    exchange::settle(server)?;
    Ok(r.files)
}

/// Save n put in the place of the world here, which is moved aside until the
/// game has started with it (`exchange::settle`): every file is read back
/// from the disk, and an error leaves the server as it was. Of a server with
/// no world yet nothing was copied out, so its own folders (its rules) are
/// kept beside for good, and so is a file that no backup made now holds.
/// Mods and settings files come back only where they are missing now: a roll
/// back takes none away and changes none. The server must be stopped.
pub fn put_in(game: &Game, env: &Env, server: &Folder, saves: &Folder, n: u64, anew: bool) -> std::io::Result<Restored> {
    exchange::undo(server)?;
    // before anything is moved
    can_restore(game, env, saves, n)?;
    fits(game, server, saves, n)?;
    shipped::end(server)?;
    let dir = dir_of(n);
    let (files, back) = coming(game, server, saves, n, anew)?;
    let all = files_of(saves, n)?;
    let plays = played_in(game, env, saves, &dir, &all.iter().map(|f| f.0.as_str()).collect::<Vec<_>>())?;
    let had = holds_world(game, server, &world_files(game, server)?)?;
    let free = |w: &str| (1..).map(|i| format!("{w}.before-{i}")).find(|p| !server.exists(p)).expect("a free name");
    let mut beside = Vec::new();
    for w in &game.world {
        let own = |f: &(String, u64)| named_worlds(game).is_none_or(|n| f.0 != n.mark);
        if !anew && !had && server.files_under(w)?.iter().any(own) {
            beside.push((w.clone(), free(w)));
        }
    }
    let folders = making_way(game, env, server, &files)?;
    let outside: Vec<String> = files.iter().map(|f| f.0.clone()).filter(|p| !folders.iter().any(|w| within(p, w))).collect();
    if !anew {
        // nothing goes that the backup of the present world does not hold:
        // there is none without a world, and it leaves the install's out
        let held: BTreeSet<String> = if had { all_files(game, server)?.into_iter().map(|f| f.0).collect() } else { BTreeSet::new() };
        for p in outside.iter().filter(|p| !held.contains(*p) && server.exists(p) && !server.is_dir(p)) {
            beside.push((p.clone(), free(p)));
        }
    }
    let of_mods: Vec<String> = back.into_iter().map(|f| f.0).collect();
    let list = game.mods.as_ref().and_then(|m| m.list.as_ref()).map(|l| l.file.as_str());
    let plan = exchange::Plan { save: n, folders: &folders, beside: &beside, files: &outside, of_mods: &of_mods, list };
    let put = exchange::begin(server, plan).and_then(|mut open| {
        for (path, _) in &files {
            saves.copy_to(&format!("{dir}/{path}"), server, path)?;
        }
        for (path, _) in &files {
            if server.settled(path)? != saves.settled(&format!("{dir}/{path}"))? {
                return Err(invalid(&format!("{path} is not on the disk as it came")));
            }
        }
        if let Some(m) = &game.mods {
            mods::put_back(server, m, &saves.sub(&dir)?)?;
        }
        if let (Some(named), Some(name)) = (named_worlds(game), plays) {
            server.write(named.mark, name.as_bytes())?;
        }
        exchange::whole(server, &mut open)
    });
    if let Err(e) = put {
        exchange::undo(server).map_err(|u| std::io::Error::new(u.kind(), format!("{e}; and what was here is not back yet: {u}")))?;
        return Err(e);
    }
    Ok(Restored { files: files.len(), aside: beside.into_iter().map(|b| b.1).collect() })
}

/// The present world kept as a save and read to its end against it, before
/// another takes its place; None where there is no world to keep
pub fn keep_present(game: &Game, server: &Folder, saves: &Folder, n: u64, next: u64) -> std::io::Result<Option<u64>> {
    let kept = match make_room(game, server, saves, Some(n)) {
        // the same already, compared to its last byte
        Ok(Some((same, _))) => return Ok(Some(same)),
        Ok(None) => save(game, server, saves, next),
        Err(e) => Err(e),
    };
    match kept {
        Ok((b, _)) if holds(server, saves, b, &all_files(game, server)?)? => Ok(Some(b)),
        Ok((b, _)) => {
            let_go(saves, b)?;
            Err(invalid("the world as it is now could not be kept, so it was left as it is"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_games_core::catalogue::{bundled, ModSource};

    // on another box the install has laid its own settings file already: the
    // server's own takes its place there, and in no roll back
    #[test]
    fn a_moved_server_keeps_its_settings_files() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        server.write("world/level.dat", b"v1").unwrap();
        server.write("server.properties", b"motd=theirs").unwrap();
        save(&game, &server, &saves, 1).unwrap();
        let there = Folder::open(&tmp.path().join("there")).unwrap();
        there.write("server.properties", b"motd=new").unwrap();
        restore(&game, &Env::new(), &there, &saves, 1).unwrap();
        assert_eq!(there.read("server.properties").unwrap(), b"motd=new");
        assert_eq!(restore_whole(&game, &Env::new(), &there, &saves, 1).unwrap(), 2);
        assert_eq!(there.read("server.properties").unwrap(), b"motd=theirs");
    }

    // the folder follows the setting, and one it can't follow, or that the
    // install put something in, leaves the roll back as it was
    #[test]
    fn numbered_saves_make_way_where_they_are_known_to_lie() {
        let game = bundled().game("foundry").unwrap().clone();
        for (set, at, goes) in [(None, "serverfiles/save", true), (Some("/home/container/w"), "w/save", true), (Some("/home/container"), "save", true), (Some("/srv/x"), "serverfiles/save", false), (Some("/home/container/../x"), "serverfiles/save", false)] {
            for installs in [false, true] {
                let tmp = tempfile::tempdir().unwrap();
                let server = Folder::open(&tmp.path().join("server")).unwrap();
                let saves = Folder::open(&tmp.path().join("saves")).unwrap();
                let env: Env = set.map(|s| ("SAVE_PATH".to_string(), s.to_string())).into_iter().collect();
                shipped::begin(&server).unwrap();
                if installs {
                    server.write(&format!("{at}/read.me"), b"the game's").unwrap();
                }
                shipped::end(&server).unwrap();
                server.write(&format!("{at}/My/1"), b"1").unwrap();
                save(&game, &server, &saves, 1).unwrap();
                server.write(&format!("{at}/My/2"), b"2").unwrap();
                restore(&game, &env, &server, &saves, 1).unwrap();
                assert!(server.exists(&format!("{at}/My/1")));
                assert_eq!(server.exists(&format!("{at}/read.me")), installs);
                assert_eq!(!server.exists(&format!("{at}/My/2")), goes && !installs, "{set:?} {installs}");
            }
        }
    }

    // the save written last is so after a roll back too
    #[test]
    fn files_come_back_with_the_times_they_had() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("stationeers").unwrap().clone();
        let at = |p: &str| tmp.path().join("server").join(p);
        let time = |s| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s);
        for (p, s) in [("saves/a/world.xml", 2_000_000), ("saves/a/zbackup.xml", 1_000_000)] {
            server.write(p, b"x").unwrap();
            std::fs::File::options().write(true).open(at(p)).unwrap().set_modified(time(s)).unwrap();
        }
        save(&game, &server, &saves, 1).unwrap();
        restore(&game, &Env::new(), &server, &saves, 1).unwrap();
        assert_eq!(std::fs::metadata(at("saves/a/world.xml")).unwrap().modified().unwrap(), time(2_000_000));
        assert_eq!(std::fs::metadata(at("saves/a/zbackup.xml")).unwrap().modified().unwrap(), time(1_000_000));
    }

    // what a person put on the server by hand is in its backups, and a roll
    // back to an old one leaves today's in the backup made first
    #[test]
    fn a_roll_back_loses_nothing_put_in_by_hand() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("don-t-starve-together").unwrap().clone();
        const D: &str = "DoNotStarveTogether/config/server";
        let by_hand = ["mods/dedicated_server_mods_setup.lua".to_string(), "mods/mine/modmain.lua".into(), format!("{D}/cluster_token.txt"), format!("{D}/adminlist.txt")];
        let put = |what: &str| {
            for p in &by_hand {
                server.write(p, what.as_bytes()).unwrap();
            }
            server.write(&format!("{D}/Master/save/session/A/{what}"), b"w").unwrap();
        };
        shipped::begin(&server).unwrap();
        server.write("mods/dedicated_server_mods_setup.lua", b"the game's").unwrap();
        shipped::end(&server).unwrap();
        put("old");
        save(&game, &server, &saves, 1).unwrap();
        put("today");
        assert_eq!(keep_present(&game, &server, &saves, 1, 2).unwrap(), Some(2));
        restore(&game, &Env::new(), &server, &saves, 1).unwrap();
        for p in &by_hand {
            assert_eq!(server.read(p).unwrap(), b"old", "{p}");
            assert_eq!(saves.read(&format!("{}/{p}", dir_of(2))).unwrap(), b"today", "{p}");
        }
        assert!(!server.exists(&format!("{D}/Master/save/session/A/today")));
        // and that one brings all of it back, here and on another box
        restore(&game, &Env::new(), &server, &saves, 2).unwrap();
        let there = Folder::open(&tmp.path().join("there")).unwrap();
        there.write("mods/dedicated_server_mods_setup.lua", b"the game's").unwrap();
        restore_whole(&game, &Env::new(), &there, &saves, 2).unwrap();
        for p in &by_hand {
            assert_eq!((server.read(p).unwrap(), there.read(p).unwrap()), (b"today".to_vec(), b"today".to_vec()), "{p}");
        }
    }

    // the backup made first holds neither what lies beside the folders the
    // catalogue names nor the install's own files: the first stay as they are,
    // the others are kept beside
    #[test]
    fn a_roll_back_writes_over_nothing_no_backup_holds() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        // a backup of before the catalogue named the folders: all there was
        let game = bundled().game("v-rising").unwrap().clone();
        let mut then = game.clone();
        then.world.clear();
        server.write("save-data/Saves/v4/w/AutoSave_1.save", b"1").unwrap();
        server.write("notes/mine.txt", b"old").unwrap();
        server.write("notes/gone.txt", b"old").unwrap();
        save(&then, &server, &saves, 1).unwrap();
        server.write("save-data/Saves/v4/w/AutoSave_2.save", b"2").unwrap();
        server.write("notes/mine.txt", b"today").unwrap();
        server.remove("notes/gone.txt").unwrap();
        restore(&game, &Env::new(), &server, &saves, 1).unwrap();
        assert_eq!(server.read("notes/mine.txt").unwrap(), b"today");
        assert_eq!(server.read("notes/gone.txt").unwrap(), b"old");
        assert!(!server.exists("save-data/Saves/v4/w/AutoSave_2.save"));
        // an install's file where the backup has one of the server's own
        let game = bundled().game("don-t-starve-together").unwrap().clone();
        let there = Folder::open(&tmp.path().join("there")).unwrap();
        let kept = Folder::open(&tmp.path().join("kept")).unwrap();
        there.write("mods/a.lua", b"mine").unwrap();
        save(&game, &there, &kept, 1).unwrap();
        there.remove("mods/a.lua").unwrap();
        shipped::begin(&there).unwrap();
        there.write("mods/a.lua", b"the game's").unwrap();
        shipped::end(&there).unwrap();
        there.write("own", b"x").unwrap();
        assert_eq!(restore(&game, &Env::new(), &there, &kept, 1).unwrap().aside, ["mods/a.lua.before-1"]);
        assert_eq!((there.read("mods/a.lua").unwrap(), there.read("mods/a.lua.before-1").unwrap()), (b"mine".to_vec(), b"the game's".to_vec()));
    }

    #[test]
    fn save_and_roll_back() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        server.write("world/level.dat", b"v1").unwrap();
        server.write("world/region/r.0.0.mca", b"r1").unwrap();
        server.write("server.jar", b"the game").unwrap();
        assert_eq!(save(&game, &server, &saves, 1).unwrap(), (1, 2));
        server.write("world/level.dat", b"v2").unwrap();
        server.write("world/new.dat", b"later").unwrap();
        save(&game, &server, &saves, 2).unwrap();
        assert_eq!(restore(&game, &Env::new(), &server, &saves, 1).unwrap().files, 2);
        assert_eq!(server.read("world/level.dat").unwrap(), b"v1");
        assert!(!server.exists("world/new.dat"));
        assert_eq!(server.read("server.jar").unwrap(), b"the game");
        for n in 3..8 {
            save(&game, &server, &saves, n).unwrap();
            // all in one hour
            saves.write(&format!("{}/.complete", dir_of(n)), b"1700000000").unwrap();
        }
        for n in 1..3 {
            saves.write(&format!("{}/.complete", dir_of(n)), b"1700000000").unwrap();
        }
        saves.write("000000000009/world/half.dat", b"unfinished").unwrap();
        prune_on(&game, &saves, None, ROOMY).unwrap();
        // the newest ones, and the first of the day
        assert_eq!(saves.top().unwrap().len(), KEEP_NEWEST + 1);
        assert!(restore(&game, &Env::new(), &server, &saves, 2).is_err());
        assert_eq!(backups(&game, &saves).unwrap().iter().map(|b| b.save).collect::<Vec<_>>(), [1, 5, 6, 7]);
    }

    const ROOMY: (u64, u64) = (50 << 30, 100 << 30);
    const MIN: u64 = 60;
    const DAY: u64 = 86400;

    fn made(save: u64, at: u64, bytes: u64) -> Backup {
        Backup { save, at, bytes, files: 1, without_mods: false }
    }

    // a backup every 15 minutes, each unlike the last, the folder opened anew
    // each time as after a restart: broken at 10:00 with nobody there, the
    // world of before is still here the next evening, of a server made that
    // morning too
    #[test]
    fn a_world_broken_with_nobody_there_is_here_the_next_evening() {
        for made_at in [100 * DAY + 9 * 60 * MIN, 100 * DAY - 6 * 60 * MIN] {
            broken_at_ten(made_at);
        }
    }

    fn broken_at_ten(start: u64) {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        let (broken, evening) = (100 * DAY + 10 * 60 * MIN, 101 * DAY + 20 * 60 * MIN);
        for (n, at) in (1u64..).zip((start..=evening).step_by(15 * 60)) {
            let saves = Folder::open(&tmp.path().join("saves")).unwrap();
            let state = if at < broken { "good" } else { "broken" };
            server.write("world/level.dat", format!("{state} {n}").as_bytes()).unwrap();
            save(&game, &server, &saves, n).unwrap();
            assert_eq!(once(&game, &saves, n).unwrap(), n);
            saves.write(&format!("{}/.complete", dir_of(n)), at.to_string().as_bytes()).unwrap();
            prune_on(&game, &saves, None, ROOMY).unwrap();
            assert!(backups(&game, &saves).unwrap().len() <= KEEP_NEWEST + KEEP_HOURS + 2 * KEEP_DAYS);
        }
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let good = backups(&game, &saves).unwrap().into_iter().find(|b| b.at < broken).expect("a good world");
        restore(&game, &Env::new(), &server, &saves, good.save).unwrap();
        assert!(server.read("world/level.dat").unwrap().starts_with(b"good"));
    }

    #[test]
    fn a_world_nobody_changed_is_kept_once_and_a_failed_backup_takes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        server.write("world/level.dat", b"v1").unwrap();
        save(&game, &server, &saves, 1).unwrap();
        for n in 2..6 {
            save(&game, &server, &saves, n).unwrap();
            assert_eq!(once(&game, &saves, n).unwrap(), 1);
        }
        // a world no disk holds takes none of them (a file of holes)
        server.create("world/huge").unwrap().set_len(1 << 43).unwrap();
        let e = make_room(&game, &server, &saves, None).unwrap_err().to_string();
        assert!(e.contains("too small for backups: make it at least"), "{e}");
        assert_eq!(backups(&game, &saves).unwrap().len(), 1);
        server.remove("world/huge").unwrap();
        // as large, not the same
        server.write("world/level.dat", b"v2").unwrap();
        save(&game, &server, &saves, 6).unwrap();
        assert_eq!(once(&game, &saves, 6).unwrap(), 6);
        // empty ones of before, and one cut short (a file where it wants a folder)
        for n in 7..12 {
            saves.write(&format!("{}/.complete", dir_of(n)), b"1700000000").unwrap();
        }
        saves.write("000000000012/world", b"").unwrap();
        assert!(save(&game, &server, &saves, 12).is_err());
        assert!(!saves.exists("000000000012"));
        prune_on(&game, &saves, None, ROOMY).unwrap();
        assert_eq!(backups(&game, &saves).unwrap().iter().map(|b| b.save).collect::<Vec<_>>(), [1, 6]);
    }

    // on disks of any room: what cannot be enough takes none; and one whose
    // going was cut short is no backup, and goes at the next look
    #[test]
    fn a_full_disk_and_a_removal_cut_short_lose_no_good_one() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        for n in 1..6 {
            server.write("world/level.dat", format!("v{n}").as_bytes()).unwrap();
            save(&game, &server, &saves, n).unwrap();
            saves.write(&format!("{}/.complete", dir_of(n)), (n * 3600).to_string().as_bytes()).unwrap();
        }
        let here = || backups(&game, &saves).unwrap().iter().map(|b| b.save).collect::<Vec<_>>();
        for disk in [(9 << 30, 100 << 30), (0, 100 << 30)] {
            prune_on(&game, &saves, None, disk).unwrap();
            assert_eq!(here(), if disk.0 == 0 { vec![1, 3, 4, 5] } else { vec![1, 2, 3, 4, 5] });
        }
        saves.remove("000000000005/.complete").unwrap();
        assert!(saves.exists("000000000005/world/level.dat"));
        assert_eq!(here(), [1, 3, 4]);
        prune_on(&game, &saves, None, ROOMY).unwrap();
        assert!(!saves.exists("000000000005"));
        assert_eq!(here(), [1, 3, 4]);
    }

    #[test]
    fn a_full_disk_lets_the_closest_go_first() {
        // three days ago, two and one, then three today a quarter apart
        let at = [1, 2, 3].map(|d| d * DAY).into_iter().chain([0, 15, 30].map(|m| 4 * DAY + m * MIN));
        let all: Vec<Backup> = (1..).zip(at).map(|(n, at)| made(n, at, 10)).collect();
        assert!(to_go(&all, 60, None).is_empty());
        assert_eq!(to_go(&all, 50, None), [5]);
        assert_eq!(to_go(&all, 30, None), [1, 2, 5], "one of another day after the rest");
        // the newest and the first of its day stay, whatever the room
        assert_eq!(to_go(&all, 0, None), [1, 2, 3, 5]);
        assert_eq!(to_go(&all, 0, Some(1)), [2, 3, 5]);
        // tiny worlds on a disk filled by the game: none gives the tenth
        const GB: u64 = 1 << 30;
        let tiny: Vec<Backup> = (0..14).map(|i| made(i + 1, 10 * DAY + i * DAY / 2, 5 << 20)).collect();
        assert_eq!(for_room(&tiny, (9 * GB, 100 * GB), 5 << 20, None), Some(vec![]));
        // large ones: as many go as the next one needs, a tenth where it can be
        let large: Vec<Backup> = (0..6).map(|i| made(i + 1, 10 * DAY + i * 3600, 2 * GB)).collect();
        assert_eq!(for_room(&large, (GB, 100 * GB), 2 * GB, None), Some(vec![2]));
        assert_eq!(for_room(&large, (9 * GB, 100 * GB), 2 * GB, None), Some(vec![2, 3]));
        // nothing would do
        assert_eq!(for_room(&large, (GB, 100 * GB), 50 * GB, None), None);
        // a server gone for months keeps its days, a clock set back harms none
        let all = [made(1, 9 * DAY, 1), made(2, 10 * DAY, 1), made(3, 300 * DAY, 1), made(4, 5 * DAY, 1)];
        assert!(to_go(&all, 4, None).is_empty());
    }

    // a file where each game keeps its world is saved; without it there is
    // no save, whatever its other folders hold
    #[test]
    fn a_save_without_the_world_is_none_for_every_game() {
        for game in bundled().games.iter().filter(|g| !g.world.is_empty()) {
            let tmp = tempfile::tempdir().unwrap();
            let server = Folder::open(&tmp.path().join("server")).unwrap();
            let saves = Folder::open(&tmp.path().join("saves")).unwrap();
            for other in &game.world[1..] {
                server.write(&format!("{other}/x"), b"x").unwrap();
            }
            server.write("elsewhere/world.sav", b"x").unwrap();
            assert!(save(game, &server, &saves, 1).is_err(), "{}", game.id);
            assert!(saves.top().unwrap().is_empty(), "{}", game.id);
            let place = match named_worlds(game) {
                Some(n) => format!("{}/home/world.sav", n.worlds),
                None => format!("{}/world.sav", game.world[0]),
            };
            server.write(&place, b"w").unwrap();
            assert_eq!(save(game, &server, &saves, 2).unwrap(), (2, game.world.len()), "{}", game.id);
            assert_eq!(backups(game, &saves).unwrap().len(), 1);
            server.write(&place, b"later").unwrap();
            restore(game, &Env::new(), &server, &saves, 2).unwrap();
            assert_eq!(server.read(&place).unwrap(), b"w", "{}", game.id);
        }
    }

    // one of before, marked complete with nothing in it
    #[test]
    fn an_empty_save_is_no_backup_and_never_put_back() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("project-zomboid").unwrap().clone();
        saves.write("000000000001/.complete", b"1700000000").unwrap();
        server.write(".cache/Saves/Multiplayer/x/map.bin", b"m").unwrap();
        assert!(backups(&game, &saves).unwrap().is_empty());
        assert!(restore(&game, &Env::new(), &server, &saves, 1).is_err());
        assert_eq!(server.read(".cache/Saves/Multiplayer/x/map.bin").unwrap(), b"m");
        let empty = zip::ZipWriter::new(std::io::Cursor::new(Vec::new())).finish().unwrap();
        assert!(put(&game, &saves, 2, empty).is_err());
        assert!(!saves.exists("000000000002"));
    }

    fn zomboid(dir: &std::path::Path, given: &str) -> (Game, Env, Folder) {
        let game = bundled().game("project-zomboid").unwrap().clone();
        (game, [("SERVER_NAME".to_string(), given.to_string())].into(), Folder::open(dir).unwrap())
    }

    fn plays(game: &Game, env: &Env, server: &Folder) -> String {
        played(game, env, server).unwrap().unwrap().1
    }

    // as the box moves one: out as an archive, in on another server
    fn moved(game: &Game, from: &Folder, to: &Folder) {
        let mut zip = std::io::Cursor::new(Vec::new());
        archive(game, from, 1, &mut zip).unwrap();
        zip.set_position(0);
        put(game, to, 1, zip).unwrap();
    }

    #[test]
    fn a_world_put_on_another_server_is_the_one_played_there() {
        // renamed in its life, before its name was fixed: two worlds, and only
        // the runner knows which one is played
        for marked in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let (game, knox, a) = zomboid(&tmp.path().join("a"), "Knox");
            let (sa, sb) = (Folder::open(&tmp.path().join("sa")).unwrap(), Folder::open(&tmp.path().join("sb")).unwrap());
            a.write(".cache/Saves/Multiplayer/Pelican/map.bin", b"first").unwrap();
            a.write(".cache/Saves/Multiplayer/Knox/map.bin", b"years of play").unwrap();
            a.write(".cache/Server/Knox.ini", b"rules").unwrap();
            if marked {
                mark_played(&game, &knox, &a).unwrap();
            }
            save(&game, &a, &sa, 1).unwrap();
            let (_, new, b) = zomboid(&tmp.path().join("b"), "Pelican");
            moved(&game, &sa, &sb);
            let put_back = restore(&game, &new, &b, &sb, 1);
            if !marked {
                // a runner of before: refused with the reason, nothing touched
                assert!(put_back.err().unwrap().to_string().contains("several worlds (Knox, Pelican)"));
                assert!(b.top().unwrap().is_empty());
                // the server itself knows its name
                restore(&game, &knox, &a, &sa, 1).unwrap();
                assert_eq!(plays(&game, &knox, &a), "Knox");
                continue;
            }
            put_back.unwrap();
            assert_eq!(plays(&game, &new, &b), "Knox");
            mark_played(&game, &new, &b).unwrap();
            // and so on from there: its next backup, on a third
            let sc = Folder::open(&tmp.path().join("sc")).unwrap();
            save(&game, &b, &sc, 1).unwrap();
            let (_, _, c) = zomboid(&tmp.path().join("c"), "Pelican");
            restore(&game, &new, &c, &sc, 1).unwrap();
            assert_eq!(plays(&game, &new, &c), "Knox");
        }
    }

    #[test]
    fn a_save_with_one_world_needs_no_mark() {
        let tmp = tempfile::tempdir().unwrap();
        let (game, new, server) = zomboid(&tmp.path().join("b"), "Pelican");
        let saves = Folder::open(&tmp.path().join("s")).unwrap();
        saves.write("000000000001/.cache/Saves/Multiplayer/Knox/map.bin", b"w").unwrap();
        saves.write("000000000001/.complete", b"1").unwrap();
        // this server has played its own by then
        server.write(".cache/Saves/Multiplayer/Pelican/map.bin", b"new").unwrap();
        mark_played(&game, &new, &server).unwrap();
        restore(&game, &new, &server, &saves, 1).unwrap();
        assert_eq!(plays(&game, &new, &server), "Knox");
        // a new server without a world plays the name it was given
        let (_, _, fresh) = zomboid(&tmp.path().join("c"), "Pelican");
        assert_eq!(plays(&game, &new, &fresh), "Pelican");
        // a mark that is no name is none
        fresh.write(".cache/Server/.commonty-world", b"../x").unwrap();
        assert_eq!(plays(&game, &new, &fresh), "Pelican");
        assert!(played(bundled().game("minecraft").unwrap(), &new, &fresh).unwrap().is_none());
    }

    #[test]
    fn rules_without_a_world_are_no_backup_and_are_kept_when_one_is_put_back() {
        let tmp = tempfile::tempdir().unwrap();
        let (game, env, server) = zomboid(&tmp.path().join("server"), "Pelican");
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        server.write(".cache/Server/Pelican.ini", b"my rules").unwrap();
        mark_played(&game, &env, &server).unwrap();
        assert!(save(&game, &server, &saves, 1).is_err());
        // made by a runner of before: not listed, not put back, not taken in
        saves.write("000000000002/.cache/Server/Pelican.ini", b"old rules").unwrap();
        saves.write("000000000002/.complete", b"1").unwrap();
        assert!(backups(&game, &saves).unwrap().is_empty());
        assert!(restore(&game, &env, &server, &saves, 2).is_err());
        let mut zip = std::io::Cursor::new(Vec::new());
        archive(&game, &saves, 2, &mut zip).unwrap();
        zip.set_position(0);
        assert!(put(&game, &saves, 3, zip).is_err() && !saves.exists("000000000003"));
        assert_eq!(server.read(".cache/Server/Pelican.ini").unwrap(), b"my rules");
        // a world with rules of its own: this server's are kept beside
        saves.write("000000000004/.cache/Saves/Multiplayer/Pelican/map.bin", b"w").unwrap();
        saves.write("000000000004/.cache/Server/Pelican.ini", b"its rules").unwrap();
        saves.write("000000000004/.complete", b"1").unwrap();
        assert_eq!(restore(&game, &env, &server, &saves, 4).unwrap().aside, [".cache/Server.before-1"]);
        assert_eq!(server.read(".cache/Server.before-1/Pelican.ini").unwrap(), b"my rules");
        assert_eq!(server.read(".cache/Server/Pelican.ini").unwrap(), b"its rules");
        // with a world there is a copy of all of it, and nothing is set aside
        assert!(restore(&game, &env, &server, &saves, 4).unwrap().aside.is_empty());
        // a new server that has only been started has nothing to keep
        let (_, _, fresh) = zomboid(&tmp.path().join("fresh"), "Pelican");
        mark_played(&game, &env, &fresh).unwrap();
        assert!(restore(&game, &env, &fresh, &saves, 4).unwrap().aside.is_empty());
    }

    // a game that names no folders is saved without these: none may be told
    // to keep its world there
    #[test]
    fn no_game_is_told_to_keep_its_world_where_a_save_does_not_look() {
        for g in bundled().games.iter().filter(|g| g.world.is_empty()) {
            let told = format!("{} {}", g.recipe.startup, g.recipe.files);
            for n in NOT_WORLD.iter().filter(|n| n.starts_with('.')) {
                for home in ["/home/container", "~", "$HOME", "${HOME}"] {
                    assert!(!told.contains(&format!("{home}/{n}")), "{}: {n}", g.id);
                }
            }
        }
    }

    #[test]
    fn a_save_out_as_an_archive_and_back_in() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        server.write("world/level.dat", b"v1").unwrap();
        server.write("world/region/r.0.0.mca", &[7u8; 5000]).unwrap();
        save(&game, &server, &saves, 1).unwrap();
        let b = &backups(&game, &saves).unwrap()[0];
        assert_eq!((b.save, b.files, b.bytes), (1, 2, 5002));
        assert!(b.at > 1_700_000_000);
        let mut zip = std::io::Cursor::new(Vec::new());
        let total = archive(&game, &saves, 1, &mut zip).unwrap();
        assert_eq!(total as usize, zip.get_ref().len());
        assert!(archive(&game, &saves, 9, std::io::Cursor::new(Vec::new())).is_err());
        zip.set_position(0);
        assert_eq!(put(&game, &saves, 2, &mut zip).unwrap(), 2);
        server.write("world/level.dat", b"v2").unwrap();
        restore(&game, &Env::new(), &server, &saves, 2).unwrap();
        assert_eq!(server.read("world/level.dat").unwrap(), b"v1");
        assert_eq!(server.read("world/region/r.0.0.mca").unwrap(), vec![7u8; 5000]);
        // an entry that climbs out leaves no save behind
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        w.start_file("ok.dat", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"x").unwrap();
        w.start_file("../escape", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"x").unwrap();
        let bad = w.finish().unwrap();
        assert!(put(&game, &saves, 3, std::io::Cursor::new(bad.into_inner())).is_err());
        assert!(!saves.exists("000000000003"));
        assert!(!tmp.path().join("escape").exists());
        assert!(put(&game, &saves, 4, std::io::Cursor::new(b"not a zip".to_vec())).is_err());
        assert!(put(&game, &saves, 2, std::io::Cursor::new(Vec::new())).is_err(), "never over a save that is there");
    }

    #[test]
    fn what_the_install_put_there_stays_out_until_something_changes_it() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let mut game = bundled().game("barotrauma").unwrap().clone();
        game.world.clear();
        let got = || world_files(&game, &server).unwrap().into_iter().map(|f| f.0).collect::<Vec<_>>();
        // a try that failed half way, then one that ends well
        shipped::begin(&server).unwrap();
        server.write("Game/big.pak", &[1; 9000]).unwrap();
        shipped::begin(&server).unwrap();
        server.write("Game/config.ini", b"port=1").unwrap();
        server.write("start.sh", b"x").unwrap();
        shipped::end(&server).unwrap();
        assert_eq!(got(), Vec::<String>::new());
        // the game runs: a new save, and a config changed to one of the same size
        server.write("Saves/a.sav", b"day 1").unwrap();
        server.write("Game/config.ini", b"port=2").unwrap();
        assert_eq!(got(), ["Game/config.ini", "Saves/a.sav"]);
        save(&game, &server, &saves, 1).unwrap();
        // an update brings a file, and touches every file there is
        shipped::begin(&server).unwrap();
        server.write("Game/more.pak", b"new").unwrap();
        server.write("Game/big.pak", &[2; 9000]).unwrap();
        server.write("Game/config.ini", b"port=2").unwrap();
        server.write("Saves/a.sav", b"day 1").unwrap();
        shipped::end(&server).unwrap();
        assert_eq!(got(), ["Game/config.ini", "Saves/a.sav"]);
        // put back over it, it is the server's own still
        server.write("Saves/a.sav", b"day 2").unwrap();
        restore(&game, &Env::new(), &server, &saves, 1).unwrap();
        assert_eq!(server.read("Saves/a.sav").unwrap(), b"day 1");
        assert_eq!(got(), ["Game/config.ini", "Saves/a.sav"]);
        // a note that can't be read leaves nothing out
        server.write(".commonty/installed.json", b"{").unwrap();
        assert_eq!(got(), ["Game/big.pak", "Game/config.ini", "Game/more.pak", "Saves/a.sav", "start.sh"]);
    }

    #[test]
    fn what_a_backup_leaves_out_on_purpose_is_named() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let mut game = bundled().game("barotrauma").unwrap().clone();
        game.world.clear();
        shipped::begin(&server).unwrap();
        server.write("Engine/core.pak", b"x").unwrap();
        shipped::end(&server).unwrap();
        assert!(left_out(&game, &server).unwrap().is_empty(), "the install's own is no loss");
        server.write("Engine/Saved/a.log", b"x").unwrap();
        server.write(".cache/x", b"x").unwrap();
        server.write("Saves/a.sav", b"x").unwrap();
        assert_eq!(left_out(&game, &server).unwrap(), [".cache", "Engine"]);
    }

    // an install the power cut short, and a world put back before it is tried
    // again: what it fetched stays the install's, the world put back is not
    #[test]
    fn a_world_put_back_over_an_install_cut_short_is_the_servers_own() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let mut game = bundled().game("barotrauma").unwrap().clone();
        game.world.clear();
        game.mods = None;
        server.write("Saves/a.sav", b"day 1").unwrap();
        save(&game, &server, &saves, 1).unwrap();
        shipped::begin(&server).unwrap();
        server.write("Game/half.pak", b"x").unwrap();
        server.remove("Saves/a.sav").unwrap();
        restore(&game, &Env::new(), &server, &saves, 1).unwrap();
        shipped::begin(&server).unwrap();
        server.write("Game/whole.pak", b"x").unwrap();
        shipped::end(&server).unwrap();
        let got: Vec<String> = world_files(&game, &server).unwrap().into_iter().map(|f| f.0).collect();
        assert_eq!(got, ["Saves/a.sav"]);
    }

    // one installed before there was a note: all of it, as before, an update too
    #[test]
    fn a_server_without_a_note_is_saved_whole() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let mut game = bundled().game("barotrauma").unwrap().clone();
        game.world.clear();
        server.write("Game/big.pak", b"x").unwrap();
        server.write("Saves/a.sav", b"x").unwrap();
        shipped::begin(&server).unwrap();
        server.write("Game/more.pak", b"x").unwrap();
        shipped::end(&server).unwrap();
        let got: Vec<String> = world_files(&game, &server).unwrap().into_iter().map(|f| f.0).collect();
        assert_eq!(got, ["Game/big.pak", "Saves/a.sav"]);
    }

    #[test]
    fn mods_and_settings_files_come_back_only_where_they_are_missing() {
        // one whose world is all but the install, one with world folders
        for (id, folder, level) in [("starrupture", "StarRupture/Content/Paks", "StarRupture/Saved/a.sav"), ("minecraft", "mods", "world/level.dat")] {
            let tmp = tempfile::tempdir().unwrap();
            let server = Folder::open(&tmp.path().join("server")).unwrap();
            let saves = Folder::open(&tmp.path().join("saves")).unwrap();
            let mut game = bundled().game(id).unwrap().clone();
            let m = commonty_games_core::catalogue::Mods { folder: folder.into(), ..bundled().game("starrupture").unwrap().mods.clone().unwrap() };
            game.mods = Some(m.clone());
            if id == "starrupture" {
                game.world.clear();
            }
            // the install brings a file of its own into the mods' folder
            shipped::begin(&server).unwrap();
            server.write(&format!("{folder}/game.pak"), b"the game").unwrap();
            shipped::end(&server).unwrap();
            for (name, bytes) in [("a.pak", b"a1"), ("a.ucas", b"a1"), ("b.pak", b"b1"), ("c.pak", b"c1")] {
                mods::install(&server, &m, name, bytes).unwrap();
            }
            mods::switch(&server, &m, "c.pak", false).unwrap();
            server.write(level, b"v1").unwrap();
            save(&game, &server, &saves, 1).unwrap();
            assert!(!saves.exists(&format!("{}/{folder}/game.pak", dir_of(1))), "{id}: not the install's");
            // since then: one taken out, one newer, one new, one turned on
            mods::remove(&server, &m, "a.pak").unwrap();
            mods::remove(&server, &m, "b.pak").unwrap();
            mods::install(&server, &m, "b.pak", b"b2").unwrap();
            mods::install(&server, &m, "d.pak", b"d1").unwrap();
            mods::switch(&server, &m, "c.pak", true).unwrap();
            server.write(level, b"v2").unwrap();
            restore(&game, &Env::new(), &server, &saves, 1).unwrap();
            assert_eq!(server.read(level).unwrap(), b"v1", "{id}");
            let mut on = mods::on(&server, &m);
            on.sort();
            assert_eq!(on, ["a.pak", "a.ucas", "b.pak", "c.pak", "d.pak"], "{id}");
            for (name, is) in [("a.pak", "a1"), ("a.ucas", "a1"), ("b.pak", "b2"), ("c.pak", "c1"), ("d.pak", "d1"), ("game.pak", "the game")] {
                assert_eq!(server.read(&format!("{folder}/{name}")).unwrap(), is.as_bytes(), "{id}: {name}");
            }
            // each is whole again: taken out, its parts go too
            mods::remove(&server, &m, "a.pak").unwrap();
            assert!(!server.exists(&format!("{folder}/a.ucas")), "{id}");
        }
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft-fabric").unwrap().clone();
        server.write("world/level.dat", b"v1").unwrap();
        server.write("server.properties", b"motd=then").unwrap();
        save(&game, &server, &saves, 1).unwrap();
        server.write("server.properties", b"motd=now").unwrap();
        restore(&game, &Env::new(), &server, &saves, 1).unwrap();
        assert_eq!(server.read("server.properties").unwrap(), b"motd=now");
        server.remove("server.properties").unwrap();
        restore(&game, &Env::new(), &server, &saves, 1).unwrap();
        assert_eq!(server.read("server.properties").unwrap(), b"motd=then");
    }

    #[test]
    fn mods_by_id_come_back_with_what_was_written_for_them() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let mut game = bundled().game("quake-live").unwrap().clone();
        game.world.clear();
        let ids = game.mods.as_ref().unwrap().ids.clone().unwrap();
        let env = Default::default();
        server.write("baseq3/scores.txt", b"a world").unwrap();
        crate::ids::add(&server, &ids, "111", "", &[]).unwrap();
        assert_eq!(crate::ids::tell(&server, &ids, &env), Vec::<String>::new());
        save(&game, &server, &saves, 1).unwrap();
        crate::ids::remove(&server, "111").unwrap();
        crate::ids::add(&server, &ids, "222", "", &[]).unwrap();
        crate::ids::tell(&server, &ids, &env);
        restore(&game, &Env::new(), &server, &saves, 1).unwrap();
        let named = || crate::ids::list(&server, &ids).unwrap().into_iter().map(|x| x.name).collect::<Vec<_>>();
        assert_eq!(named(), ["222", "111"]);
        // still ours: taken out, no line of them stays
        crate::ids::remove(&server, "111").unwrap();
        crate::ids::remove(&server, "222").unwrap();
        crate::ids::tell(&server, &ids, &env);
        let text = String::from_utf8(server.read("baseq3/workshop.txt").unwrap()).unwrap();
        assert!(!text.contains("111") && !text.contains("222"), "{text}");
    }

    #[test]
    fn a_game_without_world_folders_saves_all_but_the_install() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let mut game = bundled().game("minecraft").unwrap().clone();
        game.world.clear();
        server.write("steamcmd/steamcmd.sh", b"x").unwrap();
        server.write(".commonty-installed", b"").unwrap();
        server.write("Saves/a.sav", b"x").unwrap();
        server.write("config.ini", b"x").unwrap();
        let mut got: Vec<String> = world_files(&game, &server).unwrap().into_iter().map(|f| f.0).collect();
        got.sort();
        assert_eq!(got, ["Saves/a.sav", "config.ini"]);
    }

    // a backup's mark is another's word: a name that is not one of
    // its worlds, or no name, decides nothing and touches nothing outside
    #[test]
    fn a_mark_that_is_no_world_of_the_backup_decides_nothing() {
        for bad in ["../../../x", "..", "", "a\nb", "Elsewhere", "/etc"] {
            let tmp = tempfile::tempdir().unwrap();
            let (game, env, server) = zomboid(&tmp.path().join("server"), "Pelican");
            let saves = Folder::open(&tmp.path().join("saves")).unwrap();
            saves.write("000000000001/.cache/Saves/Multiplayer/Knox/map.bin", b"w").unwrap();
            saves.write("000000000001/.cache/Server/.commonty-world", bad.as_bytes()).unwrap();
            saves.write("000000000001/.complete", b"1").unwrap();
            restore(&game, &env, &server, &saves, 1).unwrap();
            assert_eq!(plays(&game, &env, &server), "Knox", "{bad:?}");
            // with two worlds it is refused, and the server keeps its own
            saves.write("000000000001/.cache/Saves/Multiplayer/Pelican/map.bin", b"w").unwrap();
            server.write(".cache/Saves/Multiplayer/Knox/map.bin", b"mine").unwrap();
            assert!(restore(&game, &env, &server, &saves, 1).is_err(), "{bad:?}");
            assert_eq!(server.read(".cache/Saves/Multiplayer/Knox/map.bin").unwrap(), b"mine");
        }
    }

    // for every game: its settings files and a mod, without a world, make no
    // backup, and one marked complete costs none that has a world
    #[test]
    fn settings_and_mods_are_no_world_and_cost_no_backup_with_one() {
        for game in &bundled().games {
            let tmp = tempfile::tempdir().unwrap();
            let server = Folder::open(&tmp.path().join("server")).unwrap();
            let saves = Folder::open(&tmp.path().join("saves")).unwrap();
            let world = match (named_worlds(game), game.world.first()) {
                (Some(n), _) => format!("{}/home/world.sav", n.worlds),
                (None, Some(w)) => format!("{w}/world.sav"),
                (None, None) => "somewhere/world.sav".to_string(),
            };
            let mut without = 0;
            for p in settings(game) {
                server.write(p, b"port=1").unwrap();
                without += 1;
            }
            match &game.mods {
                Some(m) if m.ids.is_some() => _ = crate::ids::add(&server, m.ids.as_ref().unwrap(), "111", "", &[]),
                Some(m) if by_name(m) => {
                    let name = format!("a.{}", m.ext.first().map_or("dat", |e| e));
                    server.write(&format!("{}/{name}", m.folder), b"mod").unwrap();
                    server.write(".commonty/mods.json", format!("[\"{name}\"]").as_bytes()).unwrap();
                }
                Some(m) => server.write(&format!("{}/a/info.json", m.folder), b"mod").unwrap(),
                None if without == 0 => continue,
                None => {}
            }
            assert!(!all_files(game, &server).unwrap().is_empty(), "{}", game.id);
            assert!(save(game, &server, &saves, 9).is_err(), "{}", game.id);
            // one of a runner that took it, newer than three with a world
            for n in 1..=3u64 {
                saves.write(&format!("{}/{world}", dir_of(n)), n.to_string().as_bytes()).unwrap();
                saves.write(&format!("{}/.complete", dir_of(n)), (1_700_000_000 + n).to_string().as_bytes()).unwrap();
            }
            for n in 4..=9u64 {
                for (p, _) in all_files(game, &server).unwrap() {
                    saves.write(&format!("{}/{p}", dir_of(n)), &server.read(&p).unwrap()).unwrap();
                }
                saves.write(&format!("{}/.complete", dir_of(n)), (1_700_000_000 + n).to_string().as_bytes()).unwrap();
            }
            for disk in [ROOMY, (0, 100 << 30)] {
                prune_on(game, &saves, None, disk).unwrap();
                let here: Vec<u64> = backups(game, &saves).unwrap().iter().map(|b| b.save).collect();
                assert_eq!(here, if disk == ROOMY { vec![1, 2, 3] } else { vec![1, 3] }, "{}", game.id);
            }
            assert!(can_restore(game, &Env::new(), &saves, 9).is_err(), "{}", game.id);
        }
    }

    fn by_name(m: &commonty_games_core::catalogue::Mods) -> bool {
        m.source == ModSource::Files
    }

    #[test]
    fn room_is_made_for_the_mods_too() {
        const MB: u64 = 1 << 20;
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft-fabric").unwrap().clone();
        for n in 1..=6u64 {
            server.write("world/level.dat", &vec![n as u8; MB as usize]).unwrap();
            save(&game, &server, &saves, n).unwrap();
            saves.write(&format!("{}/.complete", dir_of(n)), (n * 3600).to_string().as_bytes()).unwrap();
        }
        // three times the world in mods, one of them off
        let m = game.mods.as_ref().unwrap();
        for name in ["a.jar", "b.jar"] {
            mods::install(&server, m, name, &vec![7; 3 * MB as usize / 2]).unwrap();
        }
        mods::switch(&server, m, "b.jar", false).unwrap();
        let disk = (MB, 10 * MB);
        assert_eq!(make_room_on(&game, &server, &saves, None, disk, 7 * 3600).unwrap(), None);
        let left = backups(&game, &saves).unwrap();
        assert!(disk.0 + 6 * MB - left.iter().map(|b| b.bytes).sum::<u64>() >= 4 * MB, "{left:?}");
        // the newest, and the first of its day
        assert_eq!(left.iter().map(|b| b.save).collect::<Vec<_>>(), [1, 6]);
        // mods no disk holds take none of them
        server.create("mods/huge.jar").unwrap().set_len(1 << 43).unwrap();
        mods::switch(&server, m, "a.jar", true).unwrap();
        server.write(".commonty/mods.json", b"[\"a.jar\",\"huge.jar\"]").unwrap();
        assert!(make_room_on(&game, &server, &saves, None, disk, 7 * 3600).is_err());
        assert_eq!(backups(&game, &saves).unwrap().len(), 2);
    }

    // refused, not a file of the server is another; put back, the world is
    // the backup's whole and the rest only where it was missing
    #[test]
    fn a_backup_refused_takes_nothing_from_the_server() {
        let all = |f: &Folder| f.marks().unwrap().into_keys().map(|p| (p.clone(), f.read(&p).unwrap())).collect::<Vec<_>>();
        let tmp = tempfile::tempdir().unwrap();
        let (game, env, server) = zomboid(&tmp.path().join("server"), "Pelican");
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        server.write(".cache/Saves/Multiplayer/Pelican/map.bin", b"now").unwrap();
        server.write(".cache/Server/Pelican.ini", b"rules").unwrap();
        mark_played(&game, &env, &server).unwrap();
        // an install that was cut short: what was here before is noted
        shipped::begin(&server).unwrap();
        let before = all(&server);
        // no world; two, neither known as the one played; not whole
        saves.write("000000000001/.cache/Server/Pelican.ini", b"old rules").unwrap();
        for w in ["One", "Two"] {
            saves.write(&format!("000000000002/.cache/Saves/Multiplayer/{w}/map.bin"), b"old").unwrap();
        }
        saves.write("000000000003/.cache/Saves/Multiplayer/Pelican/map.bin", b"old").unwrap();
        for n in [1, 2] {
            saves.write(&format!("{}/.complete", dir_of(n)), b"1").unwrap();
        }
        for n in 1..=4 {
            assert!(restore(&game, &env, &server, &saves, n).is_err(), "{n}");
            assert!(all(&server) == before, "{n}");
        }
        saves.write("000000000003/.complete", b"1").unwrap();
        restore(&game, &env, &server, &saves, 3).unwrap();
        assert_eq!(server.read(".cache/Saves/Multiplayer/Pelican/map.bin").unwrap(), b"old");
        // the note is gone: the world put back is not taken for the install's
        assert!(all(&server).len() < before.len());
    }

    // for each game that names no world folder: one file that is no known mod
    // nor settings file is its world, in the mods' folder too
    #[test]
    fn a_file_nobody_knows_counts_as_the_world() {
        for game in bundled().games.iter().filter(|g| g.world.is_empty()) {
            let by_file = game.mods.as_ref().filter(|m| m.source == ModSource::Files);
            let odd = by_file.map(|m| format!("{}/of the house.{}", m.folder, m.ext.first().map_or("dat", |e| e)));
            for file in ["profile.bin".to_string(), "Game/Saved/x/notes".to_string()].into_iter().chain(odd) {
                let tmp = tempfile::tempdir().unwrap();
                let server = Folder::open(&tmp.path().join("server")).unwrap();
                let saves = Folder::open(&tmp.path().join("saves")).unwrap();
                shipped::begin(&server).unwrap();
                server.write("Game/engine.bin", b"the game").unwrap();
                shipped::end(&server).unwrap();
                for p in settings(game) {
                    server.write(p, b"port=1").unwrap();
                }
                if let Some(m) = by_file {
                    server.write(&format!("{}/a.{}", m.folder, m.ext.first().map_or("dat", |e| e)), b"mod").unwrap();
                    server.write(".commonty/mods.json", format!("[\"a.{}\"]", m.ext.first().map_or("dat", |e| e)).as_bytes()).unwrap();
                }
                assert!(save(game, &server, &saves, 1).is_err(), "{}", game.id);
                server.write(&file, b"played").unwrap();
                save(game, &server, &saves, 2).unwrap();
                assert_eq!(backups(game, &saves).unwrap().len(), 1, "{}: {file}", game.id);
                server.remove(&file).unwrap();
                restore(game, &Env::new(), &server, &saves, 2).unwrap();
                assert_eq!(server.read(&file).unwrap(), b"played", "{}: {file}", game.id);
            }
        }
    }

    // a Windows game that keeps its world in its user's folders under Wine: it
    // is in the backup and comes back, and Wine's own files are not
    #[test]
    fn a_world_in_wines_user_folders_is_in_the_backup() {
        let game = bundled().games.iter().find(|g| g.wine && g.world.is_empty()).unwrap().clone();
        let users = ".wine/drive_c/users/container";
        for place in ["AppData/LocalLow/Studio/Game/saves/w.dat", "AppData/Local/Game/Saved/w.sav", "AppData/Roaming/Game/w.sav", "Documents/My Games/w.sav", "Saved Games/w.sav"] {
            let tmp = tempfile::tempdir().unwrap();
            let server = Folder::open(&tmp.path().join("server")).unwrap();
            let saves = Folder::open(&tmp.path().join("saves")).unwrap();
            let wines = [
                ".wine/system.reg".to_string(),
                ".wine/drive_c/windows/system32/ntdll.dll".into(),
                ".wine/drive_c/Program Files/Common Files/x.dll".into(),
                ".wine/drive_c/Program Files (x86)/x.dll".into(),
                ".wine/drive_c/ProgramData/Microsoft/x.dat".into(),
                format!("{users}/Temp/x.tmp"),
                format!("{users}/AppData/Local/Temp/x.tmp"),
                format!("{users}/AppData/Roaming/Microsoft/Windows/x.lnk"),
            ];
            for w in &wines {
                server.write(w, b"wine").unwrap();
            }
            assert!(save(&game, &server, &saves, 1).is_err(), "Wine alone is no world");
            let world = format!("{users}/{place}");
            server.write(&world, b"v1").unwrap();
            assert_eq!(save(&game, &server, &saves, 2).unwrap(), (2, 1), "{place}");
            server.write(&world, b"v2").unwrap();
            restore(&game, &Env::new(), &server, &saves, 2).unwrap();
            assert_eq!(server.read(&world).unwrap(), b"v1", "{place}");
            assert!(wines.iter().all(|w| server.exists(w)));
        }
    }

    // too large with its mods, a backup goes out without their files and says
    // which they were; with a world too large itself it stays here
    #[test]
    fn mods_too_large_never_keep_the_world_on_the_server() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("satisfactory").unwrap().clone();
        let level = format!("{}/a.sav", game.world[0]);
        let ini = "FactoryGame/Saved/Config/LinuxServer/Game.ini";
        let lib = "FactoryGame/Mods/SML/lib.so";
        server.write(&level, b"v1").unwrap();
        server.write(ini, b"rules").unwrap();
        server.write("FactoryGame/Mods/SML/SML.uplugin", br#"{"SemVersion":"3.12.1"}"#).unwrap();
        server.write(lib, b"so").unwrap();
        save(&game, &server, &saves, 1).unwrap();
        let out = |n: u64| {
            let mut zip = std::io::Cursor::new(Vec::new());
            archive(&game, &saves, n, &mut zip).map(|_| zip::ZipArchive::new(zip).unwrap())
        };
        // small: whole
        assert!(!handed_out(&game, &saves).unwrap()[0].without_mods);
        assert!(out(1).unwrap().by_name(lib).is_ok());
        // a mod of holes, over the limit
        saves.create(&format!("{}/{lib}", dir_of(1))).unwrap().set_len(ARCHIVE_MAX).unwrap();
        let here = &backups(&game, &saves).unwrap()[0];
        assert!(here.bytes > ARCHIVE_MAX && !here.without_mods, "it takes its room here");
        let b = &handed_out(&game, &saves).unwrap()[0];
        assert_eq!((b.bytes, b.files, b.without_mods), (7, 2, true));
        let mut z = out(1).unwrap();
        let mut names: Vec<String> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
        names.sort();
        assert_eq!(names, [LEFT_OUT, level.as_str(), ini]);
        let mut said = String::new();
        z.by_name(LEFT_OUT).unwrap().read_to_string(&mut said).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&said).unwrap(), json!([{"name": "SML", "source": "ficsit", "version": "3.12.1", "on": true}]));
        // put on a server: the world as it was, the server's own mods as they are
        let mut zip = z.into_inner();
        zip.set_position(0);
        put(&game, &saves, 2, zip).unwrap();
        assert!(handed_out(&game, &saves).unwrap()[1].without_mods, "it says so there too");
        server.write(&level, b"v2").unwrap();
        restore(&game, &Env::new(), &server, &saves, 2).unwrap();
        assert_eq!(server.read(&level).unwrap(), b"v1");
        assert_eq!(server.read(lib).unwrap(), b"so");
        assert!(!server.exists(LEFT_OUT));
        // the world alone is too large
        saves.create(&format!("{}/{level}", dir_of(1))).unwrap().set_len(ARCHIVE_MAX + 1).unwrap();
        let b = &handed_out(&game, &saves).unwrap()[0];
        assert!(b.bytes > ARCHIVE_MAX && !b.without_mods);
        assert!(out(1).is_err());
    }

    // the ids of mods a game fetches itself weigh nothing and stay in
    #[test]
    fn mods_by_id_stay_in_a_backup_too_large_with_others() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let game = bundled().game("quake-live").unwrap().clone();
        let m = game.mods.as_ref().unwrap();
        crate::ids::add(&server, m.ids.as_ref().unwrap(), "111", "", &[]).unwrap();
        assert_eq!(mods::files(&server, m).unwrap(), [crate::ids::RECORD]);
        assert!(mods::heavy(&server, m).unwrap().is_empty());
    }

    // thirty days of a backup every 15 minutes, each unlike the last, on the
    // disks new servers get (less what the filesystem keeps)
    #[test]
    fn backups_go_on_where_only_two_fit() {
        const M: u64 = 1 << 20;
        for (home, game, live, two) in [(10u64 << 10, 2774u64, 2100u64, true), (12 << 10, 400, 3600, true), (12 << 10, 400, 4600, false)] {
            let (disk, b) = (home * M / 100 * 95, live * M);
            let mut all: Vec<Backup> = vec![];
            let mut most = 0;
            for n in 0..30 * 96u64 {
                let now = 100 * DAY + n * 15 * MIN;
                let free = |a: &[Backup]| disk.checked_sub((game + live) * M + a.iter().map(|x| x.bytes).sum::<u64>()).expect("never over the disk");
                let had = all.len();
                match plan(&all, (free(&all), disk), b, None, now) {
                    Plan::Go(gone) => all.retain(|x| !gone.contains(&x.save)),
                    Plan::Swap(stay, _) => all.retain(|x| x.save == stay),
                    Plan::Lacks(bytes) => {
                        assert!(!two && bytes > 0 && all.len() == had);
                        // with that much more it fits
                        assert!(!matches!(plan(&all, (free(&all) + bytes, disk + bytes), b, None, now), Plan::Lacks(_)));
                        continue;
                    }
                }
                assert!(!all.is_empty() || n == 0, "one is always here");
                all.push(made(n + 1, now, b));
                let gone = for_room(&all, (free(&all), disk), b, None).unwrap_or_else(|| to_go(&all, u64::MAX, None));
                all.retain(|x| !gone.contains(&x.save));
                most = most.max(all.len());
                assert!(!two || all.last().unwrap().at == now, "the newest is of now");
                assert!(!two || now - all[0].at < 7 * DAY, "the older is of this week");
            }
            assert_eq!(all.len(), if two { 2 } else { 1 });
            assert!(most <= 3, "{most}");
        }
        // off for a day, the newer one stays; a clock set back is no age
        let two = [made(1, 9 * DAY, 10), made(2, 10 * DAY, 10)];
        assert_eq!(plan(&two, (0, 25), 10, None, 11 * DAY - 1), Plan::Swap(1, 2));
        assert_eq!(plan(&two, (0, 25), 10, None, 11 * DAY), Plan::Swap(2, 1));
        assert_eq!(plan(&two, (0, 25), 10, None, 5 * DAY), Plan::Swap(1, 2));
        // the older a week old, the newer of now
        let two = [made(1, 9 * DAY, 10), made(2, 16 * DAY - 1, 10)];
        assert_eq!(plan(&two, (0, 25), 10, None, 16 * DAY - 1), Plan::Swap(1, 2));
        assert_eq!(plan(&two, (0, 25), 10, None, 16 * DAY), Plan::Swap(2, 1));
        let two = [made(1, 9 * DAY, 10), made(2, 10 * DAY, 10)];
        // one about to be put back stays, and costs no older one its place
        assert_eq!(plan(&two, (0, 25), 10, Some(1), 11 * DAY), Plan::Swap(1, 2));
        assert_eq!(plan(&two, (0, 25), 10, Some(2), 10 * DAY), Plan::Lacks(10));
    }

    // a disk of real files with room for two backups beside the server
    fn two_fit(saves: &Folder) -> (u64, u64) {
        let had: u64 = numbered(saves).unwrap().iter().flat_map(|d| saves.files_under(d).unwrap()).map(|f| f.1.div_ceil(4096) * 4096).sum();
        ((5 * 4096u64).saturating_sub(had), 5 * 4096)
    }

    fn back_up(game: &Game, server: &Folder, saves: &Folder, n: u64, at: u64) {
        clear_unfinished(saves).unwrap();
        if make_room_on(game, server, saves, None, two_fit(saves), at).unwrap().is_some() {
            return;
        }
        assert!(!backups(game, saves).unwrap().is_empty() || n == 1, "one is always here");
        save(game, server, saves, n).unwrap();
        once(game, saves, n).unwrap();
        if saves.exists(&dir_of(n)) {
            saves.write(&format!("{}/.complete", dir_of(n)), at.to_string().as_bytes()).unwrap();
        }
        prune_on(game, saves, None, two_fit(saves)).unwrap();
    }

    #[test]
    fn a_world_broken_since_day_three_leaves_the_good_one_where_two_fit() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        for n in 1..=7 * 24u64 {
            let state = if n < 3 * 24 { "good" } else { "broken" };
            server.write("world/level.dat", format!("{state} {n}").as_bytes()).unwrap();
            back_up(&game, &server, &saves, n, 100 * DAY + n * 3600);
        }
        let here = backups(&game, &saves).unwrap();
        assert_eq!((here.len(), here[0].save, here[1].save), (2, 1, 168));
        // nothing changed for more than a day: neither goes for the same again
        back_up(&game, &server, &saves, 169, 100 * DAY + 200 * 3600);
        assert_eq!(backups(&game, &saves).unwrap(), here);
        restore(&game, &Env::new(), &server, &saves, here[0].save).unwrap();
        assert!(server.read("world/level.dat").unwrap().starts_with(b"good"));
    }

    // the runner stops after each step of a new one taking the newer one's
    // place: the older is whole every time, and the next backup is made
    #[test]
    fn a_stop_at_any_step_leaves_one_whole_backup() {
        for stop in 0..5 {
            let tmp = tempfile::tempdir().unwrap();
            let server = Folder::open(&tmp.path().join("server")).unwrap();
            let saves = Folder::open(&tmp.path().join("saves")).unwrap();
            let game = bundled().game("minecraft").unwrap().clone();
            for n in 1..=2u64 {
                server.write("world/level.dat", format!("v{n}").as_bytes()).unwrap();
                back_up(&game, &server, &saves, n, 100 * DAY + n * 3600);
            }
            server.write("world/level.dat", b"v3").unwrap();
            let steps: [&dyn Fn(); 4] = [
                &|| saves.remove(&format!("{}/.complete", dir_of(2))).unwrap(),
                &|| saves.remove(&dir_of(2)).unwrap(),
                &|| saves.write(&format!("{}/world/level.dat", dir_of(3)), b"v").unwrap(),
                &|| saves.write(&format!("{}/world/level.dat", dir_of(3)), b"v3").unwrap(),
            ];
            for step in &steps[..stop] {
                step();
            }
            assert!(backups(&game, &saves).unwrap().iter().any(|b| b.save == 1) && reads(&saves, 1), "{stop}");
            back_up(&game, &server, &saves, 4, 100 * DAY + 4 * 3600);
            assert_eq!(backups(&game, &saves).unwrap().iter().map(|b| b.save).collect::<Vec<_>>(), [1, 4], "{stop}");
            assert_eq!(saves.read(&format!("{}/world/level.dat", dir_of(1))).unwrap(), b"v1");
            assert_eq!(saves.read(&format!("{}/world/level.dat", dir_of(4))).unwrap(), b"v3");
        }
    }

    #[test]
    fn a_server_without_its_world_costs_no_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        for n in 1..=2u64 {
            server.write("world/level.dat", format!("v{n}").as_bytes()).unwrap();
            back_up(&game, &server, &saves, n, 100 * DAY + n * 3600);
        }
        server.remove("world").unwrap();
        server.write("server.properties", b"motd=x").unwrap();
        assert_eq!(make_room_on(&game, &server, &saves, None, two_fit(&saves), 100 * DAY + 3 * 3600).unwrap(), None);
        assert_eq!(backups(&game, &saves).unwrap().len(), 2);
    }

    // the one to stay does not read: the other stays; neither does: none goes
    #[test]
    fn a_backup_that_does_not_read_is_never_the_one_left() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        for n in 1..=2u64 {
            server.write("world/level.dat", format!("v{n}").as_bytes()).unwrap();
            back_up(&game, &server, &saves, n, 100 * DAY + n * 3600);
        }
        server.write("world/level.dat", b"v3").unwrap();
        let shut = |n: u64, mode: u32| std::fs::set_permissions(tmp.path().join("saves").join(dir_of(n)).join("world/level.dat"), std::fs::Permissions::from_mode(mode)).unwrap();
        let room = || make_room_on(&game, &server, &saves, None, two_fit(&saves), 100 * DAY + 4 * 3600);
        shut(1, 0);
        assert!(!reads(&saves, 1) && reads(&saves, 2));
        shut(2, 0);
        assert!(room().is_err());
        assert_eq!(numbered(&saves).unwrap().len(), 2);
        shut(2, 0o600);
        assert_eq!(room().unwrap(), None);
        assert_eq!(numbered(&saves).unwrap(), [dir_of(2)]);
    }

    // the older a week old, but the newer does not read: the older stays
    #[test]
    fn a_week_old_backup_stays_while_the_newer_does_not_read() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        for (n, at) in [(1u64, 100 * DAY), (2, 107 * DAY)] {
            server.write("world/level.dat", format!("v{n}").as_bytes()).unwrap();
            back_up(&game, &server, &saves, n, at);
        }
        server.write("world/level.dat", b"v3").unwrap();
        std::fs::set_permissions(tmp.path().join("saves").join(dir_of(2)).join("world/level.dat"), std::fs::Permissions::from_mode(0o000)).unwrap();
        make_room_on(&game, &server, &saves, None, two_fit(&saves), 107 * DAY + 60).unwrap();
        assert_eq!(numbered(&saves).unwrap(), [dir_of(1)]);
    }

    // an older world larger than the disk has room for, or one that does not
    // read: refused before anything of the world here is touched
    #[test]
    fn a_world_that_does_not_fit_leaves_the_one_here() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        server.write("world/level.dat", b"old").unwrap();
        save(&game, &server, &saves, 1).unwrap();
        server.write("world/level.dat", b"now").unwrap();
        let far = tmp.path().join("saves").join(dir_of(1)).join("world/far.mca");
        // takes no room itself
        std::fs::File::create(&far).unwrap().set_len(8 << 40).unwrap();
        let e = restore(&game, &Env::new(), &server, &saves, 1).err().unwrap();
        assert!(e.to_string().contains("GB larger"), "{e}");
        assert_eq!(server.read("world/level.dat").unwrap(), b"now");
        // nor does a backup go to make room for it
        save(&game, &server, &saves, 2).unwrap();
        server.write("world/level.dat", b"later").unwrap();
        assert!(make_room(&game, &server, &saves, Some(1)).is_err());
        assert_eq!(numbered(&saves).unwrap().len(), 2);
        std::fs::File::options().write(true).open(&far).unwrap().set_len(5).unwrap();
        std::fs::set_permissions(&far, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(restore(&game, &Env::new(), &server, &saves, 1).is_err());
        assert_eq!(server.read("world/level.dat").unwrap(), b"later");
        std::fs::set_permissions(&far, std::fs::Permissions::from_mode(0o600)).unwrap();
        restore(&game, &Env::new(), &server, &saves, 1).unwrap();
        assert_eq!(server.read("world/level.dat").unwrap(), b"old");
    }

    // what is here stays until the game has started with the other: a world put
    // back needs all its room, whatever is here
    #[test]
    fn a_world_put_back_needs_room_beside_the_one_here() {
        const K: u64 = 1 << 10;
        let tmp = tempfile::tempdir().unwrap();
        let server = Folder::open(&tmp.path().join("server")).unwrap();
        let saves = Folder::open(&tmp.path().join("saves")).unwrap();
        let game = bundled().game("minecraft").unwrap().clone();
        let world = |k: u64| server.write("world/level.dat", &vec![1; (k * K) as usize]).unwrap();
        world(400);
        save(&game, &server, &saves, 1).unwrap();
        world(100);
        assert_eq!(growth(&game, &server, &saves, 1).unwrap(), 404 * K);
        world(500);
        assert_eq!(growth(&game, &server, &saves, 1).unwrap(), 404 * K);
        server.remove("world").unwrap();
        // the folder counts too
        assert_eq!(growth(&game, &server, &saves, 1).unwrap(), 404 * K);
        // without a world yet its own rules stay beside, and give no room
        let (game, _, fresh) = zomboid(&tmp.path().join("fresh"), "Pelican");
        fresh.write(".cache/Server/Pelican.ini", &vec![1; (400 * K) as usize]).unwrap();
        saves.write("000000000002/.cache/Saves/Multiplayer/Pelican/map.bin", &vec![1; (400 * K) as usize]).unwrap();
        saves.write("000000000002/.complete", b"1").unwrap();
        assert!(growth(&game, &fresh, &saves, 2).unwrap() > 400 * K);
    }
}
