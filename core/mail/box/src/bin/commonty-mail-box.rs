use clap::{Parser, Subcommand};
use commonty_mail_box::{mail_prefix, round, HttpHold};
use commonty_storage::boxes::DirStore;
use commonty_storage::keys::KeySigner;
use commonty_storage_net::config::load_or_make_key;
use commonty_storage_net::removed::{UsersLog, LOG_EVERY};
use commonty_storage_net::service::spaces_in;
use commonty_storage_net::wire::unhex32;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(
    name = "commonty-mail-box",
    about = "Take members' sealed mail from the hold into their storage"
)]
struct Cli {
    #[arg(
        long,
        env = "COMMONTY_MAIL_BOX_CONFIG",
        default_value = "/etc/commonty-mail/box.json"
    )]
    config: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the key this box fetches with (the box's storage key), for a
    /// member to name it in their hold's fetchers
    Key,
    /// One round over every account now
    Fetch,
    /// A round whenever the hold says there is mail, and every `every`
    /// seconds besides
    Serve,
}

// written by the NixOS module (os/services/mail)
#[derive(Deserialize)]
struct Config {
    worker: String,
    // the piece store and the key, as the storage server's
    data: PathBuf,
    key_file: PathBuf,
    // Members are those of the users log whose space this box holds: the
    // log's address, the fleet's key there and the admins' keys (fleet.json's
    // usersUrl, usersOwner, adminKeys), as the storage server reads them
    #[serde(default)]
    users: Option<String>,
    #[serde(default)]
    users_owner: Option<String>,
    #[serde(default)]
    admin_keys: Vec<String>,
    // a secret, only for a member's mail budget: one line per member,
    // "<account hex> <storage space hex> [mail budget in bytes]"
    #[serde(default)]
    accounts_file: Option<PathBuf>,
    #[serde(default = "every")]
    every: u64,
}

// the hold wakes the box when mail comes (watch); this round is the
// fallback for a socket that is down
fn every() -> u64 {
    7200
}

fn listed(file: &Path) -> Result<Vec<Member>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let hex64 = |s: &str| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| match l.split_whitespace().collect::<Vec<_>>()[..] {
            [a, s] if hex64(a) && hex64(s) => Ok((a.to_string(), s.to_string(), None)),
            [a, s, b] if hex64(a) && hex64(s) && b.parse::<u64>().is_ok() => {
                Ok((a.to_string(), s.to_string(), b.parse().ok()))
            }
            _ => Err(format!("not \"<account> <space> [budget]\": {l}")),
        })
        .collect()
}

type Member = (String, String, Option<u64>);

// Whose mail this box takes: the file's members, then every member of the
// users log whose space is here. Neither one read is said; the other stands
fn accounts(cfg: &Config, log: Option<&UsersLog>, store: &DirStore) -> Result<Vec<Member>, String> {
    let mut out = match &cfg.accounts_file {
        Some(f) => listed(f)?,
        None => Vec::new(),
    };
    if let Some(log) = log {
        match log.members() {
            Ok(members) => {
                let held = spaces_in(store);
                for (account, space) in members.into_iter().filter(|(_, s)| held.contains(s)) {
                    let account = commonty_mail::member::hex(&account);
                    if !out.iter().any(|(a, ..)| *a == account) {
                        out.push((account, commonty_mail::member::hex(&space), None));
                    }
                }
            }
            Err(e) => eprintln!("the users log: {e}"),
        }
    }
    Ok(out)
}

fn users_log(cfg: &Config) -> Result<Option<UsersLog>, String> {
    let (Some(url), Some(owner)) = (&cfg.users, &cfg.users_owner) else {
        return Ok(None);
    };
    if cfg.admin_keys.is_empty() {
        return Err("reading the users log needs admin_keys, to check it".into());
    }
    let owner = unhex32(owner).ok_or("users_owner is not a hex key")?;
    Ok(Some(UsersLog::new(url, owner, cfg.admin_keys.clone())))
}

