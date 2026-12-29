//! `commonty-compute-box`: the box's compute commands.
//!   firewall --table NAME --uids FIRST-LAST
//!                       those users' egress table, for `nft -f -`
//!   lan --table NAME    the home's networks into it, from `ip -j route`
//!   serve CONFIG        the computers: orders on CONFIG's run/orders.sock
//!   order CONFIG        one request from stdin to that socket, its answer out
//!   now CONFIG          one ask from stdin to run/now.sock, its answer out
//!   wake CONFIG         the same to run/wake.sock (games.rs)
//!   game CONFIG         the same to run/game.sock (games.rs)
//!   pipe SOCKET         stdin and stdout to a VM's socket, as its user (the
//!                       service runs it for QMP and the guest agent)
//!   start SOCKET MAC... the waiting VM's NICs, their links at 3, 4..., then
//!                       the guest let run, as its user
use commonty_compute_box::host::{lock, work_as, Config, Host, Job};
use commonty_compute_box::later::Later;
use commonty_games_box::{self as games, Games};
use commonty_compute_box::now;
use commonty_compute_box::order::Order;
use commonty_compute_box::qmp::{pipe_main, start_main};
use std::path::Path;
use commonty_compute_core::egress::{lan_update, nft, on_link};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A table's name goes into nft's commands as it is
fn table(name: &str) -> Result<&str, String> {
    let ok = name.starts_with(|c: char| c.is_ascii_lowercase()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    ok.then_some(name).ok_or("--table: a name of a-z, 0-9 and -".into())
}

fn routes(v6: bool) -> Result<String, String> {
    let mut c = Command::new("ip");
    c.env_clear().env("PATH", std::env::var("PATH").unwrap_or_default());
    // `table all` lists both families unless one is named
    c.arg(if v6 { "-6" } else { "-4" });
    let out = c.args(["-j", "route", "show", "table", "all"]).output().map_err(|e| format!("ip: {e}"))?;
    if !out.status.success() {
        return Err(format!("ip route: {}", String::from_utf8_lossy(&out.stderr)));
    }
    String::from_utf8(out.stdout).map_err(|_| "ip route: not UTF-8".into())
}

fn config(path: &str) -> Result<Config, String> {
    serde_json::from_slice(&std::fs::read(path).map_err(|e| format!("{path}: {e}"))?).map_err(|e| format!("{path}: {e}"))
}

// a request is one line, an envelope at most
const LINE_MAX: u64 = 1 << 17;

fn work(host: &Mutex<Host>, begin: impl FnOnce(&mut Host) -> Result<Job, String>) -> Result<serde_json::Value, String> {
    work_as(host, None, begin)
}

/// One request: a signed order (an envelope), or `{"ask":"status"}`
fn answer(host: &Arc<Mutex<Host>>, later: &Later, line: &str) -> serde_json::Value {
    let v: serde_json::Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return serde_json::json!({"error": format!("not JSON: {e}")}),
    };
    let r = if v.get("ask").and_then(|a| a.as_str()) == Some("status") {
        Ok(lock(host).status())
    } else {
        match serde_json::from_value::<commonty_control_worker::wire::Envelope>(v) {
            Ok(e) => {
                // taken here already (the agent asked again after a restart):
                // said apart, so it is not told as a failure
                let stale = lock(host).stale(&e);
                if stale {
                    return serde_json::json!({"error": "an order already taken", "stale": true});
                }
                // a server still waiting for its players stops now, first
                if let Some(id) = named(&e.payload) {
                    later.hurry(&id);
                }
                order_taken(host, later, &e)
            }
            Err(e) => Err(format!("not an envelope: {e}")),
        }
    };
    match r {
        Ok(v) => serde_json::json!({"ok": v}),
        Err(e) => serde_json::json!({"error": e}),
    }
}

/// The computer an order names, before it is checked: only to end its wait
fn named(payload: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(payload).ok()?;
    v.get("id").or_else(|| v.get("settings").and_then(|s| s.get("id"))).and_then(|i| i.as_str()).map(String::from)
}

