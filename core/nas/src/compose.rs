//! The text a person pastes into their NAS: one container that may do little,
//! with the folders they named, read-only
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// The image the person loads by hand
pub const IMAGE: &str = "commonty-nas:1";
/// what an environment variable may hold, with room to spare
const MOST_JOIN: usize = 100_000;

/// The kinds of NAS, and whose files the container reads as there: the first
/// user a person makes on it, or the one it has for its apps
pub const KINDS: &[(&str, &str)] =
    &[("synology", "1026:100"), ("qnap", "1000:100"), ("truenas", "568:568"), ("unraid", "99:100"), ("omv", "1000:100"), ("other", "1000:1000")];

// a name for each folder in the container: its last part, told apart
fn names(paths: &[String]) -> Vec<String> {
    let mut had = BTreeSet::new();
    paths
        .iter()
        .map(|p| {
            let base = p.rsplit('/').next().unwrap_or("folder");
            let mut name = base.to_string();
            let mut n = 2;
            while !had.insert(name.clone()) {
                name = format!("{base} {n}");
                n += 1;
            }
            name
        })
        .collect()
}

fn path(p: &str) -> Result<String, String> {
    let t = p.trim().trim_end_matches('/');
    let bad = !t.starts_with('/') || t.chars().any(char::is_control) || t.split('/').skip(1).any(|x| matches!(x, "" | "." | "..") || x.len() > 200);
    if bad { Err(format!("{} is no full path: it starts with / and names a folder", p.trim())) } else { Ok(t.into()) }
}

fn user(u: &str) -> Result<&str, String> {
    let u = u.trim();
    let id = |s: &str| s.parse::<u32>().is_ok_and(|n| n > 0);
    u.split_once(':').filter(|(a, b)| id(a) && id(b)).map(|_| u).ok_or_else(|| "Runs as takes two numbers over 0, as 1000:100".into())
}

// JSON's strings are YAML's; a $ is compose's own unless doubled
fn text(s: &str) -> String {
    Value::from(s.replace('$', "$$")).to_string()
}

pub fn compose(name: &str, as_user: &str, paths: &[String], joining: &str) -> Result<String, String> {
    if joining.len() > MOST_JOIN {
        return Err("Your account's history is too long for a NAS: type your recovery key once in Settings to shorten it".into());
    }
    let as_user = user(as_user)?;
    let mut seen = BTreeSet::new();
    let paths: Vec<String> = paths.iter().filter(|p| !p.trim().is_empty()).map(|p| path(p)).collect::<Result<Vec<_>, _>>()?.into_iter().filter(|p| seen.insert(p.clone())).collect();
    if paths.is_empty() {
        return Err("Name at least one folder".into());
    }
    let mut mounts = String::new();
    for (p, n) in paths.iter().zip(names(&paths)) {
        mounts += &format!(
            "      - type: bind\n        source: {}\n        target: {}\n        read_only: true\n        bind:\n          create_host_path: false\n",
            text(p),
            text(&format!("/folders/{n}"))
        );
    }
    Ok(format!(
        "services:\n  commonty:\n    image: {IMAGE}\n    pull_policy: never\n    container_name: commonty-nas\n    user: \"{as_user}\"\n    read_only: true\n    cap_drop: [ALL]\n    security_opt: [\"no-new-privileges:true\"]\n    mem_limit: 512m\n    restart: unless-stopped\n    environment:\n      COMMONTY_NAME: {}\n      COMMONTY_JOIN: {}\n    volumes:\n      - type: volume\n        source: commonty\n        target: /data\n{mounts}volumes:\n  commonty: {{}}\n",
        text(name),
        text(joining)
    ))
}

pub fn kinds() -> Value {
    KINDS.iter().map(|(k, u)| json!({ "kind": k, "user": u })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_gives_the_folders_and_nothing_more() {
        let of = |paths: &[&str]| compose("Attic \"1\"\n$HOME", "1026:100", &paths.iter().map(|s| s.to_string()).collect::<Vec<_>>(), "abc");
        let t = of(&["/volume1/films/", " /volume2/films", "/volume1/a: b $x\"", "", "/volume1/films"]).unwrap();
        for has in [
            "source: \"/volume1/films\"\n        target: \"/folders/films\"\n        read_only: true",
            "source: \"/volume2/films\"\n        target: \"/folders/films 2\"\n        read_only: true",
            "source: \"/volume1/a: b $$x\\\"\"",
            "COMMONTY_NAME: \"Attic \\\"1\\\"\\n$$HOME\"",
            "cap_drop: [ALL]",
            "read_only: true\n    cap_drop",
            "no-new-privileges:true",
        ] {
            assert!(t.contains(has), "{has}\n{t}");
        }
        assert_eq!(t.matches("type: bind").count(), 3);
        for no in ["privileged: true", "network_mode", "ports:", "docker.sock", "devices:", "cap_add"] {
            assert!(!t.contains(no), "{no}");
        }
    }

    #[test]
    fn what_is_no_path_or_user_is_refused() {
        let of = |p: &str, u: &str| compose("a", u, &[p.to_string()], "abc");
        for p in ["", "films", "/", "/a/../b", "/a//b", "/a\nb", "./a"] {
            assert!(of(p, "1000:100").is_err(), "{p}");
        }
        for u in ["0:0", "0:100", "root", "1000", "1000:0", "1000:100\nprivileged: true", ""] {
            assert!(of("/a", u).is_err(), "{u}");
        }
    }
}
