//! The admin's side of the alerts service (workers/alerts)
use super::unlock::{self, Signed};
use crate::install::check_name;
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const NAMESPACE: &str = "commonty-alerts";
/// Who a box belongs to, until there is anyone but the admin
const OWNER: &str = "admin";

#[derive(clap::Subcommand)]
pub enum Alerts {
    /// Give the service the list of boxes, their keys and owner
    Publish(Signed),
    /// Every box the service watches: last report, and what is wrong
    Status(Signed),
    /// Whether each of the fleet's own boxes has reported lately, asked before
    /// a release is built; signed with a release key. 3 when one has not
    Up(Signed),
    /// Send the weekly summary now
    Weekly(Signed),
    /// Explicitly resume a rollout paused after a release failure
    ResumeRollout(Resume),
    /// Put the service's code on Cloudflare
    Deploy(Deploy),
}

#[derive(clap::Args)]
pub struct Resume {
    #[command(flatten)]
    signed: Signed,
    /// The paused release's counter
    #[arg(long)]
    counter: u64,
}

#[derive(clap::Args)]
pub struct Deploy {
    /// The Cloudflare account's id
    #[arg(long)]
    account: String,
    /// A file holding an API token that may edit this one Worker
    #[arg(long)]
    token_file: PathBuf,
    /// Where the admin's alerts go: kept by the service, not in the repository
    #[arg(long)]
    to: String,
    /// What they come from, on a domain whose email Cloudflare handles
    #[arg(long)]
    from: String,
    #[arg(long, default_value = "commonty-os-alerts")]
    name: String,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    repo: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fleet {
    admin_keys: Vec<String>,
    /// what releases are signed with: a box's question about a rollout
    /// carries its release, checked against these
    #[serde(default)]
    release_keys: Vec<String>,
    /// CI's release keys among them: kept apart, taken only for releases
    /// announced by the release train (workers/alerts, /v1/release)
    #[serde(default)]
    release_provenance: Option<Value>,
    #[serde(default)]
    alerts_url: Option<String>,
}

impl Fleet {
    /// (people's release keys, CI's)
    fn split_release_keys(&self) -> (Vec<String>, Vec<String>) {
        let ci: Vec<String> = self
            .release_provenance
            .as_ref()
            .and_then(|p| p["keys"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|k| k.as_str())
            .map(|k| k.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
            .collect();
        self.release_keys.iter().cloned().partition(|k| {
            !ci.contains(&k.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
        })
    }
}

const UP: &str = "commonty-release-boxes-up";

/// The fleet's own boxes (fleet/boxes) that have not reported within the time
/// a silent box is mailed, each with since when, as the alerts service says
pub fn silent(args: &Signed) -> Result<Vec<String>> {
    let mut boxes: Vec<String> = fs::read_dir(args.repo.join(FLEET).join("boxes"))
        .context("reading fleet/boxes")?
        .filter_map(|f| Some(f.ok()?.file_name().to_str()?.strip_suffix(".json")?.to_string()))
        .collect();
    boxes.sort();
    let url = fleet(&args.repo)?
        .alerts_url
        .context("fleet.json names no alerts service (alertsUrl)")?;
    let answer = unlock::post(args, &url, UP, "up", json!({ "boxes": boxes }))?;
    said_silent(&answer, unlock::now()?)
}

fn said_silent(answer: &str, now: u64) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Answer {
        silent: Vec<Silent>,
    }
    #[derive(Deserialize)]
    struct Silent {
        name: String,
        when: Option<u64>,
    }
    let answer: Answer = serde_json::from_str(answer).context("the service's answer")?;
    Ok(answer
        .silent
        .iter()
        .map(|b| match b.when {
            Some(at) => format!("{} (last heard {} minutes ago)", b.name, now.saturating_sub(at) / 60),
            None => format!("{} (never heard)", b.name),
        })
        .collect())
}

fn fleet(repo: &Path) -> Result<Fleet> {
    let text =
        fs::read_to_string(repo.join(FLEET).join("fleet.json")).context("reading fleet.json")?;
    serde_json::from_str(&text).context("fleet.json")
}

pub fn run(command: &Alerts) -> Result<()> {
    match command {
        Alerts::Publish(args) => {
            if !publish(args)? {
                bail!("fleet.json names no alerts service (alertsUrl)");
            }
            Ok(())
        }
        Alerts::Up(args) => {
            let silent = silent(args)?;
            if silent.is_empty() {
                println!("every box of the fleet has reported lately");
                return Ok(());
            }
            println!("not reporting: {}", silent.join(", "));
            std::process::exit(3);
        }
        Alerts::Status(args) => {
            let answer = send(args, "admin", json!({ "action": "status" }))?
                .context("fleet.json names no alerts service (alertsUrl)")?;
            print!("{}", table(&answer)?);
            Ok(())
        }
        Alerts::Weekly(args) => {
            send(args, "admin", json!({ "action": "weekly" }))?
                .context("fleet.json names no alerts service (alertsUrl)")?;
            println!("sent");
            Ok(())
        }
        Alerts::ResumeRollout(args) => {
            send(
                &args.signed,
                "admin",
                json!({ "action": "resume-rollout", "counter": args.counter }),
            )?
            .context("fleet.json names no alerts service (alertsUrl)")?;
            println!("rollout {} resumed", args.counter);
            Ok(())
        }
        Alerts::Deploy(args) => deploy(args),
    }
}

/// None where the fleet has no alerts service
fn send(args: &Signed, path: &str, order: Value) -> Result<Option<String>> {
    // a repository without fleet.json has no service either. --url is the
    // unlock service's, where both are published in one go
    if !args.repo.join(FLEET).join("fleet.json").exists() {
        return Ok(None);
    }
    let Some(url) = fleet(&args.repo)?.alerts_url else {
        return Ok(None);
    };
    unlock::post(args, &url, NAMESPACE, path, order).map(Some)
}

/// Whether there was a service to tell
pub fn publish(args: &Signed) -> Result<bool> {
    let boxes: BTreeMap<String, Value> = unlock::boxes(&args.repo)?
        .into_iter()
        .map(|(name, key)| (name, json!({ "key": key, "owner": OWNER })))
        .collect();
    let answer = send(args, "boxes", json!({ "boxes": boxes }))?;
    if let Some(answer) = &answer {
        println!("the alerts service watches {answer}");
    }
    Ok(answer.is_some())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    #[serde(rename = "box")]
    name: String,
    last_report: Option<u64>,
    silent: bool,
    open: BTreeMap<String, String>,
    #[serde(default)]
    release: Option<ReleaseStatus>,
    /// the newest rollout: which wave the box is in (none: enrolled after it
    /// began), whether that wave has started, and whether it is paused
    #[serde(default)]
    rollout: Option<RolloutStatus>,
}

#[derive(Deserialize)]
struct RolloutStatus {
    counter: u64,
    wave: Option<u8>,
    started: bool,
    paused: bool,
}

#[derive(Deserialize)]
struct ReleaseStatus {
    kept: Option<u64>,
    trial: Option<u64>,
    failed: Option<u64>,
    #[serde(default)]
    authorized: Option<u64>,
    booted: bool,
    #[serde(default)]
    rollback: Option<commonty::update::RollbackIntent>,
}

fn table(answer: &str) -> Result<String> {
    let boxes: Vec<Status> = serde_json::from_str(answer).context("the service's answer")?;
    let plain = |s: &str| -> String { s.chars().filter(|c| !c.is_control()).collect() };
    let mut out = String::new();
    for b in boxes {
        check_name(&b.name)?;
        let how = match (b.silent, b.last_report, b.open.is_empty()) {
            (true, ..) => "SILENT".to_string(),
            (_, None, _) => "has not reported".to_string(),
            (_, _, true) => "well".to_string(),
            _ => b
                .open
                .iter()
                .map(|(n, d)| format!("{}: {}", plain(n), plain(d)))
                .collect::<Vec<_>>()
                .join("; "),
        };
        out.push_str(&format!("{}  {how}", b.name));
        if let Some(r) = b.rollout {
            let wave = match r.wave {
                Some(0) => "first wave",
                Some(1) => "the tenth",
                Some(_) => "everyone",
                None => "new: takes it when it comes",
            };
            let state = if r.paused {
                ", paused"
            } else if r.wave.is_some() && !r.started {
                ", waiting"
            } else {
                ""
            };
            out.push_str(&format!("; 0.{}: {wave}{state}", r.counter));
        }
        if let Some(r) = b.release {
            if let Some(order) = r.rollback {
                let outcome = if r.authorized.is_some_and(|n| n > order.counter) {
                    "superseded"
                } else if r.failed == Some(order.counter) {
                    "failed"
                } else if r.trial == Some(order.counter) {
                    "on trial"
                } else if r.kept == Some(order.counter) && r.booted {
                    "kept"
                } else {
                    "pending"
                };
                out.push_str(&format!(
                    "; last reported rollback {} to {}: {outcome}",
                    order.counter, order.target
                ));
            }
        }
        out.push('\n');
    }
    Ok(out)
}

/// The controller's routes namespace (core/control/worker/deploy.sh makes
/// it), bound here as CONTROL: past the brake the hourly usage check writes
/// its slow key there
const CONTROL_KV: &str = "commonty-controller-routes";

/// CONTROL's namespace: the one with the controller's title, else the one the
/// service is bound to now (a token that may not list namespaces)
fn control_kv(namespaces: Option<&[Value]>, had: &[Value]) -> Option<String> {
    let listed = namespaces
        .into_iter()
        .flatten()
        .find(|n| n["title"] == CONTROL_KV)
        .and_then(|n| n["id"].as_str());
    let bound = had
        .iter()
        .find(|b| b["name"] == "CONTROL" && b["type"] == "kv_namespace")
        .and_then(|b| b["namespace_id"].as_str());
    listed.or(bound).map(String::from)
}

/// What the service is told: every binding it uses, but the secrets set by
/// hand, which stay
fn metadata(
    to: &str,
    from: &str,
    admin_keys: &[String],
    release_keys: &[String],
    rule: &str,
    control: Option<&str>,
    made: bool,
) -> Value {
    let owners = json!({ "admin": to }).to_string();
    let mut bindings = vec![
        json!({ "type": "durable_object_namespace", "name": "BOX", "class_name": "Box" }),
        json!({ "type": "durable_object_namespace", "name": "FLEET", "class_name": "Fleet" }),
        json!({ "type": "send_email", "name": "MAIL", "destination_address": to }),
        json!({ "type": "secret_text", "name": "OWNERS", "text": owners }),
        json!({ "type": "plain_text", "name": "FROM", "text": from }),
        json!({ "type": "plain_text", "name": "ADMIN_KEYS", "text": admin_keys.join("\n") }),
        json!({ "type": "plain_text", "name": "RELEASE_KEYS", "text": release_keys.join("\n") }),
        json!({ "type": "plain_text", "name": "CI_RELEASE_RULE", "text": rule }),
    ];
    if let Some(id) = control {
        bindings.push(json!({ "type": "kv_namespace", "name": "CONTROL", "namespace_id": id }));
    }
    let mut metadata = json!({
        "main_module": "alerts/worker.js",
        "compatibility_date": "2026-11-01",
        "bindings": bindings,
        // secrets set by hand stay: USAGE_TOKEN and ACCOUNT_ID, for the
        // hourly usage check (docs/internal/cloudflare-budget.md)
        "keep_bindings": ["secret_text"],
        // no request logs kept: Workers Logs and Logpush off
        "observability": { "enabled": false },
        "logpush": false,
    });
    if !made {
        metadata["migrations"] = json!({ "new_tag": "v1", "new_sqlite_classes": ["Box", "Fleet"] });
    }
    metadata
}

fn deploy(args: &Deploy) -> Result<()> {
    unlock::check_hex(&args.account, "account")?;
    check_name(&args.name)?;
    for address in [&args.to, &args.from] {
        if !address.contains('@') || address.chars().any(|c| c.is_whitespace() || c == '"') {
            bail!("{address} is not an email address");
        }
    }
    let fleet = fleet(&args.repo)?;
    let (people, _ci) = fleet.split_release_keys();
    let rule = fleet
        .release_provenance
        .as_ref()
        .map(|r| r.to_string())
        .unwrap_or_default();
    let keys = fleet.admin_keys;
    if people.is_empty() {
        bail!("fleet.json names no release keys (releaseKeys)");
    }
    let token = fs::read_to_string(&args.token_file).context("reading the token")?;
    // the token goes to curl on its input, never on a command line
    let config = format!("header = \"Authorization: Bearer {}\"\n", token.trim());
    let api = format!(
        "https://api.cloudflare.com/client/v4/accounts/{}/workers/scripts/{}",
        args.account, args.name
    );
    let ask = |extra: &[String], url: &str| -> Result<Value> {
        let mut curl = Command::new("curl");
        curl.args([
            "--silent",
            "--show-error",
            "--max-time",
            "60",
            "--config",
            "-",
        ])
        .args(extra)
        .arg(url);
        let answer = unlock::piped(curl, config.as_bytes()).context("reaching Cloudflare")?;
        serde_json::from_str(&answer).context("Cloudflare's answer")
    };
    let had = ask(&[], &format!("{api}/settings"))?["result"]["bindings"].clone();
    let had = had.as_array().cloned().unwrap_or_default();
    // the objects' storage is made once, by the first deploy that has them
    let made = had.iter().any(|b| b["type"] == "durable_object_namespace");
    let namespaces = ask(
        &[],
        &format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/storage/kv/namespaces?per_page=100",
            args.account
        ),
    )
    .ok()
    .filter(|a| a["success"] == json!(true))
    .and_then(|a| a["result"].as_array().cloned());
    let control = control_kv(namespaces.as_deref(), &had);
    let metadata = metadata(
        &args.to,
        &args.from,
        &keys,
        &people,
        &rule,
        control.as_deref(),
        made,
    );
    if control.is_none() {
        println!(
            "no {CONTROL_KV} namespace (the controller's): the usage check cannot slow the controller"
        );
    }
    // the address is in it: handed to curl by a file only this user can read
    let work = crate::install::Scratch::new()?;
    let file = work.0.join("metadata.json");
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)?
            .write_all(metadata.to_string().as_bytes())?;
    }
    let mut extra = vec![
        "--request".to_string(),
        "PUT".to_string(),
        "--form".to_string(),
        format!("metadata=<{}", file.display()),
    ];
    for module in ["alerts/worker.js", "unlock/worker.js"] {
        let path = args.repo.join("workers").join(module);
        if !path.is_file() {
            bail!("there is no {}", path.display());
        }
        extra.push("--form".into());
        extra.push(format!(
            "{module}=@{};filename={module};type=application/javascript+module",
            path.display()
        ));
    }
    let answer = ask(&extra, &api)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_box_is_named_with_since_when() {
        assert!(said_silent(r#"{"silent":[]}"#, 9_000).unwrap().is_empty());
        let said = said_silent(r#"{"silent":[{"name":"home1","when":3000},{"name":"home3","when":null}]}"#, 9_000).unwrap();
        assert_eq!(said, ["home1 (last heard 100 minutes ago)", "home3 (never heard)"]);
        // an answer that is not one is no "all up"
        assert!(said_silent("not here", 0).is_err());
        assert!(said_silent("{}", 0).is_err());
    }

    // the bindings the service had on 2026-12-19, CONTROL added by hand
    fn live() -> Vec<Value> {
        serde_json::from_str(r#"[
            {"type":"secret_text","name":"ACCOUNT_ID"},
            {"type":"plain_text","name":"ADMIN_KEYS","text":"a"},
            {"type":"durable_object_namespace","name":"BOX","class_name":"Box"},
            {"type":"kv_namespace","name":"CONTROL","namespace_id":"0123456789abcdef0123456789abcdef"},
            {"type":"durable_object_namespace","name":"FLEET","class_name":"Fleet"},
            {"type":"plain_text","name":"FROM","text":"alerts@example.org"},
            {"type":"send_email","name":"MAIL","destination_address":"admin@example.org"},
            {"type":"secret_text","name":"OWNERS"},
            {"type":"plain_text","name":"RELEASE_KEYS","text":"r"},
            {"type":"secret_text","name":"USAGE_TOKEN"}
        ]"#).unwrap()
    }

    #[test]
    fn a_deploy_keeps_every_binding_the_service_has() {
        let had = live();
        let control = control_kv(None, &had);
        let m = metadata(
            "admin@example.org",
            "alerts@example.org",
            &["a".into()],
            &["r".into()],
            "",
            control.as_deref(),
            true,
        );
        let kept: Vec<&str> = m["keep_bindings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap())
            .collect();
        let declared = m["bindings"].as_array().unwrap();
        for b in &had {
            let name = b["name"].as_str().unwrap();
            let ty = b["type"].as_str().unwrap();
            let same = declared.iter().find(|d| d["name"] == name);
            assert!(
                kept.contains(&ty) || same.is_some_and(|d| d["type"] == ty),
                "{name} ({ty}) would be dropped"
            );
        }
        let ns = declared.iter().find(|d| d["name"] == "CONTROL").unwrap();
        assert_eq!(ns["namespace_id"], "0123456789abcdef0123456789abcdef");
        assert!(m.get("migrations").is_none());
        assert_eq!(m["observability"]["enabled"], json!(false));
        assert_eq!(m["logpush"], json!(false));
    }

    #[test]
    fn control_is_the_controllers_routes_namespace() {
        let listed = [
            json!({"title":"other","id":"1"}),
            json!({"title":CONTROL_KV,"id":"2"}),
        ];
        // the listed namespace wins over what is bound now
        assert_eq!(control_kv(Some(&listed), &live()).as_deref(), Some("2"));
        // a token that may not list namespaces keeps the bound one
        assert_eq!(
            control_kv(None, &live()).as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );
        // no controller: no binding, and the deploy says so
        assert_eq!(control_kv(Some(&listed[..1]), &[]), None);
        let m = metadata("a@b", "c@d", &[], &["r".into()], "", None, false);
        assert!(m["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["name"] != "CONTROL"));
        assert!(m.get("migrations").is_some());
    }

    #[test]
    fn status_says_what_matters() {
        let answer = r#"[{"box":"one","lastReport":5,"silent":false,"open":{"disks":"bad\u001b[2J"}},
            {"box":"two","lastReport":null,"silent":false,"open":{}},
            {"box":"three","lastReport":5,"silent":true,"open":{}}]"#;
        assert_eq!(
            table(answer).unwrap(),
            "one  disks: bad[2J\ntwo  has not reported\nthree  SILENT\n"
        );
    }

    #[test]
    fn status_says_each_boxs_wave() {
        let rollout = |wave: &str, started, paused| {
            format!(
                r#""rollout":{{"counter":7,"wave":{wave},"started":{started},"paused":{paused}}}"#
            )
        };
        let answer = format!(
            r#"[{{"box":"a","lastReport":5,"silent":false,"open":{{}},{}}},
            {{"box":"b","lastReport":5,"silent":true,"open":{{}},{}}},
            {{"box":"c","lastReport":5,"silent":false,"open":{{}},{}}},
            {{"box":"d","lastReport":5,"silent":false,"open":{{}},{}}}]"#,
            rollout("0", true, false),
            rollout("1", false, false),
            rollout("null", false, false),
            rollout("2", true, true),
        );
        assert_eq!(
            table(&answer).unwrap(),
            "a  well; 0.7: first wave\nb  SILENT; 0.7: the tenth, waiting\n\
             c  well; 0.7: new: takes it when it comes\nd  well; 0.7: everyone, paused\n"
        );
    }

    #[test]
    fn rollback_outcomes_are_per_box_and_silence_never_becomes_success() {
        let answer = r#"[
            {"box":"one","lastReport":5,"silent":false,"open":{},"release":{
                "kept":9,"trial":null,"failed":null,"authorized":9,"booted":true,
                "rollback":{"counter":9,"target":4,"withdrawn":8}}},
            {"box":"two","lastReport":5,"silent":true,"open":{},"release":{
                "kept":8,"trial":9,"failed":null,"authorized":9,"booted":false,
                "rollback":{"counter":9,"target":4,"withdrawn":8}}},
            {"box":"three","lastReport":5,"silent":false,"open":{},"release":{
                "kept":8,"trial":null,"failed":9,"authorized":9,"booted":true,
                "rollback":{"counter":9,"target":4,"withdrawn":8}}}]
            "#;
        assert_eq!(table(answer).unwrap(),
            "one  well; last reported rollback 9 to 4: kept\ntwo  SILENT; last reported rollback 9 to 4: on trial\nthree  well; last reported rollback 9 to 4: failed\n");
    }
}
