//! The runner of box release 0.48, as it reads what a box gives it. A server
//! keeps the runner it was made with, so a box of any later release must
//! describe every game in words this one can read, or its servers do not
//! start. `v0.48/` is that release's own code, each file as its tag has it up
//! to its tests (`git show v0.48:core/games/core/src/<file>`): never edited.
#![allow(dead_code)]
#[path = "v0.48/catalogue.rs"]
mod catalogue;
#[path = "v0.48/idle.rs"]
mod idle;
#[path = "v0.48/settings.rs"]
mod settings;
#[path = "v0.48/spec.rs"]
mod spec;

use commonty_games_core::catalogue::{bundled, ModSource};
use commonty_games_core::{spec as now, start};

#[test]
fn a_server_of_0_48_reads_todays_description_of_every_game() {
    let c = bundled();
    assert!(c.games.len() > 100);
    let mut refused = vec![];
    for g in &c.games {
        let mine = now::Settings { game: now::Choice::Catalogue(g.id.clone()), settings: Default::default(), update_on_start: false, auto_stop: None, auto_stop_after_secs: None, backup_every_secs: None };
        // a game with a setting only its owner can give still has its description
        let env = now::configure(&c, None, mine.clone(), &mut |b| b.fill(7)).map(|k| k.env).unwrap_or_default();
        let s = now::spec(&c, &now::Kept { settings: mine, env }, 4096).unwrap();
        // the box's line, read as that runner's `take` reads it
        let line = serde_json::to_string(&s).unwrap();
        let old = serde_json::from_str::<spec::Spec>(&line).map_err(|e| e.to_string()).and_then(|o| catalogue::check_game(&o.game).map(|()| o).map_err(|e| e.to_string()));
        let old = match old {
            Ok(o) => o,
            Err(e) => {
                refused.push(format!("{}: {e}", g.id));
                continue;
            }
        };
        // and it runs the game as this release would
        assert_eq!((&old.env, old.memory_mib, old.backup_every_secs), (&s.env, 4096, s.backup_every_secs));
        let (mut was, mut is) = (serde_json::to_value(&old.game).unwrap(), serde_json::to_value(g).unwrap());
        let (had, _) = (was["mods"].take(), is["mods"].take());
        // the start line and stop are its own kind, tried in the runner's tests
        let (startup, stop) = start::before(&g.recipe);
        (is["recipe"]["startup"], is["recipe"]["stop"]) = (startup.into(), stop.into());
        assert_eq!(was, is, "{}: a field that runner passes over", g.id);
        // the mods it knows are where they are, the others none
        let knows = g.mods.as_ref().filter(|m| matches!(m.source, ModSource::Modrinth | ModSource::Thunderstore | ModSource::Files));
        assert_eq!(had["folder"].as_str(), knows.map(|m| m.folder.as_str()), "{}", g.id);
    }
    assert!(refused.is_empty(), "their servers would not start: {refused:#?}");
}
