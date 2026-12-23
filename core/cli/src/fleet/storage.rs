//! The admin's side of the storage service (workers/storage)
use super::tunnel::Api;
use super::{secrets, unlock};
use crate::install::{check_name, hex, random, Scratch};
use anyhow::{bail, Context, Result};
use commonty::FLEET;
use ed25519_dalek::SigningKey;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(clap::Subcommand)]
pub enum Storage {
    /// Put the service on Cloudflare with the fleet's boxes and the owner's key,
    /// write where it is into fleet.json, and give the owner's key to each box
    /// that stores, in its secrets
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
    /// An owner's storage key (`commonty-storage fleet owner` on their
    /// device), the first being the fleet's: the service's OWNER and OWNERS.
    /// With no users service (fleet.json's usersOwner) they also go, one per
    /// line, into the secrets of each box whose facts have a storage section;
    /// with one, boxes serve the log's members and are given no new list
    #[arg(long, required = true)]
    owner: Vec<String>,
    /// An age key that opens the boxes' secrets files, where they have them
    #[arg(long)]
    secrets_key: Option<PathBuf>,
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
    storage_worker_key: Option<String>,
    // the users Worker's names key: the table of removed members is signed with it
    #[serde(default)]
    users_names_key: Option<String>,
    // the fleet's key at the users service: with it, boxes serve the log's members
    #[serde(default)]
    users_owner: Option<String>,
    // where boxes and devices reach the service: a custom domain once one
    // is set, which a deploy keeps
    #[serde(default)]
    storage_url: Option<String>,
}

