//! The admin's side of the storage service (workers/storage)
use super::tunnel::Api;
use super::unlock;
use crate::install::{check_name, hex, random, Scratch};
use anyhow::{bail, Context, Result};
use ed25519_dalek::SigningKey;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

#[derive(clap::Subcommand)]
pub enum Storage {
    /// Put the service on Cloudflare with the fleet's boxes and the owner's key,
    /// and write where it is into fleet.json
    Deploy(Deploy),
}

#[derive(clap::Args)]
pub struct Deploy {
    /// The Cloudflare account's id
    #[arg(long)]
    account: String,
    /// A file holding an API token that may edit Workers
    #[arg(long)]
    token_file: PathBuf,
    /// Where the owner's storage alerts go: kept by the service, not in the repository
    #[arg(long)]
    to: String,
    /// What they come from, on a domain whose email Cloudflare handles
    #[arg(long)]
    from: String,
    /// The owner's storage key (`commonty-storage fleet owner` on their device),
    /// kept in fleet.json as storageOwner
    #[arg(long)]
    owner: Option<String>,
    #[arg(long, default_value = "commonty-os-storage")]
    name: String,
    /// The checkout of the fleet's repository
    #[arg(long, default_value = ".")]
    repo: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fleet {
    #[serde(default)]
    storage_owner: Option<String>,
    #[serde(default)]
    storage_worker_key: Option<String>,
}

pub fn run(command: &Storage) -> Result<()> {
    match command {
        Storage::Deploy(args) => deploy(args),
    }
}

fn check_key(key: &str, what: &str) -> Result<()> {
    if key.len() != 64
        || !key
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        bail!("{what} is not a key: 64 lowercase hex digits");
    }
    Ok(())
}

fn check_address(address: &str) -> Result<()> {
    if !address.contains('@') || address.chars().any(|c| c.is_whitespace() || c == '"') {
        bail!("{address} is not an email address");
    }
    Ok(())
}

/// What the service is told. `seed` is None where the Worker keeps the one it has
fn metadata(
    owner: &str,
    boxes: &BTreeMap<String, String>,
    worker_key: &str,
    seed: Option<&str>,
    to: &str,
    from: &str,
    made: bool,
) -> Value {
    let boxes: BTreeMap<&String, Value> = boxes
        .iter()
        .map(|(name, tpm)| (name, json!({ "tpm": tpm })))
        .collect();
    let mut bindings = vec![
        json!({ "type": "durable_object_namespace", "name": "MAILBOX", "class_name": "Mailbox" }),
        json!({ "type": "durable_object_namespace", "name": "STORAGE", "class_name": "Storage" }),
        json!({ "type": "send_email", "name": "MAIL", "destination_address": to }),
        json!({ "type": "plain_text", "name": "OWNER", "text": owner }),
        json!({ "type": "plain_text", "name": "BOXES", "text": json!(boxes).to_string() }),
        json!({ "type": "plain_text", "name": "WORKER_KEY", "text": worker_key }),
        json!({ "type": "plain_text", "name": "FROM", "text": from }),
        json!({ "type": "secret_text", "name": "TO", "text": to }),
    ];
    if let Some(seed) = seed {
        bindings.push(json!({ "type": "secret_text", "name": "WORKER_SEED", "text": seed }));
    }
    let mut metadata = json!({
        "main_module": "storage/worker.js",
        "compatibility_date": "2026-11-01",
        "bindings": bindings,
    });
    if seed.is_none() {
        // the service's own key never leaves Cloudflare after the first deploy
        metadata["keep_bindings"] = json!(["secret_text"]);
    }
    if !made {
        metadata["migrations"] =
            json!({ "new_tag": "v1", "new_sqlite_classes": ["Mailbox", "Storage"] });
    }
    metadata
}

