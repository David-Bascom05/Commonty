//! What commonty-games-core promises the app, the box and the runner: a checked
//! catalogue, custom eggs held to the same checks, startup lines that never
//! carry a member's value into a shell, passwords made fresh and kept, and
//! pure rules for who may do what, chipping in and auto-stop.
use commonty_games_core::access::{may, place, AccountKind, Action, Place};
use commonty_games_core::allowance::{fit, ChipIns, Fit, Share};
use commonty_games_core::catalogue::{self, bundled, check_game, is_inside, parse};
use commonty_games_core::idle::{AutoStop, Decision, Watch};
use commonty_games_core::render;
use commonty_games_core::settings::{self, Env};
use commonty_games_core::spec::{self, Choice, Settings};
use commonty_games_core::state::{word, Status, Word};
use std::collections::BTreeMap;

fn counter() -> impl FnMut(&mut [u8]) {
    let mut n = 1u8;
    move |b: &mut [u8]| {
        for x in b {
            n = n.wrapping_mul(29).wrapping_add(11);
            *x = n;
        }
    }
}

fn minecraft(settings: &[(&str, &str)]) -> Settings {
    Settings {
        game: Choice::Catalogue("minecraft".into()),
        settings: settings.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
        update_on_start: false,
        auto_stop: None,
        auto_stop_after_secs: None,
        backup_every_secs: None,
    }
}

#[test]
fn every_bundled_game_passes_the_checks_a_custom_egg_meets() {
    let c = bundled();
    assert!(!c.games.is_empty());
    for g in &c.games {
        assert!(check_game(g).is_ok(), "{}", g.id);
        assert!(g.world.iter().all(|w| is_inside(w)), "{}", g.id);
    }
}

#[test]
fn a_catalogue_that_is_malformed_or_names_a_game_twice_is_refused() {
    for bad in ["", "not json", "{}", "[]", r#"{"version":1,"eggs":{},"games":[{"id":"x"}]}"#] {
        assert!(parse(bad).is_err(), "{bad:?}");
    }
    let mut c = bundled();
    let g = c.games[0].clone();
    c.games.push(g);
    assert!(parse(&serde_json::to_string(&c).unwrap()).is_err());
}

#[test]
fn a_custom_egg_reaching_outside_its_folder_is_refused() {
    let base = bundled().game("minecraft").unwrap().clone();
    let mut world = base.clone();
    world.world = vec!["/etc".into()];
    let mut id = base.clone();
    id.id = "../x".into();
    let mut port = base.clone();
    port.ports.clear();
    for g in [world, id, port] {
        assert!(check_game(&g).is_err());
    }
    for p in ["..", "a/../../b", "/root", "a\\..\\b", "a/\u{0}"] {
        assert!(!catalogue::is_inside(p), "{p:?}");
    }
}

#[test]
fn the_startup_line_names_variables_never_their_values() {
    let env: Env = [("SERVER_NAME".to_string(), "$(reboot)`id`".to_string())].into();
    let (line, missing) = render::startup("./run --name {{SERVER_NAME}} --port {{SERVER_PORT}}", &env);
    assert_eq!(line, "./run --name ${SERVER_NAME} --port ${SERVER_PORT}");
    assert_eq!(missing, ["SERVER_PORT"]);
    assert_eq!(render::value("name={{SERVER_NAME}}", &env), "name=$(reboot)`id`");
}

#[test]
fn a_new_server_gets_its_own_passwords_and_keeps_them_across_changes() {
    let c = bundled();
    let g = c.game("minecraft").unwrap();
    let rcon = g.rcon.as_ref().and_then(|r| r.password_var.clone()).unwrap();
    let first = spec::configure(&c, None, minecraft(&[]), &mut counter()).unwrap();
    let made = first.env[&rcon].clone();
    assert_eq!(made.len(), 20);
    assert!(!settings::is_common(&made));
    let again = spec::configure(&c, Some(&first), minecraft(&[]), &mut |b: &mut [u8]| b.fill(0)).unwrap();
    assert_eq!(again.env[&rcon], made);
    // the runner's spec is made from what the box kept, and reads back the same
    let s = spec::spec(&c, &again, 2048).unwrap();
    assert_eq!(s.env, again.env);
    assert_eq!(serde_json::from_str::<spec::Spec>(&serde_json::to_string(&s).unwrap()).unwrap(), s);
}

#[test]
fn settings_the_form_does_not_show_or_unknown_fields_are_refused() {
    let c = bundled();
    let g = c.game("minecraft").unwrap();
    let chosen: BTreeMap<String, String> = [("LD_PRELOAD".to_string(), "/tmp/x.so".to_string())].into();
    assert!(settings::environment(g, &chosen, &mut counter()).is_err());
    assert!(spec::configure(&c, None, minecraft(&[("LD_PRELOAD", "x")]), &mut counter()).is_err());
    assert!(serde_json::from_str::<Settings>(r#"{"game":{"catalogue":"minecraft"},"startup":"sh"}"#).is_err());
}

#[test]
fn made_passwords_are_twenty_unambiguous_letters() {
    let p = settings::password(&mut counter());
    assert_eq!(p.len(), 20);
    assert!(p.chars().all(|ch| ch.is_ascii_alphanumeric() && !"0O1lI".contains(ch)), "{p}");
}

#[test]
fn a_guest_never_reaches_more_than_joining() {
    for (owner, manages) in [(true, true), (true, false), (false, true)] {
        let p = place(AccountKind::Guest, owner, manages, true);
        assert_eq!(p, Place::Guest);
        assert!(may(p, Action::Join) && !may(p, Action::ChipIn) && !may(p, Action::Console));
    }
    assert_eq!(place(AccountKind::Organisation, true, true, true), Place::Nobody);
}

#[test]
fn only_the_owner_deletes_or_sees_secrets_and_chip_ins() {
    for a in [Action::Delete, Action::Secrets, Action::SeeChipIns] {
        assert!(may(Place::Owner, a));
        assert!(!may(Place::Manager, a));
    }
}

#[test]
fn own_hardware_always_fits_and_others_need_the_allowance() {
    let need = Share { cores: 64, memory_mib: 1 << 20 };
    let small = Share { cores: 1, memory_mib: 512 };
    assert_eq!(fit(need, true, Share::default(), &ChipIns::default()), Fit::Own);
    assert!(matches!(fit(need, false, small, &ChipIns::default()), Fit::Short(_)));
}

#[test]
fn an_unreadable_player_count_never_stops_a_server() {
    let rule = AutoStop { enabled: true, after_secs: 60 };
    let mut w = Watch::started(0);
    for t in [100, 10_000, 1 << 30] {
        assert_eq!(w.look(t, None, rule), Decision::KeepRunning);
    }
}

#[test]
fn the_runner_status_has_a_stable_json_form_and_failure_shows_failed() {
    assert_eq!(serde_json::to_string(&Status::Running).unwrap(), r#"{"status":"running"}"#);
    let f: Status = serde_json::from_str(r#"{"status":"failed","why":"exit 2"}"#).unwrap();
    assert!(serde_json::from_str::<Status>(r#"{"status":"exploded"}"#).is_err());
    for (want, up) in [(true, true), (false, false), (true, false)] {
        assert_eq!(word(want, up, Some(&f), true), Word::Failed);
    }
}
