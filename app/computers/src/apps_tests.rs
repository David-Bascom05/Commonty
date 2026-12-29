//! An app's data through everything that can cut an install, an update or the
//! way back: apps.sh run as it is against a pretend Podman and systemd
//! (apps_pretend.sh), the job killed or the power gone at each of its steps,
//! before one and half way through. After each cut the computer comes on, the
//! owner writes where the app lets them, and the app looks again.
use super::*;
use std::path::{Path, PathBuf};
use std::process::Command;

const PRETEND: &str = include_str!("apps_pretend.sh");
/// two programs, each with folders of its own
const APP: &str = "paperless-ngx";

struct World {
    dir: tempfile::TempDir,
    real: String,
}

/// How the app is after something was done to it
#[derive(Debug, Clone, PartialEq)]
struct Now {
    state: String,
    rev: u32,
    tried: u32,
    why: String,
}

fn version(rev: u32, image: &str) -> Recipe {
    let mut r = recipe(APP).unwrap();
    r.rev = rev;
    for c in &mut r.containers {
        c.image = format!("sha256:{image:0<64}");
    }
    r
}

impl World {
    fn new() -> World {
        let w = World { dir: tempfile::tempdir().unwrap(), real: std::env::var("PATH").unwrap() };
        for d in ["bin", "images", "up", "home", "run", "tmp"] {
            std::fs::create_dir_all(w.at(d)).unwrap();
        }
        let pretend = w.at("pretend");
        std::fs::write(&pretend, format!("#!/bin/sh\n{PRETEND}")).unwrap();
        std::fs::set_permissions(&pretend, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        for n in "mv cp rm mkdir touch chmod mktemp sync podman systemctl systemd-run sudo df loginctl journalctl ss newuidmap pasta boot".split(' ') {
            std::os::unix::fs::symlink("../pretend", w.at("bin").join(n)).unwrap();
        }
        w.set("free", "99999999");
        w.uncut();
        w
    }
    /// another computer just as this one is
    fn again(&self) -> World {
        let dir = tempfile::tempdir().unwrap();
        assert!(Command::new("cp").arg("-a").arg(self.at(".")).arg(dir.path()).status().unwrap().success());
        World { dir, real: self.real.clone() }
    }
    fn at(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }
    fn set(&self, p: &str, s: &str) {
        std::fs::write(self.at(p), format!("{s}\n")).unwrap();
    }
    fn uncut(&self) {
        for (f, s) in [("n", "0"), ("cut", "0 -"), ("began", "")] {
            self.set(f, s);
        }
        for f in ["was-cut", "power"] {
            let _ = std::fs::remove_file(self.at(f));
        }
    }
    fn sh(&self, script: &str) -> String {
        let dir = self.dir.path().display().to_string();
        let store = format!("{dir}/store/commonty-apps");
        let script = script.replace("/var/lib/commonty-apps", &store).replace("/run/user/$(id -u)", &format!("{dir}/run")).replace("sleep 2", "sleep 0");
        let out = Command::new("sh").args(["-c", &script]).env_clear()
            .env("PATH", format!("{dir}/bin:{}", self.real)).env("REAL", &self.real).env("W", &dir).env("HOME", self.at("home")).env("TMPDIR", self.at("tmp"))
            .env("XDG_RUNTIME_DIR", self.at("run")).env("STORE", format!("{store}/{}", nix_id())).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
    fn now(&self) -> Now {
        let said = self.sh(&doing("state", "").unwrap());
        said.lines().skip(1).filter_map(is).find(|i| i.app == APP).map_or(Now { state: "none".into(), rev: 0, tried: 0, why: String::new() }, |i| Now { state: i.state.into(), rev: i.rev, tried: i.tried, why: i.why })
    }
    fn act(&self, what: &str, r: &Recipe) -> Now {
        self.sh(&done(what, r));
        self.now()
    }
    /// what the owner has in it: the same in each of its folders, or None
    fn data(&self) -> Option<String> {
        let mut all = BTreeSet::new();
        for c in &recipe(APP).unwrap().containers {
            for k in c.keeps.keys() {
                all.insert(std::fs::read_to_string(self.at("home/apps").join(APP).join(k).join("db")).ok()?.trim().to_string());
            }
        }
        (all.len() == 1).then(|| all.pop_first()).flatten()
    }
    /// what each folder has, for when it is not one thing
    fn found(&self) -> String {
        String::from_utf8_lossy(&Command::new("sh").args(["-c", "cd \"$1\" && find home/apps up -type f | while read -r f; do echo \"$f: $(cat \"$f\")\"; done; cat log", "sh"]).arg(self.dir.path()).output().unwrap().stdout).into_owned()
    }
    fn word(&self) -> Option<String> {
        self.data().and_then(|d| d.split_once(' ').map(|(w, _)| w.to_string()))
    }
    fn runs(&self) -> bool {
        ["valkey", "main"].iter().all(|c| self.at("up").join(format!("commonty-{APP}-{c}")).exists())
    }
    /// the owner at work in it: only where it runs
    fn write(&self, word: &str) -> bool {
        if !self.runs() {
            return false;
        }
        for c in &recipe(APP).unwrap().containers {
            for k in c.keeps.keys() {
                let f = self.at("home/apps").join(APP).join(k).join("db");
                let was = std::fs::read_to_string(&f).unwrap();
                std::fs::write(&f, format!("{word} {}\n", was.trim().split_once(' ').unwrap().1)).unwrap();
            }
        }
        true
    }
    /// the power gone and back: what ran, runs again where it may
    fn power(&self) {
        for d in ["up", "run"] {
            std::fs::remove_dir_all(self.at(d)).unwrap();
            std::fs::create_dir(self.at(d)).unwrap();
        }
        self.sh("boot");
    }
    fn left(&self) -> Vec<String> {
        let names = |d: &Path| std::fs::read_dir(d).map(|l| l.map(|e| e.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>()).unwrap_or_default();
        let me = self.at("home/.config/commonty-apps");
        names(&self.at("home/apps")).into_iter().filter(|n| n.starts_with('.')).chain(names(&me).into_iter().filter(|n| n.starts_with(".new"))).chain(names(&me.join(APP)).into_iter().filter(|n| n.contains("before") || n == "first")).collect()
    }
}

fn nix_id() -> String {
    String::from_utf8(Command::new("id").arg("-u").output().unwrap().stdout).unwrap().trim().into()
}

/// one computer with version 1 on it and `mine` written in it
fn begun() -> World {
    let w = World::new();
    let now = w.act("install", &version(1, "1"));
    assert_eq!((now.state.as_str(), now.rev), ("running", 1), "{now:?} {}", std::fs::read_to_string(w.at("log")).unwrap_or_default());
    assert!(w.write("mine"));
    w
}

/// `what` with `r` on what `from` made, cut at each step in each way; `then`
/// says what is right after the look that follows
fn cut_everywhere(from: &(dyn Fn() -> World + Sync), what: &str, r: &(dyn Fn() -> Recipe + Sync), then: &(dyn Fn(&World, &Now, &str) + Sync)) {
    let from = from();
    let w = from.again();
    w.uncut();
    w.act(what, &r());
    let steps: usize = std::fs::read_to_string(w.at("n")).unwrap().trim().parse().unwrap();
    assert!(steps > 10, "{steps}");
    let next = std::sync::atomic::AtomicUsize::new(0);
    let all: Vec<(usize, &str, bool)> = (1..=steps).flat_map(|n| [(n, "before", false), (n, "half", true)]).collect();
    std::thread::scope(|t| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            t.spawn(|| {
                while let Some(&(n, how, power)) = all.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let w = from.again();
                    w.uncut();
                    w.set("cut", &format!("{n} {how}"));
                    if power {
                        w.set("power", "");
                    }
                    w.sh(&done(what, &r()));
                    let Ok(at) = std::fs::read_to_string(w.at("was-cut")) else { panic!("{n} was not reached") };
                    assert!(!w.at("not-cut").exists(), "{at} went on");
                    let at = format!("{what} cut {how}, power {power}, at {}", at.trim());
                    if power {
                        w.power();
                    }
                    // what the owner sees in it now is what stays
                    let word = match w.runs() {
                        true => {
                            assert_eq!(w.word().as_deref(), Some("mine"), "{at}: shown to its owner: {}", w.found());
                            assert!(w.write("later"));
                            "later"
                        }
                        false => "mine",
                    };
                    let now = w.now();
                    w.uncut();
                    // the daily look, or its owner where it waits for them
                    let due = if now.state == "cut" && now.rev >= r().rev { "start" } else { what };
                    let now = w.act(due, &r());
                    assert_eq!(w.word().as_deref(), Some(word), "{at}: then {now:?}");
                    then(&w, &now, &at);
                    assert_eq!(w.left(), Vec::<String>::new(), "{at}: left behind");
                }
            });
        }
    });
}