/// `text` (fleet.json) with `key` set to the string `value`, the rest untouched
fn set_field(text: &str, key: &str, value: &str) -> Result<String> {
    let mut parsed: Value = serde_json::from_str(text).context("fleet.json")?;
    let quoted = json!(value).to_string();
    let field = format!("\"{key}\":");
    let out = if let Some(at) = text.find(&field) {
        let rest = &text[at + field.len()..];
        let start = rest.find('"').context("fleet.json: a string value")?;
        let len = rest[start + 1..]
            .find('"')
            .context("fleet.json: a string value")?
            + 2;
        let begin = at + field.len() + start;
        format!("{}{quoted}{}", &text[..begin], &text[begin + len..])
    } else {
        let end = text.rfind('}').context("fleet.json: an object")?;
        let body = text[..end].trim_end();
        format!("{body},\n  \"{key}\": {quoted}\n}}\n")
    };
    // what was written is what was meant
    parsed[key] = json!(value);
    let check: Value = serde_json::from_str(&out).context("fleet.json after the change")?;
    if check != parsed {
        bail!("fleet.json: could not set {key} without changing anything else");
    }
    Ok(out)
}

fn has(bindings: &Value, pred: impl Fn(&Value) -> bool) -> bool {
    bindings.as_array().is_some_and(|b| b.iter().any(pred))
}

