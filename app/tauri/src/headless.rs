//! `--walk` and `--frame-test` keep to themselves, however they are started:
//! never on a real screen and never in the person's own data. Before GTK
//! starts, X11 is the only way out (Wayland would reach the real session
//! whatever the X display), the X display must be an Xvfb, and every data
//! folder (the app's, WebKit's storage and cache, the XDG folders, HOME) is
//! a fresh one of their own. Otherwise the app refuses to start
#[allow(unused_imports)]
use crate::services::prelude::*;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The test asked for, if any
pub fn wanted(args: &[String]) -> Option<&'static str> {
    ["--walk", "--frame-test", "--agent-test"].into_iter().find(|t| args.iter().any(|a| a == t))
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
        refuse("only on Linux, under Xvfb".into());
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
    let root = fresh_root().unwrap_or_else(|e| refuse(e));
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
        assert_eq!(wanted(&a(&["app", "--smoke"])), None);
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
}
