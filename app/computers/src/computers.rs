//! Remote computers from the app (docs/design/compute.md, Remote computers):
//! made, listed, started, stopped, deleted to Trash, restored and purged
//! through the controller, each call signed by this device. The SSH key a
//! computer lets in is this device's own, made here and kept sealed to the
//! device key: its secret never leaves the app.
#[allow(unused_imports)]
use crate::prelude::*;
pub use commonty_app_device::ask_pace::openssh_public;
use commonty_app_device::ask_pace::{BUSY_FOR, LIST_BUSY_EVERY, LIST_EVERY, LIST_MOST_WAIT};
use commonty_app_device::control::Control;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{Held, OfSitting, Sitting};
use serde_json::{json, Value};
use commonty_storage::keys::DeviceKey;
use std::collections::BTreeMap;
use zeroize::Zeroizing;
use crate::kept;

const GIB: u64 = 1 << 30;

/// The member's login on their computers: their name as a Linux user, or
/// `member` when it makes none the box takes
pub fn login(username: &str) -> String {
    let mut u: String = commonty_control_worker::compute::label(username).chars().take(32).collect();
    while u.ends_with('-') {
        u.pop();
    }
    const TAKEN: &[&str] = &[
        "root", "daemon", "bin", "sys", "sync", "games", "man", "lp", "mail", "news", "uucp", "proxy", "backup", "list", "irc",
        "gnats", "nobody", "messagebus", "sshd", "syslog", "admin", "adm", "wheel", "sudo", "ubuntu", "debian", "fedora",
        "nixos", "operator", "ftp", "halt", "shutdown", "polkitd", "tss",
    ];
    let ok = u.bytes().next().is_some_and(|b| b.is_ascii_lowercase()) && !TAKEN.contains(&u.as_str()) && !u.starts_with("systemd-");
    if ok { u } else { "member".into() }
}

/// The system disk of a computer whose one disk the member sized: a
/// quarter of it, from 8 to 32 GiB; the rest is /home, which a new system
/// disk keeps (docs/design/compute.md, Remote computers)
pub fn system_disk(disk: u64) -> u64 {
    (disk / 4).clamp(8, 32)
}

/// the one disk at least: the smallest system disk and 8 GiB of /home
pub const MIN_DISK: u64 = 16;

/// The library's images for computers (docs/design/images.md), as the page
/// lists them: NixOS first
pub fn images() -> Value {
    let name = |os: &str| match os {
        "nixos" => "NixOS".to_string(),
        _ => os[..1].to_ascii_uppercase() + &os[1..],
    };
    commonty_control_worker::compute::IMAGES.iter().map(|(_, os)| json!({ "id": os, "name": name(os), "base": os })).collect()
}

/// Those a box has ready for this member, by the controller's list; NixOS
/// alone when it names none (no box yet, or a controller from before it did)
pub fn offered(list: &Value) -> Value {
    let all = images();
    let ready = |i: &&Value| list["images"].as_array().is_some_and(|r| r.contains(&i["base"]));
    let some: Vec<Value> = all.as_array().into_iter().flatten().filter(ready).cloned().collect();
    if some.is_empty() { json!([all[0]]) } else { Value::Array(some) }
}

