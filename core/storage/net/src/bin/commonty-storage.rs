use commonty_storage::boxes::{PieceStore, Scoped};
use commonty_storage::cli::main_with;
use commonty_storage::client::{Access, Client};
use commonty_storage::Error;
use commonty_storage_net::arbiter::Worker;
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{parse_spec, spec_tpm, Nearest, RemoteStore, Route};

static TOLD: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());
use commonty_storage_net::tpm;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

// `commonty-storage fleet status|check|where --worker <url> [--count n]`: what
// the storage Worker knows, asked with the owner's key. `fleet home --worker
// <url> --box <key> --home <name>`: the owner names a box's home itself (an
// empty name hands it back to the Worker's). `fleet mine-clear --worker
// <url> --since <t>`: the fleet's owner clears record slots made since t.
// `fleet owner`: the owner key's public half
fn fleet(args: &[String]) -> Result<(), String> {
    let mut worker = None;
    let mut count = 3u64;
    let (mut box_key, mut home) = (None, None);
    let mut since = None;
    let mut dir = std::env::var_os("COMMONTY_STORAGE_DIR").map(PathBuf::from);
    let mut it = args.iter().skip(1);
    let what = it.next().cloned().unwrap_or_default();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--worker" => worker = Some(value()?),
            "--count" => count = value()?.parse().map_err(|_| "--count is a number")?,
            "--dir" => dir = Some(PathBuf::from(value()?)),
            "--box" => box_key = Some(value()?),
            "--home" => home = Some(value()?),
            "--since" => since = Some(value()?.parse::<u64>().map_err(|_| "--since is seconds since 1970")?),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    let dir = dir.unwrap_or_else(|| {
        PathBuf::from(std::env::var("HOME").unwrap_or_default())
            .join(".local/share/commonty-storage")
    });
    // the device's own key asks; the Worker takes it while the account lists it
    let c = Client::open(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // the owner's root key, for `commonty storage deploy --owner`
    if what == "owner" {
        let key: String = c.owner().iter().map(|b| format!("{b:02x}")).collect();
        println!("{key}");
        return Ok(());
    }
    let w = Worker::new(&worker.ok_or("--worker <url>")?, c.device_key());
    w.account(&c.account().encode())?;
    let out = match what.as_str() {
        "status" => w.call("status", serde_json::json!({}))?,
        "check" => w.call("check", serde_json::json!({ "count": count }))?,
        "where" => w.call("where", serde_json::json!({}))?,
        // the fleet's owner clears the "this box is mine" slots made since a
        // time: a flood of them, which nothing else tells from members'
        "mine-clear" => w.call(
            "mine-clear",
            serde_json::json!({ "since": since.ok_or("--since <seconds since 1970>")? }),
        )?,
        "home" => {
            let k = box_key
                .as_deref()
                .and_then(commonty_storage::stripe::unhex)
                .ok_or("--box <the box's key, 64 hex digits>")?;
            w.name_home(&k, &home.ok_or("--home <name>")?)?
        }
        _ => return Err("fleet owner | fleet status|check|where|home|mine-clear --worker <url>".into()),
    };
    println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    Ok(())
}

// A box is taken only when its TPM key, as the admin has it in
// fleet/boxes/<name>.key and the spec carries it, signed the network key it
// answers with. Bindings only move forward, as the Worker takes them: what
// this device has taken is kept beside its catalog.
fn bound(dir: &Path, spec: &str, key: &[u8; 32], remote: &RemoteStore) -> Result<(), String> {
    let tpm = spec_tpm(spec)
        .ok_or("the box's TPM key is missing: add tpm=<fleet/boxes/<name>.key> to it")?;
    let (name, at, sig) = remote
        .binding()
        .map_err(|e| format!("the box did not say who it is: {e}"))?;
    if !tpm::verify(&tpm, &name, key, at, &sig) {
        return Err(format!(
            "{name}: its network key is not signed by that TPM key"
        ));
    }
    let file = dir.join("bindings.json");
    let mut kept: tpm::Bindings = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    tpm::take(&mut kept, &name, key, at)?;
    let bytes = serde_json::to_vec_pretty(&kept).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    commonty_storage::boxes::atomic_write(dir, "bindings.json", &bytes, None)
        .map_err(|e| e.to_string())
}

// The owner's command: boxes may be directories or, written
// "net:<box key>?direct=<url>&relay=<url>", boxes on the network.
fn main() -> ExitCode {
    // ring, as everywhere here (rustls 0.23.48 marks it for lacking post-quantum key exchange)
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("fleet") {
        return match fleet(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("commonty-storage: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let nearest = Arc::new(Nearest::default());
    let ranker = nearest.clone();
    let open = move |spec: &str, access: Access, adding: Option<&Path>| {
        let (spec, disk) = commonty_storage_net::remote::spec_disk(spec);
        let (key, routes) = parse_spec(spec)?;
        let place = commonty_storage_core::disks::disk_place(place_id(&key), disk);
        // the relay takes a device's requests once the Worker has the
        // account that lists it: given once per Worker, per run
        if let Some(account) = &access.account {
            for r in &routes {
                if let Route::Relay(base) = r {
                    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
                    if told.insert(base.clone()) {
                        if let Err(e) = Worker::new(base, access.signer.clone()).account(account) {
                            eprintln!("commonty-storage: the Worker did not take the account: {e}");
                        }
                    }
                }
            }
        }
        let remote = RemoteStore::new(key, access.signer, routes).on_disk(disk);
        if let Some(dir) = adding {
            if let Err(e) = bound(dir, spec, &key, &remote) {
                return Some(Err(Error::Refused(e)));
            }
        }
        let store: Arc<dyn PieceStore> = Arc::new(nearest.track(place, remote));
        // boxes keep each owner's blobs in its own space
        let store: Arc<dyn PieceStore> = match access.owner {
            Some(owner) => Arc::new(Scoped::new(store, &owner)),
            None => store,
        };
        Some(Ok((place, store)))
    };
    if args.first().map(String::as_str) == Some("mine") {
        return match mine(&args, &open) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("commonty-storage: {e}");
                ExitCode::FAILURE
            }
        };
    }
    main_with(
        &open,
        Some(ranker),
        Some(&|c: &Client| {
            // the Worker the boxes' relay is: it saw them connect
            let base = c
                .cat
                .boxes
                .iter()
                .filter_map(|b| parse_spec(&b.path))
                .flat_map(|(_, routes)| routes)
                .find_map(|r| match r {
                    Route::Relay(base) => Some(base),
                    _ => None,
                })?;
            match Worker::new(&base, c.device_key()).where_now() {
                Ok(found) => Some(found),
                Err(e) => {
                    eprintln!("commonty-storage: where the boxes are, not heard: {e}");
                    None
                }
            }
        }),
        Some(&|c: &Client| {
            // the relay's account, asked as this device asks boxes (with the
            // recovery key's root while the account does not list it yet)
            let base = relay_of(c)?;
            Some(
                Arc::new(WorkerAccount(Worker::new(&base, c.access().signer)))
                    as Arc<dyn commonty_storage::client::AccountService>,
            )
        }),
    )
}

// `commonty-storage mine [--json]`: the owner's own boxes, and whether each
// answers. `mine add|rename <box> <name>`, `mine remove <box>`: "this box is
// mine" at the storage Worker (commonty_storage_net::mine); removing drains
// this owner's pieces off the box. `--worker <url>` where the boxes' relay
// is not the Worker to ask
fn mine(args: &[String], open: &commonty_storage::cli::Opener) -> Result<(), String> {
    use commonty_storage_net::mine as m;
    let mut worker = None;
    let mut json = false;
    let mut rest = Vec::new();
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--worker" => worker = Some(it.next().cloned().ok_or("--worker needs a value")?),
            "--json" => json = true,
            _ => rest.push(a.clone()),
        }
    }
    let dir = std::env::var_os("COMMONTY_STORAGE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(commonty_storage::cli::default_dir);
    let mut c = commonty_storage::cli::open_connected(&dir, open).map_err(|e| e.to_string())?;
    let base = worker
        .or_else(|| relay_of(&c))
        .ok_or("no storage Worker: add a box reached through the relay, or give --worker <url>")?;
    let base = m::WorkerSlots::new(&base, c.device_key());
    fn show<'a>(c: &Client, b: &'a m::MyBox) -> (&'a m::MyBox, bool) {
        let up = b
            .place
            .and_then(|p| c.store(p))
            .is_some_and(|s| s.free().is_ok());
        (b, up)
    }
    let drained = |d: commonty_storage::client::Drain| {
        format!(
            "{} piece(s) moved off; {} waiting for the box, {} with no room elsewhere",
            d.moved, d.waiting, d.no_room
        )
    };
    match rest.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {
            let (boxes, d) = m::my_boxes(&mut c, &base)?;
            if json {
                let list: Vec<_> = boxes
                    .iter()
                    .map(|b| show(&c, b))
                    .map(|(b, up)| serde_json::json!({ "id": b.id, "name": b.name, "added": b.added, "up": up }))
                    .collect();
                println!("{}", serde_json::json!({ "boxes": list, "drained": { "moved": d.moved, "waiting": d.waiting, "no_room": d.no_room } }));
            } else {
                for (b, up) in boxes.iter().map(|b| show(&c, b)) {
                    println!("{}  {}  {}", b.id, b.name, if up { "up" } else { "down" });
                }
                if d != commonty_storage::client::Drain::default() {
                    println!("Removed boxes: {}", drained(d));
                }
            }
        }
        ["add", id, name] => {
            m::add_box(&c, &base, id, name)?;
            println!("{id} is on this account as {name:?}.");
        }
        ["rename", id, name] => {
            m::rename_box(&c, &base, id, name)?;
            println!("{id} is now {name:?}.");
        }
        ["remove", id] => {
            m::remove_box(&mut c, &base, id)?;
            let d = m::settle(&mut c, &base)?;
            println!("{id} is off this account: {}.", drained(d));
        }
        _ => return Err("mine [--json] | mine add <box> <name> | mine rename <box> <name> | mine remove <box> [--worker <url>]".into()),
    }
    Ok(())
}

// the Worker the boxes' relay is
fn relay_of(c: &Client) -> Option<String> {
    c.cat
        .boxes
        .iter()
        .filter_map(|b| parse_spec(&b.path))
        .flat_map(|(_, routes)| routes)
        .find_map(|r| match r {
            Route::Relay(base) => Some(base),
            _ => None,
        })
}

struct WorkerAccount(Worker);

impl commonty_storage::client::AccountService for WorkerAccount {
    fn newest(&self) -> Vec<Vec<u8>> {
        self.0.account_now().unwrap_or_default()
    }
    fn tell(&self, account: &[u8]) {
        if let Err(e) = self.0.account(account) {
            eprintln!("commonty-storage: the Worker did not take the account: {e}");
        }
    }
}
