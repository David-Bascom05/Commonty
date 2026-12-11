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
// The fleet's public files (storage.md, Public fleet files). The admin key
// (`--key`, its .pub: the private half or the ssh agent signs) signs records
// only, over content the admin's own device has read back; nothing else
// needs it.
//   public put <file> --name <n> --version <v> --key <admin.pub>: plan, sign, upload
//   public stagers --key <admin.pub> --box <key>... [--devices]: who may
//       stage, signed by the admin for 90 days: the admin's own boxes with
//       room; this account's devices only with --devices
//   public stage <file> --version <YYYYMMDD>: the planet's pieces and record,
//       signed by this device, left for an admin, with no admin key
//   public sign planet.pmtiles --key <admin.pub>: what is staged, with each
//       record's digest; with --digest <d> the admin's device reads every
//       chunk of exactly that record back, checks it, and signs and publishes it
//   public pack <dir> <out>: many small files (the map's glyphs) as one
//   public check <name> [--full]: the weekly check, putting back what a box lost
//   public refresh <url ending YYYYMMDD.pmtiles> --into <dir> [--key ..]: a
//       newer planet fetched and staged (or, with a key, put up): run on a
//       box with room, as only boxes are stagers by default
fn public(args: &[String]) -> Result<(), String> {
    use commonty_storage::public as p;
    let (mut name, mut version, mut key, mut fleet_file, mut into, mut full) = (None, None, None, None, None, false);
    let mut devices = false;
    let mut named_boxes: Vec<String> = Vec::new();
    let mut digest: Option<String> = None;
    let mut dir = std::env::var_os("COMMONTY_STORAGE_DIR").map(PathBuf::from);
    let mut rest = Vec::new();
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--name" => name = Some(value()?),
            "--version" => version = Some(value()?.parse::<u64>().map_err(|_| "--version is a number")?),
            "--key" => key = Some(PathBuf::from(value()?)),
            "--fleet" => fleet_file = Some(PathBuf::from(value()?)),
            "--into" => into = Some(PathBuf::from(value()?)),
            "--dir" => dir = Some(PathBuf::from(value()?)),
            "--full" => full = true,
            "--devices" => devices = true,
            "--box" => named_boxes.push(value()?),
            "--digest" => digest = Some(value()?),
            _ => rest.push(a.clone()),
        }
    }
    let dir = dir.unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share/commonty-storage"));
    let c = Client::open(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // every box of the fleet, reached as this device, outside any owner's space
    let boxes: Vec<(String, Arc<dyn PieceStore>)> = c.cat.boxes.iter().filter_map(|b| parse_spec(&b.path))
        .map(|(k, routes)| (commonty_storage_net::wire::hex(&k), Arc::new(RemoteStore::new(k, c.access().signer, routes)) as Arc<dyn PieceStore>))
        .collect();
    let admins = || -> Result<Vec<String>, String> {
        let f = fleet_file.clone().unwrap_or_else(|| PathBuf::from("fleet/fleet.json"));
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&f).map_err(|e| format!("{}: {e} (--fleet <fleet.json>)", f.display()))?).map_err(|e| e.to_string())?;
        Ok(v["adminKeys"].as_array().into_iter().flatten().filter_map(|k| k.as_str().map(String::from)).collect())
    };
    let sign = |key: &Path| {
        let key = key.to_path_buf();
        move |bytes: &[u8]| -> Result<String, String> {
            use std::io::Write;
            let mut child = std::process::Command::new("ssh-keygen").args(["-q", "-Y", "sign", "-n", p::NAMESPACE, "-f"]).arg(&key)
                .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().map_err(|e| format!("ssh-keygen: {e}"))?;
            child.stdin.take().ok_or("ssh-keygen: no stdin")?.write_all(bytes).map_err(|e| e.to_string())?;
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            if !out.status.success() { return Err("ssh-keygen did not sign".into()); }
            String::from_utf8(out.stdout).map_err(|e| e.to_string())
        }
    };
    let started = std::time::Instant::now();
    let progress = move |what: &str, done: u64, of: u64| {
        let secs = started.elapsed().as_secs_f64();
        let eta = if done > 0 && of > done { format!(", about {} min left", ((of - done) as f64 * secs / done as f64 / 60.0).ceil()) } else { String::new() };
        eprint!("\r{what}: {:.1} of {:.1} GB ({}%){eta}          ", done as f64 / 1e9, of as f64 / 1e9, done * 100 / of.max(1));
    };
    let put = |file: &Path, name: &str, version: u64, key: &Path| -> Result<(), String> {
        let signed = p::publish(file, name, version, &boxes, &sign(key), &progress)?;
        let r: p::Record = serde_json::from_str(&signed.record).map_err(|e| e.to_string())?;
        eprintln!();
        println!("{name} version {version}: {} bytes, blake3 {}, on {} boxes", r.size, r.blake3, boxes.len());
        Ok(())
    };
    let me = c.access().signer;
    let now = commonty_storage_net::wire::now();
    let stage = |file: &Path, version: u64| -> Result<(), String> {
        let signed = p::newest(p::STAGEABLE, &admins()?, &boxes).ok().map(|(_, r)| r.version);
        if !p::plausible(p::STAGEABLE, version, signed, now) { return Err(format!("{version} is not a date newer than the signed planet and not ahead")); }
        let r = p::stage(file, p::STAGEABLE, version, me.as_ref(), &boxes, &progress)?;
        eprintln!();
        println!("{} version {version}: {} bytes staged, blake3 {}; an admin's device checks and signs it", p::STAGEABLE, r.size, r.blake3);
        Ok(())
    };
    match rest.first().map(String::as_str) {
        Some("put") => {
            let file = rest.get(1).ok_or("public put <file> --name <n> --version <v> --key <admin key.pub>")?;
            put(Path::new(file), &name.ok_or("--name <n>")?, version.ok_or("--version <v>")?, &key.ok_or("--key <admin key.pub>")?)
        }
        Some("stagers") => {
            // who may stage: the boxes named (the admin's own, with room for
            // the 100+ GB planet); this account's devices only when asked,
            // as a device keeps nothing that large by default
            let key = key.ok_or("public stagers --key <admin key.pub> --box <its key, hex>... [--devices]")?;
            let mut keys: Vec<[u8; 32]> = if devices { c.account().devices().iter().map(|d| d.sign).collect() } else { Vec::new() };
            for b in &named_boxes {
                keys.push(commonty_storage::stripe::unhex(b).ok_or("--box takes a box's key, 64 hex digits")?);
            }
            let version = p::stagers(&admins()?, &boxes, now).map_or(1, |l| l.version + 1);
            let sign_list = |bytes: &[u8]| -> Result<String, String> {
                use std::io::Write;
                let mut child = std::process::Command::new("ssh-keygen").args(["-q", "-Y", "sign", "-n", p::STAGERS_NAMESPACE, "-f"]).arg(&key)
                    .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().map_err(|e| format!("ssh-keygen: {e}"))?;
                child.stdin.take().ok_or("ssh-keygen: no stdin")?.write_all(bytes).map_err(|e| e.to_string())?;
                let out = child.wait_with_output().map_err(|e| e.to_string())?;
                if !out.status.success() { return Err("ssh-keygen did not sign".into()); }
                String::from_utf8(out.stdout).map_err(|e| e.to_string())
            };
            if keys.is_empty() { return Err("name the boxes that stage: --box <its key, hex>".into()); }
            p::put_stagers(&keys, version, now + p::STAGERS_LIFE, &boxes, &sign_list)?;
            println!("{} keys may stage for 90 days (list version {version}); run this again before then", keys.len());
            Ok(())
        }
        Some("stage") => {
            let file = rest.get(1).ok_or("public stage <file> --version <YYYYMMDD>")?;
            stage(Path::new(file), version.ok_or("--version <YYYYMMDD>")?)
        }
        Some("sign") => {
            let name = rest.get(1).ok_or("public sign planet.pmtiles --key <admin key.pub> [--digest <d>]")?;
            let key = key.ok_or("--key <admin key.pub>")?;
            let found = p::staging(name, &admins()?, &boxes, now);
            match &digest {
                // shown first: what is staged and worth checking
                None => {
                    if found.is_empty() { return Err(format!("nothing of {name} is staged newer than the signed version")); }
                    for st in &found {
                        println!("{name} version {}: {} bytes, blake3 {}, staged by {}  --digest {}", st.record.version, st.record.size, st.record.blake3, &st.by[..8.min(st.by.len())], p::digest(&st.record));
                    }
                    Ok(())
                }
                // then: exactly that record, every chunk read back and checked here, then signed
                Some(d) => {
                    let st = found.iter().find(|st| p::digest(&st.record) == *d).ok_or("nothing staged has that digest")?;
                    let builds = commonty_storage_net::public::upstream_builds()?;
                    p::check_and_sign(&st.record, &boxes, &builds, &|done, of| progress("checking", done, of), &sign(&key))?;
                    eprintln!();
                    println!("{name} version {}: Protomaps' build of that date, every chunk read back and checked; signed and published", st.record.version);
                    Ok(())
                }
            }
        }
        Some("pack") => {
            let (from, to) = (rest.get(1).ok_or("public pack <dir> <out>")?, rest.get(2).ok_or("public pack <dir> <out>")?);
            let mut files = Vec::new();
            let mut dirs = vec![PathBuf::from(from)];
            while let Some(d) = dirs.pop() {
                for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))? {
                    let e = e.map_err(|e| e.to_string())?;
                    let path = e.path();
                    if path.is_dir() { dirs.push(path); continue; }
                    let name = path.strip_prefix(from).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
                    files.push((name, std::fs::read(&path).map_err(|e| e.to_string())?));
                }
            }
            files.sort();
            let n = files.len();
            std::fs::write(to, p::pack(&files)?).map_err(|e| e.to_string())?;
            println!("{to}: {n} files");
            Ok(())
        }
        Some("check") => {
            let name = rest.get(1).ok_or("public check <name> [--full]")?;
            let (signed, r) = p::newest(name, &admins()?, &boxes)?;
            let n = r.chunks.len() as u64;
            let (fixed, bad) = p::recheck(&signed, full, &boxes, &|i| progress("checking", i as u64 + 1, n));
            eprintln!();
            println!("{name} version {}: {fixed} pieces put back, {bad} chunks not whole", r.version);
            if bad > 0 { return Err(format!("{bad} chunks of {name} could not be made whole: put it up again")); }
            Ok(())
        }
        Some("refresh") => {
            let url = rest.get(1).ok_or("public refresh <url ending YYYYMMDD.pmtiles> --into <dir> [--key <admin key.pub>]")?;
            let stem = url.rsplit('/').next().unwrap_or_default();
            let version: u64 = stem.strip_suffix(".pmtiles").filter(|d| d.len() == 8).and_then(|d| d.parse().ok()).ok_or("the URL's file is named by its date, YYYYMMDD.pmtiles")?;
            let signed = p::newest(p::STAGEABLE, &admins()?, &boxes).ok().map(|(_, r)| r.version);
            if !p::plausible(p::STAGEABLE, version, signed, now) {
                println!("{} is already version {} or newer", p::STAGEABLE, signed.unwrap_or_default());
                return Ok(());
            }
            let into = into.ok_or("--into <dir with room for the file>")?;
            std::fs::create_dir_all(&into).map_err(|e| e.to_string())?;
            let file = into.join(stem);
            // resumed where a stopped download was
            let ok = std::process::Command::new("curl").args(["-fL", "--retry", "5", "-C", "-", "-o"]).arg(&file).arg(url).status().map_err(|e| format!("curl: {e}"))?;
            if !ok.success() { return Err(format!("{url} did not download")); }
            match key {
                Some(k) => put(&file, p::STAGEABLE, version, &k)?,
                None => stage(&file, version)?,
            }
            std::fs::remove_file(&file).map_err(|e| e.to_string())
        }
        _ => Err("public put|stagers|stage|sign|pack|check|refresh".into()),
    }
}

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
    if args.first().map(String::as_str) == Some("public") {
        return match public(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("commonty-storage: {e}");
                ExitCode::FAILURE
            }
        };
    }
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