// Mail kept: the storage box's live change feed tells the owner's devices
// at once (docs/design/feed.md; commonty_feed::local, one stored name a
// datagram, never waited on)
fn tell_feed(name: &str) {
    #[cfg(unix)]
    if let Ok(s) = std::os::unix::net::UnixDatagram::unbound() {
        let _ = s.set_nonblocking(true);
        let _ = s.send_to(format!("{name}new").as_bytes(), "/run/commonty-feed/sock");
    }
}

fn once(list: &[Member], hold: &HttpHold, store: &DirStore) -> bool {
    let mut ok = true;
    for (account, space, budget) in list.iter().cloned() {
        match round(hold, &account, &space, store, budget) {
            Ok(r) => {
                if r.stored > 0 {
                    tell_feed(&mail_prefix(&space));
                }
                if r.stored + r.refused + r.over > 0 {
                    println!(
                        "{}: kept {}, acknowledged {}, refused {}, left in the hold for want of room {}",
                        &account[..8],
                        r.stored,
                        r.acked,
                        r.refused,
                        r.over
                    );
                }
            }
            // not named by this member (yet, or the collector is another box)
            Err(e) if e.starts_with("list: HTTP 403") => {}
            Err(e) => {
                eprintln!("{}: {e}", &account[..8]);
                ok = false;
            }
        }
    }
    ok
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let cfg: Config = match std::fs::read(&cli.config)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{}: {e}", cli.config.display());
            return ExitCode::FAILURE;
        }
    };
    let key = match load_or_make_key(&cfg.key_file) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("{}: {e}", cfg.key_file.display());
            return ExitCode::FAILURE;
        }
    };
    if let Command::Key = cli.command {
        println!("{}", commonty_mail::member::hex(&KeySigner::public(&key)));
        return ExitCode::SUCCESS;
    }
    let store = match DirStore::create(&cfg.data) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: {e}", cfg.data.display());
            return ExitCode::FAILURE;
        }
    };
    let hold = HttpHold::new(&cfg.worker, Box::new(key));
    let log = match users_log(&cfg) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    match cli.command {
        Command::Fetch => match accounts(&cfg, log.as_ref(), &store) {
            Ok(list) if once(&list, &hold, &store) => ExitCode::SUCCESS,
            Ok(_) => ExitCode::FAILURE,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        _ => {
            let (wake, woken) = std::sync::mpsc::channel();
            let mut watched = BTreeSet::new();
            let mut round_at: Option<Instant> = None;
            let every = Duration::from_secs(cfg.every.max(1));
            // members are looked for this often, so a new one is soon watched
            let look = every.min(Duration::from_secs(LOG_EVERY));
            let mut asked = true;
            loop {
                let list = accounts(&cfg, log.as_ref(), &store).unwrap_or_else(|e| {
                    eprintln!("{e}");
                    Vec::new()
                });
                for (account, _, _) in &list {
                    if watched.insert(account.clone()) {
                        watch(wake.clone(), cfg.worker.clone(), cfg.key_file.clone(), account.clone());
                        asked = true;
                    }
                }
                if asked || round_at.is_none_or(|t| t.elapsed() >= every) {
                    once(&list, &hold, &store);
                    round_at = Some(Instant::now());
                }
                asked = woken.recv_timeout(look).is_ok();
                // several wakes at once are one round
                while woken.try_recv().is_ok() {}
            }
        }
    }
}

// a thread keeping one member's "mail" socket
fn watch(wake: Sender<()>, base: String, file: PathBuf, account: String) {
    std::thread::spawn(move || {
        let mut wait = 5;
        loop {
            let started = Instant::now();
            match load_or_make_key(&file) {
                Ok(key) => match commonty_mail_box::watch(&base, &key, &account, &wake) {
                    Ok(()) => {}
                    Err(e) => eprintln!("{}: watch: {e}", &account[..8]),
                },
                Err(e) => eprintln!("{}: {e}", file.display()),
            }
            // a socket that stood a while is reconnected soon; one refused
            // at once waits longer each time
            wait = if started.elapsed() > Duration::from_secs(600) { 5 } else { (wait * 2).min(600) };
            std::thread::sleep(Duration::from_secs(wait));
        }
    });
}
