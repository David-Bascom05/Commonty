//! A world put in the place of another (games.md, Worlds): nothing here is
//! emptied. What the old world takes the place of is moved aside on the same
//! disk, and goes only once the game has started with the old one. Anything
//! that fails before that, a power cut too, moves it back.
use crate::confined::Folder;
use crate::{ids, mods, packs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const JOURNAL: &str = ".commonty/roll-back.json";
const ASIDE: &str = ".commonty/world-before";
// what the runner itself keeps about the mods
const RECORDS: &[&str] = &[mods::RECORD, ids::RECORD, packs::RECORD];

/// An exchange not yet settled
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Open {
    /// the save that is put in
    pub save: u64,
    /// every file of it is in and was read back: the game may run
    pub whole: bool,
    /// moved aside: from where, to where
    pub moved: Vec<(String, String)>,
    /// where nothing was before
    pub new: Vec<String>,
    /// mods that come back with it, which were not here
    pub mods: Vec<String>,
    /// lists of the mods, copied aside: they are only added to
    lists: Vec<String>,
    /// the runner's records of the mods as the exchange left them: changed
    /// since, the mods are a person's again and stay
    left: Vec<Vec<u8>>,
}

fn aside(path: &str) -> String {
    format!("{ASIDE}/{path}")
}

fn records(server: &Folder) -> std::io::Result<Vec<Vec<u8>>> {
    RECORDS.iter().map(|r| server.read(r)).collect()
}

pub fn open(server: &Folder) -> std::io::Result<Option<Open>> {
    let bytes = server.read(JOURNAL)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&bytes)?))
}

fn note(server: &Folder, o: &Open) -> std::io::Result<()> {
    server.write(JOURNAL, &serde_json::to_vec(o)?)?;
    server.sync()
}

/// What is to happen: `folders` make way as they are, each to the name kept
/// for it in `beside` if it is to stay for good; `files` are what comes in
/// outside them, `of_mods` the mods' files that come back, `list` the game's
/// own list of its mods
pub struct Plan<'a> {
    pub save: u64,
    pub folders: &'a [String],
    pub beside: &'a [(String, String)],
    pub files: &'a [String],
    pub of_mods: &'a [String],
    pub list: Option<&'a str>,
}

/// Noted first, then moved aside. One not settled before is undone first
pub fn begin(server: &Folder, p: Plan) -> std::io::Result<Open> {
    undo(server)?;
    server.remove(ASIDE)?;
    let mut o = Open { save: p.save, ..Open::default() };
    let paths: BTreeSet<&String> = p.folders.iter().chain(p.files).collect();
    for path in paths {
        if !server.exists(path) {
            o.new.push(path.clone());
        } else if !p.folders.contains(path) && server.is_dir(path) {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{path} is a folder here and a file in the backup")));
        } else {
            let to = p.beside.iter().find(|b| b.0 == *path).map_or_else(|| aside(path), |b| b.1.clone());
            o.moved.push((path.clone(), to));
        }
    }
    o.mods = p.of_mods.iter().filter(|f| !server.exists(f)).cloned().collect();
    for l in RECORDS.iter().copied().chain(p.list) {
        // one that is itself moved comes back with that
        if o.moved.iter().any(|(m, _)| m == l) || o.new.iter().any(|n| n == l) {
            continue;
        }
        if server.exists(l) {
            // whole before the journal names it
            server.copy_to(l, server, &aside(l))?;
            o.lists.push(l.to_string());
        } else if !o.mods.iter().any(|m| m == l) {
            o.mods.push(l.to_string());
        }
    }
    // the copies are on the disk before the journal names them
    server.sync()?;
    note(server, &o)?;
    for (from, to) in &o.moved {
        server.rename(from, to)?;
    }
    Ok(o)
}

/// Every file is in and was read back
pub fn whole(server: &Folder, o: &mut Open) -> std::io::Result<()> {
    // the files and their names, before the journal says so
    server.sync()?;
    o.left = records(server)?;
    o.whole = true;
    note(server, o)
}

/// The game has started with it: what was moved aside goes
pub fn settle(server: &Folder) -> std::io::Result<()> {
    server.remove(JOURNAL)?;
    server.sync()?;
    // without the journal it is in nobody's way: the next exchange clears it
    let _ = server.remove(ASIDE);
    Ok(())
}

