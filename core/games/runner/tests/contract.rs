//! What commonty-games-runner promises the box and the game's VM: nothing it
//! writes leaves the server's folder, by a path, a link or an archive; a
//! world saved comes back whole; names and text never break a game command;
//! RCON stays on loopback; every control line gets one answer, with its id.
use commonty_games_core::catalogue::{bundled, ModSource, Mods};
use commonty_games_runner::confined::Folder;
use commonty_games_runner::game::Layout;
use commonty_games_runner::rcon::{self, Rcon};
use commonty_games_runner::serve::Runner;
use commonty_games_runner::{files, mods, players, world};
use std::io::{Cursor, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::time::Duration;

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in entries {
        w.start_file(*name, opts).unwrap();
        w.write_all(bytes).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn plugins() -> Mods {
    Mods { source: ModSource::Thunderstore, found: None, folder: "BepInEx/plugins".into(), loader: None, community: Some("valheim".into()), build: None, players: Default::default(), kind: Default::default(), ext: vec![], list: None, tell: vec![], ids: None }
}

#[test]
fn paths_outside_the_folder_are_refused_and_nothing_lands_outside() {
    let tmp = tempfile::tempdir().unwrap();
    let f = Folder::open(&tmp.path().join("server")).unwrap();
    for bad in ["../x", "/tmp/x", "a/../../x", "", "a//b", "a\\..\\x"] {
        assert!(f.write(bad, b"x").is_err(), "{bad:?}");
        assert!(f.read(bad).is_err(), "{bad:?}");
        assert!(f.remove(bad).is_err(), "{bad:?}");
    }
    assert!(f.rename("ok", "../out").is_err());
    let names: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, ["server"]);
}

#[test]
fn a_link_planted_in_the_folder_is_never_read_or_written_through() {
    let tmp = tempfile::tempdir().unwrap();
    let server = tmp.path().join("server");
    std::fs::create_dir_all(&server).unwrap();
    let secret = tmp.path().join("secret");
    std::fs::write(&secret, "kept").unwrap();
    std::os::unix::fs::symlink(&secret, server.join("ops.json")).unwrap();
    let f = Folder::open(&server).unwrap();
    assert!(f.read("ops.json").is_err());
    assert!(f.write("ops.json", b"[]").is_err());
    assert!(f.open_file("ops.json", true).is_err());
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "kept");
}

#[test]
fn a_world_restored_is_the_save_and_nothing_newer() {
    let tmp = tempfile::tempdir().unwrap();
    let server = Folder::open(&tmp.path().join("server")).unwrap();
    let saves = Folder::open(&tmp.path().join("saves")).unwrap();
    let game = bundled().game("minecraft").unwrap().clone();
    let dir = game.world[0].clone();
    server.write(&format!("{dir}/level.dat"), b"old").unwrap();
    world::save(&game, &server, &saves, 1).unwrap();
    server.write(&format!("{dir}/level.dat"), b"new").unwrap();
    server.write(&format!("{dir}/later.dat"), b"x").unwrap();
    // out as an archive and in again under another number, as the box moves saves
    let mut zip = Cursor::new(Vec::new());
    world::archive(&game, &saves, 1, &mut zip).unwrap();
    zip.set_position(0);
    world::put(&game, &saves, 2, zip).unwrap();
    world::restore(&game, &Default::default(), &server, &saves, 2).unwrap();
    assert_eq!(server.read(&format!("{dir}/level.dat")).unwrap(), b"old");
    assert!(!server.exists(&format!("{dir}/later.dat")));
}

#[test]
fn a_hostile_world_archive_leaves_no_save() {
    let game = bundled().game("minecraft").unwrap().clone();
    let tmp = tempfile::tempdir().unwrap();
    let saves = Folder::open(&tmp.path().join("saves")).unwrap();
    for (n, bad) in [zip_of(&[("world/a", b"x"), ("../../etc/cron.d/x", b"x")]), zip_of(&[("/abs", b"x")]), b"PK\x03\x04 truncated".to_vec()].into_iter().enumerate() {
        assert!(world::put(&game, &saves, n as u64 + 1, Cursor::new(bad)).is_err());
    }
    assert!(world::backups(&game, &saves).unwrap().is_empty());
    assert!(saves.top().unwrap().is_empty());
}

