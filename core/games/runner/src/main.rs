//! commonty-game-runner [--spec FILE] [--channel PORT] <state dir> <server dir> <socket>
//! Runs the server its spec describes and answers the host, one JSON request
//! a line, one answer a line: on PORT (the VM's game channel, the box's
//! way in) and on the socket (made 0600, for the VM's own use). The spec is
//! FILE when it is there; otherwise the box's first spec on the channel,
//! kept in FILE for the rest of the boot.
use commonty_games_runner::game::Layout;
use commonty_games_runner::serve::Runner;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// SIGTERM heard: the VM is going off, or the unit is stopped
static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn told_to_stop(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

const USAGE: &str = "usage: commonty-game-runner [--spec FILE] [--channel PORT] <state dir> <server dir> <socket>";

fn main() {
    let mut spec = None;
    let mut channel = None;
    let mut rest = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--spec" => spec = Some(PathBuf::from(args.next().expect(USAGE))),
            "--channel" => channel = Some(PathBuf::from(args.next().expect(USAGE))),
            _ => rest.push(a),
        }
    }
    if rest.len() != 3 {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let wrap: Vec<String> = std::env::var("COMMONTY_GAME_WRAP").map(|w| w.split_whitespace().map(str::to_string).collect()).unwrap_or_default();
    let layout = Layout {
        state: PathBuf::from(&rest[0]),
        server: PathBuf::from(&rest[1]),
        wrap,
        xvfb: std::env::var("COMMONTY_GAME_XVFB").ok(),
    };
    let runner = Runner::new(layout, spec);
    // a handler, not a blocked mask, so the game's process starts with
    // the signal as usual
    // SAFETY: the handler only stores to an atomic
    unsafe {
        libc::signal(libc::SIGTERM, told_to_stop as extern "C" fn(libc::c_int) as libc::sighandler_t);
    }
    {
        let r = runner.clone();
        std::thread::spawn(move || {
            while !STOP.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(100));
            }
            r.shut_down();
            std::process::exit(0);
        });
    }
    runner.begin().unwrap_or_else(|e| panic!("{e}"));
    if let Some(port) = channel {
        let r = runner.clone();
        std::thread::spawn(move || r.serve_channel(port));
    }
    let _ = std::fs::remove_file(&rest[2]);
    let listener = UnixListener::bind(&rest[2]).expect("the socket");
    std::fs::set_permissions(&rest[2], std::fs::Permissions::from_mode(0o600)).expect("the socket's mode");
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        let runner = runner.clone();
        std::thread::spawn(move || {
            if let Ok(out) = conn.try_clone() {
                runner.serve_lines(conn, out);
            }
        });
    }
}
