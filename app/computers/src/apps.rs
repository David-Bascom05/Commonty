//! One-click apps on a computer (docs/design/compute-apps.md): the recipes
//! (apps.json), and what the owner's own login is told to do with one
//! (apps.sh). A recipe says images by their hash, folders, one port and how
//! it is known to be up; it holds no script and no file of its own. All it
//! says is put into the files here, checked first.
use crate::keys::{words, Login};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const SCRIPT: &str = include_str!("apps.sh");
const RECIPES: &str = include_str!("apps.json");
/// the most a computer says of its apps
const MOST_SAID: u64 = 16 * 1024;
/// free on the disk beside what an app takes, in MB
const SPARE: u64 = 512;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    /// what it is for, in a few words
    #[serde(rename = "for")]
    pub about: String,
    pub licence: String,
    /// where its maker says so
    pub source: String,
    /// counts up at each change of the recipe
    pub rev: u32,
    /// within one, an update is taken by itself
    pub series: String,
    /// MB it needs to run, and on the system's disk
    pub memory: u64,
    pub disk: u64,
    /// where it listens inside, and on the computer when that is free
    pub port: u16,
    pub opens: u16,
    /// a page, or something else that takes an address
    pub web: bool,
    /// whom the password is for, where there is one
    #[serde(default)]
    pub user: Option<String>,
    /// in the order they start. They share the network of the first, so
    /// each reaches the others at 127.0.0.1 and nothing else does
    pub containers: Vec<Container>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Container {
    pub name: String,
    /// `sha256:…` of what its maker published, for every processor
    pub image: String,
    /// the same image at each, the first asked first
    pub from: Vec<String>,
    /// what its maker calls the newest of this series: the weekly job asks
    /// for its hash (.github/apps_newer.py), a computer never does
    pub tag: String,
    /// folders of the app's data, and where it finds them
    pub keeps: BTreeMap<String, String>,
    /// files its data starts with, line by line; one that is there is its
    /// owner's and stays
    #[serde(default)]
    pub writes: BTreeMap<String, Vec<String>>,
    /// settings; `@password` and `@key` are made on the computer, the same
    /// in all of one app's
    pub env: BTreeMap<String, String>,
    /// the lines of a settings file it finds at `/etc/commonty.conf`, for what
    /// a program would otherwise be told on its command line
    #[serde(default)]
    pub conf: Vec<String>,
    /// as the computer's owner themselves, with no other right: root inside is
    /// the owner outside, and nothing else is given. Not Podman's `keep-id`,
    /// which wants the folder of all images open to everyone
    #[serde(default)]
    pub as_owner: bool,
    /// a command of its own instead of the image's
    #[serde(default)]
    pub command: Vec<String>,
    /// run inside it: it ends well once the app is up
    pub up: Vec<String>,
}

fn plain(s: &str, more: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c))
}

/// Whether a setting ends in a word made on the computer
fn made(v: &str) -> bool {
    ["@password", "@key"].iter().any(|w| v.strip_suffix(w).is_some_and(|before| before.is_empty() || before.ends_with(' ') && plain(before, "- ")))
}

