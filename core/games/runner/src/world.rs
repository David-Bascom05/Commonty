//! A world's saves (games.md, Worlds): after the game has saved, its world
//! folders are copied out of the server's folder into a numbered save, which
//! the storage side takes from there with history; a save is put back over
//! the server's folder to roll back. Both sides are confined folders.
use crate::confined::Folder;
use commonty_games_core::catalogue::Game;

// what a game the catalogue knows no world folders for keeps out of a save:
// the install, not the world
const NOT_WORLD: &[&str] = &["steamcmd", ".steam", "Steam", ".wine", ".cache", "linux64", "Engine", ".local/share/Steam"];
const KEEP_LOCAL: usize = 3;

pub fn world_files(game: &Game, server: &Folder) -> std::io::Result<Vec<(String, u64)>> {
    if game.world.is_empty() {
        let mut all = Vec::new();
        for (path, size) in whole(server)? {
            if !NOT_WORLD.iter().any(|n| path == *n || path.starts_with(&format!("{n}/"))) && !path.starts_with(".commonty") {
                all.push((path, size));
            }
        }
        return Ok(all);
    }
    let mut out = Vec::new();
    for w in &game.world {
        out.extend(server.files_under(w)?);
    }
    Ok(out)
}

fn whole(server: &Folder) -> std::io::Result<Vec<(String, u64)>> {
    // the top level by name, each folder walked by files_under
    let mut out = Vec::new();
    for name in server.top()? {
        if server.is_dir(&name) {
            out.extend(server.files_under(&name)?);
        } else {
            out.push((name.clone(), server.read(&name)?.len() as u64));
        }
    }
    Ok(out)
}

/// Copy the world into `saves/<n>`; returns n and the files copied. Keeps
/// the last few here; storage keeps them all.
pub fn save(game: &Game, server: &Folder, saves: &Folder, n: u64) -> std::io::Result<(u64, usize)> {
    let files = world_files(game, server)?;
    let dir = format!("{n:012}");
    for (path, _) in &files {
        let bytes = server.read(path)?;
        saves.write(&format!("{dir}/{path}"), &bytes)?;
    }
    saves.write(&format!("{dir}/.complete"), b"")?;
    let mut kept: Vec<String> = saves.top()?.into_iter().filter(|d| d.len() == 12 && d.bytes().all(|b| b.is_ascii_digit())).collect();
    kept.sort();
    while kept.len() > KEEP_LOCAL {
        saves.remove(&kept.remove(0))?;
    }
    Ok((n, files.len()))
}

/// Put save n back: the world folders emptied first, so nothing of the newer
/// world stays mixed in. The server must be stopped.
pub fn restore(game: &Game, server: &Folder, saves: &Folder, n: u64) -> std::io::Result<usize> {
    let dir = format!("{n:012}");
    if !saves.exists(&format!("{dir}/.complete")) {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no complete save by that number"));
    }
    for w in &game.world {
        server.remove(w)?;
    }
    let files = saves.files_under(&dir)?;
    let mut count = 0;
    for (path, _) in files {
        let rel = &path[dir.len() + 1..];
        if rel == ".complete" {
            continue;
        }
        server.write(rel, &saves.read(&path)?)?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_games_core::catalogue::bundled;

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
        assert_eq!(saves.top().unwrap().len(), KEEP_LOCAL);
        assert!(restore(&game, &server, &saves, 1).is_err());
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