/// An order taken and done; a stop of a game server with players on is
/// answered at once and done once they have had their moment (the box's
/// orders come one at a time, and none waits for this)
fn order_taken(host: &Arc<Mutex<Host>>, later: &Later, e: &commonty_control_worker::wire::Envelope) -> Result<serde_json::Value, String> {
    let job = lock(host).take(e)?;
    let id = job.order.id().to_string();
    let config = job.config.clone();
    let what = commonty_compute_box::now::event_of(job.order.verb());
    let warned = job.stopping_game().is_some_and(|r| games::warn(&config, r));
    if warned && lock(host).stop_ordered(&id).is_ok() {
        let (host, done_for) = (host.clone(), id.clone());
        later.after(&id, games::WARN_TIME, move || {
            let done = job.run(&|r| lock(&host).keep(r));
            if let Err(e) = lock(&host).finish(&done_for, what, done) {
                eprintln!("computer {done_for}: {e}");
            }
        });
        return Ok(serde_json::json!({"stopping": id}));
    }
    let done = job.run(&|r| lock(host).keep(r));
    lock(host).finish(&id, what, done)
}

/// Computers ordered stopped that the service ended before it had stopped
fn stop_left_on(host: &Mutex<Host>) {
    let (on, c) = {
        let h = lock(host);
        let c = h.config.clone();
        (h.left_on(|_| true), c)
    };
    for id in on.into_iter().filter(|id| commonty_compute_box::host::running(&c, id)) {
        if let Err(e) = work(host, |h| h.begin(Order::Stop { id: id.clone() })) {
            eprintln!("computer {id}: {e}");
        }
    }
}

/// How often running computers are told their image has a newer version
const TELL_EVERY: Duration = Duration::from_secs(600);

/// Each running computer whose image is behind told so in the guest
/// (host::NOTICE), through its agent; one whose agent does not answer is
/// told at the next round
fn tell(host: &Mutex<Host>) {
    let (list, c) = {
        let h = lock(host);
        (h.to_tell(), h.config.clone())
    };
    // which they are, for the control agent to say (observe.rs)
    let mut ids: Vec<&str> = list.iter().map(|(id, _, _)| id.as_str()).collect();
    ids.sort();
    let path = c.run.join(commonty_compute_box::host::BEHIND);
    let tmp = path.with_extension("new");
    let written = std::fs::write(&tmp, serde_json::json!(ids).to_string())
        .and_then(|_| std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)))
        .and_then(|_| std::fs::rename(&tmp, &path));
    if let Err(e) = written {
        eprintln!("{}: {e}", path.display());
    }
    for (id, uid, notice) in list {
        let d = commonty_compute_box::host::dirs(&c, &id);
        let told = commonty_compute_box::qmp::agent(&d.agent(), uid, Duration::from_secs(20))
            .and_then(|mut a| commonty_compute_box::qmp::write_guest_file(&mut a, commonty_compute_box::host::NOTICE, notice.to_string().as_bytes()));
        if let Err(e) = told {
            eprintln!("computer {id}: not told of its newer image: {e}");
        }
    }
}

/// How often a computer left running is tried again at the service's start
const RESTORE_TRIES: u32 = 30;

/// Each computer its owner left running started again. One that fails is
/// tried again, waiting twice as long each time up to a minute (about half
/// an hour in all): at a box's boot the private network's attach socket
/// comes up with the storage service, after this one, and a single try
/// left the computer stopped for good (home3, 2026-12-13). A computer
/// stopped or trashed meanwhile is no longer wanted and is left alone
fn restore(host: &Mutex<Host>, tries: u32, first: Duration) -> u32 {
    let mut wait = first;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    let system = std::fs::read_link("/run/current-system").map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let what = lock(host).came_back(boot.trim(), &system);
    for n in 1..=tries {
        let wanted = lock(host).wanted();
        let failed = wanted
            .into_iter()
            .filter(|id| match work_as(host, Some(what), |h| h.begin(Order::Start { id: id.clone() })) {
                Ok(_) => false,
                Err(e) => {
                    eprintln!("computer {id}: {e} (try {n} of {tries})");
                    true
                }
            })
            .count();
        if failed == 0 {
            return n;
        }
        std::thread::sleep(wait);
        wait = (wait * 2).min(Duration::from_secs(60));
    }
    tries
}