impl Recipe {
    /// Nothing in it can mean more to a shell or a unit than its own words
    pub fn check(&self) -> Result<(), String> {
        let no = |what: &str| Err(format!("{}: {what}", self.id));
        if !plain(&self.id, "-") || !plain(&self.series, ".") || !plain(&self.name, " -.") || self.rev == 0 || self.opens < 1024 || self.port == 0 {
            return no("its numbers");
        }
        if self.containers.is_empty() || self.containers.last().is_some_and(|c| c.name != "main") {
            return no("the last is `main`");
        }
        let mut folders = BTreeSet::new();
        for c in &self.containers {
            let hash = c.image.strip_prefix("sha256:").unwrap_or("");
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                return no("an image without its hash");
            }
            if !plain(&c.name, "") || !plain(&c.tag, "-.") || c.from.is_empty() || !c.from.iter().all(|f| f.contains('.') && plain(f, "-._/")) {
                return no("an image's name");
            }
            if !c.keeps.iter().all(|(k, at)| folders.insert(k) && plain(k, "-") && at.starts_with('/') && !at.contains("..") && plain(at, "-._/")) {
                return no("a folder");
            }
            if !c.env.iter().all(|(k, v)| plain(k, "_") && (made(v) || plain(v, "-._/:, '$[]();") && !v.contains("$("))) {
                return no("a setting");
            }
            if !c.conf.iter().all(|l| made(l) || plain(l, "-._/ ")) {
                return no("a settings file");
            }
            // only where the owner's own user writes
            if !c.writes.iter().all(|(at, lines)| {
                let into = at.split_once('/').is_some_and(|(k, f)| c.keeps.contains_key(k) && plain(f, "-.") && !f.starts_with('.'));
                into && c.as_owner && lines.iter().all(|l| !l.is_empty() && !l.starts_with('#') && !l.chars().any(char::is_control))
            }) {
                return no("a file");
            }
            if c.up.is_empty() || !c.up.iter().chain(&c.command).all(|w| plain(w, "-._/:=,")) {
                return no("a command");
            }
        }
        Ok(())
    }

    fn password(&self) -> bool {
        self.containers.iter().any(|c| c.env.values().chain(&c.conf).any(|v| v.ends_with("@password")))
    }

    fn local(&self, c: &Container) -> String {
        format!("localhost/commonty/{}-{}:{}", self.id, c.name, c.image.strip_prefix("sha256:").unwrap_or_default().get(..16).unwrap_or_default())
    }

    // the file Quadlet makes a unit of
    fn unit(&self, n: usize) -> String {
        let (c, id) = (&self.containers[n], &self.id);
        let named = |c: &Container| format!("commonty-{id}-{}", c.name);
        let first = &self.containers[0];
        let mut u = format!("[Unit]\nDescription={}\nConditionPathExists=!%h/.config/commonty-apps/{id}/off\n", self.name);
        if n > 0 {
            // it lives in the first one's network, and starts again with it
            let before: Vec<String> = self.containers[..n].iter().map(|c| format!("{}.service", named(c))).collect();
            u += &format!("BindsTo={0}\nAfter={0}\n", before.join(" "));
        }
        let later: Vec<String> = self.containers[n + 1..].iter().map(|c| format!("{}.service", named(c))).collect();
        if !later.is_empty() {
            u += &format!("Upholds={}\n", later.join(" "));
        }
        u += &format!("[Container]\nContainerName={}\nImage={}\nPull=never\nNoNewPrivileges=true\n", named(c), self.local(c));
        if n == 0 {
            u += &format!("PublishPort=127.0.0.1:@PORT@:{}\n", self.port);
        } else {
            u += &format!("Network=container:{}\n", named(first));
        }
        if c.as_owner {
            u += "User=0\nGroup=0\nDropCapability=all\n";
        }
        for (k, at) in &c.keeps {
            u += &format!("Volume=%h/apps/{id}/{k}:{at}:Z\n");
        }
        if !c.conf.is_empty() {
            u += &format!("Volume=%h/.config/commonty-apps/{id}/conf-{}:/etc/commonty.conf:ro,Z\n", c.name);
        }
        for (k, v) in c.env.iter().filter(|(_, v)| !made(v)) {
            u += &format!("Environment=\"{k}={v}\"\n");
        }
        if c.env.values().any(|v| made(v)) {
            u += &format!("EnvironmentFile=%h/.config/commonty-apps/{id}/env-{}\n", c.name);
        }
        if !c.command.is_empty() {
            u += &format!("Exec={}\n", c.command.join(" "));
        }
        // after a cut of the power all are still in the store, and the first is
        // not replaced while another names it
        let clear = if n == 0 && self.containers.len() > 1 { format!("ExecStartPre=-/usr/bin/podman rm -f -i --depend {}\n", named(c)) } else { String::new() };
        // on data that is not settled only the job that settles it starts it
        // (apps.sh), never the computer coming on
        let settled = format!("ExecCondition=/bin/sh -c '[ -e %t/commonty-apps-{id} ] || [ -e %h/.config/commonty-apps/{id}/is -a ! -e %h/apps/.{id}.before ]'\n");
        // with its image gone it waits for the app instead of failing for ever
        u + &format!("[Service]\nExecCondition=/usr/bin/podman image exists {}\n", self.local(c)) + &settled + &clear + "Environment=CONTAINERS_STORAGE_CONF=%h/.config/commonty-apps/storage.conf\nRestart=always\nRestartSec=5\nTimeoutStartSec=300\n[Install]\nWantedBy=default.target\n"
    }

    // what apps.sh reads of it
    fn told(&self) -> String {
        let quoted = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
        let lines = |f: &dyn Fn(&Container) -> Vec<String>| quoted(&self.containers.iter().flat_map(f).collect::<Vec<_>>().join("\n"));
        let units: Vec<String> = (0..self.containers.len()).map(|n| format!("### commonty-{}-{}.container\n{}", self.id, self.containers[n].name, self.unit(n))).collect();
        format!("rev={} series={} opens={}\nimages={}\nenvs={}\nkeeps={}\nfiles={}\nconfs={}\nups={}\nunits={}\n", self.rev, self.series, self.opens,
            lines(&|c| vec![format!("{} {} {}", self.local(c), c.image, c.from.join(" "))]),
            lines(&|c| c.env.iter().filter(|(_, v)| made(v)).map(|(k, v)| format!("{} {k} {v}", c.name)).collect()),
            lines(&|c| c.keeps.keys().cloned().collect()),
            lines(&|c| c.writes.iter().map(|(at, l)| format!("### {at}\n{}", l.join("\n"))).collect()),
            lines(&|c| if c.conf.is_empty() { vec![] } else { vec![format!("### {}\n{}", c.name, c.conf.join("\n"))] }),
            lines(&|c| vec![format!("{}\t{}", c.name, c.up.join(" "))]),
            quoted(units.join("").trim_end()))
    }
}