fn deploy(args: &Deploy) -> Result<()> {
    unlock::check_hex(&args.account, "account")?;
    check_name(&args.name)?;
    check_address(&args.to)?;
    check_address(&args.from)?;
    let fleet_file = args.repo.join("fleet.json");
    let mut text = fs::read_to_string(&fleet_file).context("reading fleet.json")?;
    let fleet: Fleet = serde_json::from_str(&text).context("fleet.json")?;
    let owner = match (&args.owner, &fleet.storage_owner) {
        (Some(o), _) => o.clone(),
        (None, Some(o)) => o.clone(),
        (None, None) => bail!(
            "whose storage is it? Run `commonty-storage fleet owner` on your device and pass it as --owner"
        ),
    };
    check_key(&owner, "the owner's key")?;
    let boxes = unlock::boxes(&args.repo)?;

    let api = Api::new(&args.token_file)?;
    let script = format!("accounts/{}/workers/scripts/{}", args.account, args.name);
    let settings = api.answer("GET", &format!("{script}/settings"), None)?;
    let bindings = if settings["success"] == json!(true) {
        settings["result"]["bindings"].clone()
    } else {
        json!([])
    };
    let made = has(&bindings, |b| b["type"] == "durable_object_namespace");
    let kept_seed = has(&bindings, |b| b["name"] == "WORKER_SEED");
    let (worker_key, seed) = match (&fleet.storage_worker_key, kept_seed) {
        (Some(key), true) => (key.clone(), None),
        (Some(_), false) => bail!(
            "fleet.json has storageWorkerKey but the service holds no key; \
             remove storageWorkerKey to make a new one (boxes trust it from their next release)"
        ),
        (None, _) => {
            let seed = random::<32>()?;
            let key = SigningKey::from_bytes(&seed).verifying_key();
            (hex(key.as_bytes()), Some(hex(&seed)))
        }
    };
    check_key(&worker_key, "storageWorkerKey")?;
    let metadata = metadata(
        &owner,
        &boxes,
        &worker_key,
        seed.as_deref(),
        &args.to,
        &args.from,
        made,
    );

    // the seed and the address are in it: handed to curl by a file only this user reads
    let work = Scratch::new()?;
    let file = work.0.join("metadata.json");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)?
        .write_all(metadata.to_string().as_bytes())?;
    let mut forms = vec![format!("metadata=<{}", file.display())];
    for module in ["storage/worker.js", "unlock/worker.js"] {
        let path = args.repo.join("workers").join(module);
        if !path.is_file() {
            bail!("there is no {}", path.display());
        }
        forms.push(format!(
            "{module}=@{};filename={module};type=application/javascript+module",
            path.display()
        ));
    }
    api.upload(&script, &forms)?;

    // reachable at <name>.<account's subdomain>.workers.dev
    api.call(
        "POST",
        &format!("{script}/subdomain"),
        Some(json!({ "enabled": true })),
    )?;
    let sub = api.call(
        "GET",
        &format!("accounts/{}/workers/subdomain", args.account),
        None,
    )?;
    let sub = sub["subdomain"]
        .as_str()
        .context("the account has no workers.dev subdomain")?;
    check_name(sub)?;
    let url = format!("https://{}.{sub}.workers.dev", args.name);

    let after = api.call("GET", &format!("{script}/settings"), None)?;
    if !has(&after["bindings"], |b| b["name"] == "WORKER_SEED") {
        bail!("deployed, but the service's key is missing: run deploy again");
    }

    for (key, value) in [
        ("storageOwner", owner.as_str()),
        ("storageWorkerKey", worker_key.as_str()),
        ("storageUrl", url.as_str()),
    ] {
        text = set_field(&text, key, value)?;
    }
    fs::write(&fleet_file, text).context("writing fleet.json")?;
    println!(
        "{} is deployed at {url}, knowing {} box(es). fleet.json has its key and address: commit it.",
        args.name,
        boxes.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxes() -> BTreeMap<String, String> {
        BTreeMap::from([("home1".to_string(), "tpm-key".to_string())])
    }

    #[test]
    fn the_first_deploy_makes_the_objects_and_the_key() {
        let m = metadata(
            &"a".repeat(64),
            &boxes(),
            &"b".repeat(64),
            Some("seed"),
            "me@x.org",
            "s@x.org",
            false,
        );
        assert_eq!(
            m["migrations"]["new_sqlite_classes"],
            json!(["Mailbox", "Storage"])
        );
        assert!(m.get("keep_bindings").is_none());
        let seed = m["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == "WORKER_SEED")
            .unwrap();
        assert_eq!(seed["type"], "secret_text");
        let boxes = m["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == "BOXES")
            .unwrap();
        assert_eq!(boxes["text"], r#"{"home1":{"tpm":"tpm-key"}}"#);
    }

    #[test]
    fn later_deploys_keep_the_key_and_the_objects() {
        let m = metadata(
            &"a".repeat(64),
            &boxes(),
            &"b".repeat(64),
            None,
            "me@x.org",
            "s@x.org",
            true,
        );
        assert!(m.get("migrations").is_none());
        assert_eq!(m["keep_bindings"], json!(["secret_text"]));
        assert!(!m["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["name"] == "WORKER_SEED"));
        // the address stays out of anything shown
        let to = m["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == "TO")
            .unwrap();
        assert_eq!(to["type"], "secret_text");
    }

    #[test]
    fn fleet_json_changes_only_the_field() {
        let text = "{\n  \"adminKeys\": [\"k\"],\n  \"sshDomain\": \"commonty.org\"\n}\n";
        let added = set_field(text, "storageUrl", "https://s.example.workers.dev").unwrap();
        assert_eq!(
            added,
            "{\n  \"adminKeys\": [\"k\"],\n  \"sshDomain\": \"commonty.org\",\n  \"storageUrl\": \"https://s.example.workers.dev\"\n}\n"
        );
        let changed = set_field(&added, "sshDomain", "example.org").unwrap();
        assert!(changed.contains("\"sshDomain\": \"example.org\","));
        assert!(changed.contains("\"adminKeys\": [\"k\"]"));
    }

    #[test]
    fn keys_are_checked() {
        assert!(check_key(&"a".repeat(64), "k").is_ok());
        assert!(check_key(&"A".repeat(64), "k").is_err());
        assert!(check_key("abc", "k").is_err());
        assert!(check_address("me@x.org").is_ok());
        assert!(check_address("me x@x.org").is_err());
    }
}
