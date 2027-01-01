//! `--walk` and `--frame-test` keep to themselves, however they are started:
//! never on a real screen and never in the person's own data. Before GTK
//! starts, X11 is the only way out (Wayland would reach the real session
//! whatever the X display), the X display must be an Xvfb, and every data
//! folder (the app's, WebKit's storage and cache, the XDG folders, HOME) is
//! a fresh one of their own. Otherwise the app refuses to start.
//!
//! `--door-test` also runs on Windows and the Macs, on a GitHub-hosted runner
//! alone: a machine made for the run, with a desktop and nobody's data. The
//! app's folder there is `data` in the run's own
#[allow(unused_imports)]
use crate::services::prelude::*;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Whether a test may open a window where there is no Xvfb: the door test,
/// on a runner GitHub says it made for this job (never a self-hosted one)
pub fn on_hosted_runner(test: &str, runner: Option<OsString>) -> bool {
    test == "--door-test" && runner.is_some_and(|r| r == "github-hosted")
}

/// Whether this is an iPhone's simulator, which holds nobody's data: the walk
/// runs there, and never in a build for an iPhone itself
pub fn on_simulator(test: &str) -> bool {
    test == "--walk" && cfg!(all(target_os = "ios", target_abi = "sim"))
}

/// The test asked for, if any
pub fn wanted(args: &[String]) -> Option<&'static str> {
    if args.iter().any(|a| a.starts_with("--live-check")) {
        return Some("--live-check");
    }
    ["--walk", "--frame-test", "--agent-test", "--door-test", "--tv-test"].into_iter().find(|t| args.iter().any(|a| a == t))
}