/// The service's address for fleet.json: the one configured, else the
/// workers.dev address it was just given
fn service_url(configured: Option<&str>, workers_dev: String) -> String {
    match configured {
        Some(url) if url.starts_with("https://") => url.to_string(),
        _ => workers_dev,
    }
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
    owners: &[String],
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
        json!({ "type": "plain_text", "name": "OWNER", "text": owners.first().map_or("", |o| o.as_str()) }),
        json!({ "type": "plain_text", "name": "BOXES", "text": json!(boxes).to_string() }),
        json!({ "type": "plain_text", "name": "WORKER_KEY", "text": worker_key }),
        json!({ "type": "plain_text", "name": "FROM", "text": from }),
        json!({ "type": "secret_text", "name": "TO", "text": to }),
    ];
    if owners.len() > 1 {
        bindings
            .push(json!({ "type": "plain_text", "name": "OWNERS", "text": owners[1..].join(" ") }));
    }
    if let Some(seed) = seed {
        bindings.push(json!({ "type": "secret_text", "name": "WORKER_SEED", "text": seed }));
    }
    let mut metadata = json!({
        "main_module": "storage/worker.js",
        "compatibility_date": "2026-11-01",
        "bindings": bindings,
        // no request logs kept: Workers Logs and Logpush off
        "observability": { "enabled": false },
        "logpush": false,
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

/// The users Worker, for the members an admin removed (docs/design/storage.md,
/// Removing a member): reached by a service binding, its table checked
/// against its names key (fleet.json's usersNamesKey)
pub const USERS_SERVICE: &str = "commonty-users";

fn with_users(metadata: &mut Value, names_key: Option<&str>) {
    let (Some(key), Some(bindings)) = (names_key, metadata["bindings"].as_array_mut()) else {
        return;
    };
    bindings.push(json!({ "type": "plain_text", "name": "NAMES_KEY", "text": key }));
    bindings.push(json!({ "type": "service", "name": "USERS", "service": USERS_SERVICE }));
}

/// The storage-owner secret: the owners the boxes serve, one per line
fn allow_list(owners: &[String]) -> String {
    match owners {
        [one] => one.clone(),
        many => many.iter().map(|o| format!("{o}\n")).collect(),
    }
}

/// `text` (fleet.json) with `key` set to the string `value`, the rest untouched
pub(super) fn set_field(text: &str, key: &str, value: &str) -> Result<String> {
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

/// `text` (fleet.json) without `key`, the rest untouched
fn drop_field(text: &str, key: &str) -> Result<String> {
    let mut parsed: Value = serde_json::from_str(text).context("fleet.json")?;
    let object = parsed.as_object_mut().context("fleet.json: an object")?;
    if object.remove(key).is_none() {
        return Ok(text.into());
    }
    let at = text
        .find(&format!("\"{key}\":"))
        .context("fleet.json: the field")?;
    let start = text[..at].rfind('\n').unwrap_or(0);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let mut before = &text[..start];
    // the last field gone, the one before it is last now
    if !text[at..end].trim_end().ends_with(',') {
        before = before.trim_end().strip_suffix(',').unwrap_or(before);
    }
    let out = format!("{before}{}", &text[end..]);
    let check: Value = serde_json::from_str(&out).context("fleet.json after the change")?;
    if check != parsed {
        bail!("fleet.json: could not remove {key} without changing anything else");
    }
    Ok(out)
}

/// The boxes whose facts say where they are for storage
fn storing(repo: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let dir = repo.join(FLEET).join("boxes");
    if !dir.exists() {
        return Ok(out);
    }
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let facts: Value = serde_json::from_str(&fs::read_to_string(&path)?)
            .with_context(|| format!("reading {}", path.display()))?;
        if facts.get("storage").is_some() {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .context("a box's file name")?;
            check_name(name)?;
            out.push(name.to_string());
        }
    }
    out.sort();
    Ok(out)
}

fn has(bindings: &Value, pred: impl Fn(&Value) -> bool) -> bool {
    bindings.as_array().is_some_and(|b| b.iter().any(pred))
}

// what a storage Worker that dates its boxes list has in its code
const DATES_LISTS: &str = "commonty storage boxes list v1";

// A box that has taken a dated boxes list takes no other: a Worker that does
// not date its own would leave every box without the others a day later. The
// release train asks the same (.github/release/workers.py, no_way_back)
fn no_way_back(code: &str, live: impl FnOnce() -> Result<Option<Value>>) -> Result<()> {
    if code.contains(DATES_LISTS) {
        return Ok(());
    }
    let dated = live().context("whether the live storage service dates its boxes list could not be read; not deployed")?;
    if dated.is_some_and(|v| v.get("sig").is_some()) {
        bail!(
            "not deployed, there is no way back to this version: the live storage service dates its boxes \
             list and this one does not. Boxes that took a dated list take no other, so 24 hours later no \
             box would accept any other box and repair would stop. Go forward instead: fix the current \
             version (docs/internal/releases.md, Workers)"
        );
    }
    Ok(())
}

// the live service's boxes list; None when no address is known yet
fn boxes_answer(url: Option<&str>) -> Result<Option<Value>> {
    let Some(url) = url else { return Ok(None) };
    let out = std::process::Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--max-time", "30", "--header", "content-type: application/json", "--data", "{}"])
        .arg(format!("{}/storage/boxes", url.trim_end_matches('/')))
        .output()
        .context("curl")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(Some(serde_json::from_slice(&out.stdout)?))
}

fn deploy(args: &Deploy) -> Result<()> {
    unlock::check_hex(&args.account, "account")?;
    check_name(&args.name)?;
    check_address(&args.to)?;
    check_address(&args.from)?;
    let fleet_file = args.repo.join(FLEET).join("fleet.json");
    let mut text = fs::read_to_string(&fleet_file).context("reading fleet.json")?;
    let fleet: Fleet = serde_json::from_str(&text).context("fleet.json")?;
    for owner in &args.owner {
        check_key(owner, "the owner's key")?;
    }
    // the boxes' allow-list: one key as before, several one per line
    let owner = allow_list(&args.owner);
    let boxes = unlock::boxes(&args.repo)?;
    // each storing box reads the owner's key from its own secrets, so nothing
    // public says whose files it keeps
    // with the users service the boxes serve its members: no list to give
    let storing = if fleet.users_owner.is_some() { Vec::new() } else { storing(&args.repo)? };
    for name in &storing {
        secrets::put(
            &args.repo,
            name,
            "storage-owner",
            &owner,
            args.secrets_key.as_deref(),
        )?;
    }

    let code = fs::read_to_string(args.repo.join("workers/storage/worker.js")).context("workers/storage/worker.js")?;
    no_way_back(&code, || boxes_answer(fleet.storage_url.as_deref()))?;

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
    let mut metadata = metadata(
        &args.owner,
        &boxes,
        &worker_key,
        seed.as_deref(),
        &args.to,
        &args.from,
        made,
    );
    if let Some(k) = &fleet.users_names_key {
        check_key(k, "usersNamesKey")?;
    }
    with_users(&mut metadata, fleet.users_names_key.as_deref());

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
    for module in [
        "storage/worker.js",
        "unlock/worker.js",
        "status/beat.js",
        "status/types.js",
    ] {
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
    let url = service_url(
        fleet.storage_url.as_deref(),
        format!("https://{}.{sub}.workers.dev", args.name),
    );

    let after = api.call("GET", &format!("{script}/settings"), None)?;
    if !has(&after["bindings"], |b| b["name"] == "WORKER_SEED") {
        bail!("deployed, but the service's key is missing: run deploy again");
    }

    for (key, value) in [
        ("storageWorkerKey", worker_key.as_str()),
        ("storageUrl", url.as_str()),
    ] {
        text = set_field(&text, key, value)?;
    }
    // where an earlier deploy put the owner's key in public
    text = drop_field(&text, "storageOwner")?;
    fs::write(&fleet_file, text).context("writing fleet.json")?;
    println!(
        "{} is deployed at {url}, knowing {} box(es). fleet.json has its key and address, \
         and the owner's key is in the secrets of: {}. Commit them.",
        args.name,
        boxes.len(),
        if fleet.users_owner.is_some() {
            "no box: they serve the users log's members".to_string()
        } else if storing.is_empty() {
            "no box yet (none has a storage section in its facts)".to_string()
        } else {
            storing.join(", ")
        }
    );
    // "this box is mine" is the owner's to sign, on their own device: this
    // command holds no owner's key, and the service is told nothing of whose
    // box is whose (docs/design/accounts.md, Privacy)
    println!(
        "Each owner puts their own boxes on their account from a device of theirs: \
         commonty-storage mine add <box> <their name for it>."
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
    fn a_storage_service_does_not_go_back_once_it_dated_its_list() {
        let dated = || Ok(Some(json!({ "boxes": [], "at": 1, "mark": "m", "sig": "s" })));
        let plain = || Ok(Some(json!({ "boxes": [] })));
        let never = || -> Result<Option<Value>> { panic!("asked") };
        no_way_back(&format!("x {DATES_LISTS}"), never).unwrap();
        no_way_back("0.46", plain).unwrap();
        no_way_back("0.46", || Ok(None)).unwrap();
        let why = no_way_back("0.46", dated).unwrap_err().to_string();
        assert!(why.contains("no way back") && why.contains("24 hours"), "{why}");
        assert!(no_way_back("0.46", || bail!("no answer")).is_err());
    }

    #[test]
    fn the_users_worker_is_bound_with_its_names_key_when_fleet_json_has_it() {
        let made = || metadata(&["a".repeat(64)], &boxes(), &"b".repeat(64), None, "me@x.org", "s@x.org", true);
        let mut m = made();
        with_users(&mut m, None);
        assert_eq!(m, made());
        with_users(&mut m, Some(&"c".repeat(64)));
        let named = |n: &str| {
            m["bindings"]
                .as_array()
                .unwrap()
                .iter()
                .find(|b| b["name"] == n)
                .cloned()
                .unwrap()
        };
        assert_eq!(named("NAMES_KEY"), json!({ "type": "plain_text", "name": "NAMES_KEY", "text": "c".repeat(64) }));
        assert_eq!(named("USERS"), json!({ "type": "service", "name": "USERS", "service": "commonty-users" }));
    }

    #[test]
    fn the_first_deploy_makes_the_objects_and_the_key() {
        let m = metadata(
            &["a".repeat(64)],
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
            &["a".repeat(64)],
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
    fn a_configured_address_is_kept_and_workers_dev_is_only_the_first() {
        let dev = || "https://s.example.workers.dev".to_string();
        assert_eq!(
            service_url(Some("https://storage.commonty.org"), dev()),
            "https://storage.commonty.org"
        );
        assert_eq!(service_url(None, dev()), dev());
        assert_eq!(service_url(Some(""), dev()), dev());
        let fleet: Fleet =
            serde_json::from_str(r#"{"storageUrl": "https://storage.commonty.org"}"#).unwrap();
        assert_eq!(fleet.storage_url.as_deref(), Some("https://storage.commonty.org"));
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
    fn the_owner_leaves_fleet_json_and_nothing_else_does() {
        let last = "{\n  \"adminKeys\": [\"k\"],\n  \"storageOwner\": \"aa\"\n}\n";
        assert_eq!(
            drop_field(last, "storageOwner").unwrap(),
            "{\n  \"adminKeys\": [\"k\"]\n}\n"
        );
        let middle = "{\n  \"a\": 1,\n  \"storageOwner\": \"aa\",\n  \"b\": 2\n}\n";
        assert_eq!(
            drop_field(middle, "storageOwner").unwrap(),
            "{\n  \"a\": 1,\n  \"b\": 2\n}\n"
        );
        let without = "{\n  \"a\": 1\n}\n";
        assert_eq!(drop_field(without, "storageOwner").unwrap(), without);
        // one line: refused rather than guessed at
        assert!(drop_field("{\"a\": 1, \"storageOwner\": \"aa\"}", "storageOwner").is_err());
    }

    #[test]
    fn only_boxes_with_a_place_store() {
        let repo = std::env::temp_dir().join(format!("commonty-storing-{}", std::process::id()));
        fs::create_dir_all(repo.join(FLEET).join("boxes")).unwrap();
        fs::write(
            repo.join(FLEET).join("boxes/one.json"),
            r#"{"storage": {"region": "r", "home": "h"}}"#,
        )
        .unwrap();
        fs::write(
            repo.join(FLEET).join("boxes/two.json"),
            r#"{"hostId": "x"}"#,
        )
        .unwrap();
        fs::write(repo.join(FLEET).join("boxes/one.key"), "not facts").unwrap();
        assert_eq!(storing(&repo).unwrap(), vec!["one".to_string()]);
    }

    #[test]
    fn several_owners_go_to_the_boxes_one_per_line_and_to_the_service() {
        let one = vec!["a".repeat(64)];
        assert_eq!(allow_list(&one), "a".repeat(64), "one owner as before");
        let two = vec!["a".repeat(64), "c".repeat(64)];
        assert_eq!(
            allow_list(&two),
            format!("{}\n{}\n", "a".repeat(64), "c".repeat(64))
        );
        let named = |m: &Value, n: &str| {
            m["bindings"]
                .as_array()
                .unwrap()
                .iter()
                .find(|b| b["name"] == n)
                .cloned()
        };
        let m = metadata(
            &two,
            &boxes(),
            &"b".repeat(64),
            None,
            "me@x.org",
            "s@x.org",
            true,
        );
        assert_eq!(named(&m, "OWNER").unwrap()["text"], "a".repeat(64));
        assert_eq!(named(&m, "OWNERS").unwrap()["text"], "c".repeat(64));
        let m = metadata(
            &one,
            &boxes(),
            &"b".repeat(64),
            None,
            "me@x.org",
            "s@x.org",
            true,
        );
        assert!(named(&m, "OWNERS").is_none());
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
