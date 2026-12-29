//! The VM goes off: systemd's word to the runner ends the game its own way
use commonty_games_core::{catalogue::bundled, spec::{Purpose, Spec}};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn the_game_saves_as_the_vm_goes_off() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut game = bundled().game("valheim").unwrap().clone();
    game.recipe.install = String::new();
    game.recipe.startup = "exec 2>&1; trap 'sleep 1; echo x > saved; exit 0' INT; echo x > up; while :; do sleep 0.1; done".into();
    game.recipe.stop = "^C".into();
    game.ports.insert("SERVER_PORT".into(), 1);
    let env = [("SERVER_PORT".to_string(), "1".to_string())].into();
    let spec = Spec { game, env, update_on_start: false, memory_mib: 512, auto_stop: Default::default(), backup_every_secs: 3600, purpose: Purpose::Play };
    std::fs::write(dir.join("spec.json"), serde_json::to_vec(&spec).unwrap()).unwrap();
    let at = |n: &str| dir.join(n);
    let mut runner = Command::new(env!("CARGO_BIN_EXE_commonty-game-runner")).arg("--spec").args([at("spec.json"), at("state"), at("server"), at("sock")]).spawn().unwrap();
    let from = Instant::now();
    while !at("server/up").exists() || UnixStream::connect(at("sock")).is_err() {
        assert!(from.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(unsafe { libc::kill(runner.id() as i32, libc::SIGTERM) }, 0);
    assert!(runner.wait().unwrap().success());
    assert!(at("server/saved").exists());
}