/// `--live-check`'s folders: the account's own, kept between runs, named by
/// COMMONTY_LIVE_HOME, an absolute folder that exists and holds neither the
/// person's home nor their app data (livecheck.rs)
pub fn live_root(home: Option<OsString>, person_home: Option<OsString>, person_data: Option<OsString>) -> Result<PathBuf, String> {
    let root = PathBuf::from(home.ok_or("set COMMONTY_LIVE_HOME to the test account's own folder")?);
    if !root.is_absolute() || !root.is_dir() {
        return Err(format!("COMMONTY_LIVE_HOME {} is not an absolute folder that exists", root.display()));
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let person_home = person_home.map(PathBuf::from).and_then(|p| p.canonicalize().ok());
    let data = person_data.map(PathBuf::from).or_else(|| person_home.as_ref().map(|h| h.join(".local/share"))).map(|d| d.join("org.commonty.app"));
    for theirs in person_home.iter().chain(data.iter()) {
        if theirs.starts_with(&root) || root.starts_with(theirs) && theirs.ends_with("org.commonty.app") || &root == theirs {
            return Err(format!("COMMONTY_LIVE_HOME {} holds or is the person's own folders", root.display()));
        }
    }
    Ok(root)
}

/// Why a walk may not run with compositing off: its videos' frames then
/// wait on the page while a pause or a seek on the page waits on a frame, and
/// the window hangs now and then (WebKitGTK 2.52 with GStreamer 1.24, seen on
/// the CI's Ubuntu, 2026-12-17). People's windows are composited.
pub fn uncomposited(test: &str, off: Option<OsString>) -> Option<String> {
    (test == "--walk" && off.is_some_and(|v| !v.is_empty() && v != "0"))
        .then(|| "WEBKIT_DISABLE_COMPOSITING_MODE is set: a playing video and the page can wait on each other and hang the window".into())
}

/// The display number of an X display name (`:99`, `:99.0`,
/// `unix:99`); never one over the network
pub fn display_number(display: &str) -> Option<u32> {
    let (host, rest) = display.rsplit_once(':')?;
    if !(host.is_empty() || host == "unix") {
        return None;
    }
    let n = rest.split('.').next()?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok()
}

/// Whether one of the command lines (argv, NUL-separated as /proc has
/// them) is an Xvfb serving display `n`
pub fn xvfb_serves(cmdlines: &[Vec<u8>], n: u32) -> bool {
    let want = format!(":{n}");
    cmdlines.iter().any(|c| {
        let args: Vec<&[u8]> = c.split(|b| *b == 0).collect();
        let program = args.first().map(|a| Path::new(std::str::from_utf8(a).unwrap_or_default()));
        program.and_then(|p| p.file_name()).is_some_and(|f| f == "Xvfb")
            && args.iter().skip(1).any(|a| *a == want.as_bytes())
    })
}

fn cmdlines() -> Vec<Vec<u8>> {
    std::fs::read_dir("/proc")
        .map(|d| {
            d.flatten()
                .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
                .filter_map(|e| std::fs::read(e.path().join("cmdline")).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// The folders the run uses instead of the person's, all under `root`
pub fn folders(root: &Path) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("HOME", root.join("home")),
        ("XDG_DATA_HOME", root.join("data")),
        ("XDG_CACHE_HOME", root.join("cache")),
        ("XDG_CONFIG_HOME", root.join("config")),
        ("XDG_STATE_HOME", root.join("state")),
        // the agent's socket, in a folder of the test's own
        ("XDG_RUNTIME_DIR", root.join("run")),
    ]
}

/// A fresh folder of the run's own, under the system's temporary folder
fn fresh_root() -> Result<PathBuf, String> {
    let base = std::env::temp_dir();
    for i in 0..1000u32 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let dir = base.join(format!("commonty-test-{}-{nanos}-{i}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err("no fresh temporary folder".into())
}

/// Called first thing, before any thread or GTK: with `--walk` or
/// `--frame-test`, the display checked and the data folders moved, else the
/// process ends. Returns the run's own folder
pub fn isolate() -> Option<PathBuf> {
    let args: Vec<String> = std::env::args().collect();
    let test = wanted(&args)?;
    let refuse = |why: String| -> ! {
        eprintln!("{test}: refused: {why}");
        std::process::exit(2);
    };
    if !cfg!(target_os = "linux") {
        if !on_simulator(test) && !on_hosted_runner(test, std::env::var_os("RUNNER_ENVIRONMENT")) {
            refuse("only on Linux, under Xvfb, or in an iPhone simulator (--door-test also on a GitHub-hosted runner)".into());
        }
        let root = fresh_root().unwrap_or_else(|e| refuse(e));
        eprintln!("{test}: on a runner or a simulator, data in {}", root.display());
        return Some(root);
    }
    let display = std::env::var("DISPLAY").unwrap_or_default();
    let Some(n) = display_number(&display) else {
        refuse(format!("DISPLAY {display:?} is not a local X display (run under xvfb-run)"));
    };
    if !xvfb_serves(&cmdlines(), n) {
        refuse(format!("DISPLAY {display:?} is not an Xvfb: it could be a real screen (run under xvfb-run)"));
    }
    if let Some(why) = uncomposited(test, std::env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE")) {
        refuse(why);
    }
    let root = if test == "--live-check" {
        live_root(std::env::var_os("COMMONTY_LIVE_HOME"), std::env::var_os("HOME"), std::env::var_os("XDG_DATA_HOME")).unwrap_or_else(|e| refuse(e))
    } else {
        fresh_root().unwrap_or_else(|e| refuse(e))
    };
    let moved = folders(&root);
    for (_, dir) in &moved {
        if let Err(e) = std::fs::create_dir_all(dir) {
            refuse(format!("{}: {e}", dir.display()));
        }
    }
    let set: Vec<(&str, OsString)> = moved
        .iter()
        .map(|(k, v)| (*k, v.clone().into_os_string()))
        .chain([("GDK_BACKEND", "x11".into())])
        .collect();
    // nothing else runs yet: this is the process's first act
    for (k, v) in set {
        std::env::set_var(k, v);
    }
    std::env::remove_var("WAYLAND_DISPLAY");
    std::env::remove_var("WAYLAND_SOCKET");
    // `--live-check` runs in the account's own folder, kept between runs, so
    // it alone is also kept from the person's session bus (their keyring) and
    // from sound: its keys are in its own file store, and nothing it plays is
    // heard. The walk and the other tests keep the environment they were
    // started in (their timings are measured in it)
    if test == "--live-check" {
        std::env::remove_var("DBUS_SESSION_BUS_ADDRESS");
        std::env::set_var("PULSE_SERVER", "unix:/nonexistent");
        let silent = root.join("asound.conf");
        if std::fs::write(&silent, "pcm.!default { type null }\nctl.!default { type hw card 0 }\n").is_ok() {
            std::env::set_var("ALSA_CONFIG_PATH", &silent);
        }
        // Open terminal's stand-in (livecheck.rs): it runs what the app hands
        // a terminal, its input two lines, and logs what came back
        #[cfg(unix)]
        {
            let bin = root.join("home/live-bin");
            let term = bin.join("live-terminal");
            let script = "#!/bin/sh\n[ \"$1\" = -e ] && shift\n( printf 'echo live-terminal-ok\\nexit\\n' | \"$@\" >> \"$HOME/live-terminal.log\" 2>&1 ) &\nexit 0\n";
            if std::fs::create_dir_all(&bin).is_ok() && std::fs::write(&term, script).is_ok() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&term, std::fs::Permissions::from_mode(0o755));
                std::env::set_var("TERMINAL", &term);
            }
        }
    }
    eprintln!("{test}: on Xvfb {display}, data in {}", root.display());
    Some(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    // a walk asked to run uncomposited is refused; other checks, and a walk
    // composited, are not
    #[test]
    fn a_walk_runs_composited() {
        assert!(uncomposited("--walk", Some("1".into())).is_some());
        assert!(uncomposited("--walk", None).is_none());
        assert!(uncomposited("--walk", Some("0".into())).is_none());
        assert!(uncomposited("--frame-test", Some("1".into())).is_none());
    }

    fn within(inner: &Path, outer: &Path) -> bool {
        inner.starts_with(outer)
    }

    #[test]
    fn only_the_two_tests_are_held_to_it() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(wanted(&a(&["app", "--walk"])), Some("--walk"));
        assert_eq!(wanted(&a(&["app", "--frame-test"])), Some("--frame-test"));
        assert_eq!(wanted(&a(&["app", "--agent-test"])), Some("--agent-test"));
        assert_eq!(wanted(&a(&["app", "--door-test"])), Some("--door-test"));
        assert_eq!(wanted(&a(&["app", "--tv-test"])), Some("--tv-test"));
        assert_eq!(wanted(&a(&["app", "--smoke"])), None);
        assert_eq!(wanted(&a(&["app", "--live-check=check"])), Some("--live-check"));
        assert_eq!(wanted(&a(&["app"])), None);
    }

    #[test]
    fn a_local_display_only() {
        assert_eq!(display_number(":99"), Some(99));
        assert_eq!(display_number(":0.0"), Some(0));
        assert_eq!(display_number("unix:7"), Some(7));
        for bad in ["", "localhost:10.0", "host:0", ":", ":x", "wayland-0"] {
            assert_eq!(display_number(bad), None, "{bad}");
        }
    }

    #[test]
    fn an_xvfb_on_that_display_and_nothing_else() {
        let line = |args: &[&str]| args.join("\0").into_bytes();
        let xvfb = line(&["/nix/store/x-xorg-server/bin/Xvfb", ":99", "-screen", "0", "1280x800x24"]);
        let xorg = line(&["/usr/lib/xorg/Xorg", ":0", "vt2"]);
        let xwayland = line(&["/usr/bin/Xwayland", ":0", "-rootless"]);
        assert!(xvfb_serves(&[xorg.clone(), xvfb.clone()], 99));
        assert!(!xvfb_serves(&[xvfb], 98));
        assert!(!xvfb_serves(&[xorg, xwayland.clone()], 0));
        assert!(!xvfb_serves(&[line(&["/bin/notXvfb", ":0"])], 0));
        // its name only as an argument of something else is not an Xvfb
        assert!(!xvfb_serves(&[line(&["/bin/sh", "Xvfb", ":0"])], 0));
    }

    // what a walk run uses is all inside its own folder, never the person's
    #[test]
    fn every_data_folder_is_the_runs_own() {
        let root = Path::new("/tmp/commonty-test-1-2-0");
        let real = [
            PathBuf::from("/home/someone"),
            PathBuf::from("/home/someone/.local/share"),
            PathBuf::from("/home/someone/.local/share/org.commonty.app"),
            PathBuf::from("/home/someone/.cache"),
            PathBuf::from("/home/someone/.config"),
        ];
        let moved = folders(root);
        let keys: Vec<&str> = moved.iter().map(|m| m.0).collect();
        for k in ["HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME"] {
            assert!(keys.contains(&k), "{k}");
        }
        for (_, dir) in &moved {
            assert!(within(dir, root));
            assert!(real.iter().all(|r| !within(dir, r) && !within(r, dir)), "{}", dir.display());
        }
    }

    #[test]
    fn without_xvfb_only_the_door_test_on_a_hosted_runner() {
        let hosted = || Some(OsString::from("github-hosted"));
        assert!(on_hosted_runner("--door-test", hosted()));
        for test in ["--walk", "--frame-test", "--agent-test", "--tv-test", "--live-check"] {
            assert!(!on_hosted_runner(test, hosted()), "{test}");
        }
        assert!(!on_hosted_runner("--door-test", None));
        assert!(!on_hosted_runner("--door-test", Some("self-hosted".into())));
    }

    // the test account's folder is never the person's home or app data
    #[test]
    fn a_live_check_keeps_out_of_the_persons_folders() {
        let base = std::env::temp_dir().join(format!("live-root-{}", std::process::id()));
        let home = base.join("home");
        let mine = base.join("data/test-account-home");
        std::fs::create_dir_all(home.join(".local/share/org.commonty.app")).unwrap();
        std::fs::create_dir_all(&mine).unwrap();
        let o = |p: &Path| Some(p.as_os_str().to_os_string());
        assert_eq!(live_root(o(&mine), o(&home), None).unwrap(), mine.canonicalize().unwrap());
        assert!(live_root(None, o(&home), None).is_err());
        assert!(live_root(Some("relative".into()), o(&home), None).is_err());
        assert!(live_root(o(&home), o(&home), None).is_err());
        assert!(live_root(o(&base), o(&home), None).is_err());
        assert!(live_root(o(&home.join(".local/share/org.commonty.app")), o(&home), None).is_err());
        assert!(live_root(o(&home.join(".local/share")), o(&home), None).is_err());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