/// What the page sends to make one: cores in quarters, memory in MiB as GB
/// with decimals, and one disk in whole GiB split into system and /home
pub fn ask(id: &str, username: &str, key: &str, a: &Value) -> Result<Value, String> {
    let name = a["name"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    let n = |k: &str, d: f64| a[k].as_f64().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(d);
    let cores = n("cores", 1.0);
    let disk = n("disk", 32.0).round() as u64;
    if disk < MIN_DISK {
        return Err(format!("a disk of {MIN_DISK} GB at least"));
    }
    let image = a["image"].as_str().unwrap_or("nixos");
    let os = images().as_array().and_then(|l| l.iter().find(|i| i["id"] == image).map(|i| i["base"].clone())).ok_or("no such image")?;
    let ask = json!({
        "id": id,
        "name": name,
        "os": os,
        "cpuMillis": ((cores * 4.0).round() as u64) * 250,
        "memory": ((n("memory", 2.0) * 1024.0).round() as u64) << 20,
        "rootBytes": system_disk(disk) * GIB,
        "homeBytes": (disk - system_disk(disk)) * GIB,
        "where": if a["where"] == "mine" { "myHardwareOnly" } else { "any" },
        "user": login(username),
        "sshKeys": [key],
    });
    let parsed: commonty_control_worker::compute::Ask = serde_json::from_value(ask.clone()).map_err(|e| e.to_string())?;
    parsed.check()?;
    Ok(ask)
}

/// One computer as the page shows it: its state in a word, and how to
/// reach it
pub fn shown(c: &Value, username: &str) -> Value {
    // a disk not made larger keeps nothing from running
    let not_larger = c["resizeFailed"] == true;
    let failed = c["failed"].as_str().filter(|f| !f.is_empty());
    let state = if c["purging"] == true {
        "purging"
    } else if c["trashed"].as_u64().unwrap_or(0) != 0 {
        "trash"
    } else if c["unmade"] == true || (failed.is_some() && !not_larger) {
        "failed"
    } else {
        match (c["pending"].as_str(), c["running"] == true) {
            (Some("create" | "start" | "restore"), _) => "starting",
            (Some("stop" | "delete" | "restart"), _) => "stopping",
            (_, true) => "running",
            _ => "stopped",
        }
    };
    let me = commonty_control_worker::compute::label(username);
    let name = c["name"].as_str().unwrap_or("");
    let gb = |k: &str| (c[k].as_u64().unwrap_or(0) as f64 / GIB as f64 * 100.0).round() / 100.0;
    json!({
        "id": c["id"], "name": name, "os": c["os"], "box": c["box"],
        "kind": c["kind"].as_str().unwrap_or(commonty_control_worker::compute::KIND_COMPUTER),
        "cores": c["cpuMillis"].as_u64().unwrap_or(0) as f64 / 1000.0,
        "memory": gb("memory"),
        "system": gb("rootBytes"),
        "home": gb("homeBytes"),
        "state": state,
        // the order its box has yet to answer, if any
        "pending": c["pending"],
        "failed": failed.filter(|_| !not_larger),
        // why its disk was not made larger, until it is
        "notLarger": failed.filter(|_| not_larger),
        // on one of the member's own boxes, or someone else's
        "ours": c["ours"] == true,
        "address": format!("{name}.{me}.internal"),
        "user": login(username),
    })
}

/// The controller's `computer-change`: `what`, and for a `resize` the one
/// disk, in GB, the page asks for
fn change(id: &str, what: &str, action: &Value) -> Result<Value, String> {
    let mut c = json!({ "id": id, "do": what });
    if what == "resize" {
        c["disk"] = json!(action["disk"].as_u64().filter(|d| (MIN_DISK..=16384).contains(d)).ok_or("how large")? * GIB);
    }
    Ok(c)
}

/// Only computers: a game server is a VM too, but the Games service shows it
pub fn computers_only(list: &Value, username: &str) -> Vec<Value> {
    list["computers"].as_array().into_iter().flatten()
        .filter(|c| c["kind"].as_str().unwrap_or(commonty_control_worker::compute::KIND_COMPUTER) == commonty_control_worker::compute::KIND_COMPUTER)
        .map(|c| shown(c, username)).collect()
}

/// The list as the page takes it, from the controller's answer
pub fn list_shown(all: &Value, username: &str) -> Value {
    json!({ "computers": computers_only(all, username), "room": room(all), "images": offered(all) })
}

/// The largest computer each choice allows now with each system offered, as
/// the page shows it: cores, GB and the box. A controller from before `rooms`
/// says NixOS's alone, which then stands for all.
pub fn room(list: &Value) -> Value {
    let one = |r: &Value| {
        if r.is_null() {
            return Value::Null;
        }
        json!({ "cores": r["cpuMillis"].as_u64().unwrap_or(0) as f64 / 1000.0,
            "memory": ((r["memory"].as_u64().unwrap_or(0) >> 20) as f64 / 1024.0 * 10.0).floor() / 10.0, "box": r["box"] })
    };
    let of = |os: &Value| match list.get("rooms") {
        Some(rooms) => rooms[os.as_str().unwrap_or("")].clone(),
        None => list["room"].clone(),
    };
    offered(list).as_array().into_iter().flatten().map(|i| {
        let r = of(&i["base"]);
        (i["id"].as_str().unwrap_or("").to_string(), json!({ "any": one(&r["any"]), "mine": one(&r["mine"]) }))
    }).collect::<serde_json::Map<_, _>>().into()
}

/// What of the member's allowance on other people's boxes is free, and what
/// takes the rest, each by the controller's rule (games.rs `charge`): a
/// computer there its size while out of Trash, a game server there what its
/// chip-ins leave while it runs, and what the member gave to others'
/// servers. `list` is the controller's `computers`, `games` its `games`
pub fn allowance_shown(list: &Value, games: &Value) -> Value {
    let n = |v: &Value, k: &str| v[k].as_u64().unwrap_or(0);
    let row = |kind: &str, c: &Value, cpu: u64, memory: u64| json!({ "kind": kind, "id": c["id"], "name": c["name"], "owner": c["owner"],
        "cores": cpu as f64 / 1000.0, "memory": ((memory >> 20) as f64 / 1024.0 * 100.0).round() / 100.0 });
    let there = |c: &&Value| c["ours"] != true && n(c, "trashed") == 0;
    let each = |v: &Value, k: &str| v[k].as_array().cloned().unwrap_or_default();
    let mut takes: Vec<Value> = each(list, "computers").iter().filter(there)
        .filter(|c| c["kind"].as_str().unwrap_or(commonty_control_worker::compute::KIND_COMPUTER) == commonty_control_worker::compute::KIND_COMPUTER)
        .map(|c| row("computer", c, n(c, "cpuMillis"), n(c, "memory"))).collect();
    takes.extend(each(games, "games").iter().filter(there).filter(|g| g["running"] == true)
        .map(|g| row("game", g, n(g, "cpuMillis").saturating_sub(n(&g["chipped"], "cpuMillis")), n(g, "memory").saturating_sub(n(&g["chipped"], "memory")))));
    takes.extend(each(games, "chippedIn").iter().map(|g| row("given", g, n(&g["mine"], "cpuMillis"), n(&g["mine"], "memory"))));
    takes.retain(|t| t["cores"] != 0.0 || t["memory"] != 0.0);
    // a controller that says no allowance is told from one with none free
    let free = &games["elsewhere"]["free"];
    let free = if free.is_object() { row("", free, n(free, "cpuMillis"), n(free, "memory")) } else { Value::Null };
    json!({ "free": free, "takes": takes })
}

/// The box's word on what a computer is doing now, as the page shows it
pub fn now_shown(v: &Value, connects: &[u64]) -> Value {
    let mut events: Vec<Value> = v["events"].as_array().cloned().unwrap_or_default();
    // larger disks since it last started: its system uses the space from its
    // next start (its box keeps these in the order they happened)
    let last = events.iter().rev().find_map(|e| e["what"].as_str().filter(|w| ["created", "started", "rebuilt", "resized", "box-restarted", "box-updated"].contains(w)));
    let grown = v["running"] == true && last == Some("resized");
    events.extend(connects.iter().map(|at| json!({ "at": at, "what": "connected" })));
    events.sort_by_key(|e| std::cmp::Reverse(e["at"].as_u64().unwrap_or(0)));
    events.truncate(12);
    json!({
        "running": v["running"], "since": v["since"], "cpu": v["cpu"], "cores": v["cpuMillis"].as_u64().unwrap_or(0) as f64 / 1000.0,
        "memory": v["memory"], "system": v["root"], "home": v["home"], "events": events, "grown": grown,
    })
}

/// What an AppImage's own launcher sets for the app's libraries, Python,
/// Perl, GTK and GStreamer, and which would break any program started from
/// it: Ubuntu's gnome-terminal is a Python script, and with the AppImage's
/// PYTHONHOME it dies before it draws (2026-12-19, Open terminal did
/// nothing). Path lists keep their entries outside the AppImage
#[cfg(target_os = "linux")]
const APPIMAGE_ONLY: &[&str] = &[
    "APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_THEME", "GTK_MODULES", "GDK_BACKEND", "GST_REGISTRY_REUSE_PLUGIN_SCANNER", "PYTHONDONTWRITEBYTECODE",
];

/// The environment for a program the app starts for the person, as the
/// desktop would give it: without what an AppImage set for the app alone
#[cfg(target_os = "linux")]
pub fn desktop_env(vars: impl IntoIterator<Item = (String, String)>) -> (Vec<(String, String)>, Vec<String>) {
    let vars: Vec<(String, String)> = vars.into_iter().collect();
    let Some(dir) = vars.iter().find(|(k, _)| k == "APPDIR").map(|(_, v)| v.trim_end_matches('/').to_string()).filter(|d| d.len() > 1) else {
        return (vars, vec![]);
    };
    let (mut keep, mut drop) = (vec![], vec![]);
    for (k, v) in vars {
        if APPIMAGE_ONLY.contains(&k.as_str()) {
            drop.push(k);
        } else if v.contains(&dir) {
            let rest: Vec<&str> = v.split(':').filter(|p| !p.is_empty() && !p.starts_with(&dir)).collect();
            // a list, of which some was the system's
            if v.contains(':') && !rest.is_empty() {
                keep.push((k, rest.join(":")));
            } else {
                drop.push(k);
            }
        } else {
            keep.push((k, v));
        }
    }
    (keep, drop)
}

/// how long a terminal has to fail before it counts as opened: a terminal
/// that hands the window to its server (gnome-terminal) has left by then,
/// one that runs the window itself (xterm) is still there
#[cfg(target_os = "linux")]
const TERMINAL_FAILS_WITHIN: std::time::Duration = std::time::Duration::from_millis(1500);

/// A started program, waited on until it fails or the time is up: Ok once
/// it ran that long or left without an error, else what it said
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub fn started(mut child: std::process::Child, within: std::time::Duration) -> Result<(), String> {
    use std::io::Read;
    let until = std::time::Instant::now() + within;
    loop {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => return Ok(()),
            Ok(Some(st)) => {
                let mut said = String::new();
                if let Some(mut e) = child.stderr.take() {
                    let _ = (&mut e).take(8 << 10).read_to_string(&mut said);
                }
                let line = said.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("").chars().take(200).collect::<String>();
                return Err(if line.is_empty() { format!("it stopped ({st})") } else { line });
            }
            Ok(None) if std::time::Instant::now() >= until => {
                // still running: its window is open; what it says read
                // away (a full pipe would stop it) and it reaped when it ends
                std::thread::spawn(move || {
                    if let Some(mut e) = child.stderr.take() {
                        let _ = std::io::copy(&mut e, &mut std::io::sink());
                    }
                    let _ = child.wait();
                });
                return Ok(());
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// The line run in the terminal: the command, and should it fail, the
/// window kept open with its error until the person closes it
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn ssh_script() -> &'static str {
    r#""$0" computer ssh "$1"; s=$?; if [ "$s" -ne 0 ]; then printf '\ncommonty computer ssh %s stopped (%s). Press Enter to close.\n' "$1" "$s"; read -r _; fi"#
}

/// Opens `name`'s SSH in a terminal on Linux: each terminal in turn until
/// one opens, `cmd` the commonty command, `vars` the app's environment.
/// False when none of them is on this computer
#[cfg(target_os = "linux")]
pub fn open_terminal_linux(cmd: &std::path::Path, name: &str, terminals: Vec<(String, Vec<&'static str>)>, vars: Vec<(String, String)>) -> Result<bool, String> {
    let (vars, _) = desktop_env(vars);
    let path = vars.iter().find(|(k, _)| k == "PATH").map(|(_, v)| v.clone()).unwrap_or_default();
    let mut tried = vec![];
    for (t, how) in terminals {
        let Some(exe) = on_path_in(&t, &path) else { continue };
        let mut c = std::process::Command::new(&exe);
        c.args(&how).arg("sh").arg("-c").arg(ssh_script()).arg(cmd).arg(name);
        c.env_clear().envs(vars.iter().map(|(k, v)| (k, v)));
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
        match c.spawn().map_err(|e| e.to_string()).and_then(|child| started(child, TERMINAL_FAILS_WITHIN)) {
            Ok(()) => return Ok(true),
            Err(e) => tried.push(format!("{t}: {e}")),
        }
    }
    if tried.is_empty() {
        return Ok(false);
    }
    Err(format!("No terminal opened. {}", tried.join("; ")))
}

/// The terminals tried, in order, each with how it takes a command: the
/// person's own choice ($TERMINAL), then the system's default, then the
/// usual ones
#[cfg(target_os = "linux")]
pub fn terminals(chosen: Option<String>) -> Vec<(String, Vec<&'static str>)> {
    let mut t: Vec<(String, Vec<&'static str>)> = Vec::new();
    if let Some(c) = chosen.filter(|c| !c.is_empty() && !c.contains(char::is_whitespace)) {
        t.push((c, vec!["-e"]));
    }
    for (name, how) in [
        ("xdg-terminal-exec", vec![]),
        ("x-terminal-emulator", vec!["-e"]),
        ("gnome-terminal", vec!["--"]),
        ("ptyxis", vec!["--"]),
        ("kgx", vec!["--"]),
        ("konsole", vec!["-e"]),
        ("xfce4-terminal", vec!["-x"]),
        ("kitty", vec![]),
        ("alacritty", vec!["-e"]),
        ("wezterm", vec!["start", "--"]),
        ("foot", vec![]),
        ("xterm", vec!["-e"]),
    ] {
        t.push((name.to_string(), how));
    }
    t
}

/// Where a program is on a PATH
#[cfg(target_os = "linux")]
pub fn on_path_in(name: &str, path: &str) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let p = std::path::Path::new(name);
    let runnable = |f: &std::path::Path| f.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if p.is_absolute() {
        return runnable(p).then(|| p.to_path_buf());
    }
    std::env::split_paths(path).map(|d| d.join(name)).find(|f| runnable(f))
}

/// The commonty command, for a computer of this name
fn commonty_command(name: &str) -> Result<std::path::PathBuf, String> {
    if !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') || name.is_empty() {
        return Err("not a computer's name".into());
    }
    let cmd = commonty_agent::install::bin_dir().map_err(|e| e.to_string())?.join(if cfg!(windows) { "commonty.exe" } else { "commonty" });
    if !cmd.is_file() {
        return Err("Turn on Developer settings first: they put the commonty command on this computer".into());
    }
    Ok(cmd)
}

/// The same command as a terminal of the app's own runs it (terminal.rs)
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn command_here(name: &str) -> Result<std::process::Command, String> {
    let mut c = program_here(commonty_command(name)?);
    c.args(["computer", "ssh", name]);
    c.env("TERM", "xterm-256color").env("COLORTERM", "truecolor");
    Ok(c)
}

// a program of the system's, with the person's environment and not the app's
// own; what the app was started from says nothing of a terminal of its own
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn program_here(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut c = std::process::Command::new(program);
    let vars: Vec<(String, String)> = std::env::vars().collect();
    #[cfg(target_os = "linux")]
    let vars = desktop_env(vars).0;
    c.env_clear().envs(vars.into_iter().filter(|(k, _)| !["TERMINFO", "COLUMNS", "LINES"].contains(&k.as_str())));
    c
}

/// What runs on a computer (reach.rs): `reach` makes the way there and says
/// what listens; `reachOpen` puts one port on this device; `reachEnd` lets go
/// of all of it
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn reached(sitting: &Sitting, action: &Value, id: &str, name: &str) -> Result<Value, String> {
    use crate::reach::{Way, Ways};
    if action["do"] == "reachEnd" {
        sitting.memory(|w: &mut Ways| w.end(id));
        return Ok(json!({ "ended": true }));
    }
    let d = sitting.device();
    let way = sitting.memory(|w: &mut Ways| w.of(id)).ok_or("locked")?;
    if action["do"] == "reachOpen" {
        let port = action["port"].as_u64().and_then(|n| u16::try_from(n).ok()).filter(|p| *p > 0).ok_or("a port is a number up to 65535")?;
        let way = way.ok_or("not connected to it")?;
        let door = d.computer_door(id, name)?;
        return Ok(json!({ "here": way.open(&|| door.login(), port)? }));
    }
    let way = match way {
        Some(w) => w,
        // a lock meanwhile drops it, which ends it
        None => {
            let new = Way::start(d.computer_door(id, name)?.login())?;
            connected(&d.dir, &d.username()?, name, commonty_app_device::device::now());
            sitting.memory(|w: &mut Ways| w.add(id, new)).ok_or("locked")?
        }
    };
    // the next ask starts again
    way.look().inspect_err(|_| { sitting.memory(|w: &mut Ways| w.end(id)); })
}

/// What a login to one computer from here takes
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub struct Door<'a> {
    user: String,
    keys: Vec<ed25519_dalek::SigningKey>,
    carry: Box<dyn Fn(std::net::TcpStream) + 'a>,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Door<'_> {
    pub fn login(&self) -> crate::keys::Login<'_> {
        self.by(&self.keys)
    }
    pub fn by<'a>(&'a self, keys: &'a [ed25519_dalek::SigningKey]) -> crate::keys::Login<'a> {
        crate::keys::Login { ssh: program_here("ssh"), user: &self.user, keys, carry: &*self.carry }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn terminal_here(name: &str, cols: u16, rows: u16, sitting: &Sitting) -> Result<u64, String> {
    shown_here(crate::terminal::run(command_here(name)?, cols, rows)?, sitting)
}

// an open one, held until the page closes it or a lock ends it: its number
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn shown_here((one, typing): (std::sync::Arc<crate::terminal::One>, crate::terminal::Typing), sitting: &Sitting) -> Result<u64, String> {
    let n = sitting.memory(|t: &mut crate::terminal::Terminals| t.add(&one)).unwrap_or_else(|| Err("locked".into()));
    if n.is_err() {
        one.end(9);
        return n;
    }
    let device = sitting.device();
    device.behind("computers", move |_| typing.run());
    device.behind("computers", move |s| one.read(|| {
        if let Some(tell) = s.device().page.get().filter(|_| s.now()) {
            tell(&["computers-terminal"]);
        }
    }));
    n
}

/// A computer's desktop (desktop.rs): `desktop` says whether it has one,
/// `desktopInstall` puts one there, `desktopOpen` opens its screen, whose
/// number the page uses as a terminal's, `desktopEnd` ends all that runs on it
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn desktop(sitting: &Sitting, what: &str, id: &str, name: &str) -> Result<Value, String> {
    let d = sitting.device();
    let door = d.computer_door(id, name)?;
    let who = d.username()?;
    let v = match what {
        "desktopOpen" => json!({ "terminal": shown_here(crate::desktop::open(door.login())?, sitting)? }),
        "desktopInstall" => {
            let v = crate::desktop::told(door.login(), "install")?;
            crate::wished::over(sitting, &who, id);
            v
        }
        "desktopEnd" => crate::desktop::told(door.login(), "end")?,
        _ => {
            let v = crate::desktop::told(door.login(), "state")?;
            // made with one: it is on its way before the page asks for it
            match (v["state"].as_str(), crate::wished::of(sitting, &who, id)) {
                (Some("none"), (true, _)) => crate::desktop::told(door.login(), "install")?,
                (Some("failed"), (true, true)) => json!({ "state": "installing" }),
                _ => v,
            }
        }
    };
    connected(&d.dir, &who, name, commonty_app_device::device::now());
    Ok(v)
}

/// What the page tells and asks of a terminal by its number; `memory` gives
/// the open ones
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn terminal_told(action: &Value, memory: impl Fn(&mut dyn FnMut(&mut crate::terminal::Terminals))) -> Result<Value, String> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let n = action["terminal"].as_u64().ok_or("which terminal")?;
    let size = |k: &str| action[k].as_u64().and_then(|n| u16::try_from(n).ok()).filter(|n| (1..=1000).contains(n)).ok_or("no such size");
    let mut one = Err("locked".to_string());
    memory(&mut |t| one = t.of(n));
    match action["do"].as_str().unwrap_or("") {
        "terminalTake" => {
            let t = one?.take();
            return Ok(json!({ "data": b64.encode(t.data), "ended": t.ended, "why": t.why }));
        }
        "terminalType" => one?.typed(b64.decode(action["data"].as_str().unwrap_or_default()).map_err(|e| e.to_string())?)?,
        "terminalSize" => one?.resize(size("cols")?, size("rows")?)?,
        _ => memory(&mut |t| t.close(n)),
    }
    Ok(Value::Null)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
const NOT_HERE: &str = "A computer's terminal in the app is on Linux and Mac only";

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn terminal_here(_: &str, _: u16, _: u16, _: &Sitting) -> Result<u64, String> {
    Err(NOT_HERE.into())
}

/// The person's terminal, running `commonty computer ssh <name>`; an error
/// that says why when none opened, false when this computer has none known
pub fn open_terminal(name: &str) -> Result<bool, String> {
    let cmd = commonty_command(name)?;
    #[cfg(target_os = "linux")]
    {
        open_terminal_linux(&cmd, name, terminals(std::env::var("TERMINAL").ok()), std::env::vars().collect())
    }
    // a .command file opens in the person's terminal (Terminal, or the one
    // they chose for such files) with no permission to script it asked for
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join("commonty-terminal");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join(format!("{name}.command"));
        let q = format!("'{}'", cmd.display().to_string().replace('\'', "'\\''"));
        let body = format!("#!/bin/sh\nset -- {q} {name}\n{}\n", ssh_script().replace("\"$1\"", "\"$2\"").replace("\"$0\"", "\"$1\""));
        std::fs::write(&file, body).map_err(|e| e.to_string())?;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        let child = std::process::Command::new("/usr/bin/open").arg(&file)
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped())
            .spawn().map_err(|e| format!("open: {e}"))?;
        started(child, std::time::Duration::from_secs(5)).map(|()| true).map_err(|e| format!("Terminal did not open: {e}"))
    }
    // a console of its own (Windows Terminal where it is the default),
    // opened by `start` so it has the console's own input and output, and
    // kept open after, so an error stays to be read
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let line = format!("/D /C start \"\" cmd.exe /D /K \"\"{}\" computer ssh {name}\"", cmd.display());
        let child = std::process::Command::new("cmd.exe").raw_arg(line).creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped())
            .spawn().map_err(|e| format!("Could not open a console: {e}"))?;
        started(child, std::time::Duration::from_secs(5)).map(|()| true).map_err(|e| format!("The console did not open: {e}"))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = cmd;
        Err("Open terminal is on computers, not phones; copy the command instead".into())
    }
}

