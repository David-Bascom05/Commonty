//! `commonty-compute-box`: the box's compute commands.
//!   firewall --uids FIRST-LAST   the egress table, for `nft -f -`
//!   lan                 the home's networks into it, from `ip -j route`
use commonty_compute_core::egress::{lan_update, nft, on_link};
use std::process::{Command, ExitCode};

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
        _ => Err("usage: commonty-compute-box firewall --uids FIRST-LAST | lan".into()),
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