#[test]
fn an_update_cut_anywhere_keeps_its_data_and_is_taken_after() {
    cut_everywhere(&begun, "update", &|| version(2, "2"), &|w, now, at| {
        assert_eq!((now.state.as_str(), w.runs()), ("running", true), "{at}: {now:?}");
        assert_eq!(w.data().unwrap().split_once(' ').unwrap().1, format!("v{}", now.rev), "{at}");
    });
}

#[test]
fn a_broken_update_cut_anywhere_and_its_way_back_too_leave_what_was_there() {
    cut_everywhere(&begun, "update", &|| version(2, "bad"), &|w, now, at| {
        assert_eq!((now.state.as_str(), now.rev, w.runs()), ("running", 1, true), "{at}: {now:?}");
        assert_eq!(w.data().unwrap().split_once(' ').unwrap().1, "v1", "{at}");
    });
}

fn removed() -> World {
    let w = begun();
    assert_eq!(w.act("remove", &version(1, "1")).state, "none");
    assert_eq!(w.data().as_deref(), Some("mine v1"));
    w
}

fn reset() -> World {
    let w = begun();
    // the system's disk is new, the home folder is not
    for d in ["images", "up", "run", "store"] {
        let _ = std::fs::remove_dir_all(w.at(d));
        if d != "store" {
            std::fs::create_dir(w.at(d)).unwrap();
        }
    }
    assert_eq!(w.now().state, "gone");
    w
}