/// Every recipe of this app
pub fn recipes() -> Result<Vec<Recipe>, String> {
    let all: Vec<Recipe> = serde_json::from_str(RECIPES).map_err(|e| e.to_string())?;
    all.iter().try_for_each(Recipe::check)?;
    Ok(all)
}

fn recipe(id: &str) -> Result<Recipe, String> {
    recipes()?.into_iter().find(|r| r.id == id).ok_or_else(|| "no such app".into())
}

/// One app as its computer says it is
#[derive(Debug, PartialEq)]
struct Is<'a> {
    app: &'a str,
    state: &'a str,
    rev: u32,
    series: &'a str,
    port: u16,
    /// the version that last did not start on it
    tried: u32,
    why: String,
}

// a line of its answer, read as from a stranger
fn is(line: &str) -> Option<Is<'_>> {
    let mut w = line.splitn(7, ' ');
    let (app, state) = (w.next()?, w.next()?);
    if !["installing", "updating", "removing", "running", "starting", "down", "stopped", "gone", "failed", "cut"].contains(&state) {
        return None;
    }
    let (rev, series, port) = (w.next()?.parse().ok()?, w.next()?, w.next()?.parse().ok()?);
    let tried = w.next()?.parse().ok()?;
    let why = w.next().unwrap_or("").chars().filter(|c| !c.is_control()).take(200).collect::<String>();
    Some(Is { app, state, rev, series, port, tried, why: why.trim().into() })
}

/// Whether what this app has may take the place of what is there: never an
/// older one, as another device of the owner may have a newer app, and never
/// another series, whose files are not the same
fn follows(r: &Recipe, i: &Is) -> bool {
    r.rev >= i.rev && r.series == i.series
}

/// Why it cannot be put there, in numbers
fn no_room(r: &Recipe, memory: u64, left: u64, disk: u64) -> Option<String> {
    if memory < r.memory + 256 {
        Some(format!("it needs a computer with {} GB of memory", (r.memory + 256).div_ceil(512) as f64 / 2.0))
    } else if left < r.memory {
        Some(format!("it needs {} MB of memory, and {left} MB are free", r.memory))
    } else if disk < r.disk + SPARE {
        Some(format!("it needs {:.1} GB of the system's disk, and {:.1} GB are free", (r.disk + SPARE) as f64 / 1024.0, disk as f64 / 1024.0))
    } else {
        None
    }
}