/// connections kept per computer, for its activity
const CONNECTS: usize = 10;
const CONNECTS_FILE: &str = "computer-connects.json";

/// When this device last connected to each computer, by account and name
fn connects(dir: &std::path::Path) -> BTreeMap<String, Vec<u64>> {
    std::fs::read(dir.join(CONNECTS_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn connected(dir: &std::path::Path, who: &str, name: &str, at: u64) {
    let mut all = connects(dir);
    let l = all.entry(format!("{who}/{name}")).or_default();
    l.push(at);
    let extra = l.len().saturating_sub(CONNECTS);
    l.drain(..extra);
    if let Ok(b) = serde_json::to_vec(&all) {
        let _ = std::fs::write(dir.join(CONNECTS_FILE), b);
    }
}

/// What computers.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait ComputersExt {
    fn controller_key(&self) -> Result<std::sync::Arc<dyn DeviceKey>, String>;
    fn computer_call(&self, op: &str, payload: String) -> Result<Value, String>;
    fn computers(&self, action: &Value) -> Result<Value, String>;
    fn computers_in(&self, sitting: &Sitting, action: &Value) -> Result<Value, String>;
    fn computers_listed(&self, sitting: &Sitting, username: &str) -> Result<(Value, Option<String>), String>;
    fn keep_computers(&self, username: &str, all: &Value);
    fn computers_kept(&self, username: &str) -> Option<Value>;
    fn nows_kept(&self, sitting: &Sitting, username: &str) -> Value;
    fn keep_now(&self, sitting: &Sitting, username: &str, id: &str, v: &Value);
    fn seal_kept(&self, file: &str, v: &Value);
    fn unsealed(&self, file: &str, username: &str) -> Option<Value>;
    fn computer_by_id(&self, sitting: &Sitting, username: &str, id: &str) -> Result<Value, String>;
    fn computer_now(&self, sitting: &Sitting, username: &str, id: &str) -> Result<Value, String>;
    fn computer_box_ask(&self, sitting: &Sitting, username: &str, id: &str, save: Option<&Value>, wait: std::time::Duration) -> Result<(String, Value), String>;
    fn computer_changed(&self, sitting: &Sitting, username: &str, change: &Value) -> Result<Value, String>;
    fn computer_made(&self, sitting: &Sitting, username: &str, action: &Value, disks: Option<(u64, u64)>) -> Result<Value, String>;
    fn computer_address(&self, name: &str) -> Result<(String, Value), String>;
    fn computers_agent(&self, req: commonty_agent::proto::Request) -> Result<commonty_agent::server::Reply, String>;
    fn devices_gone(&self) -> Result<std::collections::BTreeSet<u64>, String>;
    fn computer_id(&self, name: &str) -> Result<String, String>;
    fn computer_keys(&self) -> Result<(Vec<crate::keys::Kept>, Option<String>), String>;
    fn computer_key_add(&self, key: &crate::keys::Kept) -> Result<(), String>;
    fn computer_offers(&self, id: &str) -> Result<Vec<ed25519_dalek::SigningKey>, String>;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn computer_door(&self, id: &str, name: &str) -> Result<Door<'_>, String>;
}

impl ComputersExt for Device {
    // the device key for the controller: the one kept for this sitting,
    // so a sync holding the client never holds up the page
    fn controller_key(&self) -> Result<std::sync::Arc<dyn DeviceKey>, String> {
        match self.this_sitting().and_then(|s| s.memory(|k: &mut KeptKey| k.0.clone())).flatten() {
            Some(k) => Ok(k),
            None => self.with_client(|c| Ok(c.device_key())),
        }
    }

    fn computer_call(&self, op: &str, payload: String) -> Result<Value, String> {
        let control = Control::from_fleet()?;
        let key = self.controller_key()?;
        let device = hex::encode(key.public());
        let answer = control.call(&|m| key.sign(m), &device, op, payload)?;
        serde_json::from_str(&answer).map_err(|e| e.to_string())
    }

    /// The window's `computers` command
    fn computers(&self, action: &Value) -> Result<Value, String> {
        // nothing while locked, and nothing of an answer whose sitting ended
        // before it was ready
        let sitting = self.this_sitting().ok_or("locked")?;
        let out = self.computers_in(&sitting, action);
        if sitting.now() { out } else { Err("locked".into()) }
    }

    fn computers_in(&self, sitting: &Sitting, action: &Value) -> Result<Value, String> {
        let username = self.username()?;
        match action["do"].as_str().unwrap_or("") {
            // the controller asked when due; the last list with why a newer
            // one did not come, when it did not
            "list" => {
                let (all, error) = self.computers_listed(sitting, &username)?;
                let mut v = list_shown(&all, &username);
                v["nows"] = self.nows_kept(sitting, &username);
                if let Some(e) = error {
                    v["error"] = json!(e);
                }
                Ok(v)
            }
            // the last list given, from this device alone and at once: the
            // page draws it while the controller is asked (null: none yet)
            "known" => {
                let mem = LIST.with(|| sitting.stands(), |l| l.good(&username)).ok_or("locked")?;
                let all = match mem {
                    Some(v) => Some(v),
                    None => self.computers_kept(&username).inspect(|v| {
                        LIST.with(|| sitting.stands(), |l| l.keep_good(&username, v.clone()));
                    }),
                };
                Ok(all.map(|a| {
                    let mut v = list_shown(&a, &username);
                    v["nows"] = self.nows_kept(sitting, &username);
                    v
                }).unwrap_or(Value::Null))
            }
            // with a desktop: installed once it has started
            "create" => {
                let c = self.computer_made(sitting, &username, action, None)?;
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                if let Some(id) = c["id"].as_str().filter(|_| action["desktop"] == true) {
                    crate::wished::wish(sitting, &username, id);
                }
                Ok(shown(&c, &username))
            }
            "now" => {
                let id = action["id"].as_str().ok_or("which computer")?;
                let now = self.computer_now(sitting, &username, id);
                // the page keeps its last look when this fails: said here, once per cause
                let why = match &now {
                    Err(e) => format!("not known: {e}"),
                    Ok(v) if v["running"] == true && (v["cpu"].is_null() || v["memory"]["used"].is_null()) => "its box gave no CPU or memory".into(),
                    Ok(_) => String::new(),
                };
                if !why.is_empty() && sitting.memory(|Said(last)| *last != why) == Some(true) {
                    eprintln!("computers: what one is doing now: {why}");
                }
                sitting.memory(|Said(last)| *last = why);
                let mut v = now?;
                v["at"] = json!(commonty_app_device::device::now());
                self.keep_now(sitting, &username, id, &v);
                Ok(v)
            }
            // this device's SSH key, and when each computer was last opened
            // from here: the controller does not say whose keys one lets in
            "access" => {
                let mut v = key_shown(&self.ssh_key()?);
                let all = connects(&self.dir);
                let list = self.computers_listed(sitting, &username)?.0;
                let opened: serde_json::Map<String, Value> = computers_only(&list, &username).iter()
                    .filter_map(|c| Some((c["id"].as_str()?.to_string(), json!(all.get(&format!("{username}/{}", c["name"].as_str()?))?.last()?)))).collect();
                // of one computer: the key of its own, once the account has one
                if let Some(id) = action["id"].as_str() {
                    let (all, _) = self.computer_keys()?;
                    v["its"] = all.iter().any(|k| k.of == id).then(|| crate::keys::offered(&all, id, None).first().map(key_shown)).flatten().unwrap_or(Value::Null);
                }
                v["opened"] = json!(opened);
                Ok(v)
            }
            "allowance" => {
                let (games, error) = paced_list(&GAMES, || sitting.stands(), &username, commonty_app_device::device::now(), || self.computer_call("games", "null".into()))?;
                let (list, late) = self.computers_listed(sitting, &username)?;
                let mut v = allowance_shown(&list, &games);
                if let Some(e) = error.or(late) {
                    v["error"] = json!(e);
                }
                Ok(v)
            }
            "terminal" => {
                let id = action["id"].as_str().ok_or("which computer")?;
                let c = self.computer_by_id(sitting, &username, id)?;
                Ok(json!({ "opened": open_terminal(c["name"].as_str().unwrap_or_default())? }))
            }
            // the same in the app's own terminal: its number, then what it
            // prints, what is typed, its size and its end by that number
            "terminalHere" => {
                let id = action["id"].as_str().ok_or("which computer")?;
                let c = self.computer_by_id(sitting, &username, id)?;
                let size = |k: &str, or: u16| action[k].as_u64().and_then(|n| u16::try_from(n).ok()).unwrap_or(or).min(1000);
                let n = terminal_here(c["name"].as_str().unwrap_or_default(), size("cols", 80), size("rows", 24), sitting)?;
                Ok(json!({ "terminal": n }))
            }
            "reach" | "reachOpen" | "reachEnd" => {
                let id = action["id"].as_str().ok_or("which computer")?;
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                {
                    let c = self.computer_by_id(sitting, &username, id)?;
                    reached(sitting, action, id, c["name"].as_str().unwrap_or_default())
                }
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                Err(format!("{id}: not on this system yet"))
            }
            what @ ("desktop" | "desktopInstall" | "desktopOpen" | "desktopEnd") => {
                let id = action["id"].as_str().ok_or("which computer")?;
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                {
                    let c = self.computer_by_id(sitting, &username, id)?;
                    desktop(sitting, what, id, c["name"].as_str().unwrap_or_default())
                }
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                Err(format!("{id}: {what} is not on this system yet"))
            }
            "terminalTake" | "terminalType" | "terminalSize" | "terminalClose" => {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                return terminal_told(action, |f| { sitting.memory(|t: &mut crate::terminal::Terminals| f(t)); });
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                Err(NOT_HERE.into())
            }
            what @ ("start" | "stop" | "restart" | "rebuild" | "resize" | "delete" | "restore" | "purge") => {
                let id = action["id"].as_str().ok_or("which computer")?;
                let c = self.computer_changed(sitting, &username, &change(id, what, action)?)?;
                if c["purged"] == true {
                    return Ok(json!({ "id": id, "state": "gone" }));
                }
                Ok(shown(&c, &username))
            }
            "saves" | "savesKept" | "saveNow" | "saveSize" | "deleteSaves" | "goBack" | "createFrom" => kept::told(self, sitting, &username, action),
            other => Err(format!("{other:?}: not a computers action")),
        }
    }

    // a new one, through the controller; `disks`: those of the save it is for
    fn computer_made(&self, sitting: &Sitting, username: &str, action: &Value, disks: Option<(u64, u64)>) -> Result<Value, String> {
        let mut id = [0u8; 8];
        getrandom::getrandom(&mut id).map_err(|e| e.to_string())?;
        // a key of its own, in the account's storage before there is a computer
        let key = crate::keys::made(&hex::encode(id), commonty_app_device::device::now(), self.devices_gone()?)?;
        let mut ask = ask(&hex::encode(id), username, &crate::keys::line(&key.key), action)?;
        if let Some((root, home)) = disks {
            ask["rootBytes"] = json!(root);
            ask["homeBytes"] = json!(home);
        }
        self.computer_key_add(&key)?;
        let c = self.computer_call("computer-create", ask.to_string())?;
        LIST.with(|| sitting.stands(), |l| l.changed(username, commonty_app_device::device::now(), &c));
        GAMES.with(|| sitting.stands(), |l| l.changed(username, commonty_app_device::device::now(), &c));
        Ok(c)
    }

    // an order for one of them (`change`), through the controller
    fn computer_changed(&self, sitting: &Sitting, username: &str, change: &Value) -> Result<Value, String> {
        let c = self.computer_call("computer-change", change.to_string())?;
        LIST.with(|| sitting.stands(), |l| l.changed(username, commonty_app_device::device::now(), &c));
        GAMES.with(|| sitting.stands(), |l| l.changed(username, commonty_app_device::device::now(), &c));
        Ok(c)
    }

    // the controller's list as paced (paced_list), kept on the device when new
    fn computers_listed(&self, sitting: &Sitting, username: &str) -> Result<(Value, Option<String>), String> {
        paced_list(&LIST, || sitting.stands(), username, commonty_app_device::device::now(), || {
            let all = self.computer_call("computers", "null".into())?;
            self.keep_computers(username, &all);
            Ok(all)
        })
    }

    fn keep_computers(&self, username: &str, all: &Value) {
        self.seal_kept(KEPT_LIST, &json!({ "who": username, "list": all }));
    }

    fn seal_kept(&self, file: &str, v: &Value) {
        let Ok(key) = self.controller_key() else { return };
        let plain = Zeroizing::new(v.to_string());
        let Ok(sealed) = commonty_storage::keys::seal_to(&key.seal_public(), plain.as_bytes()) else { return };
        if let Err(e) = commonty_storage::boxes::atomic_write(&self.dir, file, &sealed, None) {
            eprintln!("computers: {file} not written: {e}");
        }
    }

    fn computers_kept(&self, username: &str) -> Option<Value> {
        self.unsealed(KEPT_LIST, username).map(|v| v["list"].clone())
    }

    // what this account kept on the device, with only the key kept for this
    // sitting: never waits on the client
    fn unsealed(&self, file: &str, username: &str) -> Option<Value> {
        let key = self.this_sitting()?.memory(|k: &mut KeptKey| k.0.clone())??;
        let sealed = std::fs::read(self.dir.join(file)).ok()?;
        let plain = Zeroizing::new(key.unseal(&sealed).ok()?);
        let v: Value = serde_json::from_slice(&plain).ok()?;
        (v["who"] == username).then_some(v)
    }

    // what each computer was doing when its box last said, by id, each with
    // its `at`: this sitting's, or the ones kept on the device
    fn nows_kept(&self, sitting: &Sitting, username: &str) -> Value {
        let had = sitting.memory(|k: &mut KeptNows| k.who == username).unwrap_or(false);
        if !had {
            let kept = self.unsealed(KEPT_NOWS, username).and_then(|v| v["nows"].as_object().cloned()).unwrap_or_default();
            sitting.memory(|k: &mut KeptNows| {
                if k.who != username {
                    *k = KeptNows { who: username.into(), by: kept, wrote: 0 };
                }
            });
        }
        sitting.memory(|k: &mut KeptNows| Value::Object(k.by.clone())).unwrap_or_else(|| json!({}))
    }

    // the newest word on one, in memory at once and on the device at most
    // once in NOWS_EVERY: an open page looks every few seconds
    fn keep_now(&self, sitting: &Sitting, username: &str, id: &str, v: &Value) {
        self.nows_kept(sitting, username);
        let listed = LIST.with(|| sitting.stands(), |l| l.good(username)).flatten();
        let write = sitting.memory(|k: &mut KeptNows| k.keep(id, v, listed.as_ref(), commonty_app_device::device::now())).flatten();
        if let Some(by) = write {
            self.seal_kept(KEPT_NOWS, &json!({ "who": username, "nows": by }));
        }
    }

    // one of the member's computers by id, as the controller last said
    fn computer_by_id(&self, sitting: &Sitting, username: &str, id: &str) -> Result<Value, String> {
        let (all, _) = self.computers_listed(sitting, username)?;
        one_computer(&all, id).ok_or_else(|| "no computer of yours by that id".into())
    }

    /// What one of the member's computers is doing now, asked of the box it
    /// runs on over the transport (commonty_storage_net::compute_now), with
    /// this device's own connections to it
    fn computer_now(&self, sitting: &Sitting, username: &str, id: &str) -> Result<Value, String> {
        // the list this device has names its box: a look never waits for the
        // controller, which the page asks beside it
        let (name, v) = self.computer_box_ask(sitting, username, id, None, NOW_WAIT)?;
        let mine = connects(&self.dir).remove(&format!("{username}/{name}")).unwrap_or_default();
        Ok(now_shown(&v, &mine))
    }

    // one ask of the box a computer is on: what it does now, or `save`, one
    // of its saves' asks (saves.rs). The computer's name, and the answer
    fn computer_box_ask(&self, sitting: &Sitting, username: &str, id: &str, save: Option<&Value>, wait: std::time::Duration) -> Result<(String, Value), String> {
        let have = LIST.with(|| sitting.stands(), |l| l.good(username)).flatten().and_then(|l| one_computer(&l, id));
        let c = match have {
            Some(c) => c,
            None => self.computer_by_id(sitting, username, id)?,
        };
        let name = c["name"].as_str().unwrap_or_default().to_string();
        let key: [u8; 32] = hex::decode(c["boxKey"].as_str().unwrap_or_default()).ok().and_then(|k| k.try_into().ok())
            .ok_or("its box is not known yet")?;
        let node = format!("{name}.{}", commonty_control_worker::compute::label(username));
        let (addr, t, rt) = self.with_client(|cl| self.net.box_dial_key(cl, &key).ok_or_else(|| "not connected to the fleet".to_string()))?;
        let most = if save.is_some() { 8 << 20 } else { 64 << 10 };
        let mut ask = json!({ "node": node });
        if let Some(s) = save {
            ask["save"] = s.clone();
            ask["id"] = json!(id);
        }
        let ask = ask.to_string();
        let got = commonty_app_device::net::off_runtime(|| rt.block_on(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            tokio::time::timeout(wait, async {
                let conn = t.dial(&addr, commonty_storage_net::compute_now::ALPN).await.map_err(|e| e.to_string())?;
                let mut s = conn.open().await.map_err(|e| e.to_string())?;
                s.send.write_all(ask.as_bytes()).await.map_err(|e| e.to_string())?;
                s.send.shutdown().await.map_err(|e| e.to_string())?;
                let mut out = Vec::new();
                (&mut s.recv).take(most).read_to_end(&mut out).await.map_err(|e| e.to_string())?;
                Ok::<_, String>(out)
            }).await.map_err(|_| "its box did not answer".to_string())?
        }))?;
        let v: Value = serde_json::from_slice(&got).map_err(|_| "its box said something else".to_string())?;
        if let Some(e) = v.get("error") {
            return Err(e.as_str().unwrap_or("its box refused").to_string());
        }
        Ok((name, v))
    }

    /// Every key to the account's computers in its storage, and why one of
    /// them did not come
    fn computer_keys(&self) -> Result<(Vec<crate::keys::Kept>, Option<String>), String> {
        self.with_client(|c| {
            let (mut out, mut wrong) = (vec![], None);
            for l in c.list_under(crate::keys::FOLDER) {
                match c.get(&l.name).map(Zeroizing::new) {
                    Ok(b) => out.extend(crate::keys::read(&l.name, &b)),
                    Err(e) => wrong = Some(format!("a key in your storage did not come: {e}")),
                }
            }
            Ok((out, wrong))
        })
    }

    fn computer_key_add(&self, key: &crate::keys::Kept) -> Result<(), String> {
        self.by("computers").with_client_lent(|c| {
            c.put(&crate::keys::path(key), &crate::keys::written(key)).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())
        })
    }

    fn devices_gone(&self) -> Result<std::collections::BTreeSet<u64>, String> {
        self.with_client(|c| Ok(c.devices().into_iter().filter(|d| d.2).map(|d| d.0).collect()))
    }

    fn computer_offers(&self, id: &str) -> Result<Vec<ed25519_dalek::SigningKey>, String> {
        let (all, wrong) = self.computer_keys()?;
        if let Some(e) = wrong {
            eprintln!("computers: {e}");
        }
        Ok(crate::keys::offered(&all, id, Some(&self.ssh_key()?)))
    }

    fn computer_id(&self, name: &str) -> Result<String, String> {
        let list = self.computers(&json!({ "do": "list" }))?;
        list["computers"].as_array().and_then(|l| l.iter().find(|c| c["name"] == name)).and_then(|c| c["id"].as_str()).map(String::from)
            .ok_or_else(|| format!("{name}: no computer of yours by that name"))
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn computer_door(&self, id: &str, name: &str) -> Result<Door<'_>, String> {
        let (address, user) = self.computer_address(name)?;
        let user = user.as_str().filter(|u| !u.is_empty() && !u.starts_with('-')).ok_or("the controller named no login")?.to_string();
        let keys = self.computer_offers(id)?;
        // in the app where it is on the network there, else through the system
        let carry: Box<dyn Fn(std::net::TcpStream) + '_> = match self.privnet.reach(&address).zip(self.net.router()) {
            Some(((stack, ip), (_, rt, _))) => Box::new(move |s| {
                let (rt, stack) = (rt.clone(), stack.clone());
                let Ok(into) = s.try_clone() else { return };
                self.behind("computers", move |_| commonty_app_device::privnet::carry(&rt, &stack, (ip, 22).into(), Box::new(s), Box::new(crate::keys::Whole(into))));
            }),
            None => {
                let st = self.privnet.status(self.net.router().map(|r| r.0).as_ref());
                if !st["networks"].as_array().into_iter().flatten().any(|n| n["kind"] == "member" && n["joined"].get("system").is_some()) {
                    return Err(format!("{name} is not on a network this device is on"));
                }
                Box::new(move |s| {
                    let address = address.clone();
                    self.behind("computers", move |_| crate::keys::between(s, &address));
                })
            }
        };
        Ok(Door { user, keys, carry })
    }

    // one of the member's computers by name: its `.internal` address and login
    fn computer_address(&self, name: &str) -> Result<(String, Value), String> {
        let list = self.computers(&json!({ "do": "list" }))?;
        let c = list["computers"].as_array().and_then(|l| l.iter().find(|c| c["name"] == name).cloned())
            .ok_or_else(|| format!("{name}: no computer of yours by that name"))?;
        if matches!(c["state"].as_str(), Some("trash" | "purging")) {
            return Err(format!("{name} is in Trash"));
        }
        Ok((c["address"].as_str().unwrap_or_default().to_string(), c["user"].clone()))
    }

    /// Developer settings' Computers (docs/design/agent.md): the list, how
    /// to reach one's SSH, this device's key, and a login signed with it
    fn computers_agent(&self, req: commonty_agent::proto::Request) -> Result<commonty_agent::server::Reply, String> {
        use commonty_agent::proto::Request;
        use commonty_agent::server::Reply;
        match req {
            Request::ComputersList => {
                let v = self.computers(&json!({ "do": "list" }))?;
                Ok(Reply::Json(v["computers"].clone()))
            }
            // every key to try at one, this device's own by itself
            Request::ComputersKey { name } => {
                let mut v = key_shown(&self.ssh_key()?);
                if let Some(name) = name {
                    let id = self.computer_id(&name)?;
                    v["keys"] = self.computer_offers(&id)?.iter().map(|k| json!(hex::encode(k.verifying_key().to_bytes()))).collect();
                }
                Ok(Reply::Json(v))
            }
            Request::ComputersReach { name } => {
                let (address, user) = self.computer_address(&name)?;
                // on the member's network through the system: by name;
                // otherwise ssh's ProxyCommand asks computers.connect
                let router = self.net.router().map(|r| r.0);
                let st = self.privnet.status(router.as_ref());
                let system = st["networks"].as_array().into_iter().flatten()
                    .any(|n| n["kind"] == "member" && n["joined"].get("system").is_some());
                Ok(Reply::Json(json!({ "host": address, "user": user, "proxy": !system })))
            }
            Request::ComputersConnect { name } => {
                let (address, _) = self.computer_address(&name)?;
                connected(&self.dir, &self.username()?, &name, commonty_app_device::device::now());
                let (_, rt, _) = self.net.router().ok_or("not connected to the fleet")?;
                let (stack, ip) = self.privnet.reach(&address).ok_or_else(|| format!("{name} is not on a network this device is on"))?;
                Ok(Reply::Pipe(json!({ "host": address }), Box::new(move |from, into| {
                    commonty_app_device::privnet::carry(&rt, &stack, (ip, 22).into(), from, into);
                })))
            }
            Request::ComputersSign { data } => {
                let own = self.ssh_key()?;
                if let Ok(v) = login_signed(&data, &own) {
                    return Ok(Reply::Json(v));
                }
                self.computer_keys()?.0.iter().find_map(|k| login_signed(&data, &k.key).ok()).map(Reply::Json)
                    .ok_or_else(|| "not a public-key login for a key to your computers".into())
            }
            _ => Err("not a computers request".into()),
        }
    }
}

