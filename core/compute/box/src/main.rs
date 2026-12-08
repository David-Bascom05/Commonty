//! `commonty-compute-box`: the box's compute commands.
//!   firewall --uid N    the egress table, for `nft -f -`
//!   lan                 the home's networks into it, from `ip -j route`
use commonty_compute_core::egress::{lan_update, nft, on_link};
use std::process::{Command, ExitCode};

pub const TABLE: &str = "commonty-compute";

fn routes(v6: bool) -> Result<String, String> {
    let mut c = Command::new("ip");
    c.env_clear().env("PATH", std::env::var("PATH").unwrap_or_default());
    if v6 {
        c.arg("-6");
    }
    let out = c.args(["-j", "route", "show", "table", "all"]).output().map_err(|e| format!("ip: {e}"))?;
    if !out.status.success() {
        return Err(format!("ip route: {}", String::from_utf8_lossy(&out.stderr)));
    }
    String::from_utf8(out.stdout).map_err(|_| "ip route: not UTF-8".into())
}

fn run() -> Result<String, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["firewall", "--uid", uid] => Ok(nft(TABLE, uid.parse().map_err(|_| "--uid takes a number")?)),
        ["lan"] => {
            let (l4, l6) = on_link(&routes(false)?, &routes(true)?)?;
            Ok(lan_update(TABLE, &l4, &l6))
        }
        _ => Err("usage: commonty-compute-box firewall --uid N | lan".into()),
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