/// All of them as the page shows them, from what the computer says
pub fn shown(said: &str) -> Result<Value, String> {
    let mut lines = said.lines();
    let room: Vec<&str> = lines.next().and_then(|l| l.strip_prefix("room ")).ok_or("it does not say what is on it")?.split(' ').collect();
    let n = |i: usize| room.get(i).and_then(|w| w.parse::<u64>().ok()).ok_or("it does not say what room it has");
    let (memory, left, disk) = (n(0)?, n(1)?, n(2)?);
    let here: Vec<Is> = lines.filter_map(is).collect();
    // Podman there would need its owner's configuration changed
    if room.get(4) == Some(&"nixos") {
        return Ok(json!({ "apps": [], "not": "Apps are not on NixOS yet" }));
    }
    let apps: Vec<Value> = recipes()?.iter().map(|r| {
        let mut v = json!({ "id": r.id, "name": r.name, "about": r.about, "licence": r.licence, "web": r.web, "state": "none",
            "user": r.user, "password": r.password() });
        match here.iter().find(|i| i.app == r.id) {
            Some(i) => {
                // Start puts the version before back, and starts it
                let (state, why) = if i.state == "cut" { ("down", "Its update was cut off, and the version before is still there") } else { (i.state, i.why.as_str()) };
                v["state"] = json!(state);
                v["port"] = json!(i.port);
                v["why"] = json!(why);
            }
            None => v["not"] = json!(no_room(r, memory, left, disk)),
        }
        v
    }).collect();
    Ok(json!({ "apps": apps }))
}

/// Those to bring back or up to date without being asked, and how
pub fn due(said: &str) -> Vec<(String, &'static str)> {
    let Ok(all) = recipes() else { return vec![] };
    said.lines().skip(1).filter_map(is).filter_map(|i| {
        let r = all.iter().find(|r| r.id == i.app)?;
        match i.state {
            // cut off half way: what it was is put back, then tried again
            "cut" if follows(r, &i) && r.rev > i.rev.max(i.tried) => Some((i.app.to_string(), "update")),
            "cut" => Some((i.app.to_string(), "start")),
            // a version that did not start is not tried again by itself, a
            // later one is
            _ if !follows(r, &i) || r.rev <= i.tried => None,
            // a Reset took its images and Podman; tried each day until it is back
            "gone" => Some((i.app.to_string(), "install")),
            "running" | "down" if r.rev > i.rev => Some((i.app.to_string(), "update")),
            _ => None,
        }
    }).collect()
}

/// `what` done with `app` there, or `state` of all: its answer
fn asked(login: Login, what: &str, app: &str) -> Result<String, String> {
    login.said_up_to(MOST_SAID, &doing(what, app)?).map_err(words)
}

pub fn doing(what: &str, app: &str) -> Result<String, String> {
    if what == "state" {
        return Ok(format!("set -- state\n{SCRIPT}"));
    }
    Ok(done(what, &recipe(app)?))
}

fn done(what: &str, r: &Recipe) -> String {
    let with = if matches!(what, "install" | "update") { r.told() } else { String::new() };
    format!("set -- {what} {}\n{with}{SCRIPT}", r.id)
}

/// What the page asks: `apps` says how all are, the others do one thing
pub fn told(login: Login, action: &Value) -> Result<Value, String> {
    let app = action["app"].as_str().unwrap_or_default();
    let what = match action["do"].as_str().unwrap_or_default() {
        "apps" => return shown(&asked(login, "state", "")?),
        "appPassword" => return Ok(json!({ "password": password(&asked(login, "password", app)?)? })),
        "appInstall" => "install",
        "appRemove" if action["wipe"] == true => "wipe",
        "appRemove" => "remove",
        "appStop" => "stop",
        "appStart" => "start",
        _ => return Err("not a computers action".into()),
    };
    asked(login, what, app).map(|_| Value::Null)
}

/// What is due there, done without being asked: whether anything was
pub fn looked<'a>(login: &dyn Fn() -> Login<'a>) -> Result<usize, String> {
    let due = due(&asked(login(), "state", "")?);
    due.iter().try_for_each(|(app, what)| asked(login(), what, app).map(|_| ()))?;
    Ok(due.len())
}