/// The list, asked for at the pace of `commonty_app_device::ask_pace`
#[derive(Default)]
pub struct Paced {
    /// the account it is for, when it was asked, and what came
    last: Option<(String, u64, Result<Value, String>)>,
    wait: u64,
    /// when this device last changed one, for that account
    changed: Option<(String, u64)>,
    /// the last list the controller gave, by account: kept through a
    /// failure, which only says why it is not newer (2026-12-20: one failed
    /// ask emptied the page for up to an hour)
    good: Option<(String, Value)>,
    /// the controller being asked: another look takes the last list
    asking: bool,
}

/// a computer with an order on its way to its box, or being purged
fn under_way(list: &Value) -> bool {
    list["computers"].as_array().into_iter().flatten().any(|c| c["pending"].is_string() || c["purging"] == true)
}

impl Paced {
    pub const fn new() -> Paced {
        Paced { last: None, wait: 0, changed: None, good: None, asking: false }
    }

    pub fn get(&mut self, who: &str, now: u64, ask: impl FnOnce() -> Result<Value, String>) -> Result<Value, String> {
        if let Some(answer) = self.due(who, now) {
            return answer;
        }
        let answer = ask();
        self.record(who, now, answer.clone());
        answer
    }

    /// The last answer while the controller is not to be asked yet
    fn due(&self, who: &str, now: u64) -> Option<Result<Value, String>> {
        let (w, at, answer) = self.last.as_ref()?;
        let busy = answer.as_ref().is_ok_and(under_way)
            && self.changed.as_ref().is_some_and(|(c, t)| c == who && now < t.saturating_add(BUSY_FOR));
        let every = if busy { LIST_BUSY_EVERY } else { self.wait.max(LIST_EVERY) };
        (w == who && now < at.saturating_add(every)).then(|| answer.clone())
    }