#[test]
fn an_install_over_data_that_was_there_cut_anywhere_keeps_it() {
    for from in [&removed as &(dyn Fn() -> World + Sync), &reset] {
        cut_everywhere(from, "install", &|| version(2, "2"), &|w, now, at| {
            assert_eq!((now.state.as_str(), w.runs()), ("running", true), "{at}: {now:?}");
        });
    }
}

#[test]
fn a_broken_install_over_data_that_was_there_cut_anywhere_keeps_it() {
    for from in [&removed as &(dyn Fn() -> World + Sync), &reset] {
        cut_everywhere(from, "install", &|| version(2, "bad"), &|w, now, at| {
            assert!(!w.runs() && ["failed", "gone"].contains(&now.state.as_str()), "{at}: {now:?}");
            assert_eq!(w.data().as_deref(), Some("mine v1"), "{at}");
        });
    }
}

#[test]
fn a_removal_cut_anywhere_keeps_the_data_it_was_to_keep() {
    cut_everywhere(&begun, "remove", &|| version(1, "1"), &|w, now, at| {
        assert!(!w.runs() && now.state == "none", "{at}: {now:?}");
    });
}

#[test]
fn never_an_older_version_nor_another_series_on_its_data() {
    for from in [&removed as &dyn Fn() -> World, &reset, &begun] {
        let w = from();
        let (was, data) = (w.now(), w.data());
        let mut other = version(1, "1");
        other.series = "4".into();
        let now = w.act("install", &other);
        assert!(now.why.contains("its data here is of version 3, and version 4 cannot read it"), "{now:?}");
        assert_eq!((w.data(), w.runs()), (data, was.state == "running"));
    }
    let w = begun();
    assert_eq!(w.act("update", &version(2, "2")).rev, 2);
    w.act("remove", &version(2, "2"));
    let now = w.act("install", &version(1, "1"));
    assert!(now.why.contains("of a newer version than this Commonty has"), "{now:?}");
    assert_eq!(w.data().as_deref(), Some("mine v2"));
    // and the right one takes it
    assert_eq!(w.act("install", &version(2, "2")).state, "running");
    assert_eq!(w.data().as_deref(), Some("mine v2"));
}

