use clap::{Parser, Subcommand};
use commonty_mail_box::{mail_prefix, round, HttpHold};
use commonty_storage::boxes::DirStore;
use commonty_storage::keys::KeySigner;
use commonty_storage_net::config::load_or_make_key;
use serde::Deserialize;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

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
    // a secret: one line per member, "<account hex> <storage space hex>
    // [mail budget in bytes]"
    accounts_file: PathBuf,
    #[serde(default = "every")]
    every: u64,
}

// the hold wakes the box when mail comes (watch); this round is the
// fallback for a socket that is down
fn every() -> u64 {
    7200
}

fn accounts(cfg: &Config) -> Result<Vec<(String, String, Option<u64>)>, String> {
    let text = std::fs::read_to_string(&cfg.accounts_file)
        .map_err(|e| format!("{}: {e}", cfg.accounts_file.display()))?;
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

fn once(cfg: &Config, hold: &HttpHold, store: &DirStore) -> bool {
    let mut ok = true;
    let list = match accounts(cfg) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            return false;
        }
    };
    for (account, space, budget) in list {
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
    match cli.command {
        Command::Fetch => {
            if once(&cfg, &hold, &store) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        _ => {
            let (wake, woken) = std::sync::mpsc::channel();
            for (account, _, _) in accounts(&cfg).unwrap_or_default() {
                let (wake, base, file) = (wake.clone(), cfg.worker.clone(), cfg.key_file.clone());
                std::thread::spawn(move || {
                    let mut wait = 5;
                    loop {
                        let started = std::time::Instant::now();
                        match load_or_make_key(&file) {
                            Ok(key) => match commonty_mail_box::watch(&base, &key, &account, &wake) {
                                Ok(()) => {}
                                Err(e) => eprintln!("{}: watch: {e}", &account[..8]),
                            },
                            Err(e) => eprintln!("{}: {e}", file.display()),
                        }
                        // a socket that stood a while is reconnected soon; one
                        // refused at once waits longer each time
                        wait = if started.elapsed() > Duration::from_secs(600) { 5 } else { (wait * 2).min(600) };
                        std::thread::sleep(Duration::from_secs(wait));
                    }
                });
            }
            loop {
                once(&cfg, &hold, &store);
                let _ = woken.recv_timeout(Duration::from_secs(cfg.every.max(1)));
                // several wakes at once are one round
                while woken.try_recv().is_ok() {}
            }
        }
    }
}
