//! `commonty-compute-box`: the box's compute commands.
//!   firewall --uids FIRST-LAST   the egress table, for `nft -f -`
//!   lan                 the home's networks into it, from `ip -j route`
//!   serve CONFIG        the computers: orders on CONFIG's run/orders.sock
//!   order CONFIG        one request from stdin to that socket, its answer out
//!   now CONFIG          one ask from stdin to run/now.sock, its answer out
//!   pipe SOCKET         stdin and stdout to a VM's socket, as its user (the
//!                       service runs it for QMP and the guest agent)
//!   start SOCKET MAC... the waiting VM's NICs, their links at 3, 4..., then
//!                       the guest let run, as its user
use commonty_compute_box::host::{Config, Host, Job};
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

pub const TABLE: &str = "commonty-compute";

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

fn lock(host: &Mutex<Host>) -> std::sync::MutexGuard<'_, Host> {
    host.lock().unwrap_or_else(|p| p.into_inner())
}

/// One order, start to end: checked and reserved under the lock, worked
/// outside it, written down under it again
fn work(host: &Mutex<Host>, begin: impl FnOnce(&mut Host) -> Result<Job, String>) -> Result<serde_json::Value, String> {
    work_as(host, None, begin)
}

/// The same, with what to call it when it worked, if not the order's own
fn work_as(host: &Mutex<Host>, what: Option<&'static str>, begin: impl FnOnce(&mut Host) -> Result<Job, String>) -> Result<serde_json::Value, String> {
    let job = begin(&mut lock(host))?;
    let id = job.order.id().to_string();
    let what = what.or_else(|| now::event_of(job.order.verb()));
    let done = job.run();
    lock(host).finish(&id, what, done)
}

/// One request: a signed order (an envelope), or `{"ask":"status"}`
fn answer(host: &Mutex<Host>, line: &str) -> serde_json::Value {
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
                work(host, |h| h.take(&e))
            }
            Err(e) => Err(format!("not an envelope: {e}")),
        }
    };
    match r {
        Ok(v) => serde_json::json!({"ok": v}),
        Err(e) => serde_json::json!({"error": e}),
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
    let host = Arc::new(Mutex::new(Host::open(c)?));
    // what the owners left running runs again, beside the orders
    let again = host.clone();
    std::thread::spawn(move || restore(&again, RESTORE_TRIES, Duration::from_secs(5)));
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
    // what a computer is doing now, for the network service to pass on
    let now_gid = lock(&host).config.now_gid;
    if let Some(gid) = now_gid {
        let sock = lock(&host).config.run.join("now.sock");
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).map_err(|e| format!("{}: {e}", sock.display()))?;
        std::os::unix::fs::chown(&sock, None, Some(gid)).map_err(|e| format!("{}: {e}", sock.display()))?;
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o660)).map_err(|e| e.to_string())?;
        let host = host.clone();
        std::thread::spawn(move || serve_now(listener, host));
    }
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        let host = host.clone();
        std::thread::spawn(move || {
            let Ok(mut out) = conn.try_clone() else { return };
            let mut lines = BufReader::new(conn.take(LINE_MAX * 64));
            let mut line = String::new();
            while (&mut lines).take(LINE_MAX).read_line(&mut line).is_ok_and(|n| n > 0) {
                if writeln!(out, "{}", answer(&host, &line)).is_err() {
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

/// One ask of now.sock, from stdin, its answer out (for the box's own checks)
fn now_ask(path: &str) -> Result<String, String> {
    let c = config(path)?;
    let mut s = UnixStream::connect(c.run.join("now.sock")).map_err(|e| e.to_string())?;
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
        ["firewall", "--uids", range] => {
            let (a, b) = range.split_once('-').ok_or("--uids takes FIRST-LAST")?;
            let a: u32 = a.parse().map_err(|_| "--uids takes FIRST-LAST")?;
            let b: u32 = b.parse().map_err(|_| "--uids takes FIRST-LAST")?;
            if a == 0 || b < a {
                return Err("--uids: a range of users above root".into());
            }
            Ok(nft(TABLE, (a, b)))
        }
        ["lan"] => {
            let (l4, l6) = on_link(&routes(false)?, &routes(true)?)?;
            Ok(lan_update(TABLE, &l4, &l6))
        }
        ["serve", path] => serve(path),
        ["order", path] => order(path),
        ["now", path] => now_ask(path),
        ["pipe", socket] => pipe_main(Path::new(socket)).map(|_| String::new()),
        ["start", socket, macs @ ..] => start_main(Path::new(socket), macs).map(|_| String::new()),
        _ => Err("usage: commonty-compute-box firewall --uids FIRST-LAST | lan | serve CONFIG | order CONFIG | now CONFIG".into()),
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
