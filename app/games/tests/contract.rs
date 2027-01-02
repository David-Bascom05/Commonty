//! What the app's Games promises the window and the device: a cover is named
//! by a store id alone, a server's worlds are kept in the app's own folder
//! (never among Files), a new server's network name is one none of the
//! others has and its size comes from the catalogue, a server's settings
//! are only what the box takes, and Games registers with the device once
//! for its covers' share of the recently viewed budget
use commonty_app_games::games::{create_ask, new_name, settings_ask};
use commonty_app_games::games_covers::store_id;
use commonty_app_games::games_worlds::{index_path, world_path};
use commonty_games_core::catalogue::bundled;
use serde_json::json;

#[test]
fn a_cover_is_named_by_a_store_id_alone() {
    assert_eq!(store_id("/games/gc/892970"), Some(892970));
    for bad in ["/games/gc/", "/games/gc/12a", "/games/gc/../x", "/games/gc/12345678901", "/movies/gc/1", "games/gc/1"] {
        assert_eq!(store_id(bad), None, "{bad}");
    }
}

#[test]
fn worlds_are_kept_in_the_apps_own_folder() {
    for p in [world_path("00000000000000a1"), index_path("00000000000000a1")] {
        assert!(p.starts_with(commonty_app_core::apps::FOLDER), "{p}");
    }
}

#[test]
fn a_new_server_has_a_name_of_its_own_and_its_games_size() {
    let c = bundled();
    let v = c.game("valheim").expect("valheim in the catalogue");
    let name = new_name(v, [0x3f, 0xa9, 0xc1]);
    assert_eq!(name, "valheim-3fa9c1");
    // a name the controller takes: at most 40, whatever the game
    for g in &c.games {
        let n = new_name(g, [0xff; 3]);
        assert!(n.len() <= 40 && !n.contains("--") && n.ends_with("-ffffff"), "{n}");
    }
    let a = create_ask("0123456789abcdef", &name, v, "mine", "ssh-ed25519 AAAA");
    assert_eq!(a["where"], "myHardwareOnly");
    assert_eq!(create_ask("0123456789abcdef", &name, v, "any", "k")["where"], "any");
    assert_eq!(a["cpuMillis"], u64::from(v.cores.max(1)) * 1000);
    assert_eq!(a["sshKeys"], json!(["ssh-ed25519 AAAA"]));
}

#[test]
fn settings_are_only_what_the_box_takes() {
    let s = settings_ask("valheim", &json!({ "settings": { "SERVER_NAME": "Midgard", "PUBLIC": true }, "backupMins": 30 })).unwrap();
    assert_eq!(s["settings"]["PUBLIC"], "1");
    assert_eq!(s["backup_every_secs"], 1800);
    assert_eq!(settings_ask("valheim", &json!({ "backupMins": -5 })).unwrap()["backup_every_secs"], json!(null));
}

#[test]
fn games_registers_with_the_device_once() {
    commonty_app_games::register();
    commonty_app_games::register();
    let n = commonty_app_device::hooks::services().into_iter().filter(|(n, _)| *n == "games").count();
    assert_eq!(n, 1);
}