fn serve(path: &str) -> Result<String, String> {
    let c = config(path)?;
    let sock = c.run.join("orders.sock");
    let catalogue = Games::default().catalogue;
    let take: commonty_compute_box::host::TakeFn = Arc::new(move |c, r, within| games::take_world(&catalogue, c, r, within));
    let host = Arc::new(Mutex::new(Host::open(c)?.with_take(take)));
    // what the owners left running runs again, beside the orders
    let again = host.clone();
    std::thread::spawn(move || {
        stop_left_on(&again);
        restore(&again, RESTORE_TRIES, Duration::from_secs(5))
    });
    // a running computer is told when its image has a newer version
    let telling = host.clone();
    std::thread::spawn(move || loop {
        tell(&telling);
        std::thread::sleep(TELL_EVERY);
    });
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).map_err(|e| format!("{}: {e}", sock.display()))?;
    // root's, and the group that hands the controller's orders on (the
    // control agent's): each order is checked here, whoever brings it
    let gid = lock(&host).config.orders_gid;
    if let Some(gid) = gid {
        std::os::unix::fs::chown(&sock, None, Some(gid)).map_err(|e| format!("{}: {e}", sock.display()))?;
    }
    let mode = if gid.is_some() { 0o660 } else { 0o600 };
    std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
    // what a computer is doing now, and game servers woken and asked, for
    // the network service to pass on: its group's only
    let now_gid = lock(&host).config.now_gid;
    let games = Arc::new(Games::default());
    if let Some(gid) = now_gid {
        let run = lock(&host).config.run.clone();
        let listen = |name: &str| -> Result<UnixListener, String> {
            let sock = run.join(name);
            let _ = std::fs::remove_file(&sock);
            let listener = UnixListener::bind(&sock).map_err(|e| format!("{}: {e}", sock.display()))?;
            std::os::unix::fs::chown(&sock, None, Some(gid)).map_err(|e| format!("{}: {e}", sock.display()))?;
            std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o660)).map_err(|e| e.to_string())?;
            Ok(listener)
        };
        let now_listener = listen("now.sock")?;
        let h = host.clone();
        std::thread::spawn(move || serve_now(now_listener, h));
        let wake = listen("wake.sock")?;
        let (h, g) = (host.clone(), games.clone());
        std::thread::spawn(move || serve_lines(wake, WAKE_AT_ONCE, 1024, move |line| games::wake(&h, &g, line)));
        let game = listen("game.sock")?;
        let (h, g) = (host.clone(), games.clone());
        std::thread::spawn(move || serve_lines(game, GAME_AT_ONCE, games::LINE_MAX, move |line| games::game(&h, &g, line)));
    }
    // each running game server's runner: its spec, and sleep when empty
    let (h, g) = (host.clone(), games.clone());
    std::thread::spawn(move || games::watch(h, g));
    let later = Arc::new(Later::default());
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        let (host, later) = (host.clone(), later.clone());
        std::thread::spawn(move || {
            let Ok(mut out) = conn.try_clone() else { return };
            let mut lines = BufReader::new(conn.take(LINE_MAX * 64));
            let mut line = String::new();
            while (&mut lines).take(LINE_MAX).read_line(&mut line).is_ok_and(|n| n > 0) {
                if writeln!(out, "{}", answer(&host, &later, &line)).is_err() {
                    return;
                }
                line.clear();
            }
        });
    }
    Ok(String::new())
}

/// asks on now.sock answered at once, at most
const NOW_AT_ONCE: usize = 8;

fn serve_now(listener: UnixListener, host: Arc<Mutex<Host>>) {
    let now = Arc::new(now::Now::default());
    // read all along, so that a first ask has something to measure from
    let (looking, h) = (now.clone(), host.clone());
    std::thread::spawn(move || loop {
        looking.look(&h);
        std::thread::sleep(now::LOOK_EVERY);
    });
    let at_once = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        let (host, now, at_once) = (host.clone(), now.clone(), at_once.clone());
        if at_once.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= NOW_AT_ONCE {
            at_once.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            let mut out = conn;
            let _ = writeln!(out, "{}", serde_json::json!({"error": "busy"}));
            continue;
        }
        std::thread::spawn(move || {
            let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
            if let Ok(mut out) = conn.try_clone() {
                let mut line = String::new();
                if BufReader::new(conn.take(1024)).read_line(&mut line).is_ok_and(|n| n > 0) {
                    let _ = writeln!(out, "{}", now::ask(&now, &host, &line));
                }
            }
            at_once.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        });
    }
}

/// connections on wake.sock and game.sock read at once, at most: what a
/// game.sock ask may then do is held per server and on the box in games.rs
const WAKE_AT_ONCE: usize = 8;
const GAME_AT_ONCE: usize = 32;

