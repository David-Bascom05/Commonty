//! A world's saves (games.md, Worlds): after the game has saved, its world
//! folders are copied out of the server's folder into a numbered save, which
//! the storage side takes from there with history; a save is put back over
//! the server's folder to roll back. Both sides are confined folders. The
//! box reads a save out as one zip archive, and puts one back as a new save,
//! a piece at a time (control.rs, backup-read and backup-write).
use crate::confined::Folder;
use crate::{mods, shipped};
use commonty_games_core::catalogue::Game;
use serde::Serialize;
use std::io::{Read, Seek, Write};

// what a game the catalogue knows no world folders for keeps out of a save,
// beside what its install put there (shipped.rs): what tools fetch as it runs
const NOT_WORLD: &[&str] = &["steamcmd", ".steam", "Steam", ".wine", ".cache", "linux64", "Engine", ".local/share/Steam", "steamapps"];
pub const KEEP_LOCAL: usize = 3;
// an archive of a save, either way, at most
pub const ARCHIVE_MAX: u64 = 2 << 30;
const ENTRIES_MAX: usize = 100_000;

fn within(path: &str, at: &str) -> bool {
    path.strip_prefix(at).is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

/// The files of the world itself, with their sizes
fn world_files(game: &Game, server: &Folder) -> std::io::Result<Vec<(String, u64)>> {
    if game.world.is_empty() {
        let mut all = shipped::own(server)?;
        all.retain(|(path, _)| !NOT_WORLD.iter().any(|n| within(path, n)) && !path.starts_with(".commonty"));
        return Ok(all);
    }
    let mut out = Vec::new();
    for w in &game.world {
        out.extend(server.files_under(w)?);
    }
    Ok(out)
}

/// The folders a backup leaves out though the server has files of its own in
/// them, for its owner to be told
pub fn left_out(game: &Game, server: &Folder) -> std::io::Result<Vec<&'static str>> {
    if !game.world.is_empty() {
        return Ok(vec![]);
    }
    let own = shipped::own(server)?;
    Ok(NOT_WORLD.iter().copied().filter(|n| own.iter().any(|(path, _)| within(path, n))).collect())
}

/// The game's own settings files, as its recipe names them
fn settings(game: &Game) -> impl Iterator<Item = &str> {
    game.recipe.files.as_object().into_iter().flat_map(|o| o.keys()).map(|p| p.trim_start_matches('/')).filter(|p| commonty_games_core::catalogue::is_inside(p))
}

/// What a backup holds: the world, the mods and the game's settings files,
/// not the install
fn all_files(game: &Game, server: &Folder) -> std::io::Result<Vec<String>> {
    let mut all: std::collections::BTreeSet<String> = world_files(game, server)?.into_iter().map(|f| f.0).collect();
    if let Some(m) = &game.mods {
        all.extend(mods::files(server, m)?);
    }
    all.extend(settings(game).filter(|p| server.exists(p) && !server.is_dir(p)).map(str::to_string));
    Ok(all.into_iter().collect())
}

fn dir_of(n: u64) -> String {
    format!("{n:012}")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Copy the world into `saves/<n>`; returns n and the files copied. The
/// save is complete once `.complete` (its time) is in.
pub fn save(game: &Game, server: &Folder, saves: &Folder, n: u64) -> std::io::Result<(u64, usize)> {
    let files = all_files(game, server)?;
    let dir = dir_of(n);
    for path in &files {
        let bytes = server.read(path)?;
        saves.write(&format!("{dir}/{path}"), &bytes)?;
    }
    saves.write(&format!("{dir}/.complete"), now().to_string().as_bytes())?;
    Ok((n, files.len()))
}

fn numbered(saves: &Folder) -> std::io::Result<Vec<String>> {
    let mut kept: Vec<String> = saves.top()?.into_iter().filter(|d| d.len() == 12 && d.bytes().all(|b| b.is_ascii_digit())).collect();
    kept.sort();
    Ok(kept)
}

/// The last `keep` saves stay here (storage keeps them all), and any
/// unfinished one goes.
pub fn prune(saves: &Folder, keep: usize) -> std::io::Result<()> {
    let mut kept = Vec::new();
    for d in numbered(saves)? {
        if saves.exists(&format!("{d}/.complete")) {
            kept.push(d);
        } else {
            saves.remove(&d)?;
        }
    }
    while kept.len() > keep {
        saves.remove(&kept.remove(0))?;
    }
    Ok(())
}

/// One save kept in the VM.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Backup {
    pub save: u64,
    // when it was made, seconds since 1970 (0: not known)
    pub at: u64,
    pub bytes: u64,
    pub files: usize,
}

