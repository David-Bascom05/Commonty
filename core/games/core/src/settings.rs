//! The settings form (games.md, The catalogue): made from the egg's variables,
//! our four first, the rest under More settings; and the server's environment
//! made from what the member chose. A choice is held to its egg's rules
//! here, once, whether it came from the app or a custom egg.
use crate::catalogue::{Game, Kind, Ours, Setting};
use std::collections::BTreeMap;

pub type Env = BTreeMap<String, String>;

pub struct Form<'a> {
    pub ours: Vec<&'a Setting>,
    pub more: Vec<&'a Setting>,
}

pub fn form(game: &Game) -> Form<'_> {
    let mut ours: Vec<&Setting> = game.settings.iter().filter(|s| s.editable && s.ours.is_some()).collect();
    // one field for each of the four: the first the egg names
    ours.sort_by_key(|s| s.ours);
    ours.dedup_by_key(|s| s.ours);
    let more = game
        .settings
        .iter()
        .filter(|s| s.editable && !ours.iter().any(|o| o.var == s.var))
        .collect();
    Form { ours, more }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    // a setting the form does not show, or no such setting
    NotEditable(String),
    NotAChoice(String),
    NotANumber(String),
    NotYesNo(String),
    TooLong(String),
    ControlCharacter(String),
    Required(String),
    // a credential everyone guesses first
    TooCommon(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotEditable(v) => write!(f, "{v} cannot be set"),
            Refused::NotAChoice(v) => write!(f, "{v} is not one of its choices"),
            Refused::NotANumber(v) => write!(f, "{v} must be a number"),
            Refused::NotYesNo(v) => write!(f, "{v} must be yes or no"),
            Refused::TooLong(v) => write!(f, "{v} is too long"),
            Refused::ControlCharacter(v) => write!(f, "{v} has a character a setting cannot hold"),
            Refused::Required(v) => write!(f, "{v} cannot be empty"),
            Refused::TooCommon(v) => write!(f, "{v} is one everyone guesses: pick another, or leave it empty for one made for you"),
        }
    }
}

// longest any value may be, whatever its egg says
const MAX_VALUE: usize = 256;
const PASSWORD_LEN: usize = 20;
const PASSWORD_ALPHABET: &[u8] = b"abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";

fn check(s: &Setting, v: &str) -> Result<(), Refused> {
    let name = || s.label.clone();
    if v.chars().any(char::is_control) {
        return Err(Refused::ControlCharacter(name()));
    }
    if v.len() > MAX_VALUE || s.max_len.is_some_and(|m| v.chars().count() > m) {
        return Err(Refused::TooLong(name()));
    }
    if v.is_empty() {
        return if s.required && s.kind != Kind::Password { Err(Refused::Required(name())) } else { Ok(()) };
    }
    if let Some(c) = &s.choices {
        if !c.iter().any(|c| c == v) {
            return Err(Refused::NotAChoice(name()));
        }
    }
    match s.kind {
        Kind::Number if v.parse::<i64>().is_err() && v.parse::<f64>().map_or(true, |f| !f.is_finite()) => {
            Err(Refused::NotANumber(name()))
        }
        Kind::Bool if !matches!(v, "0" | "1" | "true" | "false") => Err(Refused::NotYesNo(name())),
        _ => Ok(()),
    }
}