/// What was moved aside is moved back. True if there was an exchange open.
/// Cut off itself, it starts over
pub fn undo(server: &Folder) -> std::io::Result<bool> {
    let Some(mut o) = open(server)? else { return Ok(false) };
    if o.whole {
        if records(server)? != o.left {
            o.mods.clear();
            o.lists.clear();
        }
        // from here on no game starts before the undoing is done
        o.whole = false;
        note(server, &o)?;
    }
    for path in &o.new {
        server.remove(path)?;
    }
    for (from, to) in &o.moved {
        // else back already, or never moved
        if server.exists(to) {
            server.remove(from)?;
            server.rename(to, from)?;
        }
    }
    for m in &o.mods {
        server.remove(m)?;
    }
    for l in &o.lists {
        server.copy_to(&aside(l), server, l)?;
    }
    server.sync()?;
    settle(server)?;
    Ok(true)
}

/// One cut off before every file was in, undone; one that is whole stays, for
/// the game to start with. True if there was one to undo
pub fn half_undone(server: &Folder) -> std::io::Result<bool> {
    if open(server)?.is_some_and(|o| !o.whole) { undo(server) } else { Ok(false) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::confined::CUT;
    use crate::world;
    use commonty_games_core::catalogue::bundled;
    use std::collections::BTreeMap;

    type Tree = BTreeMap<String, Vec<u8>>;

    // every file there is, without the exchange's own
    fn tree(f: &Folder) -> Tree {
        let of = |d: String| if f.is_dir(&d) { f.files_under(&d).unwrap().into_iter().map(|x| x.0).collect() } else { vec![d] };
        let all = f.top().unwrap().into_iter().flat_map(of).filter(|p| p != JOURNAL && !p.starts_with(ASIDE));
        all.map(|p| (p.clone(), f.read(&p).unwrap())).collect()
    }

    // cut off after every change of the disk, and its undoing after every one
    // of its own: the server has the world from before or, once the journal
    // says so, the old one, never a mixture and never none
    fn cut_everywhere(id: &str, old: &[(&str, &str)], now: &[(&str, &str)], gone: &[&str], after: &[(&str, Option<&str>)]) {
        let game = bundled().game(id).unwrap().clone();
        let (mut cut, mut halves, mut wholes) = (0, 0, 0);
        loop {
            let tmp = tempfile::tempdir().unwrap();
            let at = tmp.path().join("server");
            let server = Folder::open(&at).unwrap();
            let saves = Folder::open(&tmp.path().join("saves")).unwrap();
            for (p, b) in old {
                server.write(p, b.as_bytes()).unwrap();
            }
            world::save(&game, &server, &saves, 1).unwrap();
            for p in gone {
                server.remove(p).unwrap();
            }
            for (p, b) in now {
                server.write(p, b.as_bytes()).unwrap();
            }
            let before = tree(&server);
            assert_eq!(world::keep_present(&game, &server, &saves, 1, 2).unwrap(), Some(2));
            let kept = tree(&saves);
            CUT.set(Some(cut));
            let done = world::put_in(&game, &Default::default(), &server, &saves, 1, false).is_ok();
            CUT.set(None);
            // the next start
            let server = Folder::open(&at).unwrap();
            if done {
                assert!(open(&server).unwrap().unwrap().whole);
            }
            // and that cut off too, at a step that differs from time to time
            CUT.set(Some(cut % 7));
            let _ = half_undone(&server);
            CUT.set(None);
            half_undone(&server).unwrap();
            if open(&server).unwrap().is_none() {
                assert_eq!(tree(&server), before, "{id}, cut after {cut}");
                halves += 1;
            } else {
                wholes += 1;
                for (p, b) in after {
                    assert_eq!(server.exists(p).then(|| server.read(p).unwrap()), b.map(|b| b.as_bytes().to_vec()), "{id} {p}");
                }
                // the game does not start with it: each way of cutting that off
                for c in 0.. {
                    let again = Folder::open(&tmp.path().join(format!("again-{c}"))).unwrap();
                    for (p, b) in every(&server) {
                        again.write(&p, &b).unwrap();
                    }
                    CUT.set(Some(c));
                    let undone = undo(&again).is_ok();
                    CUT.set(None);
                    if open(&again).unwrap().is_some() {
                        undo(&again).unwrap();
                    }
                    assert_eq!(tree(&again), before, "{id}, undoing cut after {c}");
                    if undone {
                        break;
                    }
                }
                // and it starts: only the old world stays
                settle(&server).unwrap();
                assert!(!server.exists(ASIDE) && !undo(&server).unwrap());
            }
            assert_eq!(tree(&saves), kept, "no save goes meanwhile");
            if done {
                break;
            }
            cut += 1;
            assert!(cut < 200, "{id} never comes to its end");
        }
        assert!(halves > 3 && wholes > 0, "{id}: {halves} {wholes}");
    }

    fn every(f: &Folder) -> Tree {
        let of = |d: String| if f.is_dir(&d) { f.files_under(&d).unwrap().into_iter().map(|x| x.0).collect() } else { vec![d] };
        f.top().unwrap().into_iter().flat_map(of).map(|p| (p.clone(), f.read(&p).unwrap())).collect()
    }

    #[test]
    fn cut_off_after_every_step_the_world_is_whole() {
        const D: &str = "DoNotStarveTogether/config/server";
        let d = |p: &str| format!("{D}/{p}");
        let (one, two, bans, caves, ini) = (d("Master/save/session/AB/0000000001"), d("Master/save/session/AB/0000000002"), d("blocklist.txt"), d("Caves/save/session/CD/0000000002"), d("cluster.ini"));
        cut_everywhere(
            "don-t-starve-together",
            &[(&one, "day 1"), (&bans, "a"), (&ini, "x")],
            &[(&two, "day 2"), (&caves, "caves"), (&bans, "a b"), (&ini, "y")],
            &[],
            &[(&one, Some("day 1")), (&two, None), (&caves, None), (&bans, Some("a b")), (&ini, Some("y"))],
        );
        // no folder named in the catalogue, and yet no newer save stays
        for id in ["stationeers", "stationeers-bepinex"] {
            cut_everywhere(id, &[("saves/a/world.xml", "1"), ("saves/a/Backup/world(1).xml", "0"), ("setting.xml", "x")], &[("saves/a/world.xml", "2"), ("saves/a/Backup/world(2).xml", "1"), ("later.txt", "2")], &[], &[("saves/a/world.xml", Some("1")), ("saves/a/Backup/world(2).xml", None), ("setting.xml", Some("x")), ("later.txt", Some("2"))]);
        }
        cut_everywhere("foundry", &[("serverfiles/save/My/1", "1")], &[("serverfiles/save/My/2", "2")], &["serverfiles/save/My/1"], &[("serverfiles/save/My/1", Some("1")), ("serverfiles/save/My/2", None)]);
        // V Rising numbers its saves
        cut_everywhere(
            "v-rising",
            &[("save-data/Saves/v4/world1/AutoSave_1.save", "1")],
            &[("save-data/Saves/v4/world1/AutoSave_2.save", "2")],
            &["save-data/Saves/v4/world1/AutoSave_1.save"],
            &[("save-data/Saves/v4/world1/AutoSave_1.save", Some("1")), ("save-data/Saves/v4/world1/AutoSave_2.save", None)],
        );
        // three folders, of which one is new and one goes
        cut_everywhere(
            "minecraft",
            &[("world/level.dat", "1"), ("world_nether/a", "1")],
            &[("world/level.dat", "2"), ("world_the_end/b", "2")],
            &["world_nether"],
            &[("world/level.dat", Some("1")), ("world_nether/a", Some("1")), ("world_the_end/b", None)],
        );
        // no folder named: what the save has takes its place, the rest stays
        cut_everywhere("vintage-story", &[("data/Saves/a.vcdbs", "1"), ("gone.txt", "1")], &[("data/Saves/a.vcdbs", "2"), ("later.txt", "2")], &["gone.txt"], &[("data/Saves/a.vcdbs", Some("1")), ("gone.txt", Some("1")), ("later.txt", Some("2"))]);
    }

    // a mod taken out since comes back with the old world, and goes again with
    // it, but not once a person has changed the mods in between
    #[test]
    fn mods_that_came_back_go_again_unless_changed_since() {
        let mut game = bundled().game("minecraft").unwrap().clone();
        game.mods = bundled().game("satisfactory").unwrap().mods.clone();
        let m = game.mods.clone().unwrap();
        for changed in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let server = Folder::open(&tmp.path().join("server")).unwrap();
            let saves = Folder::open(&tmp.path().join("saves")).unwrap();
            let file = format!("{}/Good/Good.uplugin", m.folder);
            server.write("world/level.dat", b"1").unwrap();
            server.write(&file, b"{}").unwrap();
            world::save(&game, &server, &saves, 1).unwrap();
            server.remove(&format!("{}/Good", m.folder)).unwrap();
            server.write("world/level.dat", b"2").unwrap();
            world::put_in(&game, &Default::default(), &server, &saves, 1, false).unwrap();
            assert!(server.exists(&file));
            if changed {
                server.write(mods::RECORD, b"[\"Good\"]").unwrap();
            }
            assert!(undo(&server).unwrap());
            assert_eq!(server.read("world/level.dat").unwrap(), b"2");
            assert_eq!(server.exists(&file), changed);
        }
    }
}