/// The complete saves here, oldest first.
pub fn backups(saves: &Folder) -> std::io::Result<Vec<Backup>> {
    let mut out = Vec::new();
    for d in numbered(saves)? {
        let mark = format!("{d}/.complete");
        if !saves.exists(&mark) {
            continue;
        }
        let at = String::from_utf8_lossy(&saves.read(&mark)?).trim().parse().unwrap_or(0);
        let files: Vec<(String, u64)> = saves.files_under(&d)?.into_iter().filter(|(p, _)| *p != mark).collect();
        out.push(Backup { save: d.parse().unwrap_or(0), at, bytes: files.iter().map(|f| f.1).sum(), files: files.len() });
    }
    Ok(out)
}

fn invalid(why: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string())
}

/// Save n as a zip archive written to `out`: its files by their paths in
/// the server's folder.
pub fn archive<W: Write + Seek>(saves: &Folder, n: u64, out: W) -> std::io::Result<u64> {
    let dir = dir_of(n);
    if !saves.exists(&format!("{dir}/.complete")) {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no complete save by that number"));
    }
    let files = saves.files_under(&dir)?;
    if files.iter().map(|f| f.1).sum::<u64>() > ARCHIVE_MAX {
        return Err(invalid("a save too large to take out whole"));
    }
    let mut z = zip::ZipWriter::new(out);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    for (path, _) in files {
        let rel = &path[dir.len() + 1..];
        if rel == ".complete" {
            continue;
        }
        z.start_file(rel, opts).map_err(|e| invalid(&e.to_string()))?;
        let mut f = saves.open_file(&path, false)?;
        std::io::copy(&mut f, &mut z)?;
    }
    let mut out = z.finish().map_err(|e| invalid(&e.to_string()))?;
    out.seek(std::io::SeekFrom::End(0))
}

/// A zip archive put in as save n, each entry's name checked and links left
/// out, the whole capped; a bad archive leaves no save behind.
pub fn put<R: Read + Seek>(saves: &Folder, n: u64, archive: R) -> std::io::Result<usize> {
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
        let mut count = 0;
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
            count += 1;
        }
        saves.write(&format!("{dir}/.complete"), now().to_string().as_bytes())?;
        Ok(count)
    })();
    if written.is_err() {
        let _ = saves.remove(&dir);
    }
    written
}

/// Put save n back: the world folders emptied first, so nothing of the newer
/// world stays mixed in. Mods and settings files come back only where they are
/// missing now: a roll back takes none away and changes none. The server must
/// be stopped.
pub fn restore(game: &Game, server: &Folder, saves: &Folder, n: u64) -> std::io::Result<usize> {
    put_in(game, server, saves, n, false).map(|files| files.len())
}

/// `restore` on a server made anew on another box: the save's settings files
/// take the place of the install's own, and every file put in is read back
/// from the disk. An error unless each is what the save holds
pub fn restore_whole(game: &Game, server: &Folder, saves: &Folder, n: u64) -> std::io::Result<usize> {
    let files = put_in(game, server, saves, n, true)?;
    for rel in &files {
        if server.settled(rel)? != saves.settled(&format!("{}/{rel}", dir_of(n)))? {
            return Err(invalid(&format!("{rel} is not on the disk as it came")));
        }
    }
    Ok(files.len())
}