/// A place among the connections, given back however its thread ends
struct Slot(Arc<std::sync::atomic::AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// One line asked on each connection to `listener`, at most `cap` bytes,
/// answered by `answer`; at most `at_once` at a time, the rest told busy
fn serve_lines(listener: UnixListener, at_once: usize, cap: u64, answer: impl Fn(&str) -> serde_json::Value + Send + Sync + 'static) {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let answer = Arc::new(answer);
    let busy = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        if busy.fetch_add(1, SeqCst) >= at_once {
            busy.fetch_sub(1, SeqCst);
            let mut out = conn;
            let _ = writeln!(out, "{}", serde_json::json!({"error": "busy"}));
            continue;
        }
        let (answer, slot) = (answer.clone(), Slot(busy.clone()));
        std::thread::spawn(move || {
            let _slot = slot;
            let _ = conn.set_read_timeout(Some(Duration::from_secs(30)));
            if let Ok(mut out) = conn.try_clone() {
                let mut line = String::new();
                let read = BufReader::new(conn.take(cap + 1)).read_line(&mut line);
                if read.is_ok_and(|n| n > 0) {
                    let a = if line.len() as u64 > cap { serde_json::json!({"error": "too long"}) } else { answer(&line) };
                    let _ = writeln!(out, "{a}");
                }
            }
        });
    }
}

/// One ask of a socket in the run directory, from stdin, its answer out
/// (for the box's own checks)
fn sock_ask(path: &str, name: &str) -> Result<String, String> {
    let c = config(path)?;
    let mut s = UnixStream::connect(c.run.join(name)).map_err(|e| e.to_string())?;
    let mut req = String::new();
    std::io::stdin().read_to_string(&mut req).map_err(|e| e.to_string())?;
    writeln!(s, "{}", req.trim()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(line)
}

fn order(path: &str) -> Result<String, String> {
    let c = config(path)?;
    let mut s = UnixStream::connect(c.run.join("orders.sock")).map_err(|e| e.to_string())?;
    let mut req = String::new();
    std::io::stdin().read_to_string(&mut req).map_err(|e| e.to_string())?;
    let req: serde_json::Value = serde_json::from_str(&req).map_err(|e| format!("not JSON: {e}"))?;
    writeln!(s, "{req}").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    match v.get("ok") {
        Some(ok) => Ok(format!("{ok}\n")),
        None => Err(v["error"].as_str().unwrap_or("no answer").to_string()),
    }
}

fn run() -> Result<String, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["firewall", "--table", name, "--uids", range] => {
            let (a, b) = range.split_once('-').ok_or("--uids takes FIRST-LAST")?;
            let a: u32 = a.parse().map_err(|_| "--uids takes FIRST-LAST")?;
            let b: u32 = b.parse().map_err(|_| "--uids takes FIRST-LAST")?;
            if a == 0 || b < a {
                return Err("--uids: a range of users above root".into());
            }
            Ok(nft(table(name)?, (a, b)))
        }
        ["lan", "--table", name] => {
            let name = table(name)?;
            let (l4, l6) = on_link(&routes(false)?, &routes(true)?)?;
            Ok(lan_update(name, &l4, &l6))
        }
        ["serve", path] => serve(path),
        ["order", path] => order(path),
        ["now", path] => sock_ask(path, "now.sock"),
        ["wake", path] => sock_ask(path, "wake.sock"),
        ["game", path] => sock_ask(path, "game.sock"),
        ["pipe", socket] => pipe_main(Path::new(socket)).map(|_| String::new()),
        ["start", socket, macs @ ..] => start_main(Path::new(socket), macs).map(|_| String::new()),
        _ => Err("usage: commonty-compute-box firewall --table NAME --uids FIRST-LAST | lan --table NAME | serve CONFIG | order CONFIG | now CONFIG | wake CONFIG | game CONFIG".into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(s) => {
            print!("{s}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("commonty-compute-box: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tables_name_adds_nothing_to_nfts_commands() {
        for good in ["commonty-compute", "commonty-ci"] {
            assert_eq!(table(good), Ok(good));
        }
        for bad in ["", "-a", "a b", "a;flush ruleset", "a\n", "A", "a{"] {
            assert!(table(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_answer_that_panics_gives_its_place_back() {
        let dir = std::env::temp_dir().join(format!("compute-box-lines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("game.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        std::thread::spawn(move || {
            serve_lines(listener, 1, 1 << 10, |line| {
                if line.starts_with("panic") {
                    panic!("an answer that panics");
                }
                serde_json::json!({"ok": line.trim()})
            })
        });
        let ask = |line: &str| {
            let mut s = UnixStream::connect(&sock).unwrap();
            writeln!(s, "{line}").unwrap();
            let mut answer = String::new();
            let _ = BufReader::new(s).read_line(&mut answer);
            answer
        };
        assert_eq!(ask("panic"), "");
        // the only place is free again once that thread is gone
        let until = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let a = ask("hello");
            if a.contains("\"ok\":\"hello\"") {
                break;
            }
            assert!(a.contains("busy") && std::time::Instant::now() < until, "{a}");
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