    fn record(&mut self, who: &str, now: u64, answer: Result<Value, String>) {
        self.wait = match &answer {
            Ok(_) => LIST_EVERY,
            Err(_) => (self.wait.max(LIST_EVERY / 2) * 2).min(LIST_MOST_WAIT),
        };
        if let Ok(v) = &answer {
            self.good = Some((who.to_string(), v.clone()));
        }
        self.last = Some((who.to_string(), now, answer));
    }

    /// The last list the controller gave this account
    pub fn good(&self, who: &str) -> Option<Value> {
        self.good.as_ref().filter(|(w, _)| w == who).map(|(_, v)| v.clone())
    }

    /// A list kept on the device, until the controller gives one
    pub fn keep_good(&mut self, who: &str, v: Value) {
        if self.good(who).is_none() {
            self.good = Some((who.to_string(), v));
        }
    }

    /// What a change answered is the newest word: kept as the list's
    pub fn changed(&mut self, who: &str, now: u64, c: &Value) {
        self.changed = Some((who.to_string(), now));
        if let Some((w, list)) = &mut self.good {
            if w == who {
                if let Some(all) = list["computers"].as_array_mut() {
                    all.retain(|x| x["id"] != c["id"]);
                    if c["purged"] != true {
                        all.push(c.clone());
                    }
                }
            }
        }
        if let Some((w, at, Ok(list))) = &mut self.last {
            if w == who {
                if let Some(all) = list["computers"].as_array_mut() {
                    all.retain(|x| x["id"] != c["id"]);
                    if c["purged"] != true {
                        all.push(c.clone());
                    }
                }
                *at = (*at).max(now.saturating_sub(LIST_EVERY / 2));
            }
        }
    }
}

