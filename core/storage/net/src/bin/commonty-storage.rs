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
    // a member's always-on service placed from this device (copies.rs):
    // the book from a box, the choice signed here, handed to each box named
    // off the Cloudflare relay; no Worker hears of it
    if what == "place" {
        return place(&c, args);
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
        // the owner names a box's home itself: signed by this device, given
        // to the boxes (they keep it in the reach book), never the Worker
        "home" => {
            let k: [u8; 32] = box_key
                .as_deref()
                .and_then(commonty_storage::stripe::unhex)
                .ok_or("--box <the box's key, 64 hex digits>")?;
            // the name stays on this device: the boxes get an opaque label of
            // it, the same on every device of the owner's that names it
            let label = home.ok_or("--home <name>")?;
            // an empty name hands the box back to the home the boxes saw
            let home = if label.is_empty() { String::new() } else { c.home_label(&label) };
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            let signer = c.device_key();
            let named = commonty_storage::locate::Named {
                box_key: k,
                home: home.clone(),
                at,
                signer: signer.public(),
                sig: signer.sign(commonty_storage::locate::home_message(&k, &home, at).as_bytes()),
            };
            let body = serde_json::to_vec(&commonty_storage_net::reach::named_json(&named)).unwrap_or_default();
            let mut told = 0;
            for (key, routes) in c.cat.boxes.iter().filter_map(|b| parse_spec(&b.path)) {
                let store = commonty_storage_net::remote::RemoteStore::new(key, signer.clone(), routes);
                match store.call(commonty_storage_net::wire::Op::Home, "", 0, 0, body.clone()) {
                    Ok(a) if a.status == commonty_storage_net::wire::Status::Ok => told += 1,
                    Ok(a) => eprintln!("a box refused the name: {:?}", a.status),
                    Err(e) => eprintln!("a box not reached: {e}"),
                }
            }
            if told == 0 {
                return Err("no box took the name".into());
            }
            serde_json::json!({ "told": told })
        }
        _ => return Err("fleet owner | fleet place --service <hex> [--want n] [--cpu m] [--memory b] [--mine] | fleet status|check|where|home|mine-clear --worker <url>".into()),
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
//   public release --key <admin key> --glyphs <dir> --out <dir> [--build YYYYMMDD] [--every <days>]:
//       the files `commonty map` puts in the release the boxes fetch from
//       (public_fetch.rs): the planet's record, read straight from Protomaps
//       and checked against its build list, the glyph pack and its record,
//       and the index naming them, each signed with the admin key
fn place(c: &Client, args: &[String]) -> Result<(), String> {
    use commonty_storage_net::copies::{place_member, Ask, Reached};
    let (mut service, mut want, mut cpu, mut memory, mut mine_only, mut gen) = (None, 2usize, 100u64, 64u64 << 20, false, None);
    let mut it = args.iter().skip(2);
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--service" => service = Some(value()?),
            "--want" => want = value()?.parse().map_err(|_| "--want is a number")?,
            "--cpu" => cpu = value()?.parse().map_err(|_| "--cpu is millicores")?,
            "--memory" => memory = value()?.parse().map_err(|_| "--memory is bytes")?,
            "--mine" => mine_only = true,
            "--gen" => gen = Some(value()?.parse::<u64>().map_err(|_| "--gen is a number")?),
            "--dir" | "--worker" => {
                value()?;
            }
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    let service: [u8; 32] = service
        .as_deref()
        .and_then(commonty_storage::stripe::unhex)
        .ok_or("--service <the service's id, 64 hex digits>")?;
    let worker_key = c.worker_key.ok_or("this device does not know the storage Worker's key yet")?;
    let reached: Vec<Reached> = c.cat.boxes.iter().filter_map(|b| parse_spec(&b.path)).map(|(key, routes)| Reached { key, routes }).collect();
    let signer = c.device_key();
    let mut book = None;
    for r in &reached {
        let store = RemoteStore::new(r.key, signer.clone(), r.routes.clone());
        match commonty_storage_net::reach::ask(&store, &worker_key) {
            Ok(b) => {
                book = Some(b);
                break;
            }
            Err(e) => eprintln!("the reach book, not from a box: {e}"),
        }
    }
    let book = book.ok_or("no box handed this device the reach book")?;
    let keys: Vec<[u8; 32]> = reached.iter().map(|r| r.key).collect();
    let mine: std::collections::BTreeSet<[u8; 32]> = keys.iter().copied().collect();
    let ask = Ask { service, want, cpu_millis: cpu, memory, mine_only };
    let gen = gen.unwrap_or_else(commonty_storage_net::wire::now);
    let p = place_member(signer, c.owner(), &ask, gen, &book, &reached, &keys, &mine, &[], None, &mut |_, _| Vec::new())?;
    let homes = book.homes_of(&keys, &keys, commonty_storage_net::wire::now());
    let used = commonty_storage::homes::homes_used(&p.boxes, &homes);
    println!("{}", serde_json::json!({
        "copies": p.boxes.iter().map(|k| commonty_storage_net::wire::hex(k)).collect::<Vec<_>>(),
        "homes": used,
        "reduced": (want >= 2 && used < 2).then_some("reduced redundancy: every copy in one home"),
    }));
    Ok(())
}

fn public(args: &[String]) -> Result<(), String> {
    use commonty_storage::public as p;
    let (mut name, mut version, mut key, mut fleet_file, mut into, mut full) = (None, None, None, None, None, false);
    let mut devices = false;
    let mut named_boxes: Vec<String> = Vec::new();
    let mut digest: Option<String> = None;
    let (mut glyphs, mut every) = (None, 28u64);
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
            "--glyphs" => glyphs = Some(PathBuf::from(value()?)),
            "--out" => into = Some(PathBuf::from(value()?)),
            "--build" => version = Some(value()?.parse::<u64>().map_err(|_| "--build is a date, YYYYMMDD")?),
            "--every" => every = value()?.parse().map_err(|_| "--every is a number of days")?,
            _ => rest.push(a.clone()),
        }
    }
    if rest.first().map(String::as_str) == Some("release") {
        let key = key.ok_or("public release --key <admin key> --glyphs <dir> --out <dir> [--build YYYYMMDD] [--every <days>]")?;
        let fleet = fleet_file.unwrap_or_else(|| PathBuf::from("fleet/fleet.json"));
        return release(&fleet, &key, &glyphs.ok_or("--glyphs <the map's glyph directory>")?, &into.ok_or("--out <dir>")?, version, every);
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

// an ssh signature by `key` over `bytes` under `namespace`
fn ssh_sign(key: &Path, namespace: &str, bytes: &[u8]) -> Result<String, String> {
    use std::io::Write;
    let mut child = std::process::Command::new("ssh-keygen").args(["-q", "-Y", "sign", "-n", namespace, "-f"]).arg(key)
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().map_err(|e| format!("ssh-keygen: {e}"))?;
    child.stdin.take().ok_or("ssh-keygen: no stdin")?.write_all(bytes).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() { return Err("ssh-keygen did not sign".into()); }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

// The release's public files (storage.md, Public fleet files: Delivery).
// The planet is Protomaps' newest build with a BLAKE3, read once from
// Protomaps and kept nowhere, its record checked against the build list's
// size and BLAKE3 and its PMTiles header before it is signed; a newer build
// replaces the published one only after `every` days. The glyph pack is
// made from `glyphs`; either keeps its signed record while its bytes and
// the fleet's boxes stay the same.
fn release(fleet: &Path, key: &Path, glyphs: &Path, out: &Path, build: Option<u64>, every: u64) -> Result<(), String> {
    use commonty_storage::public as p;
    use commonty_storage_net::public_fetch as f;
    let fleet: serde_json::Value = serde_json::from_slice(&std::fs::read(fleet).map_err(|e| format!("{}: {e}", fleet.display()))?).map_err(|e| e.to_string())?;
    let strs = |k: &str| -> Vec<String> { fleet[k].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect() };
    let admins = strs("adminKeys");
    let source = strs("releaseSources").into_iter().next().ok_or("fleet.json names no releaseSources")?;
    let index_url = format!("{}/download/map/{}", source.trim_end_matches('/'), p::INDEX);
    let worker = fleet["storageUrl"].as_str().ok_or("fleet.json has no storageUrl")?;
    let worker_key: [u8; 32] = fleet["storageWorkerKey"].as_str().and_then(commonty_storage::stripe::unhex).ok_or("fleet.json has no storageWorkerKey")?;
    // the boxes the storage Worker signs for, as the boxes themselves hear them
    let (_, listed) = commonty_storage_net::arbiter::fleet_boxes_text(worker, &worker_key)?;
    let mut boxes: Vec<String> = listed.iter().map(|b| commonty_storage_net::wire::hex(&b.key)).collect();
    boxes.sort();
    boxes.dedup();
    if boxes.len() < p::K + p::M { return Err(format!("the fleet has {} boxes; a public file needs {}", boxes.len(), p::K + p::M)); }
    let same_boxes = |r: &p::Record| {
        let mut at: Vec<&String> = r.chunks.iter().flat_map(|c| c.at.iter()).collect();
        at.sort();
        at.dedup();
        at.len() == boxes.len() && at.iter().zip(&boxes).all(|(a, b)| *a == b)
    };
    // what the release holds now, if anything
    let agent = f::agent();
    let now_held: Vec<(p::Listed, p::Signed, p::Record)> = f::get(&agent, &index_url, p::MOST_INDEX).ok()
        .and_then(|b| serde_json::from_slice::<p::Signed>(&b).ok())
        .and_then(|s| p::open_index(&s, &admins).ok())
        .map(|i| i.files.into_iter().filter_map(|l| {
            let s: p::Signed = serde_json::from_slice(&f::get(&agent, &p::beside(&index_url, &l.record), p::MOST_RECORD).ok()?).ok()?;
            let r = s.open(&admins).ok()?;
            (r.name == l.name && r.version == l.version).then_some((l, s, r))
        }).collect()).unwrap_or_default();
    let held = |name: &str| now_held.iter().find(|h| h.0.name == name);
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let sign_record = |r: &p::Record| -> Result<p::Signed, String> {
        let text = serde_json::to_string(r).map_err(|e| e.to_string())?;
        Ok(p::Signed { signature: ssh_sign(key, p::NAMESPACE, text.as_bytes())?, record: text })
    };
    let write = |name: &str, s: &p::Signed| std::fs::write(out.join(name), serde_json::to_vec(s).map_err(|e| e.to_string())?).map_err(|e| e.to_string());
    let mut files = Vec::new();

    // the glyph pack, from the glyph directory as `public pack` makes it
    let mut all = Vec::new();
    let mut dirs = vec![glyphs.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))? {
            let path = e.map_err(|e| e.to_string())?.path();
            if path.is_dir() { dirs.push(path); continue; }
            let name = path.strip_prefix(glyphs).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
            all.push((name, std::fs::read(&path).map_err(|e| e.to_string())?));
        }
    }
    all.sort();
    let pack = p::pack(&all)?;
    let name = "glyphs.pack";
    std::fs::write(out.join(name), &pack).map_err(|e| e.to_string())?;
    let b3 = blake3::hash(&pack).to_hex().to_string();
    let glyph = match held(name) {
        Some((l, s, r)) if same_boxes(r) && r.blake3 == b3 && r.size == pack.len() as u64 => {
            println!("{name} version {}: kept", l.version);
            (l.clone(), s.clone())
        }
        h => {
            let today = commonty_storage_net::wire::now() / 86_400;
            // the day's date, YYYYMMDD, past the version held
            let (y, m, d) = civil(today as i64);
            let version = (y as u64 * 10_000 + m as u64 * 100 + d as u64).max(h.map_or(0, |h| h.0.version + 1));
            let record = p::plan_of(&pack[..], name, version, &boxes, &|_| {})?;
            let s = sign_record(&record)?;
            println!("{name} version {version}: {} files, {} bytes, signed", all.len(), record.size);
            (p::Listed { name: name.into(), version, record: format!("{name}.record"), source: name.into() }, s)
        }
    };
    write(&glyph.0.record, &glyph.1)?;
    files.push(glyph.0);

    // the planet
    let builds = commonty_storage_net::public::upstream_builds()?;
    #[derive(serde::Deserialize)]
    struct Build { key: String, size: u64, b3sum: Option<String> }
    let list: Vec<Build> = serde_json::from_slice(&builds).map_err(|e| format!("Protomaps' build list: {e}"))?;
    let dated = |b: &Build| b.key.strip_suffix(".pmtiles").filter(|d| d.len() == 8).and_then(|d| d.parse::<u64>().ok());
    let pick = list.iter().filter(|b| b.b3sum.is_some()).filter_map(|b| Some((dated(b)?, b)))
        .filter(|(d, _)| build.is_none_or(|w| *d == w)).max_by_key(|(d, _)| *d)
        .ok_or("Protomaps lists no such build with a BLAKE3")?;
    let planet = match held(p::STAGEABLE) {
        Some((l, s, r)) if same_boxes(r) && (pick.0 <= l.version || (build.is_none() && f::days(pick.0) - f::days(l.version) < every as i64)) => {
            println!("{} version {}: kept (Protomaps' newest is {})", p::STAGEABLE, l.version, pick.0);
            (l.clone(), s.clone())
        }
        _ => {
            let (version, b) = pick;
            let url = format!("https://build.protomaps.com/{}", b.key);
            eprintln!("reading {url}, {:.1} GB, straight from Protomaps", b.size as f64 / 1e9);
            let mut from = f::Resuming::new(&url, b.size);
            let started = std::time::Instant::now();
            let size = b.size;
            let record = p::plan_of(&mut from, p::STAGEABLE, version, &boxes, &|done| {
                if done % (1 << 30) < p::CHUNK {
                    let secs = started.elapsed().as_secs_f64();
                    eprint!("\rread {:.1} of {:.1} GB, about {} min left     ", done as f64 / 1e9, size as f64 / 1e9, ((size - done) as f64 * secs / done.max(1) as f64 / 60.0).ceil());
                }
            })?;
            eprintln!();
            if from.head.len() < 8 || &from.head[..7] != b"PMTiles" || from.head[7] != 3 { return Err("Protomaps' build is not a PMTiles v3 file".into()); }
            p::upstream_matches(&record, &builds)?;
            let s = sign_record(&record)?;
            println!("{} version {version}: {} bytes, blake3 {}, Protomaps' build {}, signed", p::STAGEABLE, record.size, record.blake3, b.key);
            (p::Listed { name: p::STAGEABLE.into(), version, record: format!("{}.record", p::STAGEABLE), source: url }, s)
        }
    };
    write(&planet.0.record, &planet.1)?;
    files.push(planet.0);

    let text = serde_json::to_string(&p::Index { files }).map_err(|e| e.to_string())?;
    let index = p::Signed { signature: ssh_sign(key, p::INDEX_NAMESPACE, text.as_bytes())?, record: text };
    p::open_index(&index, &admins).map_err(|e| format!("the index does not open with fleet.json's admin keys: {e}"))?;
    write(p::INDEX, &index)?;
    println!("{}: the index, for the release tagged map ({index_url})", out.join(p::INDEX).display());
    Ok(())
}

