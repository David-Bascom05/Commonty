//! The admin's side of crash reports (workers/crash; docs/design/app.md,
//! Crash reports): only an admin key's signature reads them
use super::unlock::{self, Signed};
use anyhow::{Context, Result};
use commonty::FLEET;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;

const NAMESPACE: &str = "commonty-crash";

#[derive(clap::Subcommand)]
pub enum Crash {
    /// The reports kept (each at most 90 days), oldest day first: at most
    /// 2,000 at a time; one day's with --day
    List(List),
}

#[derive(clap::Args)]
pub struct List {
    #[command(flatten)]
    signed: Signed,
    /// Only this day's reports (YYYY-MM-DD, UTC)
    #[arg(long)]
    day: Option<String>,
}

#[derive(Deserialize)]
struct Kept {
    day: String,
    count: u64,
    report: Value,
}

pub fn run(command: &Crash) -> Result<()> {
    match command {
        Crash::List(List { signed: args, day }) => {
            if let Some(d) = day {
                let ok = d.len() == 10 && d.char_indices().all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() });
                anyhow::ensure!(ok, "{d} is not a day (YYYY-MM-DD)");
            }
            let url = match &args.url {
                Some(u) => u.clone(),
                None => {
                    let text = fs::read_to_string(args.repo.join(FLEET).join("fleet.json")).context("reading fleet.json")?;
                    let fleet: Value = serde_json::from_str(&text).context("fleet.json")?;
                    fleet["crashUrl"].as_str().context("fleet.json names no crash service (crashUrl)")?.to_string()
                }
            };
            let answer = unlock::post(args, &url, NAMESPACE, "admin", match day { Some(d) => json!({ "action": "list", "day": d }), None => json!({ "action": "list" }) })?;
            print!("{}", table(&answer)?);
            Ok(())
        }
    }
}

fn table(answer: &str) -> Result<String> {
    let kept: Vec<Kept> = serde_json::from_str(answer).context("the service's answer")?;
    // what the service gives back is printed, never a terminal's controls
    let plain = |v: &Value| -> String { v.as_str().unwrap_or_default().chars().filter(|c| !c.is_control()).collect() };
    let mut out = String::new();
    for k in kept {
        let r = &k.report;
        let day: String = k.day.chars().filter(|c| c.is_ascii_digit() || *c == '-').collect();
        out.push_str(&format!(
            "{day}  x{}  {} {} {}  commonty {} ({})  {}: {}",
            k.count,
            plain(&r["platform"]),
            plain(&r["arch"]),
            plain(&r["os"]),
            plain(&r["app"]),
            plain(&r["commit"]),
            plain(&r["kind"]),
            plain(&r["message"]),
        ));
        if !plain(&r["at"]).is_empty() {
            out.push_str(&format!("  at {}", plain(&r["at"])));
        }
        out.push('\n');
        let frames: Vec<String> = r["frames"].as_array().map(|f| f.iter().map(&plain).collect()).unwrap_or_default();
        if !frames.is_empty() {
            out.push_str(&format!("    {}\n", frames.join(" ")));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_print_one_a_line() {
        let answer = r#"[{"day":"2026-12-19","count":2,"report":{"v":1,"app":"0.13.0","commit":"b2c5825ac","platform":"linux","arch":"x86_64","os":"Ubuntu 24.04","kind":"panic","message":"attempt to subtract with overflow\u001b[2J","at":"app/tauri/src/device.rs:1:2","frames":["+0x1","+0x2"]}}]"#;
        assert_eq!(
            table(answer).unwrap(),
            "2026-12-19  x2  linux x86_64 Ubuntu 24.04  commonty 0.13.0 (b2c5825ac)  panic: attempt to subtract with overflow[2J  at app/tauri/src/device.rs:1:2\n    +0x1 +0x2\n"
        );
    }
}
