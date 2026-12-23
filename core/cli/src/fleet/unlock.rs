//! The admin's side of the unlock service (workers/unlock): every order is
//! signed with an SSH key the service was deployed to trust.
use crate::install::check_name;
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const NAMESPACE: &str = "commonty-unlock";

#[derive(clap::Subcommand)]
pub enum Unlock {
    /// Give the service the list of boxes and their keys (fleet/boxes/*.key)
    Publish(Signed),
    /// Every box the service knows: enrolled, when last home, waiting, stolen
    Status(Signed),
    /// Let a box waiting somewhere new unlock there
    Approve(OneBox),
    /// Never unlock this box
    Stolen(OneBox),
    /// Unlock it again
    Found(OneBox),
    /// Delete the rows the service kept before it kept no addresses
    /// (docs/design/addresses.md, Migration)
    ForgetAddresses(Signed),
    /// Put the service's code on Cloudflare
    Deploy(Deploy),
}

#[derive(clap::Args)]
pub struct Signed {
    /// The signing key: a key file, or the public half of one an agent holds
    #[arg(long)]
    pub key: PathBuf,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    pub repo: PathBuf,
    /// The service. fleet.json's unlockUrl if unset
    #[arg(long)]
    pub url: Option<String>,
}

#[derive(clap::Args)]
pub struct OneBox {
    /// The box's name
    name: String,
    #[command(flatten)]
    signed: Signed,
}

#[derive(clap::Args)]
pub struct Deploy {
    /// The Cloudflare account's id
    #[arg(long)]
    account: String,
    /// The id of the KV namespace the service keeps its state in
    #[arg(long)]
    kv: String,
    /// A file holding an API token that may edit this one Worker
    #[arg(long)]
    token_file: PathBuf,
    #[arg(long, default_value = "commonty-os-unlock")]
    name: String,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    repo: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fleet {
    admin_keys: Vec<String>,
    unlock_url: String,
}

fn fleet(repo: &Path) -> Result<Fleet> {
    let text =
        fs::read_to_string(repo.join(FLEET).join("fleet.json")).context("reading fleet.json")?;
    serde_json::from_str(&text).context("fleet.json")
}

pub fn run(command: &Unlock) -> Result<()> {
    match command {
        Unlock::Publish(args) => publish(args),
        Unlock::Status(args) => {
            let answer = send(args, "admin", json!({ "action": "status" }))?;
            print!("{}", table(&answer, now()?)?);
            Ok(())
        }
        Unlock::Approve(args) => order(args, "approve"),
        Unlock::Stolen(args) => order(args, "stolen"),
        Unlock::Found(args) => order(args, "found"),
        Unlock::ForgetAddresses(args) => {
            let answer = send(args, "admin", json!({ "action": "forget-addresses" }))?;
            println!("{}", answer.chars().filter(|c| c.is_ascii_alphanumeric() || " ,".contains(*c)).collect::<String>());
            Ok(())
        }
        Unlock::Deploy(args) => deploy(args),
    }
}

pub fn publish(args: &Signed) -> Result<()> {
    let boxes = boxes(&args.repo)?;
    let answer = send(args, "boxes", json!({ "boxes": boxes }))?;
    println!("the service keeps {answer}");
    Ok(())
}

fn order(args: &OneBox, action: &str) -> Result<()> {
    check_name(&args.name)?;
    send(
        &args.signed,
        "admin",
        json!({ "action": action, "box": args.name }),
    )?;
    println!("{}: {action}", args.name);
    Ok(())
}

pub(super) fn boxes(repo: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(repo.join(FLEET).join("boxes")).context("reading boxes/")? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "key") {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .context("a box's file name")?;
            check_name(name)?;
            out.insert(name.into(), fs::read_to_string(&path)?.trim().into());
        }
    }
    Ok(out)
}

pub(super) fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

/// Sign `order`, stamped with the time, and give it to the service
fn send(args: &Signed, path: &str, order: Value) -> Result<String> {
    let url = match &args.url {
        Some(url) => url.clone(),
        None => fleet(&args.repo)?.unlock_url,
    };
    post(args, &url, NAMESPACE, path, order)
}

/// Sign `order`, stamped with the time, for `namespace`, and give it to the
/// service at `url`
pub(super) fn post(
    args: &Signed,
    url: &str,
    namespace: &str,
    path: &str,
    mut order: Value,
) -> Result<String> {
    order["at"] = json!(now()?);
    let message = order.to_string();
    let mut sign = Command::new("ssh-keygen");
    sign.args(["-Y", "sign", "-q", "-n", namespace, "-f"])
        .arg(&args.key);
    let signature = piped(sign, message.as_bytes()).context("signing")?;
    let body = json!({ "message": message, "signature": signature }).to_string();
    let mut curl = Command::new("curl");
    curl.args(["--silent", "--show-error", "--max-time", "30"])
        .args(["--write-out", "\n%{http_code}", "--data-binary", "@-"])
        .args(["--header", "content-type: application/json"])
        .arg(format!("{url}/api/{path}"));
    let answer = piped(curl, body.as_bytes()).context("reaching the unlock service")?;
    let (text, status) = answer.rsplit_once('\n').context("no status")?;
    if status != "200" {
        bail!("the service said {status}: {text}");
    }
    Ok(text.to_string())
}