#[test]
fn a_mod_archive_climbing_out_writes_nothing_and_odd_names_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let f = Folder::open(&tmp.path().join("server")).unwrap();
    let m = plugins();
    let bad = zip_of(&[("Good/a.dll", b"x"), ("../../../evil.dll", b"x")]);
    assert!(mods::install(&f, &m, "Pack.zip", &bad).is_err());
    assert!(mods::list(&f, &m).unwrap().is_empty());
    for name in ["../x.dll", ".hidden", "a/b.dll", ""] {
        assert!(mods::install(&f, &m, name, b"MZ").is_err(), "{name:?}");
    }
    let ok = mods::install(&f, &m, "Pack.zip", &zip_of(&[("a.dll", b"x")])).unwrap();
    assert_eq!((ok.installed[0].name.as_str(), ok.installed[0].on), ("Pack", true));
    mods::switch(&f, &m, "Pack", false).unwrap();
    assert_eq!(mods::list(&f, &m).unwrap(), [mods::Installed { name: "Pack".into(), on: false, version: None, title: None, parts: vec![] }]);
}

#[test]
fn player_names_and_chat_text_never_break_a_game_command() {
    assert_eq!(players::fill("kick {name}", Some("sam_01"), None).as_deref(), Some("kick sam_01"));
    for bad in ["sam\nop eve", "a\"b", "sam;stop", " sam", "", "x".repeat(33).as_str()] {
        assert_eq!(players::fill("kick {name}", Some(bad), None), None, "{bad:?}");
    }
    assert_eq!(players::fill("say {text}", None, Some("hi\nstop")), None);
    assert_eq!(players::fill("kick {name}", None, None), None);
}

#[test]
fn a_list_answer_reads_as_player_names() {
    let game = bundled().game("minecraft").unwrap().clone();
    assert_eq!(players::parse(&game, "There are 2 of a max of 20 players online: sam, ana").unwrap(), ["sam", "ana"]);
    assert_eq!(players::parse(&game, "There are 0 of a max of 20 players online:").unwrap(), Vec::<String>::new());
    assert_eq!(players::parse(&game, "Unknown command"), None);
}

#[test]
fn rcon_stays_on_loopback_and_a_hostile_answer_is_refused() {
    let remote: SocketAddr = "198.51.100.7:25575".parse().unwrap();
    assert!(matches!(Rcon::connect(remote, "pw", Duration::from_secs(1)), Err(rcon::Error::Protocol(_))));
    // a game that answers the sign-in with a packet bigger than the protocol has
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let t = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut n = [0u8; 4];
        s.read_exact(&mut n).unwrap();
        let mut rest = vec![0u8; i32::from_le_bytes(n) as usize];
        s.read_exact(&mut rest).unwrap();
        s.write_all(&i32::MAX.to_le_bytes()).unwrap();
    });
    assert!(matches!(Rcon::connect(addr, "pw", Duration::from_secs(2)), Err(rcon::Error::Protocol(_))));
    t.join().unwrap();
}

#[test]
fn config_values_go_in_as_data_keeping_the_files_types() {
    let set = |k: &str, v: &str| vec![(k.to_string(), v.to_string())];
    let out = files::json(r#"{"port": 1, "pvp": false, "name": "a"}"#, &[set("port", "2456"), set("pvp", "1"), set("name", "x\", \"admin\": true")].concat()).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((v["port"].as_i64(), v["pvp"].as_bool()), (Some(2456), Some(true)));
    assert_eq!(v["name"], "x\", \"admin\": true");
    assert!(v.get("admin").is_none());
    assert!(files::json("{not json", &set("a", "1")).is_err());
    assert_eq!(files::properties("motd=a\n", &set("motd", "b=c")), "motd=b=c\n");
}

#[test]
fn every_control_line_gets_one_answer_carrying_its_id() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = Layout { state: tmp.path().join("state"), server: tmp.path().join("server"), wrap: vec![], xvfb: None };
    let r = Runner::new(layout, None);
    let mut out = Vec::new();
    r.serve_lines(&b"{\"do\":\"status\",\"id\":3}\n{\"do\":\"stop\",\"id\":4}\n{\"do\":\"rm -rf\",\"id\":5}\nnot json\n"[..], &mut out);
    let answers: Vec<serde_json::Value> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(answers.len(), 4);
    assert_eq!(answers[0]["id"], 3);
    assert_eq!(answers[0]["ok"]["spec"], false);
    // before a spec nothing but status is done, and nothing is installed
    assert_eq!(answers[1]["id"], 4);
    assert!(answers[1]["error"].is_string());
    assert!(answers[2]["error"].is_string() && answers[3]["error"].is_string());
    assert!(!tmp.path().join("server").exists());
}