#[test]
fn a_version_that_did_not_start_is_noted_and_a_later_one_is_taken() {
    let w = begun();
    let now = w.act("update", &version(2, "bad"));
    assert_eq!((now.state.as_str(), now.rev, now.tried), ("running", 1, 2), "{now:?}");
    assert!(now.why.contains("the version before is back"), "{now:?}");
    let now = w.act("update", &version(3, "3"));
    assert_eq!((now.state.as_str(), now.rev, now.tried, now.why.as_str()), ("running", 3, 0, ""));
    assert_eq!(w.data().as_deref(), Some("mine v3"));
}

#[test]
fn deleting_its_data_leaves_nothing_wherever_it_was_cut() {
    let from = begun();
    for n in (1..400).step_by(3) {
        let w = from.again();
        w.uncut();
        w.set("cut", &format!("{n} half"));
        w.set("power", "");
        w.sh(&done("update", &version(2, "bad")));
        if !w.at("was-cut").exists() {
            return;
        }
        assert!(!w.at("not-cut").exists());
        w.power();
        w.uncut();
        assert_eq!(w.act("wipe", &version(1, "1")).state, "none");
        assert!(!w.at("home/apps").join(APP).exists() && !w.at("home/.config/commonty-apps").join(APP).exists() && !w.runs());
        assert_eq!(w.left(), Vec::<String>::new());
    }
}

#[test]
fn a_first_install_that_is_killed_runs_nothing_and_is_begun_again() {
    let from = World::new();
    for n in (1..200).step_by(2) {
        let w = from.again();
        w.set("cut", &format!("{n} before"));
        w.sh(&done("install", &version(1, "1")));
        if !w.at("was-cut").exists() {
            return;
        }
        assert!(!w.at("not-cut").exists());
        let now = w.now();
        assert_eq!(w.runs(), now.state == "running", "{n}: {now:?}");
        w.uncut();
        assert_eq!(w.act("install", &version(1, "1")).state, "running", "{n}");
        assert_eq!(w.left(), Vec::<String>::new(), "{n}");
    }
}

#[test]
fn a_first_start_cut_short_by_the_app_itself_is_begun_anew() {
    let w = World::new();
    assert_eq!(w.act("install", &version(1, "half")).state, "running");
    assert_eq!(w.data().as_deref(), Some("empty v1"), "{}", w.found());
}

#[test]
fn with_no_room_for_a_copy_nothing_is_begun() {
    let w = begun();
    w.set("free", "1000");
    let now = w.act("update", &version(2, "2"));
    assert_eq!((now.state.as_str(), now.rev, now.tried), ("running", 1, 0));
    assert!(now.why.contains("no room to copy its data first"), "{now:?}");
    assert_eq!(w.data().as_deref(), Some("mine v1"));
    // the version that wrote it needs none, as after a Reset
    let w = reset();
    w.set("free", "1000");
    assert_eq!((w.act("install", &version(1, "1")).state.as_str(), w.data().as_deref()), ("running", Some("mine v1")));
}