// the files put in, by their paths in the server's folder
fn put_in(game: &Game, server: &Folder, saves: &Folder, n: u64, anew: bool) -> std::io::Result<Vec<String>> {
    let dir = dir_of(n);
    if !saves.exists(&format!("{dir}/.complete")) {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no complete save by that number"));
    }
    shipped::play(server)?;
    for w in &game.world {
        server.remove(w)?;
    }
    let saved = saves.sub(&dir)?;
    let files = saves.files_under(&dir)?;
    let of_mods = game.mods.as_ref().map(|m| mods::files(&saved, m)).transpose()?.unwrap_or_default();
    let mut put = vec![];
    for (path, _) in files {
        let rel = &path[dir.len() + 1..];
        let world = game.world.iter().any(|w| within(rel, w));
        let beside = of_mods.iter().any(|m| m == rel) || (!anew && !game.world.is_empty() && settings(game).any(|s| s == rel) && server.exists(rel));
        if rel == ".complete" || (beside && !world) {
            continue;
        }
        server.write(rel, &saves.read(&path)?)?;
        put.push(rel.to_string());
    }
    if let Some(m) = &game.mods {
        mods::put_back(server, m, &saved)?;
    }
    Ok(put)
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_games_core::catalogue::bundled;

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
        restore(&game, &there, &saves, 1).unwrap();
        assert_eq!(there.read("server.properties").unwrap(), b"motd=new");
        assert_eq!(restore_whole(&game, &there, &saves, 1).unwrap(), 2);
        assert_eq!(there.read("server.properties").unwrap(), b"motd=theirs");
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
        assert_eq!(restore(&game, &server, &saves, 1).unwrap(), 2);
        assert_eq!(server.read("world/level.dat").unwrap(), b"v1");
        assert!(!server.exists("world/new.dat"));
        assert_eq!(server.read("server.jar").unwrap(), b"the game");
        for n in 3..8 {
            save(&game, &server, &saves, n).unwrap();
        }
        saves.write("000000000009/world/half.dat", b"unfinished").unwrap();
        prune(&saves, KEEP_LOCAL).unwrap();
        assert_eq!(saves.top().unwrap().len(), KEEP_LOCAL);
        assert!(restore(&game, &server, &saves, 1).is_err());
        assert_eq!(backups(&saves).unwrap().iter().map(|b| b.save).collect::<Vec<_>>(), [5, 6, 7]);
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
        let b = &backups(&saves).unwrap()[0];
        assert_eq!((b.save, b.files, b.bytes), (1, 2, 5002));
        assert!(b.at > 1_700_000_000);
        let mut zip = std::io::Cursor::new(Vec::new());
        let total = archive(&saves, 1, &mut zip).unwrap();
        assert_eq!(total as usize, zip.get_ref().len());
        assert!(archive(&saves, 9, std::io::Cursor::new(Vec::new())).is_err());
        zip.set_position(0);
        assert_eq!(put(&saves, 2, &mut zip).unwrap(), 2);
        server.write("world/level.dat", b"v2").unwrap();
        restore(&game, &server, &saves, 2).unwrap();
        assert_eq!(server.read("world/level.dat").unwrap(), b"v1");
        assert_eq!(server.read("world/region/r.0.0.mca").unwrap(), vec![7u8; 5000]);
        // an entry that climbs out leaves no save behind
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        w.start_file("ok.dat", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"x").unwrap();
        w.start_file("../escape", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"x").unwrap();
        let bad = w.finish().unwrap();
        assert!(put(&saves, 3, std::io::Cursor::new(bad.into_inner())).is_err());
        assert!(!saves.exists("000000000003"));
        assert!(!tmp.path().join("escape").exists());
        assert!(put(&saves, 4, std::io::Cursor::new(b"not a zip".to_vec())).is_err());
        assert!(put(&saves, 2, std::io::Cursor::new(Vec::new())).is_err(), "never over a save that is there");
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
        restore(&game, &server, &saves, 1).unwrap();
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
            restore(&game, &server, &saves, 1).unwrap();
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
        restore(&game, &server, &saves, 1).unwrap();
        assert_eq!(server.read("server.properties").unwrap(), b"motd=now");
        server.remove("server.properties").unwrap();
        restore(&game, &server, &saves, 1).unwrap();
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
        crate::ids::add(&server, &ids, "111", "", &[]).unwrap();
        assert_eq!(crate::ids::tell(&server, &ids, &env), Vec::<String>::new());
        save(&game, &server, &saves, 1).unwrap();
        crate::ids::remove(&server, "111").unwrap();
        crate::ids::add(&server, &ids, "222", "", &[]).unwrap();
        crate::ids::tell(&server, &ids, &env);
        restore(&game, &server, &saves, 1).unwrap();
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
}