pub(super) fn piped(mut command: Command, input: &[u8]) -> Result<String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    child.stdin.take().context("no stdin")?.write_all(input)?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!("failed ({})", out.status);
    }
    Ok(String::from_utf8(out.stdout)?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    #[serde(rename = "box")]
    name: String,
    enrolled: bool,
    last_home: Option<u64>,
    waiting: Option<Waiting>,
    stolen: bool,
}

// Where a waiting box asks from, as the service compares it with home: never
// an address (docs/design/addresses.md, Unlock)
#[derive(Deserialize)]
struct Waiting {
    at: u64,
    address: String,
    router: String,
    provider: String,
    #[serde(default)]
    country: String,
}

fn table(answer: &str, now: u64) -> Result<String> {
    let boxes: Vec<Status> = serde_json::from_str(answer).context("the service's answer")?;
    let ago = |at: u64| format!("{} min ago", now.saturating_sub(at) / 60);
    let mut out = String::new();
    for b in boxes {
        let mut line = b.name.clone();
        line.push_str(if b.enrolled {
            "  enrolled"
        } else {
            "  not enrolled"
        });
        if let Some(at) = b.last_home {
            line.push_str(&format!("  home {}", ago(at)));
        }
        if let Some(w) = b.waiting {
            // the service's words: shown only as the few it may say
            let said = |what: &str| match what {
                "home" => "as at home",
                "new" => "new",
                _ => "unknown",
            };
            let country: String = w.country.chars().filter(|c| c.is_ascii_uppercase()).take(2).collect();
            line.push_str(&format!(
                "  WAITING: address {}, router {}, provider {}{} ({})",
                said(&w.address),
                said(&w.router),
                said(&w.provider),
                if country.len() == 2 { format!(", in {country}") } else { String::new() },
                ago(w.at)
            ));
        }
        if b.stolen {
            line.push_str("  STOLEN");
        }
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

fn deploy(args: &Deploy) -> Result<()> {
    check_hex(&args.account, "account")?;
    check_hex(&args.kv, "KV namespace")?;
    check_name(&args.name)?;
    let keys = fleet(&args.repo)?.admin_keys;
    let script = args.repo.join("workers/unlock/worker.js");
    if !script.is_file() {
        bail!("there is no {}", script.display());
    }
    let metadata = json!({
        "main_module": "worker.js",
        "compatibility_date": "2026-11-01",
        "bindings": [
            { "type": "kv_namespace", "name": "STATE", "namespace_id": args.kv },
            { "type": "plain_text", "name": "ADMIN_KEYS", "text": keys.join("\n") },
        ],
        // no request logs kept: Workers Logs and Logpush off
        "observability": { "enabled": false },
        "logpush": false,
    })
    .to_string();
    let token = fs::read_to_string(&args.token_file).context("reading the token")?;
    // the token goes to curl on its input, never on a command line
    let config = format!("header = \"Authorization: Bearer {}\"\n", token.trim());
    let mut curl = Command::new("curl");
    curl.args(["--silent", "--show-error", "--max-time", "60"])
        .args(["--config", "-", "--request", "PUT"])
        .args(["--form-string", &format!("metadata={metadata}")])
        .arg("--form")
        .arg(format!(
            "worker.js=@{};type=application/javascript+module",
            script.display()
        ))
        .arg(format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/workers/scripts/{}",
            args.account, args.name
        ));
    let answer = piped(curl, config.as_bytes()).context("uploading to Cloudflare")?;
    let answer: Value = serde_json::from_str(&answer).context("Cloudflare's answer")?;
    if answer["success"] != json!(true) {
        bail!("Cloudflare refused: {}", answer["errors"]);
    }
    println!(
        "{} is deployed, trusting {} admin keys",
        args.name,
        keys.len()
    );
    Ok(())
}

pub(super) fn check_hex(value: &str, what: &str) -> Result<()> {
    if value.len() != 32 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("that is not the id of a {what}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_says_what_matters() {
        let answer = r#"[{"box":"one","enrolled":true,"lastHome":60,"waiting":{"at":120,"address":"new","router":"\u001b[2Jnew","provider":"home","country":"U\u001bS"},"stolen":true},
            {"box":"two","enrolled":false,"lastHome":null,"waiting":null,"stolen":false}]"#;
        let out = table(answer, 180).unwrap();
        assert_eq!(
            out,
            "one  enrolled  home 2 min ago  WAITING: address new, router unknown, provider as at home, in US (1 min ago)  STOLEN\ntwo  not enrolled\n"
        );
    }
}