/// A new server's environment: the egg's defaults, then the member's choices
/// on the settings the form shows, then the ports. A password whose egg
/// default is not empty is replaced with a random one unless the member set
/// their own: the egg is public, so its default is too. `random` fills a
/// buffer with secure random bytes.
pub fn environment(
    game: &Game,
    chosen: &BTreeMap<String, String>,
    random: &mut dyn FnMut(&mut [u8]),
) -> Result<Env, Refused> {
    let mut env: Env = game.settings.iter().map(|s| (s.var.clone(), s.default.clone())).collect();
    apply(game, &mut env, chosen)?;
    // a credential keeps only what the member chose themselves; an egg's
    // default (public) or a common one is replaced. Only the server's join
    // password may stay empty: empty there means no password, and the
    // private network is the door
    // a token or key comes from the member (a Steam login token, an API
    // key): never the egg's default, never made up; empty until they give one
    for s in game.settings.iter().filter(|s| is_user_secret(s)) {
        if !chosen.get(&s.var).is_some_and(|c| !c.trim().is_empty()) {
            env.insert(s.var.clone(), String::new());
        }
    }
    for s in game.settings.iter().filter(|s| is_credential(s) && !is_user_secret(s)) {
        let v = env.get(&s.var).map(String::as_str).unwrap_or("");
        let own = chosen.get(&s.var).is_some_and(|c| !c.trim().is_empty());
        let open_join = s.ours == Some(Ours::Password) && v.is_empty();
        if !open_join && (!own || is_common(v)) {
            env.insert(s.var.clone(), password(random));
        }
    }
    // RCON is the runner's alone: its password is always made here, never chosen
    if let Some(r) = &game.rcon {
        if let Some(v) = &r.password_var {
            env.insert(v.clone(), password(random));
        }
        env.extend(r.set.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    for (k, p) in game.ports.iter() {
        env.insert(k.clone(), p.to_string());
    }
    let server = game.ports["SERVER_PORT"];
    for (k, off) in &game.implicit_ports {
        env.insert(k.clone(), (server + off).to_string());
    }
    Ok(env)
}

// passwords eggs ship and people pick first, lower-cased
const COMMON: &[&str] = &[
    "changeme", "change_me", "change-me", "password", "passw0rd", "pass", "admin", "administrator", "secret",
    "123456", "12345678", "1234", "12345", "123456789", "qwerty", "default", "letmein", "root", "test",
    "server", "rcon", "pterodactyl", "pelican", "adminpassword", "admin123", "password123",
];

pub fn is_common(v: &str) -> bool {
    let v = v.trim().to_ascii_lowercase();
    COMMON.contains(&v.as_str())
}

/// A setting that holds a credential: by its name's parts (PASSWORD, PASS,
/// PW, PWD...), an RCON setting that is not a switch or a port, or a label
/// or description that says password. Custom eggs are read the same way.
pub fn is_credential(s: &Setting) -> bool {
    if is_user_secret(s) {
        return true;
    }
    if s.kind == Kind::Password {
        return true;
    }
    if matches!(s.kind, Kind::Bool | Kind::Number) || s.choices.is_some() {
        return false;
    }
    let up = s.var.to_ascii_uppercase();
    let parts: Vec<&str> = up.split('_').collect();
    let by_name = parts.iter().any(|p| {
        matches!(*p, "PASSWORD" | "PASSWD" | "PASS" | "PW" | "PWD" | "PASSPHRASE" | "ADMINPASSWORD" | "RCONPASSWORD")
            || p.ends_with("PASSWORD")
            || p.ends_with("PASSWD")
    }) || (parts.contains(&"RCON") && !parts.iter().any(|p| matches!(*p, "PORT" | "ENABLE" | "ENABLED" | "IP" | "HOST")));
    let text = format!("{} {}", s.label, s.help).to_ascii_lowercase();
    by_name || !carries_arguments(&up) && (text.contains("password") || text.contains("passwd") || text.contains("passphrase"))
}

// a setting that carries a command line or flags: what its description says
// about passwords is about the game's arguments, not this value
fn carries_arguments(up: &str) -> bool {
    up.split('_').any(|p| matches!(p, "FLAGS" | "ARGS" | "ARGUMENTS" | "PARAMS" | "OPTIONS" | "CMD" | "COMMAND" | "LINE" | "STARTUP"))
}

// the Steam sign-in and branch password: the member's own, given in the
// server's console or settings, never made up (games.md, The catalogue)
const STEAM_LOGIN: &[&str] = &["STEAM_PASS", "STEAM_PASSWORD", "STEAM_AUTH", "STEAM_ACC", "STEAM_GUARD", "SRCDS_BETAPASS"];

/// A token or key the member supplies: by its name's parts (TOKEN, GSLT,
/// SECRET, KEY, APIKEY) or a label or description that says token, secret or
/// API key. Shown as a password, to the owner only, and never made up.
pub fn is_user_secret(s: &Setting) -> bool {
    if matches!(s.kind, Kind::Bool | Kind::Number) || s.choices.is_some() {
        return false;
    }
    let up = s.var.to_ascii_uppercase();
    if STEAM_LOGIN.contains(&up.as_str()) {
        return true;
    }
    let by_name = up.split('_').any(|p| {
        matches!(p, "TOKEN" | "GSLT" | "SECRET" | "KEY" | "APIKEY" | "AUTHKEY" | "LICENSE" | "LICENCE")
            || p.ends_with("TOKEN")
            || p.ends_with("APIKEY")
    });
    let text = format!("{} {}", s.label, s.help).to_ascii_lowercase();
    by_name || !carries_arguments(&up) && (text.contains("token") || text.contains("secret") || text.contains("api key") || text.contains("apikey"))
}

/// The server's credentials and their values, for its owner's eyes only
/// (access::Action::Secrets).
pub fn secrets<'a>(game: &'a Game, env: &'a Env) -> Vec<(&'a str, &'a str)> {
    let mut out: Vec<(&str, &str)> = game
        .settings
        .iter()
        .filter(|s| is_credential(s) || is_user_secret(s))
        .filter_map(|s| Some((s.label.as_str(), env.get(&s.var)?.as_str())))
        .collect();
    if let Some(v) = game.rcon.as_ref().and_then(|r| r.password_var.as_ref()) {
        if !game.settings.iter().any(|s| &s.var == v) {
            if let Some(val) = env.get(v) {
                out.push(("RCON password", val.as_str()));
            }
        }
    }
    out
}

/// Changed settings on a server that exists: only what the form shows, each
/// checked; an empty password keeps the one it has.
pub fn apply(game: &Game, env: &mut Env, chosen: &BTreeMap<String, String>) -> Result<(), Refused> {
    for (var, v) in chosen {
        let s = game
            .settings
            .iter()
            .find(|s| &s.var == var && s.editable)
            .ok_or_else(|| Refused::NotEditable(var.clone()))?;
        let v = v.trim();
        check(s, v)?;
        if is_credential(s) && is_common(v) {
            return Err(Refused::TooCommon(s.label.clone()));
        }
        if s.kind == Kind::Password && v.is_empty() && env.get(var).is_some_and(|old| !old.is_empty()) {
            continue;
        }
        let v = match (s.kind, v) {
            (Kind::Bool, "true") => "1",
            (Kind::Bool, "false") => "0",
            _ => v,
        };
        env.insert(var.clone(), v.to_string());
    }
    Ok(())
}

pub fn password(random: &mut dyn FnMut(&mut [u8])) -> String {
    let mut out = String::with_capacity(PASSWORD_LEN);
    let n = PASSWORD_ALPHABET.len();
    // rejection sampling, so every letter is as likely as any other
    let limit = 256 - 256 % n;
    while out.len() < PASSWORD_LEN {
        let mut b = [0u8; 32];
        random(&mut b);
        for x in b {
            if (x as usize) < limit && out.len() < PASSWORD_LEN {
                out.push(PASSWORD_ALPHABET[x as usize % n] as char);
            }
        }
    }
    out
}

/// What the settings say for the server page, for one of our four.
pub fn ours<'a>(game: &Game, env: &'a Env, which: Ours) -> Option<&'a str> {
    let s = game.settings.iter().find(|s| s.ours == Some(which))?;
    env.get(&s.var).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::{bundled, Kind};

    fn rng() -> impl FnMut(&mut [u8]) {
        // xorshift64: enough to stand in for the system's random bytes
        let mut n = 0x9e37_79b9_7f4a_7c15u64;
        move |b: &mut [u8]| {
            for x in b {
                n ^= n << 13;
                n ^= n >> 7;
                n ^= n << 17;
                *x = (n >> 32) as u8;
            }
        }
    }

    fn game() -> Game {
        let mut g = bundled().game("valheim").unwrap().clone();
        g.settings = vec![
            Setting {
                var: "SERVER_NAME".into(),
                label: "Server name".into(),
                default: "My Server".into(),
                kind: Kind::Text,
                help: String::new(),
                editable: true,
                required: true,
                choices: None,
                max_len: Some(10),
                ours: Some(Ours::Name),
            },
            Setting {
                var: "PASSWORD".into(),
                label: "Password".into(),
                default: "secret".into(),
                kind: Kind::Password,
                help: String::new(),
                editable: true,
                required: true,
                choices: None,
                max_len: None,
                ours: Some(Ours::Password),
            },
            Setting {
                var: "MODE".into(),
                label: "Mode".into(),
                default: "a".into(),
                kind: Kind::Text,
                help: String::new(),
                editable: true,
                required: false,
                choices: Some(vec!["a".into(), "b".into()]),
                max_len: None,
                ours: None,
            },
            Setting {
                var: "STEAM_USER".into(),
                label: "Steam user".into(),
                default: "anonymous".into(),
                kind: Kind::Text,
                help: String::new(),
                editable: false,
                required: false,
                choices: None,
                max_len: None,
                ours: None,
            },
            Setting {
                var: "PUBLIC".into(),
                label: "Public".into(),
                default: "1".into(),
                kind: Kind::Bool,
                help: String::new(),
                editable: true,
                required: false,
                choices: None,
                max_len: None,
                ours: None,
            },
        ];
        g
    }

    fn chosen(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn the_form_puts_ours_first() {
        let g = game();
        let f = form(&g);
        assert_eq!(f.ours.iter().map(|s| s.var.as_str()).collect::<Vec<_>>(), ["SERVER_NAME", "PASSWORD"]);
        assert_eq!(f.more.iter().map(|s| s.var.as_str()).collect::<Vec<_>>(), ["MODE", "PUBLIC"]);
    }

    #[test]
    fn a_public_default_password_is_never_used() {
        let g = game();
        let env = environment(&g, &chosen(&[]), &mut rng()).unwrap();
        assert_ne!(env["PASSWORD"], "secret");
        assert_eq!(env["PASSWORD"].len(), 20);
        let own = environment(&g, &chosen(&[("PASSWORD", "mine-own")]), &mut rng()).unwrap();
        assert_eq!(own["PASSWORD"], "mine-own");
    }

    #[test]
    fn choices_are_checked() {
        let g = game();
        let mut r = rng();
        assert_eq!(environment(&g, &chosen(&[("MODE", "c")]), &mut r), Err(Refused::NotAChoice("Mode".into())));
        assert_eq!(environment(&g, &chosen(&[("STEAM_USER", "me")]), &mut r), Err(Refused::NotEditable("STEAM_USER".into())));
        assert_eq!(environment(&g, &chosen(&[("NOPE", "1")]), &mut r), Err(Refused::NotEditable("NOPE".into())));
        assert_eq!(environment(&g, &chosen(&[("SERVER_NAME", "a\nb")]), &mut r), Err(Refused::ControlCharacter("Server name".into())));
        assert_eq!(environment(&g, &chosen(&[("SERVER_NAME", "elevenchars")]), &mut r), Err(Refused::TooLong("Server name".into())));
        assert_eq!(environment(&g, &chosen(&[("SERVER_NAME", " ")]), &mut r), Err(Refused::Required("Server name".into())));
        assert_eq!(environment(&g, &chosen(&[("PUBLIC", "maybe")]), &mut r), Err(Refused::NotYesNo("Public".into())));
        let env = environment(&g, &chosen(&[("PUBLIC", "false"), ("MODE", "b")]), &mut r).unwrap();
        assert_eq!((env["PUBLIC"].as_str(), env["MODE"].as_str()), ("0", "b"));
        assert_eq!(env["STEAM_USER"], "anonymous");
        assert_eq!(env["SERVER_PORT"], g.ports["SERVER_PORT"].to_string());
    }

    #[test]
    fn an_empty_password_keeps_the_one_it_has() {
        let g = game();
        let mut env = environment(&g, &chosen(&[]), &mut rng()).unwrap();
        let was = env["PASSWORD"].clone();
        apply(&g, &mut env, &chosen(&[("PASSWORD", ""), ("SERVER_NAME", "Ours")])).unwrap();
        assert_eq!(env["PASSWORD"], was);
        assert_eq!(ours(&g, &env, Ours::Name), Some("Ours"));
    }

    #[test]
    fn credentials_never_ship_a_known_default() {
        let mut listed = Vec::new();
        for g in &bundled().games {
            let env = environment(g, &BTreeMap::new(), &mut rng()).unwrap();
            for s in g.settings.iter().filter(|s| is_credential(s)) {
                listed.push(format!("{} {}", g.id, s.var));
                let v = &env[&s.var];
                assert!(!is_common(v), "{} {} ships {v:?}", g.id, s.var);
                if is_user_secret(s) {
                    continue;
                }
                assert!(v.is_empty() || *v != s.default || s.default.is_empty(), "{} {} keeps the egg's default", g.id, s.var);
                if v.is_empty() {
                    assert_eq!(s.ours, Some(Ours::Password), "{} {} left empty", g.id, s.var);
                }
            }
            if let Some(v) = g.rcon.as_ref().and_then(|r| r.password_var.as_ref()) {
                assert_eq!(env[v].len(), 20, "{} rcon", g.id);
            }
        }
        let mut tokens = Vec::new();
        for g in &bundled().games {
            let env = environment(g, &BTreeMap::new(), &mut rng()).unwrap();
            for s in g.settings.iter().filter(|s| is_user_secret(s)) {
                tokens.push(format!("{} {}", g.id, s.var));
                assert_eq!(env[&s.var], "", "{} {}: a token is the member's, never a default", g.id, s.var);
                assert_eq!(s.kind, Kind::Password, "{} {} is shown as a password", g.id, s.var);
            }
        }
        // the classification, for review: every credential the eggs have
        println!("{} credentials:\n{}\n{} of them tokens or keys:\n{}", listed.len(), listed.join("\n"), tokens.len(), tokens.join("\n"));
        for want in ["palworld ADMIN_PASSWORD", "valheim PASSWORD", "project-zomboid ADMIN_PASSWORD"] {
            assert!(listed.iter().any(|l| l == want), "{want} is not seen as a credential");
        }
    }

    #[test]
    fn credentials_by_name_label_and_description() {
        let s = |var: &str, label: &str, help: &str, kind: Kind| Setting {
            var: var.into(),
            label: label.into(),
            default: String::new(),
            kind,
            help: help.into(),
            editable: true,
            required: false,
            choices: None,
            max_len: None,
            ours: None,
        };
        for (var, label, help) in [
            ("RCON_PASS", "x", ""),
            ("ADMIN_PW", "x", ""),
            ("SERVER_PWD", "x", ""),
            ("RCON", "x", ""),
            ("ADMIN", "Admin password", ""),
            ("KEY", "x", "The password admins use"),
            ("srv_adminpassword", "x", ""),
            ("STEAM_TOKEN", "x", ""),
            ("GSLT", "x", ""),
            ("API_KEY", "x", ""),
            ("DISCORD_TOKEN", "x", ""),
            ("BOT", "x", "Your Discord bot token"),
            ("X", "Steam Web API key", ""),
        ] {
            assert!(is_credential(&s(var, label, help, Kind::Text)), "{var}");
        }
        assert!(!is_credential(&s("EXTRA_FLAGS", "Extra flags", "e.g. -password x", Kind::Text)));
        assert!(is_user_secret(&s("SRCDS_BETAPASS", "x", "", Kind::Text)) && is_user_secret(&s("STEAM_PASS", "x", "", Kind::Text)));
        for (var, label, kind) in [("RCON_PORT", "x", Kind::Text), ("RCON_ENABLED", "x", Kind::Bool), ("PASSWORD_LEN", "x", Kind::Number), ("ADMIN_USER", "Admin name", Kind::Text), ("PASSAGE", "x", Kind::Text)] {
            assert!(!is_credential(&s(var, label, "", kind)), "{var}");
        }
        assert!(is_user_secret(&s("GSLT", "x", "", Kind::Text)) && !is_user_secret(&s("SERVER_PASSWORD", "x", "", Kind::Text)));
        assert!(!is_user_secret(&s("KEYBOARD", "x", "", Kind::Text)) && !is_user_secret(&s("MONKEY_MODE", "x", "", Kind::Text)));
        assert!(is_common("ChangeMe") && is_common(" admin ") && !is_common("k3j4h5g6"));
    }

    #[test]
    fn a_member_cannot_choose_a_common_credential() {
        let g = game();
        assert_eq!(environment(&g, &chosen(&[("PASSWORD", "changeme")]), &mut rng()), Err(Refused::TooCommon("Password".into())));
        let env = environment(&g, &chosen(&[]), &mut rng()).unwrap();
        assert_eq!(secrets(&g, &env), vec![("Password", env["PASSWORD"].as_str())]);
    }

    #[test]
    fn passwords_use_the_whole_alphabet_evenly() {
        let mut counts = [0usize; 256];
        let mut r = rng();
        for _ in 0..2000 {
            for c in password(&mut r).bytes() {
                counts[c as usize] += 1;
            }
        }
        let used: Vec<usize> = PASSWORD_ALPHABET.iter().map(|&c| counts[c as usize]).collect();
        assert!(used.iter().all(|&n| n > 0));
        assert_eq!(counts.iter().sum::<usize>(), 2000 * PASSWORD_LEN);
    }

    #[test]
    fn every_bundled_game_makes_an_environment() {
        for g in &bundled().games {
            let env = environment(g, &BTreeMap::new(), &mut rng()).unwrap_or_else(|e| panic!("{}: {e}", g.id));
            assert!(env.contains_key("SERVER_PORT"), "{}", g.id);
        }
    }
}
