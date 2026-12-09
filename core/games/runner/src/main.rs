//! commonty-game-runner <spec.json> <state dir> <server dir> <socket>
//! Runs the server the spec describes and answers the host on the socket,
//! one JSON request a line, one answer a line. The socket is made 0600.
use commonty_games_runner::confined::Folder;
use commonty_games_runner::control::{Control, Request};
use commonty_games_runner::game::{Layout, Server, Spec};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

// one request is at most this: a mod is sent whole
const REQUEST_MAX: u64 = 300 << 20;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        eprintln!("usage: commonty-game-runner <spec.json> <state dir> <server dir> <socket>");
        std::process::exit(2);
    }
    let spec: Spec = serde_json::from_slice(&std::fs::read(&args[1]).expect("the spec")).expect("a spec");
    commonty_games_core::catalogue::check_game(&spec.game).unwrap_or_else(|e| panic!("the spec's game: {e}"));
    let wrap: Vec<String> = std::env::var("COMMONTY_GAME_WRAP").map(|w| w.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
    let layout = Layout {
        state: PathBuf::from(&args[2]),
        server: PathBuf::from(&args[3]),
        wrap,
        xvfb: std::env::var("COMMONTY_GAME_XVFB").ok(),
    };
    let saves = Folder::open(&layout.state.join("saves")).expect("the saves folder");
    let server = Arc::new(Server::new(spec, layout).expect("the server's folders"));
    let control = Arc::new(Control::new(server, saves));
    let life = control.clone();
    std::thread::spawn(move || life.run(Duration::from_secs(15 * 60)));
    let _ = std::fs::remove_file(&args[4]);
    let listener = UnixListener::bind(&args[4]).expect("the socket");
    std::fs::set_permissions(&args[4], std::fs::Permissions::from_mode(0o600)).expect("the socket's mode");
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        let control = control.clone();
        std::thread::spawn(move || {
            let mut out = match conn.try_clone() {
                Ok(o) => o,
                Err(_) => return,
            };
            let mut lines = BufReader::new(std::io::Read::take(conn, REQUEST_MAX));
            let mut line = String::new();
            while lines.read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
                let answer = match serde_json::from_str::<Request>(&line) {
                    Ok(req) => match control.handle(req) {
                        Ok(v) => serde_json::json!({"ok": v}),
                        Err(e) => serde_json::json!({"error": e}),
                    },
                    Err(e) => serde_json::json!({"error": format!("not a request: {e}")}),
                };
                if writeln!(out, "{answer}").is_err() {
                    return;
                }
                line.clear();
            }
        });
    }
}