// Why what a computer is doing now was not known, as the log last said
#[derive(Default)]
struct Said(String);
impl OfSitting for Said {
    const APP: &'static str = "computers";
}

static LIST: Held<Paced> = Held::new(Paced::new());
// the controller's `games`, which says what is free of the allowance
static GAMES: Held<Paced> = Held::new(Paced::new());

/// The list: the controller asked when due, never with `list` held while
/// it answers (2026-12-20: every look waited behind one slow ask); a failure
/// said beside the last list given, an error only when there is none
pub fn paced_list(list: &Held<Paced>, still: impl Fn() -> Option<u64>, who: &str, now: u64, ask: impl FnOnce() -> Result<Value, String>) -> Result<(Value, Option<String>), String> {
    let before = list.with(&still, |p| match (p.due(who, now), p.asking.then(|| p.good(who)).flatten()) {
        (Some(answer), _) => Some(answer),
        (None, Some(good)) => Some(Ok(good)),
        (None, None) => {
            p.asking = true;
            None
        }
    }).ok_or("locked")?;
    let answer = match before {
        Some(a) => a,
        None => {
            // asked again by the next look, a panic in `ask` included
            struct Asked<'a, F: Fn() -> Option<u64>>(&'a Held<Paced>, &'a F);
            impl<F: Fn() -> Option<u64>> Drop for Asked<'_, F> {
                fn drop(&mut self) {
                    self.0.with(self.1, |p| p.asking = false);
                }
            }
            let asked = Asked(list, &still);
            let a = ask();
            list.with(&still, |p| p.record(who, now, a.clone())).ok_or("locked")?;
            drop(asked);
            a
        }
    };
    match answer {
        Ok(v) => Ok((v, None)),
        Err(e) => match list.with(&still, |p| p.good(who)).flatten() {
            Some(v) => Ok((v, Some(e))),
            None => Err(e),
        },
    }
}

/// The device key kept for the sitting, as Photos' and Movies' keys are: the
/// controller asked without the client
#[derive(Default)]
struct KeptKey(Option<std::sync::Arc<dyn DeviceKey>>);
impl OfSitting for KeptKey {
    const APP: &'static str = "computers";
}

/// Unlocked: the device key kept for the sitting
pub fn keep_key(sitting: &Sitting, c: &commonty_storage::client::Client) {
    sitting.memory(|k: &mut KeptKey| k.0 = Some(c.device_key()));
}

/// Locked, by any way: the list of computers goes
pub fn forget(ended: u64) {
    LIST.forget(ended);
    GAMES.forget(ended);
}

// the last list, beside the device's files, sealed to its key
const KEPT_LIST: &str = "computers-kept";
// what each was doing at its last look, the same way
const KEPT_NOWS: &str = "computers-now-kept";
/// the least between two writes of KEPT_NOWS
const NOWS_EVERY: u64 = 60;

/// What each computer was doing when its box last said, by id
#[derive(Default)]
struct KeptNows {
    who: String,
    by: serde_json::Map<String, Value>,
    wrote: u64,
}
impl OfSitting for KeptNows {
    const APP: &'static str = "computers";
}

impl KeptNows {
    /// `v` kept as `id`'s newest, those no longer in the list dropped; what
    /// to write to the device when that is due
    fn keep(&mut self, id: &str, v: &Value, listed: Option<&Value>, now: u64) -> Option<serde_json::Map<String, Value>> {
        self.by.insert(id.into(), v.clone());
        if let Some(l) = listed {
            self.by.retain(|k, _| one_computer(l, k).is_some());
        }
        // a clock set back counts as due
        if self.wrote <= now && now < self.wrote.saturating_add(NOWS_EVERY) {
            return None;
        }
        self.wrote = now;
        Some(self.by.clone())
    }
}

/// The computer `id` in the controller's list, never a game server
fn one_computer(list: &Value, id: &str) -> Option<Value> {
    list["computers"].as_array()?.iter().find(|c| c["id"] == id)
        .filter(|c| c["kind"].as_str().unwrap_or(commonty_control_worker::compute::KIND_COMPUTER) == commonty_control_worker::compute::KIND_COMPUTER).cloned()
}

/// SSH's wire strings: a u32 length, then the bytes
fn ssh_string<'a>(b: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let s = b.get(4..4 + n)?;
    *b = &b[4 + n..];
    Some(s)
}

/// The bytes of a public-key login to sign (RFC 4252, 7): what an ssh
/// client asks its agent to sign. Only such a login, by `key`, for an
/// Ed25519 key, is ever signed: nothing else the key could vouch for
pub fn login_ok(data: &[u8], key: &[u8; 32]) -> Result<(), String> {
    let bad = || "not a public-key login for this device's key".to_string();
    let mut b = data;
    let session = ssh_string(&mut b).ok_or_else(bad)?;
    if session.is_empty() || b.first() != Some(&50) {
        return Err(bad());
    }
    b = &b[1..];
    let _user = ssh_string(&mut b).ok_or_else(bad)?;
    let service = ssh_string(&mut b).ok_or_else(bad)?;
    let method = ssh_string(&mut b).ok_or_else(bad)?;
    // OpenSSH 8.9 and later bind a login to the server's host key when the
    // server offers it: the same, then that key (PROTOCOL, 2.5)
    let bound = method == b"publickey-hostbound-v00@openssh.com";
    if service != b"ssh-connection" || !(method == b"publickey" || bound) || b.first() != Some(&1) {
        return Err(bad());
    }
    b = &b[1..];
    let alg = ssh_string(&mut b).ok_or_else(bad)?;
    let blob = ssh_string(&mut b).ok_or_else(bad)?;
    if bound && ssh_string(&mut b).is_none_or(|host| host.is_empty()) {
        return Err(bad());
    }
    let mut want = Vec::new();
    for part in [b"ssh-ed25519".as_slice(), key.as_slice()] {
        want.extend_from_slice(&(part.len() as u32).to_be_bytes());
        want.extend_from_slice(part);
    }
    if alg != b"ssh-ed25519" || blob != want.as_slice() || !b.is_empty() {
        return Err(bad());
    }
    Ok(())
}

/// This device's key as `commonty computer ssh` is told it
pub fn key_shown(key: &ed25519_dalek::SigningKey) -> Value {
    let raw = key.verifying_key().to_bytes();
    let key = openssh_public(&raw);
    // as ssh prints it
    let blob = key.split(' ').nth(1).and_then(|b| base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b).ok()).unwrap_or_default();
    let sum = <sha2::Sha256 as sha2::Digest>::digest(&blob);
    let print = format!("SHA256:{}", base64::Engine::encode(&base64::engine::general_purpose::STANDARD_NO_PAD, sum));
    json!({ "key": key, "raw": hex::encode(raw), "fingerprint": print })
}

/// The signature `commonty computer ssh` asks for: of a login by `key` alone
pub fn login_signed(data: &str, key: &ed25519_dalek::SigningKey) -> Result<Value, String> {
    use ed25519_dalek::Signer;
    let bytes = hex::decode(data).map_err(|_| "not hex")?;
    login_ok(&bytes, &key.verifying_key().to_bytes())?;
    Ok(json!({ "signature": hex::encode(key.sign(&bytes).to_bytes()) }))
}

/// what a box has to answer in
const NOW_WAIT: std::time::Duration = std::time::Duration::from_secs(8);