// year, month, day of a count of days since 1970
fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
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

// `commonty-storage restore-test <fleet.json>`, the test account's recovery
// key on stdin: the scheduled run (.github/workflows/restore-test.yml). Its
// log is public, so nothing but bare::scheduled's lines is printed, a panic's
// message included. It fails for anything but a good result
fn restore_test(args: &[String]) -> ExitCode {
    use commonty_storage_net::{bare, relay_budget};
    std::panic::set_hook(Box::new(|p| {
        eprintln!("NOT TESTED: a panic{}", p.location().map(|l| format!(" at {}:{}", l.file(), l.line())).unwrap_or_default());
    }));
    relay_budget::init(bare::RUN);
    let fleet = match args.get(1).map(std::fs::read_to_string) {
        Some(Ok(text)) => bare::Fleet::parse(&text),
        _ => None,
    };
    let Some(fleet) = fleet else {
        eprintln!("commonty-storage: restore-test <fleet.json>, the recovery key on stdin");
        return ExitCode::FAILURE;
    };
    let mut key = String::new();
    let read = std::io::stdin().read_line(&mut key);
    let (Ok(_), Ok(keys)) = (read, commonty_storage::keys::Keys::from_recovery(key.trim())) else {
        println!("NOT TESTED: what was given is not a recovery key");
        return ExitCode::FAILURE;
    };
    let (lines, good) = bare::scheduled(&fleet, &keys);
    lines.iter().for_each(|l| println!("{l}"));
    if good { ExitCode::SUCCESS } else { ExitCode::FAILURE }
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
    if args.first().map(String::as_str) == Some("restore-test") {
        return restore_test(&args);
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
            let seen = match Worker::new(&base, c.device_key()).where_now() {
                Ok((seen, _)) => seen,
                Err(e) => {
                    eprintln!("commonty-storage: where the boxes are, not heard: {e}");
                    Vec::new()
                }
            };
            // homes and the owners' names from the boxes' reach book, asked of
            // the first box that answers (docs/design/addresses.md, Homes)
            let worker = c.worker_key?;
            let boxes: Vec<_> = c.cat.boxes.iter().filter_map(|b| parse_spec(&b.path)).collect();
            let keys: Vec<[u8; 32]> = boxes.iter().map(|(k, _)| *k).collect();
            let book = boxes.iter().find_map(|(k, routes)| {
                let store = commonty_storage_net::remote::RemoteStore::new(*k, c.device_key(), routes.clone());
                commonty_storage_net::reach::ask(&store, &worker).ok()
            });
            let (homes, named) = match book {
                Some(mut b) => {
                    b.keep_only(&keys);
                    (b.homes_of(&keys, &keys, commonty_storage_net::wire::now()), b.named)
                }
                None => {
                    eprintln!("commonty-storage: the reach book, not heard from any box");
                    (Default::default(), Vec::new())
                }
            };
            Some((seen, named, homes))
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
