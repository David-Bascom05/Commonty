use super::*;
use commonty_games_core::catalogue::{bundled, Site};

fn folder() -> (tempfile::TempDir, Folder) {
    let tmp = tempfile::tempdir().unwrap();
    let f = Folder::open(tmp.path()).unwrap();
    (tmp, f)
}

fn of(game: &str) -> &'static ModIds {
    static ALL: std::sync::OnceLock<commonty_games_core::catalogue::Catalogue> = std::sync::OnceLock::new();
    ALL.get_or_init(bundled).game(game).unwrap().mods.as_ref().unwrap().ids.as_ref().unwrap()
}

fn env() -> Env {
    [("SERVER_NAME", "Muldraugh"), ("SRV_ID", "Unturned"), ("WORLD_NAME", "World"), ("GALAXY_NAME", "Avorion")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn put(f: &Folder, game: &str, id: &str) {
    add(f, of(game), id, &format!("Mod {id}"), &[]).unwrap();
}

fn text(f: &Folder, p: &str) -> String {
    String::from_utf8(f.read(p).unwrap()).unwrap()
}

fn told(f: &Folder, game: &str) {
    assert_eq!(tell(f, of(game), &env()), Vec::<String>::new());
}

/// Each game's files, with something of the person's own in them: ours go in
/// beside it, a second start changes nothing, and with ours removed the file
/// says what it said before
#[test]
fn a_games_files_keep_what_is_the_persons_own() {
    let lua = "return {\n  [\"workshop-111\"] = { enabled = true, configuration_options = { a = 1 } },\n}\n";
    let sbc = "<?xml version=\"1.0\"?>\n<MyObjectBuilder_WorldConfiguration>\n  <Mods>\n    <ModItem FriendlyName=\"Own\">\n      <Name>111.sbm</Name>\n      <PublishedFileId>111</PublishedFileId>\n    </ModItem>\n  </Mods>\n</MyObjectBuilder_WorldConfiguration>\n";
    type Files<'a> = &'a [(&'a str, &'a str, &'a str)];
    let cases: &[(&str, Files)] = &[
        ("don-t-starve-together", &[
            ("mods/dedicated_server_mods_setup.lua", "--ServerModSetup(\"222\")\nServerModSetup(\"111\")\n", "ServerModSetup(\"111\")\nServerModSetup(\"222\")\n"),
            ("DoNotStarveTogether/config/server/Master/modoverrides.lua", lua, "return {\n  [\"workshop-222\"] = { enabled = true },\n  [\"workshop-111\"]"),
            ("DoNotStarveTogether/config/server/Caves/modoverrides.lua", lua, "return {\n  [\"workshop-222\"] = { enabled = true },\n  [\"workshop-111\"]"),
        ]),
        ("quake-live", &[("baseq3/workshop.txt", "# mine\n111\n", "111\n222\n")]),
        ("avorion", &[("galaxy/Avorion/modconfig.lua", "forceEnabling = false\nmods = {\n  {workshopid = \"111\"},\n}\nallowed = {\n}\n", "mods = {\n  {workshopid = \"222\"},\n  {workshopid = \"111\"},\n}\nallowed")]),
        ("pavlov-vr", &[("Pavlov/Saved/Config/LinuxServer/Game.ini", "[/Script/Pavlov.DedicatedServer]\nbEnabled=true\nAdditionalMods=UGC111\n", "[/Script/Pavlov.DedicatedServer]\nAdditionalMods=UGC222\nbEnabled=true\nAdditionalMods=UGC111\n")]),
        ("mordhau", &[("Mordhau/Saved/Config/WindowsServer/Game.ini", "[/Script/Mordhau.MordhauGameSession]\r\nMods=111\r\nServerName=Own\r\n", "Session]\r\nMods=222\r\nMods=111\r\nServerName=Own")]),
        ("space-engineers", &[("config/Saves/World/Sandbox_config.sbc", sbc, "<PublishedFileId>222</PublishedFileId>")]),
    ];
    for (game, files) in cases {
        let (_t, f) = folder();
        for (p, before, _) in *files {
            f.write(p, before.as_bytes()).unwrap();
        }
        // the person's own is not written twice, nor taken out with ours
        put(&f, game, "111");
        put(&f, game, "222");
        told(&f, game);
        let once: Vec<String> = files.iter().map(|(p, _, _)| text(&f, p)).collect();
        for ((p, _, has), now) in files.iter().zip(&once) {
            assert!(now.contains(has), "{p}: {now}");
            assert_eq!(now.lines().filter(|l| !is_note(l) && l.contains("111") && !l.contains(".sbm")).count(), 1, "{p}: {now}");
        }
        told(&f, game);
        assert_eq!(files.iter().map(|(p, _, _)| text(&f, p)).collect::<Vec<_>>(), once, "{game}: the same at each start");
        remove(&f, "111").unwrap();
        remove(&f, "222").unwrap();
        told(&f, game);
        for (p, before, _) in *files {
            assert_eq!(text(&f, p), *before, "{p}");
        }
    }
}

#[test]
fn a_section_an_ini_file_lacks_is_added() {
    let (_t, f) = folder();
    let p = "Mordhau/Saved/Config/WindowsServer/Game.ini";
    f.write(p, b"[Other]\na=1").unwrap();
    put(&f, "mordhau", "222");
    told(&f, "mordhau");
    told(&f, "mordhau");
    assert_eq!(text(&f, p), "[Other]\na=1\n[/Script/Mordhau.MordhauGameSession]\nMods=222\n");
}

#[test]
fn json_lists_take_numbers_or_objects() {
    let (_t, f) = folder();
    let p = "Servers/Unturned/WorkshopDownloadConfig.json";
    // no file yet: one is made, and the game fills in the rest
    put(&f, "unturned", "222");
    told(&f, "unturned");
    assert_eq!(serde_json::from_str::<Value>(&text(&f, p)).unwrap(), json!({ "File_IDs": [222] }));
    f.write(p, br#"{"File_IDs":[111,222],"Max_Query_Retries":2}"#).unwrap();
    switch(&f, of("unturned"), "222", false).unwrap();
    told(&f, "unturned");
    assert_eq!(serde_json::from_str::<Value>(&text(&f, p)).unwrap(), json!({ "File_IDs": [111], "Max_Query_Retries": 2 }));

    let (_t, f) = folder();
    let a = "5965550F24A0C152";
    add(&f, of("arma-reforger"), a, "Where Am I", &[]).unwrap();
    // its config comes with the install
    assert!(tell(&f, of("arma-reforger"), &env())[0].contains("not made it yet"));
    assert!(!f.exists("config.json"));
    f.write("config.json", br#"{"game":{"name":"x","mods":[{"modId":"591AF5BDA9F7CE8B","name":"Own","version":"1"}]}}"#).unwrap();
    told(&f, "arma-reforger");
    let v: Value = serde_json::from_str(&text(&f, "config.json")).unwrap();
    assert_eq!(v["game"]["mods"], json!([{"modId":"591AF5BDA9F7CE8B","name":"Own","version":"1"}, {"modId": a, "name": "Where Am I"}]));
    // one that is no JSON is not touched
    f.write("config.json", b"{ broken").unwrap();
    assert!(tell(&f, of("arma-reforger"), &env())[0].contains("left as it is"));
    assert_eq!(text(&f, "config.json"), "{ broken");
}

#[test]
fn project_zomboid_hears_the_items_and_the_names_in_them() {
    let (_t, f) = folder();
    let g = "project-zomboid";
    let ini = ".cache/Server/Muldraugh.ini";
    add(&f, of(g), "222", "Two in one", &["Said".into(), "bad;name".into()]).unwrap();
    // the version not known: the item is fetched, its names wait
    assert!(tell(&f, of(g), &env())[0].contains("not known yet"));
    assert_eq!(text(&f, ini), "WorkshopItems=222\n");
    f.write(".cache/server-console.txt", b"java.version=17.0.1\nLOG  : General > version=42.13.1 demo=false\n").unwrap();
    f.write(ini, b"PVP=true\r\nMods=\\Mine\r\nWorkshopItems=111;222\r\nMap=Muldraugh, KY\r\n").unwrap();
    told(&f, g);
    assert_eq!(text(&f, ini), "PVP=true\r\nMods=\\Mine;\\Said\r\nWorkshopItems=111;222\r\nMap=Muldraugh, KY\r\n");
    // fetched, it says its names itself; each is switched on its own
    for (n, id) in [("A/42", "Alpha"), ("A/common", "Alpha"), ("B", "Beta")] {
        f.write(&format!("steamapps/workshop/content/108600/222/mods/{n}/mod.info"), format!("name=x\r\nid={id}\r\n").as_bytes()).unwrap();
    }
    assert_eq!(list(&f, of(g)).unwrap()[0].parts.iter().map(|p| (p.name.as_str(), p.on)).collect::<Vec<_>>(), [("Alpha", true), ("Beta", true)]);
    switch(&f, of(g), "222/Beta", false).unwrap();
    assert!(switch(&f, of(g), "222/Gamma", false).is_err());
    told(&f, g);
    assert!(text(&f, ini).contains("Mods=\\Mine;\\Alpha\r\n"));
    // the version before has no backslash
    f.write(".cache/server-console.txt", b"versionNumber=41.78 demo=false\n").unwrap();
    told(&f, g);
    assert!(text(&f, ini).contains("Mods=\\Mine;Alpha\r\n"));
    remove(&f, "222").unwrap();
    told(&f, g);
    assert_eq!(text(&f, ini), "PVP=true\r\nMods=\\Mine\r\nWorkshopItems=111\r\nMap=Muldraugh, KY\r\n");
}

#[test]
fn a_variable_has_the_persons_own_first_and_ours_in_order() {
    let (_t, f) = folder();
    let m = of("ark-survival-ascended");
    for id in ["1", "2", "3"] {
        put(&f, "ark-survival-ascended", id);
    }
    order(&f, m, &["3".into(), "1".into(), "2".into()]).unwrap();
    switch(&f, m, "1", false).unwrap();
    let mut e: Env = [("MOD_IDS".to_string(), "9, 2".to_string())].into();
    variables(&f, m, &mut e);
    assert_eq!(e["MOD_IDS"], "9,2,3");
    assert!(order(&f, of("unturned"), &[]).is_err());
}

#[test]
fn what_the_install_fetches_runs_it_again() {
    let (_t, f) = folder();
    let m = of("squad");
    assert!(!refetch(&f, m).unwrap());
    put(&f, "squad", "222");
    f.write("SquadGame/Plugins/Mods/222/a.pak", b"old").unwrap();
    f.write("SquadGame/Plugins/Mods/111/a.pak", b"own").unwrap();
    assert!(refetch(&f, m).unwrap());
    // not fetched after all: again at the next start
    assert!(refetch(&f, m).unwrap());
    fetched(&f, m).unwrap();
    assert!(!refetch(&f, m).unwrap());
    f.write("SquadGame/Plugins/Mods/222/a.pak", b"new").unwrap();
    remove(&f, "222").unwrap();
    assert!(refetch(&f, m).unwrap());
    assert!(!f.exists("SquadGame/Plugins/Mods/222") && f.exists("SquadGame/Plugins/Mods/111/a.pak"));
}

#[test]
fn an_id_is_only_an_id() {
    for (site, id) in [(Site::Steam, "$(id)"), (Site::Steam, ""), (Site::Steam, "12;3"), (Site::ModIo, "../1"), (Site::Reforger, "5965550f24a0c152"), (Site::Reforger, "123"), (Site::Steam, "012")] {
        assert!(!site.is_id(id), "{id}");
    }
    let (_t, f) = folder();
    let m = of("unturned");
    assert!(add(&f, m, "1 2", "", &[]).is_err());
    add(&f, m, "12", "a\nb", &[]).unwrap();
    assert!(add(&f, m, "12", "", &[]).unwrap_err().to_string().contains("already in"));
    assert_eq!(list(&f, m).unwrap()[0].title.as_deref(), Some("ab"));
    // a list that can't be read is not taken for an empty one
    f.write(RECORD, b"{").unwrap();
    assert!(add(&f, m, "13", "", &[]).is_err());
    assert_eq!(text(&f, RECORD), "{");
}

/// Mods that lie in the game's folder, named in its files beside the person's
/// own: twice the same, a longer name is another mod, and off is taken out
#[test]
fn a_folders_mods_are_named_in_the_games_files() {
    let all = bundled();
    let of = |g: &str| all.game(g).unwrap().mods.as_ref().unwrap().tell.clone();
    let env: Env = [("CONFIG_PATH", "server_config.cfg"), ("WORLD_NAME", "world")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let on = ["mobs".to_string(), "stairs".to_string()];
    let world = ".minetest/worlds/world/world.mt";
    let cases = [
        ("minetest", world, "gameid = x\nload_mod_mobs_redo = true\n", "gameid = x\nload_mod_mobs_redo = true\nload_mod_mobs = true\nload_mod_stairs = true\n"),
        ("wreckfest", "server_config.cfg", "#mods=example,my_mod\nmods=own\nlog=log.txt\n", "#mods=example,my_mod\nmods=own,mobs,stairs\nlog=log.txt\n"),
    ];
    for (game, file, before, after) in cases {
        let (_t, f) = folder();
        f.write(file, before.as_bytes()).unwrap();
        for _ in 0..2 {
            assert_eq!(tell_names(&f, &of(game), &on, &env), Vec::<String>::new());
            assert_eq!(text(&f, file), after, "{game}");
        }
        assert_eq!(tell_names(&f, &of(game), &[], &env), Vec::<String>::new());
        assert_eq!(text(&f, file), before, "{game}");
        assert!(tell_names(&f, &of(game), &["a,b".into()], &env)[0].starts_with("a,b: "));
        assert_eq!(text(&f, file), before, "{game}");
    }
    let (_t, f) = folder();
    f.write("server_config.json", br#"{"port": 1, "packages": ["own"]}"#).unwrap();
    for _ in 0..2 {
        tell_names(&f, &of("onset"), &on, &env);
        let v: Value = serde_json::from_str(&text(&f, "server_config.json")).unwrap();
        assert_eq!(v, json!({"port": 1, "packages": ["own", "mobs", "stairs"]}));
    }
}