#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    // what takes of the allowance is what the controller charges to it
    #[test]
    fn the_allowance_and_what_takes_of_it() {
        let gb = |n: u64| n << 30;
        let list = json!({ "computers": [
            { "id": "a", "name": "dev", "cpuMillis": 1000, "memory": gb(1), "running": false, "trashed": 0, "ours": false },
            { "id": "b", "name": "mine", "cpuMillis": 4000, "memory": gb(8), "running": true, "trashed": 0, "ours": true },
            { "id": "c", "name": "old", "cpuMillis": 4000, "memory": gb(8), "running": false, "trashed": 7, "ours": false }] });
        let games = json!({
            "games": [
                { "id": "g", "name": "craft", "cpuMillis": 2000, "memory": gb(3), "running": true, "trashed": 0, "ours": false, "chipped": { "cpuMillis": 1500, "memory": gb(2) } },
                { "id": "h", "name": "off", "cpuMillis": 2000, "memory": gb(3), "running": false, "trashed": 0, "ours": false },
                { "id": "i", "name": "given whole", "cpuMillis": 1000, "memory": gb(1), "running": true, "trashed": 0, "ours": false, "chipped": { "cpuMillis": 1000, "memory": gb(1) } }],
            "chippedIn": [{ "server": "x", "name": "valley", "owner": "dana", "mine": { "cpuMillis": 250, "memory": gb(1) / 2 } }],
            "elsewhere": { "free": { "cpuMillis": 250, "memory": gb(1) / 2 } } });
        let v = allowance_shown(&list, &games);
        let of = |k: &str| v["takes"].as_array().unwrap().iter().map(|t| t[k].clone()).collect::<Vec<_>>();
        assert_eq!((of("kind"), of("name")), (vec![json!("computer"), json!("game"), json!("given")], vec![json!("dev"), json!("craft"), json!("valley")]));
        assert_eq!((of("cores"), of("memory")), (vec![json!(1.0), json!(0.5), json!(0.25)], vec![json!(1.0), json!(1.0), json!(0.5)]));
        assert_eq!((&v["free"]["cores"], &v["free"]["memory"]), (&json!(0.25), &json!(0.5)));
        assert!(allowance_shown(&list, &json!({}))["free"].is_null(), "not said is not none");
    }

    // as `ssh-keygen -lf` prints it
    #[test]
    fn a_keys_fingerprint() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let v = key_shown(&key);
        let Ok(mut p) = std::process::Command::new("ssh-keygen").args(["-lf", "-"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn() else {
            assert!(v["fingerprint"].as_str().unwrap().starts_with("SHA256:"));
            return;
        };
        std::io::Write::write_all(&mut p.stdin.take().unwrap(), v["key"].as_str().unwrap().as_bytes()).unwrap();
        let said = String::from_utf8(p.wait_with_output().unwrap().stdout).unwrap();
        assert!(said.contains(v["fingerprint"].as_str().unwrap()), "{said}");
    }

    // a terminal of the test's own: a script, run as a terminal is
    #[cfg(target_os = "linux")]
    fn script(dir: &std::path::Path, name: &str, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let f = dir.join(name);
        std::fs::write(&f, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    // from an AppImage: what it set for the app alone is not the terminal's
    #[cfg(target_os = "linux")]
    #[test]
    fn a_terminal_gets_the_desktops_environment() {
        let v = |l: &[(&str, &str)]| l.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        let (keep, drop) = desktop_env(v(&[
            ("APPDIR", "/tmp/.mount_Commo1"), ("APPIMAGE", "/home/d/Commonty.AppImage"), ("HOME", "/home/d"),
            ("PYTHONHOME", "/tmp/.mount_Commo1/usr/"), ("LD_LIBRARY_PATH", "/tmp/.mount_Commo1/usr/lib/:/tmp/.mount_Commo1/lib/"),
            ("PATH", "/tmp/.mount_Commo1/usr/bin/:/home/d/.local/bin:/usr/bin"), ("XDG_DATA_DIRS", "/tmp/.mount_Commo1/usr/share/:/usr/share"),
            ("GTK_MODULES", "gail:atk-bridge"), ("DISPLAY", ":0"),
        ]));
        assert_eq!(keep, v(&[("HOME", "/home/d"), ("PATH", "/home/d/.local/bin:/usr/bin"), ("XDG_DATA_DIRS", "/usr/share"), ("DISPLAY", ":0")]));
        assert_eq!(drop, ["APPDIR", "APPIMAGE", "PYTHONHOME", "LD_LIBRARY_PATH", "GTK_MODULES"]);
        // not from an AppImage: as it is
        let plain = v(&[("PATH", "/usr/bin"), ("GTK_THEME", "Adwaita:dark")]);
        assert_eq!(desktop_env(plain.clone()), (plain, vec![]));
    }

    // the first terminal that opens runs the command; one that fails is
    // passed over and named if none opens; none at all says so
    #[cfg(target_os = "linux")]
    #[test]
    fn open_terminal_runs_the_command_or_says_why_not() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        let out = dir.join("out");
        script(dir, "commonty", &format!("echo \"$@\" > {}/ran", dir.display()));
        script(dir, "broken-term", "echo 'Fatal Python error: init_fs_encoding' >&2; exit 1");
        script(dir, "good-term", &format!("env > {}; shift; \"$@\"", out.display()));
        let path = format!("/tmp/.mount_X/usr/bin:{}:/usr/bin:/bin", dir.display());
        let vars = vec![("PATH".to_string(), path), ("APPDIR".into(), "/tmp/.mount_X".into()), ("PYTHONHOME".into(), "/tmp/.mount_X/usr".into())];
        let t = |l: &[&str]| l.iter().map(|n| (n.to_string(), vec!["-e"])).collect::<Vec<_>>();
        let cmd = dir.join("commonty");
        let e = open_terminal_linux(&cmd, "dev", t(&["no-such-term", "broken-term"]), vars.clone()).unwrap_err();
        assert!(e.contains("broken-term: Fatal Python error: init_fs_encoding"), "{e}");
        assert!(!dir.join("ran").exists());
        assert_eq!(open_terminal_linux(&cmd, "dev", t(&["broken-term", "good-term"]), vars.clone()), Ok(true));
        assert_eq!(std::fs::read_to_string(dir.join("ran")).unwrap(), "computer ssh dev\n");
        let env = std::fs::read_to_string(&out).unwrap();
        assert!(!env.contains("PYTHONHOME") && !env.contains("APPDIR") && !env.contains(".mount_X"), "{env}");
        // none known here: not a failure, the app shows it itself
        assert_eq!(open_terminal_linux(&cmd, "dev", t(&["no-such-term"]), vars), Ok(false));
    }

    #[test]
    fn the_key_is_in_openssh_form() {
        // RFC 8709's test key's public half
        let k = SigningKey::from_bytes(&[7; 32]).verifying_key().to_bytes();
        let line = openssh_public(&k);
        assert!(line.starts_with("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI"));
        assert_eq!(line.len(), "ssh-ed25519 ".len() + 68);
    }

    fn userauth(key: &[u8; 32], service: &[u8], method: &[u8], alg: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |b: &[u8]| {
            out.extend_from_slice(&(b.len() as u32).to_be_bytes());
            out.extend_from_slice(b);
        };
        put(&[9; 32]);
        let mut rest = vec![50];
        let mut blob = Vec::new();
        for part in [b"ssh-ed25519".as_slice(), key.as_slice()] {
            blob.extend_from_slice(&(part.len() as u32).to_be_bytes());
            blob.extend_from_slice(part);
        }
        for part in [b"dana".as_slice(), service, method] {
            rest.extend_from_slice(&(part.len() as u32).to_be_bytes());
            rest.extend_from_slice(part);
        }
        rest.push(1);
        for part in [alg, blob.as_slice()] {
            rest.extend_from_slice(&(part.len() as u32).to_be_bytes());
            rest.extend_from_slice(part);
        }
        out.extend_from_slice(&rest);
        out
    }

    // an open Computers page asks the app every three seconds while
    // something is under way, and a program may ask as often as it likes:
    // the controller is asked at most once a minute, and after failures
    // less and less often
    #[test]
    fn an_open_computers_page_asks_the_controller_once_a_minute() {
        let mut p = Paced::default();
        let mut asked: std::collections::BTreeMap<u64, u32> = Default::default();
        let start = 1_797_000_000u64;
        for t in (0..600).step_by(3) {
            let now = start + t;
            let _ = p.get("dana", now, || {
                *asked.entry(t / 60).or_default() += 1;
                Ok(json!({ "computers": [] }))
            });
        }
        assert!(asked.values().all(|&n| n <= 1), "{asked:?}");
        assert_eq!(asked.values().sum::<u32>(), 10);
        // the service failing: a minute, then two, four, eight...
        let mut p = Paced::default();
        let mut at = vec![];
        for t in (0..4000).step_by(3) {
            let _ = p.get("dana", start + t, || {
                at.push(t);
                Err("INTERNAL SERVER ERROR".into())
            });
        }
        let gaps: Vec<u64> = at.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(gaps.iter().all(|&g| g >= LIST_EVERY), "{gaps:?}");
        assert!(gaps.windows(2).all(|w| w[1] >= w[0]), "backs off: {gaps:?}");
        assert!(at.len() <= 7, "{at:?}");
        // another account on the device is its own
        let mut p = Paced::default();
        let mut n = 0;
        let _ = p.get("dana", start, || { n += 1; Ok(json!({})) });
        let _ = p.get("ravi", start + 1, || { n += 1; Ok(json!({})) });
        assert_eq!(n, 2);
    }

    // 2026-12-20: David's computer, running, missing from the page: a
    // failure took the place of the list and was kept for up to an hour,
    // and every look waited behind one slow ask with the list's lock held
    #[test]
    fn a_failure_keeps_the_last_list_and_a_slow_ask_holds_up_no_look() {
        let list = Held::<Paced>::default();
        let start = 1_797_000_000u64;
        let one = json!({ "computers": [{ "id": "4ce94784bbefa2e7", "running": true }] });
        let (v, e) = paced_list(&list, || Some(0), "david", start, || Ok(one.clone())).unwrap();
        assert_eq!((v, e), (one.clone(), None));
        // the controller fails: the list stays, with why it is not newer
        let (v, e) = paced_list(&list, || Some(0), "david", start + LIST_EVERY, || Err("INTERNAL SERVER ERROR".into())).unwrap();
        assert_eq!(v, one);
        assert_eq!(e.as_deref(), Some("INTERNAL SERVER ERROR"));
        // and while it is not asked again
        let (v, e) = paced_list(&list, || Some(0), "david", start + LIST_EVERY + 5, || panic!("not asked yet")).unwrap();
        assert_eq!((v, e.as_deref()), (one.clone(), Some("INTERNAL SERVER ERROR")));
        // never a list for another account; with none, the failure
        assert!(paced_list(&list, || Some(0), "ravi", start + 200, || Err("down".into())).is_err());
        // a slow ask: another look answers at once with the last list
        let list = std::sync::Arc::new(Held::<Paced>::default());
        paced_list(&list, || Some(0), "david", start, || Ok(one.clone())).unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let slow = {
            let list = list.clone();
            let one = one.clone();
            std::thread::spawn(move || paced_list(&list, || Some(0), "david", start + LIST_EVERY, || { rx.recv().ok(); Ok(one) }).unwrap())
        };
        let t = std::time::Instant::now();
        while !list.with(|| Some(0), |p| p.asking).unwrap() {
            assert!(t.elapsed() < std::time::Duration::from_secs(5));
            std::thread::yield_now();
        }
        let t = std::time::Instant::now();
        let (v, _) = paced_list(&list, || Some(0), "david", start + LIST_EVERY + 1, || panic!("asked twice at once")).unwrap();
        assert_eq!(v, one);
        assert!(t.elapsed() < std::time::Duration::from_millis(100), "{:?}", t.elapsed());
        tx.send(()).unwrap();
        slow.join().unwrap();
        assert!(!list.with(|| Some(0), |p| p.asking).unwrap());
    }

    // an open page looks every four seconds: the device's disk is written
    // once a minute, and a purged computer's numbers go
    #[test]
    fn the_last_numbers_are_kept_a_minute_apart() {
        let list = json!({ "computers": [{ "id": "a" }, { "id": "b" }, { "id": "g", "kind": "game-server" }] });
        let mut k = KeptNows::default();
        let start = 1_797_000_000u64;
        let writes = (0..180).step_by(4).filter(|t| k.keep("a", &json!({ "at": start + t }), Some(&list), start + t).is_some()).count();
        assert_eq!(writes, 3);
        assert_eq!(k.by["a"]["at"], start + 176, "the newest is in memory at once");
        k.keep("b", &json!({}), Some(&list), start + 180);
        k.keep("b", &json!({}), Some(&json!({ "computers": [{ "id": "b" }] })), start + 181);
        assert_eq!(k.by.keys().collect::<Vec<_>>(), ["b"]);
        assert!(k.keep("b", &json!({}), None, start - 500).is_some(), "a clock set back");
        assert!(one_computer(&list, "g").is_none(), "a game server is Games'");
    }

    #[test]
    fn a_change_is_the_lists_newest_word() {
        let mut p = Paced::default();
        let start = 1_797_000_000u64;
        p.get("dana", start, || Ok(json!({ "computers": [{ "id": "a", "running": false }] }))).unwrap();
        p.changed("dana", start + 5, &json!({ "id": "a", "running": true }));
        let l = p.get("dana", start + 6, || panic!("not asked again")).unwrap();
        assert_eq!(l["computers"][0]["running"], true);
    }

    // a restart seen through: asked every few seconds while its orders are
    // with its box, once a minute again once they are answered, and never
    // faster for long however long its box takes
    #[test]
    fn a_change_under_way_is_followed_closely() {
        let mut p = Paced::default();
        let start = 1_797_000_000u64;
        let mut asked = vec![];
        let pending = |t: u64| if t < 30 { json!("stop") } else { Value::Null };
        p.get("dana", start, || Ok(json!({ "computers": [{ "id": "a", "running": true }] }))).unwrap();
        p.changed("dana", start + 1, &json!({ "id": "a", "running": true, "pending": "stop" }));
        for t in 1..200 {
            let _ = p.get("dana", start + t, || { asked.push(t); Ok(json!({ "computers": [{ "id": "a", "running": true, "pending": pending(t) }] })) });
        }
        let gaps: Vec<u64> = asked.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(asked.iter().filter(|&&t| t < 30).count() >= 6, "{asked:?}");
        assert!(gaps.iter().all(|&g| g >= LIST_BUSY_EVERY), "{gaps:?}");
        let after: Vec<u64> = asked.iter().copied().filter(|&t| t >= 30).collect();
        assert!(after.len() >= 2 && after.windows(2).all(|w| w[1] - w[0] >= LIST_EVERY), "{asked:?}");
        // a box that never answers: busy at most BUSY_FOR after the change
        let mut p = Paced::default();
        let mut n = 0;
        p.changed("dana", start, &json!({ "id": "a" }));
        for t in 0..3600 {
            let _ = p.get("dana", start + t, || { n += 1; Ok(json!({ "computers": [{ "id": "a", "pending": "start" }] })) });
        }
        assert!(n <= BUSY_FOR / LIST_BUSY_EVERY + (3600 - BUSY_FOR) / LIST_EVERY + 2, "{n}");
        // another account's change makes none of this one's busy
        let mut p = Paced::default();
        let mut n = 0;
        p.changed("ravi", start, &json!({ "id": "a" }));
        for t in 0..60 {
            let _ = p.get("dana", start + t, || { n += 1; Ok(json!({ "computers": [{ "id": "a", "pending": "start" }] })) });
        }
        assert_eq!(n, 1);
    }

    #[test]
    fn only_a_login_by_this_key_is_signed() {
        let k = [3u8; 32];
        assert!(login_ok(&userauth(&k, b"ssh-connection", b"publickey", b"ssh-ed25519"), &k).is_ok());
        assert!(login_ok(&userauth(&[4; 32], b"ssh-connection", b"publickey", b"ssh-ed25519"), &k).is_err(), "another key");
        assert!(login_ok(&userauth(&k, b"ssh-userauth", b"publickey", b"ssh-ed25519"), &k).is_err());
        assert!(login_ok(&userauth(&k, b"ssh-connection", b"hostbased", b"ssh-ed25519"), &k).is_err());
        assert!(login_ok(&userauth(&k, b"ssh-connection", b"publickey", b"rsa-sha2-512"), &k).is_err());
        let mut more = userauth(&k, b"ssh-connection", b"publickey", b"ssh-ed25519");
        more.push(0);
        assert!(login_ok(&more, &k).is_err(), "nothing after it");
        // bound to the server's host key, as OpenSSH 8.9 and later ask
        let host = [b"\0\0\0\x0bssh-ed25519\0\0\0\x20".as_slice(), &[9u8; 32]].concat();
        let mut bound = userauth(&k, b"ssh-connection", b"publickey-hostbound-v00@openssh.com", b"ssh-ed25519");
        bound.extend_from_slice(&(host.len() as u32).to_be_bytes());
        bound.extend_from_slice(&host);
        assert!(login_ok(&bound, &k).is_ok());
        let unbound = userauth(&k, b"ssh-connection", b"publickey-hostbound-v00@openssh.com", b"ssh-ed25519");
        assert!(login_ok(&unbound, &k).is_err(), "a bound login names the host key");
        bound.push(0);
        assert!(login_ok(&bound, &k).is_err(), "nothing after the host key");
        assert!(login_ok(b"a git commit to sign", &k).is_err());
        assert!(login_ok(&[], &k).is_err());
    }

    #[test]
    fn a_login_the_box_takes() {
        assert_eq!(login("Dana B."), "dana-b");
        assert_eq!(login("root"), "member");
        assert_eq!(login("42"), "member");
        assert_eq!(login("testphone"), "testphone");
    }

    #[test]
    fn the_page_asks_in_cores_and_gib() {
        let a = ask("0123456789abcdef", "Dana", "ssh-ed25519 AAAA", &json!({ "name": "Dev", "cores": 2, "memory": 4, "disk": 20, "where": "mine" })).unwrap();
        assert_eq!(a["name"], "dev");
        assert_eq!(a["cpuMillis"], 2000);
        assert_eq!(a["memory"], 4u64 << 30);
        assert_eq!(a["os"], "nixos");
        // one disk: the system disk sized from it, the rest /home
        assert_eq!((a["rootBytes"].as_u64().unwrap() >> 30, a["homeBytes"].as_u64().unwrap() >> 30), (8, 12));
        let b = ask("0123456789abcdef", "Dana", "k", &json!({ "name": "big", "cores": 2.6, "memory": 1.5, "disk": 400 })).unwrap();
        assert_eq!((b["rootBytes"].as_u64().unwrap() >> 30, b["homeBytes"].as_u64().unwrap() >> 30), (32, 368));
        assert_eq!(b["cpuMillis"], 2500, "quarters of a core");
        assert_eq!(b["memory"], 1536u64 << 20);
        assert!(ask("0123456789abcdef", "Dana", "k", &json!({ "name": "dev", "disk": 12 })).is_err(), "too small a disk");
        assert!(ask("0123456789abcdef", "Dana", "k", &json!({ "name": "dev", "image": "windows" })).is_err());
        assert_eq!(a["where"], "myHardwareOnly");
        assert_eq!(a["user"], "dana");
        assert!(ask("0123456789abcdef", "Dana", "k", &json!({ "name": "no spaces here" })).is_err());
    }

    #[test]
    fn game_servers_are_not_computers_here() {
        let list = json!({ "computers": [
            { "id": "a", "name": "dev", "kind": "computer", "running": true, "trashed": 0 },
            { "id": "b", "name": "mc", "kind": "game-server", "running": true, "trashed": 0 },
            { "id": "c", "name": "old", "running": false, "trashed": 0 },
        ], "room": { "any": { "cpuMillis": 28000, "memory": (120u64 << 30) + (300 << 20), "box": "home2" }, "mine": null } });
        let l = computers_only(&list, "dana");
        assert_eq!(l.iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(), ["dev", "old"]);
        let nixos = json!({ "any": { "cores": 28.0, "memory": 120.2, "box": "home2" }, "mine": null });
        assert_eq!(room(&list), json!({ "nixos": nixos }), "a controller from before `rooms`");
        let mut list = list;
        list["images"] = json!(["nixos", "ubuntu"]);
        list["rooms"] = json!({ "nixos": list["room"], "ubuntu": { "any": { "cpuMillis": 4000, "memory": 8u64 << 30, "box": "home1" }, "mine": null } });
        assert_eq!(room(&list), json!({ "nixos": nixos, "ubuntu": { "any": { "cores": 4.0, "memory": 8.0, "box": "home1" }, "mine": null } }));
    }

    #[test]
    fn activity_newest_first_with_this_devices_connections() {
        let v = json!({ "running": true, "cpuMillis": 2000, "events": [{ "at": 10, "what": "started" }, { "at": 30, "what": "box-updated" }] });
        let n = now_shown(&v, &[20]);
        let what: Vec<&str> = n["events"].as_array().unwrap().iter().map(|e| e["what"].as_str().unwrap()).collect();
        assert_eq!(what, ["box-updated", "connected", "started"]);
        assert_eq!(n["cores"], 2.0);
    }

    #[test]
    fn a_larger_disk_waits_for_the_next_start() {
        let grown = |running, what: &[&str]| {
            // all in one second: their order alone says which came last
            let events: Vec<Value> = what.iter().map(|w| json!({ "at": 10, "what": w })).collect();
            now_shown(&json!({ "running": running, "events": events }), &[20])["grown"].clone()
        };
        assert_eq!(grown(true, &["started", "resized", "failed"]), true);
        for since in ["started", "rebuilt", "box-restarted", "box-updated"] {
            assert_eq!(grown(true, &["started", "resized", since]), false, "{since}");
        }
        assert_eq!(grown(false, &["started", "resized"]), false);
        assert_eq!(grown(true, &[]), false);
        assert_eq!(change("a", "resize", &json!({ "disk": 64 })), Ok(json!({ "id": "a", "do": "resize", "disk": 64 * GIB })));
        assert!(change("a", "resize", &json!({})).is_err() && change("a", "resize", &json!({ "disk": 1u64 << 60 })).is_err());
        assert_eq!(change("a", "stop", &json!({ "disk": 64 })), Ok(json!({ "id": "a", "do": "stop" })));
        // one that was refused runs on, and says why apart
        let c = shown(&json!({ "running": true, "trashed": 0, "failed": "no room", "resizeFailed": true }), "dana");
        assert_eq!((&c["state"], &c["failed"], &c["notLarger"]), (&json!("running"), &Value::Null, &json!("no room")));
    }

    #[test]
    fn states_in_a_word() {
        let c = |v: Value| shown(&v, "Dana")["state"].as_str().unwrap().to_string();
        assert_eq!(c(json!({ "running": true, "trashed": 0, "pending": "create" })), "starting");
        assert_eq!(c(json!({ "running": true, "trashed": 0, "pending": null })), "running");
        assert_eq!(c(json!({ "running": false, "trashed": 0, "failed": "no room" })), "failed");
        assert_eq!(c(json!({ "running": false, "trashed": 5 })), "trash");
        assert_eq!(c(json!({ "running": false, "trashed": 5, "purging": true })), "purging");
        assert_eq!(shown(&json!({ "name": "dev" }), "Dana B")["address"], "dev.dana-b.internal");
    }
}