/// Its first password, made there
fn password(said: &str) -> Result<String, String> {
    let p = said.trim();
    if p.len() == 32 && p.bytes().all(|b| b.is_ascii_hexdigit()) { Ok(p.into()) } else { Err("it has no password".into()) }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "apps_tests.rs"]
mod cut;

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn every_recipe_is_one_that_can_say_no_more_than_it_means() {
        let all = recipes().unwrap();
        assert_eq!(all.iter().map(|r| &r.id).collect::<BTreeSet<_>>().len(), all.len());
        let free = ["PostgreSQL", "MIT", "BSD-3-Clause", "Apache-2.0", "GPL-2.0", "GPL-2.0-or-later", "GPL-3.0", "AGPL-3.0"];
        for r in &all {
            assert!(free.contains(&r.licence.as_str()) && r.source.starts_with("https://"), "{}", r.id);
            assert!(r.user.is_none() || r.password(), "{}", r.id);
            for what in ["install", "update", "remove", "password"] {
                assert!(Command::new("sh").args(["-n", "-c", &doing(what, &r.id).unwrap()]).status().unwrap().success());
            }
        }
        // what would mean more is refused
        let bad = |f: &dyn Fn(&mut Recipe)| {
            let mut r = recipe("postgres").unwrap();
            f(&mut r);
            assert!(r.check().is_err());
        };
        bad(&|r| r.containers[0].image = "sha256:latest".into());
        bad(&|r| r.containers[0].from = vec!["docker.io/library/postgres:18".into()]);
        bad(&|r| drop(r.containers[0].keeps.insert("..".into(), "/x".into())));
        bad(&|r| drop(r.containers[0].keeps.insert("x".into(), "/x/../../etc".into())));
        bad(&|r| drop(r.containers[0].env.insert("A".into(), "$(id)".into())));
        bad(&|r| drop(r.containers[0].env.insert("A".into(), "x\nExec=y".into())));
        bad(&|r| r.containers[0].up = vec!["a;b".into()]);
        let writes = |at: &'static str, line: &'static str| move |r: &mut Recipe| {
            r.containers[0].as_owner = true;
            r.containers[0].writes.insert(at.into(), vec![line.into()]);
        };
        let mut r = recipe("postgres").unwrap();
        writes("data/a.js", "it's")(&mut r);
        r.check().unwrap();
        for (at, line) in [("data/../a", "x"), ("data/.profile", "x"), ("a.js", "x"), ("other/a.js", "x"), ("data/a.js", "### b"), ("data/a.js", "a\nb"), ("data/a.js", "")] {
            bad(&writes(at, line));
        }
        for name in ["", "a\nb", "a%h", "a\\", "$(id)"] {
            bad(&|r| r.name = name.into());
        }
        bad(&|r| r.containers[0].conf = vec!["a\nb".into()]);
        bad(&|r| r.containers[0].conf = vec!["### b".into()]);
        bad(&|r| r.id = "../x".into());
        assert!(doing("install", "$(id)").is_err());
    }

    #[test]
    fn it_listens_on_the_computer_alone_and_runs_as_its_owner() {
        for r in recipes().unwrap() {
            let units: Vec<String> = (0..r.containers.len()).map(|n| r.unit(n)).collect();
            let all = units.join("");
            assert_eq!(all.matches("PublishPort=").count(), 1, "{}", r.id);
            assert!(units[0].contains(&format!("PublishPort=127.0.0.1:@PORT@:{}\n", r.port)));
            assert_eq!(all.matches("NoNewPrivileges=true").count(), units.len());
            assert!(!all.contains("Privileged") && !all.contains("Network=host") && !all.contains("@password") && !all.contains("@key"));
            for (c, u) in r.containers.iter().zip(&units) {
                assert_eq!(c.as_owner, u.contains("User=0\nGroup=0\nDropCapability=all\n"));
                assert!(!u.contains("UserNS="));
            }
            // several come back after a cut of the power
            assert_eq!(units[0].contains("ExecStartPre=-/usr/bin/podman rm -f -i --depend "), units.len() > 1);
            // nothing of its owner's but its own folders
            assert!(all.lines().filter(|l| l.starts_with("Volume=")).all(|l| l.starts_with(&format!("Volume=%h/apps/{}/", r.id)) || l.starts_with(&format!("Volume=%h/.config/commonty-apps/{}/conf-", r.id))));
            // a word made here is on no command line, which every user can read
            assert!(r.containers.iter().all(|c| !c.command.iter().any(|w| w.contains('@')) && !c.env.iter().any(|(k, v)| k.ends_with("FLAGS") && made(v))));
            // its services are named by their beginning when it is cut off
            assert!(recipes().unwrap().iter().all(|o| o.id == r.id || !o.id.starts_with(&format!("{}-", r.id))) && !r.id.starts_with("apps"));
        }
    }

    #[test]
    fn what_a_computer_says_of_them_is_read_as_a_strangers() {
        let v = shown("room 8000 6000 9000 9000 ubuntu\npostgres running 1 18 5433 0 \nuptime-kuma failed 0 - 0 0 E: no \u{1b}[31mroom\nevil running 1 1 1 0 \npaperless-ngx owned 1 1 1 0\n").unwrap();
        let of = |id: &str| v["apps"].as_array().unwrap().iter().find(|a| a["id"] == id).cloned().unwrap();
        assert_eq!((of("postgres")["state"].as_str(), of("postgres")["port"].as_u64()), (Some("running"), Some(5433)));
        assert_eq!(of("uptime-kuma")["why"], "E: no [31mroom");
        assert_eq!(of("paperless-ngx")["state"], "none");
        assert!(!v.to_string().contains("evil"));
        for said in ["", "bash: sudo", "room x", "room 1 2"] {
            assert!(shown(said).is_err(), "{said}");
        }
        assert!(shown("room 8000 6000 9000 9000 nixos").unwrap()["not"].is_string());
        // cut off half way: off, and Start is what the page offers
        let v = shown("room 8000 6000 9000 9000 ubuntu\npostgres cut 1 18 5433 0\n").unwrap();
        let a = &v["apps"][0];
        assert!(a["state"] == "down" && a["why"].as_str().unwrap().contains("the version before is still there"), "{a}");
        // no room is said in numbers, before anything is fetched
        let v = shown("room 8000 6000 1000 9000 debian").unwrap();
        assert_eq!(v["apps"][0]["not"], "it needs 1.2 GB of the system's disk, and 1.0 GB are free");
        let v = shown("room 500 400 90000 9000 debian").unwrap();
        assert_eq!(v["apps"][0]["not"], "it needs a computer with 0.5 GB of memory");
    }

    #[test]
    fn an_update_is_taken_forwards_and_within_its_series_alone() {
        let r = recipe("postgres").unwrap();
        let (rev, series) = (r.rev, &r.series);
        let line = |state: &str, rev: u32, series: &str, tried: u32, why: &str| due(&format!("room 1 1 1 1 debian\npostgres {state} {rev} {series} 5432 {tried} {why}\n"));
        let go = |state: &str, rev: u32, series: &str, why: &str| line(state, rev, series, 0, why);
        assert_eq!(go("gone", rev, series, ""), [("postgres".to_string(), "install")]);
        assert_eq!(go("gone", rev, series, "no network"), [("postgres".to_string(), "install")]);
        assert_eq!(go("running", rev, series, ""), []);
        assert_eq!(go("running", rev + 1, series, ""), [], "another device of its owner has a newer app");
        assert_eq!(go("gone", rev + 1, series, ""), []);
        assert_eq!(go("running", rev - 1, series, ""), [("postgres".to_string(), "update")]);
        assert_eq!(go("running", rev - 1, "17", ""), [], "its files are another version's");
        assert_eq!(line("running", rev - 1, series, rev, "it did not start"), [], "not tried again and again");
        assert_eq!(line("gone", rev, series, rev, "it did not start"), []);
        assert_eq!(line("running", rev - 1, series, rev - 1, "it did not start"), [("postgres".to_string(), "update")], "a later one is");
        assert_eq!(go("running", rev - 1, series, "no network"), [("postgres".to_string(), "update")]);
        assert_eq!(go("cut", rev - 1, series, ""), [("postgres".to_string(), "update")]);
        assert_eq!(go("cut", rev, series, ""), [("postgres".to_string(), "start")]);
        assert_eq!(go("cut", rev + 1, "19", ""), [("postgres".to_string(), "start")], "what was there is put back whatever this app has");
        assert_eq!(go("stopped", rev - 1, series, ""), []);
    }

    // on a computer that lacks Valkey, named as `dana@127.0.0.1:2222` with the
    // seed of a key it lets in, in hex: installed, updated with its data kept,
    // a broken version put back, stopped, begun, removed, and there again
    #[test]
    fn an_app_lives_through_all_that_is_done_to_it() {
        use crate::keys::between_port;
        use ed25519_dalek::SigningKey;
        use std::time::{Duration, Instant};
        let (Ok(at), Ok(seed)) = (std::env::var("COMMONTY_APPS_AT"), std::env::var("COMMONTY_APPS_KEY")) else {
            eprintln!("skipped: no computer named");
            return;
        };
        let (user, at) = at.split_once('@').unwrap();
        let (host, port) = at.rsplit_once(':').unwrap();
        let (host, port) = (host.to_string(), port.parse().unwrap());
        let mut key = [0u8; 32];
        hex::decode_to_slice(seed, &mut key).unwrap();
        let keys = [SigningKey::from_bytes(&key)];
        let carry = |s: std::net::TcpStream| {
            let host = host.clone();
            std::thread::spawn(move || between_port(s, &host, port));
        };
        let login = || Login { ssh: Command::new("ssh"), user, keys: &keys, carry: &carry };
        let ask = |v: Value| told(login(), &v).unwrap();
        // what it is once the computer is done with it
        let settled = || {
            let from = Instant::now();
            loop {
                // one look missed is looked again, as the page does
                let Ok(all) = told(login(), &json!({ "do": "apps" })) else {
                    assert!(from.elapsed() < Duration::from_secs(1200));
                    continue;
                };
                let v = all["apps"].as_array().unwrap().iter().find(|a| a["id"] == "valkey").unwrap().clone();
                if !["installing", "updating", "removing", "starting"].contains(&v["state"].as_str().unwrap()) {
                    return v;
                }
                assert!(from.elapsed() < Duration::from_secs(1200), "{v}");
                std::thread::sleep(Duration::from_secs(3));
            }
        };
        let password = || ask(json!({ "do": "appPassword", "app": "valkey" }))["password"].as_str().unwrap().to_string();
        let says = |what: &str| {
            let script = format!("export CONTAINERS_STORAGE_CONF=$HOME/.config/commonty-apps/storage.conf; podman exec commonty-valkey-main valkey-cli --no-auth-warning -a {} {what} 2>/dev/null", password());
            login().said(&script).unwrap().trim().to_string()
        };
        assert_eq!(settled()["state"], "none");
        ask(json!({ "do": "appInstall", "app": "valkey" }));
        assert_eq!(settled()["state"], "running");
        let first = password();
        assert_eq!((says("set a 42").as_str(), says("get a").as_str()), ("OK", "42"));
        let begin = |what: &str, change: &dyn Fn(&mut Recipe)| {
            let mut r = recipe("valkey").unwrap();
            change(&mut r);
            login().said_up_to(MOST_SAID, &done(what, &r)).unwrap();
        };
        let update = |change: &dyn Fn(&mut Recipe)| {
            begin("update", change);
            settled()
        };
        // what kills the job once `when` is true there, by itself: a login is
        // not held that long. Then whether it did
        let kills = |when: &str| {
            let watch = format!("rm -f /tmp/cut; n=0; until {when}; do n=\\$((n + 1)); if [ \\$n -gt 9000 ]; then echo late >/tmp/cut; exit; fi; sleep 0.05; done; systemctl --user kill -s KILL commonty-apps-valkey.service && echo killed >/tmp/cut");
            login().said(&format!("rm -f /tmp/cut; systemd-run --user -q --collect --expand-environment=no sh -c \"{watch}\"")).unwrap();
        };
        let killed = || {
            for _ in 0..200 {
                let said = login().said("cat /tmp/cut 2>/dev/null; true").unwrap_or_default();
                if !said.is_empty() {
                    return said.trim() == "killed";
                }
                std::thread::sleep(Duration::from_secs(3));
            }
            false
        };
        let broken = |rev: u32| move |r: &mut Recipe| {
            r.rev = rev;
            r.containers[0].command = vec!["false".into()];
        };
        let v = update(&|r| r.rev += 1);
        assert_eq!((&v["state"], &v["why"], says("get a").as_str()), (&json!("running"), &json!(""), "42"));
        let v = update(&|r| {
            r.rev += 2;
            r.containers[0].command = vec!["false".into()];
        });
        assert_eq!((&v["state"], says("get a").as_str()), (&json!("running"), "42"));
        assert!(v["why"].as_str().unwrap().contains("the version before is back"), "{v}");
        // cut off while the copy is made, while the new one starts, and on the
        // way back: it does not run, and is what it was once it is looked at
        for when in ["[ -e ~/apps/.valkey.copying ]", "[ -e ~/apps/.valkey.before ]", "[ -e ~/.config/commonty-apps/valkey/tried ]"] {
            login().said("rm -f ~/.config/commonty-apps/valkey/tried").unwrap();
            kills(when);
            begin("update", &broken(9));
            assert!(killed(), "{when}");
            std::thread::sleep(Duration::from_secs(5));
            let v = settled();
            eprintln!("{when}: {v}");
            if v["state"] != "running" {
                ask(json!({ "do": "appStart", "app": "valkey" }));
            }
            assert_eq!((&settled()["state"], says("get a").as_str()), (&json!("running"), "42"), "{when}");
        }
        ask(json!({ "do": "appStop", "app": "valkey" }));
        assert_eq!(settled()["state"], "stopped");
        ask(json!({ "do": "appStart", "app": "valkey" }));
        assert_eq!(settled()["state"], "running");
        ask(json!({ "do": "appRemove", "app": "valkey", "wipe": false }));
        assert_eq!(settled()["state"], "none");
        // a broken version over the data it left, and one that may not
        begin("install", &broken(9));
        let v = settled();
        assert!(v["state"] == "failed" && v["why"].as_str().unwrap().contains("its data is as it was"), "{v}");
        begin("install", &|r| r.series = "8".into());
        assert!(settled()["why"].as_str().unwrap().contains("version 8 cannot read it"));
        begin("install", &|r| r.rev += 1);
        assert_eq!((&settled()["state"], says("get a").as_str()), (&json!("running"), "42"));
        ask(json!({ "do": "appRemove", "app": "valkey", "wipe": false }));
        assert_eq!(settled()["state"], "none");
        ask(json!({ "do": "appInstall", "app": "valkey" }));
        assert!(settled()["why"].as_str().unwrap().contains("of a newer version than this Commonty has"));
        begin("install", &|r| r.rev += 1);
        assert_eq!((&settled()["state"], says("get a").as_str(), password()), (&json!("running"), "42", first));
        // another app with the same image keeps it
        let shared = "export CONTAINERS_STORAGE_CONF=$HOME/.config/commonty-apps/storage.conf; I=$(podman images --format '{{.Repository}}:{{.Tag}}' | grep /valkey-main)";
        login().said(&format!("{shared}; podman tag \"$I\" localhost/commonty/another-valkey:1")).unwrap();
        ask(json!({ "do": "appRemove", "app": "valkey", "wipe": true }));
        assert_eq!(settled()["state"], "none");
        // on no command line
        assert_eq!(login().said("ps -eo args | grep -c [r]equirepass; true").unwrap().trim(), "0");
        assert_eq!(login().said("ls -A ~/apps ~/.config/commonty-apps | grep -c valkey; true").unwrap().trim(), "0");
        let left = login().said("export CONTAINERS_STORAGE_CONF=$HOME/.config/commonty-apps/storage.conf; podman images --format '{{.Repository}}' | grep valkey; podman rmi localhost/commonty/another-valkey:1 >/dev/null").unwrap();
        assert!(left.contains("another-valkey") && !left.contains("/valkey-main"), "{left}");
    }
}
