use commonty_control_agent::v2::{self, Config, Driver, ExecutionState, Journal, Observation};
use commonty_control_worker::{
    contracts::Adapter,
    protocol::{AttemptResult, JobAssignment},
    wire::{Envelope, MAX_WIRE},
};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use tungstenite::{Message, client::IntoClientRequest};
struct Installed;
impl Driver for Installed {
    fn service(&mut self, adapter: Adapter, running: bool) -> Result<(), String> {
        let unit = match adapter {
            Adapter::PublicGit => "commonty-git.service",
            Adapter::Storage => "commonty-storage.service",
            Adapter::SealedMail => "commonty-mail.service",
            Adapter::Ci => return Err("CI must use exact attempt adapter".into()),
        };
        // Storage runs on every box: it starts at boot and scheduling never
        // stops it (it owns retention, repair and downloads). Git and mail
        // run where they are placed.
        if !running && adapter == Adapter::Storage {
            return Ok(());
        }
        let status = Command::new("systemctl")
            .args([if running { "start" } else { "stop" }, unit])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("installed service transition failed".into())
        }
    }
    fn job(&mut self, assignment: &JobAssignment, action: &str) -> Result<Observation, String> {
        #[derive(serde::Deserialize)]
        struct Answer {
            job: String,
            assignment: u64,
            attempt: u64,
            generation: u64,
            state: ExecutionState,
            candidate: Option<AttemptResult>,
        }
        let mut child = Command::new("/run/current-system/sw/bin/commonty-ci-executor")
            .arg("reconcile")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| e.to_string())?;
        let body=serde_json::to_vec(&serde_json::json!({"assignment":assignment,"subject":assignment.subject,"action":action})).map_err(|e|e.to_string())?;
        child
            .stdin
            .take()
            .ok_or("executor stdin absent")?
            .write_all(&body)
            .map_err(|e| e.to_string())?;
        let mut output = Vec::new();
        child
            .stdout
            .take()
            .ok_or("executor stdout absent")?
            .take((MAX_WIRE + 1) as u64)
            .read_to_end(&mut output)
            .map_err(|e| e.to_string())?;
        if output.len() > MAX_WIRE {
            let _ = child.kill();
            let _ = child.wait();
            return Err("executor response bounds".into());
        }
        if !child.wait().map_err(|e| e.to_string())?.success() {
            return Err("executor reconciliation failed".into());
        }
        let answer: Answer = serde_json::from_slice(&output).map_err(|e| e.to_string())?;
        if answer.job != assignment.job
            || answer.assignment != assignment.id
            || answer.attempt != assignment.attempt
            || answer.generation != assignment.generation
        {
            return Err("executor response identity or state".into());
        }
        Ok(Observation {
            state: answer.state,
            candidate: answer.candidate,
        })
    }
}
/// What did not start or stop is tried again at the next turn: the agent
/// goes on, and reports, meanwhile
fn applied(r: Result<(), String>) {
    if let Err(e) = r {
        eprintln!("plan: {e}");
    }
}
/// Takes a plan; returns its slow-mode end (0 if none)
fn receive(config: &Config, journal: &mut Journal, path: &Path, text: &str) -> Result<u64, String> {
    if text.len() > MAX_WIRE {
        return Err("controller reply bounds".into());
    }
    let reply: Envelope = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let plan: commonty_control_worker::engine::BoxPlan =
        serde_json::from_str(&reply.payload).map_err(|e| e.to_string())?;
    // Verify the descriptor's repository signature and actual running store
    // path; no OS image tries to embed its own closure hash in its config.
    if !commonty_control_worker::protocol::reference(&plan.release_descriptor) {
        return Err("missing signed release descriptor".into());
    }
    // the box published this release itself (enrollment.rs); a plan for
    // another one waits until it has
    let cached = journal
        .releases
        .admitted
        .get(&config.box_name)
        .is_some_and(|r| {
            commonty_control_worker::wire::digest(r.signed.message.as_bytes())
                == plan.release_descriptor
        });
    if !cached {
        return Err("the plan names a release this box has not published".into());
    }
    let installed = journal
        .releases
        .admitted
        .get(&config.box_name)
        .ok_or("installed descriptor absent")?;
    if fs::canonicalize("/run/current-system").map_err(|e| e.to_string())?
        != Path::new(&installed.system)
    {
        return Err("descriptor does not name running system".into());
    }
    v2::receive(config, journal, &reply, super::now()?)?;
    v2::save(path, journal)?;
    applied(v2::apply(config, journal, &mut Installed));
    v2::save(path, journal)?;
    Ok(plan.slow_until)
}
/// A box reports every two minutes (720 a day), the controller's budget
const REPORT_SECONDS: u64 = 120;
/// In slow mode (the account past 70% of a daily free limit, until midnight
/// UTC; the plan says until when) four times less often, and jobs only on
/// the controller's hint or while some run
pub const SLOW_FACTOR: u64 = 4;
pub fn report_every(now: u64, slow_until: u64) -> u64 {
    if now < slow_until { REPORT_SECONDS * SLOW_FACTOR } else { REPORT_SECONDS }
}
/// Whether jobs are taken now: on a hint, while some run, or every half hour
/// (plus the box's spread) outside slow mode
pub fn jobs_now(hinted: bool, running: bool, now: u64, taken: u64, spread: u64, slow_until: u64) -> bool {
    hinted || running || (now >= slow_until && now >= taken.saturating_add(1800 + spread))
}
fn read_timeout(socket: &mut tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>, seconds: u64) -> Result<(), String> {
    match socket.get_mut() {
        tungstenite::stream::MaybeTlsStream::Plain(s) => s.set_read_timeout(Some(Duration::from_secs(seconds))).map_err(|e| e.to_string()),
        tungstenite::stream::MaybeTlsStream::Rustls(s) => s.sock.set_read_timeout(Some(Duration::from_secs(seconds))).map_err(|e| e.to_string()),
        _ => Err("unsupported transport".into()),
    }
}
fn connect(
    config: &Config,
    journal: &mut Journal,
    path: &Path,
    key: &ed25519_dalek::SigningKey,
) -> Result<(), String> {
    // Reconnect gets a fresh sequence. Every consequential report member is
    // idempotent by assignment/event identity, including lost acknowledgements.
    journal.pending = None;
    let req = v2::report(config, journal, super::now()?, key)?;
    v2::save(path, journal)?;
    let endpoint = config.endpoint.replacen("https://", "wss://", 1) + "/v2/connect";
    let mut handshake = endpoint.into_client_request().map_err(|e| e.to_string())?;
    handshake.headers_mut().insert(
        "x-commonty-auth",
        serde_json::to_string(&req)
            .map_err(|e| e.to_string())?
            .parse()
            .map_err(|_| "handshake header")?,
    );
    let mut owner_checked = super::now()?;
    // the private networks' placements: at once, on a hint, and twice a day;
    // the orders for this box's computers: at once, on a hint, and hourly.
    // A hint is taken at most once a minute (HINT_GAP): a controller that
    // hints after every ask never has a box ask in a loop (2026-12-12)
    let mut net_asked = 0_u64;
    let mut net_hinted = true;
    let mut compute_asked = 0_u64;
    let mut compute_hinted = true;
    // the tunnels this box is a door of: at once, on a hint, and hourly
    let mut doors_asked = 0_u64;
    let mut doors_hinted = true;
    let door = config.capabilities.iter().any(|c| c == commonty_control_worker::doors::DOOR);
    // what the owner's devices were last told of this box, kept across
    // reconnects and restarts so a change is told once
    let state_file = path.with_file_name("owner-state.json");
    let mut owner_state: Option<String> = std::fs::read(&state_file).ok().and_then(|b| serde_json::from_slice(&b).ok());
    // jobs are taken when the controller hints one waits (job-v2), while
    // some run here, and otherwise every half hour or so: a box never polls
    // the controller on every report (the budget, control-plane.md)
    let mut jobs_due = true;
    let mut jobs_taken = 0_u64;
    let jitter = config.box_id % 300;
    let limits = tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MAX_WIRE))
        .max_frame_size(Some(MAX_WIRE));
    let (mut socket, _) = tungstenite::client::connect_with_config(handshake, Some(limits), 3)
        .map_err(|e| e.to_string())?;
    let mut slow_until = 0_u64;
    let mut every = REPORT_SECONDS;
    read_timeout(&mut socket, every)?;
    loop {
        match socket.read() {
            Ok(Message::Text(text)) if text == "alive-v2" => {
                journal.pending = None;
                v2::save(path, journal)?;
                continue;
            }
            Ok(Message::Text(text)) if text == "report-v2" => {}
            Ok(Message::Text(text)) if text == "job-v2" => jobs_due = true,
            // the owner changed (a claim, a pause): look at once
            Ok(Message::Text(text)) if text == "owner-v2" => owner_checked = 0,
            // things placed on this box moved on the private networks
            Ok(Message::Text(text)) if text == "net-v2" => net_hinted = true,
            // orders wait for this box's computers
            Ok(Message::Text(text)) if text == "compute-v1" => compute_hinted = true,
            // the sites' tunnel changes
            Ok(Message::Text(text)) if text == commonty_control_worker::doors::HINT => doors_hinted = true,
            Ok(Message::Text(text)) => {
                slow_until = receive(config, journal, path, &text)?;
                let want = report_every(super::now()?, slow_until);
                if want != every {
                    every = want;
                    read_timeout(&mut socket, every)?;
                }
                continue;
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => continue,
            Ok(Message::Close(_)) => return Err("controller closed connection".into()),
            Ok(_) => return Err("unexpected controller frame".into()),
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(e.to_string()),
        }
        // the owner's key for CI: on the controller's hint, else hourly
        if super::now()? >= owner_checked.saturating_add(3600) {
            owner_checked = super::now()?;
            let before = journal.owner.as_ref().map(|(k, _)| k.clone());
            match super::enrollment::refresh_owner(config, journal, key) {
                Ok((state, sealed)) => {
                    use commonty_control_agent::feed;
                    let kept = path.with_file_name("owner-space.json");
                    // the space the owner's device sealed to this box at
                    // joining, kept under the owner it came with
                    if let (Some(space), Some((owner, _))) = (sealed, &journal.owner) {
                        if let Err(e) = feed::keep_owner_space(&kept, owner, &space) {
                            eprintln!("owner space not kept: {e}");
                        }
                    }
                    // a box that left tells the owner it was under; any
                    // other change, the owner it is under now
                    let owner = if state == "box-left" { before } else { journal.owner.as_ref().map(|(k, _)| k.clone()) };
                    // a change since the last look goes to the owner's
                    // devices on the box's feed (feed.md); the first look
                    // only notes it
                    feed::tell_owner_change(Path::new(feed::SOCKET), &kept, owner_state.as_deref(), state, owner.as_deref(), owner_checked);
                    if owner_state.as_deref() != Some(state) {
                        let _ = commonty_control_agent::save_value(&state_file, &state);
                        owner_state = Some(state.to_string());
                    }
                }
                Err(e) => eprintln!("owner refresh: {e}"),
            }
        }
        // where this box's things run on the private networks, signed by
        // the controller, handed to the storage box's feed (its keeper
        // checks each): only on a box whose storage routes the networks
        if hint_due(super::now()?, net_asked, net_hinted, commonty_control_worker::network::ASK_EVERY, HINT_GAP) {
            net_asked = super::now()?;
            net_hinted = false;
            use commonty_control_agent::feed;
            if let Some(carrier) = feed::node_key(Path::new(feed::NODE)) {
                let ask = serde_json::json!({ "carrier": carrier }).to_string();
                match super::enrollment::call(config, "net-placements", ask, key)
                    .and_then(|a| serde_json::from_str::<commonty_control_worker::network::Answer>(&a).map_err(|e| e.to_string()))
                {
                    Ok(a) => feed::tell_records(Path::new(feed::SOCKET), &feed::placement_records(&a)),
                    // asked again within the hour
                    Err(e) => {
                        eprintln!("network placements: {e}");
                        net_asked = net_asked.saturating_sub(commonty_control_worker::network::ASK_EVERY - 3600);
                    }
                }
            }
        }
        // the orders for this box's computers, handed to its compute service
        // one at a time, each signed afresh, on a thread of their own: a
        // computer's disks take a while to make, and reports go on meanwhile
        let gap = COMPUTE_GAP.load(std::sync::atomic::Ordering::SeqCst);
        if hint_due(super::now()?, compute_asked, compute_hinted, 3600, gap) && Path::new(commonty_control_agent::compute::SOCKET).exists() {
            // while orders are being handed on, asked again at the next turn
            if !COMPUTE_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
                compute_asked = super::now()?;
                compute_hinted = false;
                let (config, key) = (config.clone(), key.clone());
                std::thread::spawn(move || {
                    compute_orders(&config, &key);
                    COMPUTE_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
                });
            }
        }
        // a box whose release no longer makes it a door leaves them too
        let keys = path.with_file_name(commonty_control_agent::doors::KEYS);
        if hint_due(super::now()?, doors_asked, doors_hinted, 3600, HINT_GAP) {
            doors_asked = super::now()?;
            doors_hinted = false;
            use commonty_control_agent::doors;
            let answer = if door {
                doors::have(&keys)
                    .and_then(|have| serde_json::to_string(&commonty_control_worker::doors::Ask { have }).map_err(|e| e.to_string()))
                    .and_then(|ask| super::enrollment::call(config, "sites-door", ask, key))
                    .and_then(|a| serde_json::from_str(&a).map_err(|e| e.to_string()))
            } else {
                Ok(Default::default())
            };
            // unanswered, it stays on the tunnels it is on
            match answer {
                Ok(a) => doors::settle(&keys, &a, &mut systemctl).iter().for_each(|e| eprintln!("sites' tunnel: {e}")),
                Err(e) => eprintln!("sites' tunnels: {e}"),
            }
        }
        // jobs the owner sent this box, public ones placed on it, and those
        // it runs: on a hint, while any run, or every half hour
        let now = super::now()?;
        // slow mode over: the usual cadence again
        if every != report_every(now, slow_until) {
            every = report_every(now, slow_until);
            read_timeout(&mut socket, every)?;
        }
        if jobs_now(jobs_due, super::jobs::running(path), now, jobs_taken, jitter, slow_until) {
            jobs_due = false;
            jobs_taken = now;
            if let Err(e) = super::jobs::tick(config, journal, path, key) {
                eprintln!("private jobs: {e}");
            }
            super::jobs::follow(config, path);
        }
        // Status/ensure is idempotent across controller outages and agent restarts.
        applied(v2::apply(config, journal, &mut Installed));
        v2::save(path, journal)?;
        let req = v2::report(config, journal, super::now()?, key)?;
        v2::save(path, journal)?;
        socket
            .send(Message::Text(
                serde_json::to_string(&req)
                    .map_err(|e| e.to_string())?
                    .into(),
            ))
            .map_err(|e| e.to_string())?;
    }
}
fn systemctl(verb: &str, unit: &str) -> Result<(), String> {
    let done = std::process::Command::new("systemctl").args([verb, unit]).status().map_err(|e| e.to_string())?;
    done.success().then_some(()).ok_or_else(|| format!("{unit} did not {verb}"))
}
/// a hint is taken at most this often (seconds)
pub const HINT_GAP: u64 = 60;
/// Whether to ask now: `every` since the last ask, or a hint and `gap`
/// since the last ask
pub fn hint_due(now: u64, last: u64, hinted: bool, every: u64, gap: u64) -> bool {
    now >= last.saturating_add(every) || (hinted && now >= last.saturating_add(gap))
}
static COMPUTE_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// the least gap between asks for orders: a minute, doubled after each
// failed ask up to an hour, a minute again once one is answered
static COMPUTE_GAP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(HINT_GAP);
// the last order handed on (taken or refused): the agent asks past it
static COMPUTE_AFTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn compute_orders(config: &Config, key: &ed25519_dalek::SigningKey) {
    use commonty_control_worker::compute::{Done, MOST_DONE};
    use std::sync::atomic::Ordering;
    #[derive(serde::Deserialize)]
    struct Orders {
        orders: Vec<commonty_control_worker::wire::Envelope>,
    }
    // what came of the orders handed on, told with the next ask: a failure
    // at once, successes once every order that waited is handed on, so a
    // computer made and started is one write at the controller. What an
    // ask that failed could not tell waits for the next.
    let mut done: Vec<Done> = std::mem::take(&mut *COMPUTE_UNTOLD.lock().unwrap_or_else(|p| p.into_inner()));
    let mut more = false;
    // bounded: a box never asks without end
    for _ in 0..64 {
        let after = COMPUTE_AFTER.load(Ordering::SeqCst);
        let tell = !more || done.iter().any(|d| d.error.is_some()) || done.len() >= MOST_DONE;
        let told: Vec<Done> = if tell { done.drain(..done.len().min(MOST_DONE)).collect() } else { Vec::new() };
        let ask = serde_json::json!({ "after": after, "done": told }).to_string();
        let got = super::enrollment::call(config, "compute-orders", ask, key)
            .and_then(|a| serde_json::from_str::<Orders>(&a).map_err(|e| e.to_string()));
        let orders = match got {
            Ok(o) => {
                COMPUTE_GAP.store(HINT_GAP, Ordering::SeqCst);
                o.orders
            }
            Err(e) => {
                eprintln!("computer orders: {e}");
                let gap = COMPUTE_GAP.load(Ordering::SeqCst);
                COMPUTE_GAP.store(gap.saturating_mul(2).min(3600), Ordering::SeqCst);
                done.splice(0..0, told);
                // a box that cannot reach the controller keeps the newest
                let keep = done.len().saturating_sub(MOST_DONE * 4);
                done.drain(..keep);
                *COMPUTE_UNTOLD.lock().unwrap_or_else(|p| p.into_inner()) = done;
                return;
            }
        };
        let Some(order) = orders.first() else {
            if done.is_empty() {
                return;
            }
            more = false;
            continue;
        };
        more = orders.len() > 1;
        let d = commonty_control_agent::compute::hand_on(Path::new(commonty_control_agent::compute::SOCKET), order);
        match &d.error {
            None => eprintln!("computer order {}: done", order.sequence),
            Some(e) => eprintln!("computer order {}: {e}", order.sequence),
        }
        done.push(d);
        COMPUTE_AFTER.store(order.sequence, Ordering::SeqCst);
    }
    *COMPUTE_UNTOLD.lock().unwrap_or_else(|p| p.into_inner()) = done;
}
static COMPUTE_UNTOLD: std::sync::Mutex<Vec<commonty_control_worker::compute::Done>> = std::sync::Mutex::new(Vec::new());
pub fn run(args: &[String]) -> Result<(), String> {
    let config: Config = serde_json::from_slice(&fs::read(&args[2]).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    config.validate()?;
    let path = Path::new(&args[3]);
    if args[1] == "init" {
        if path.exists() {
            return Err("journal already exists".into());
        }
        // the box's own key, made here the first time: a journal never
        // stands without the key that signed its reports
        let key_file = Path::new(&args[4]);
        if !key_file.exists() {
            let mut seed = [0u8; 32];
            fs::File::open("/dev/urandom")
                .and_then(|mut f| f.read_exact(&mut seed))
                .map_err(|e| e.to_string())?;
            let tmp = key_file.with_extension("new");
            {
                use std::os::unix::fs::OpenOptionsExt;
                let mut out = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&tmp)
                    .map_err(|e| e.to_string())?;
                out.write_all(hex::encode(seed).as_bytes()).map_err(|e| e.to_string())?;
                out.sync_all().map_err(|e| e.to_string())?;
            }
            fs::rename(&tmp, key_file).map_err(|e| e.to_string())?;
        }
        return v2::save(path, &config.initialize()?);
    }
    if args[1] != "run" {
        return Err("unknown command".into());
    }
    let seed = commonty_control_worker::authority::key(
        fs::read_to_string(&args[4])
            .map_err(|e| e.to_string())?
            .trim(),
    )?;
    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
    for e in commonty_control_agent::doors::resume(&path.with_file_name(commonty_control_agent::doors::KEYS), &mut systemctl) {
        eprintln!("sites' tunnel: {e}");
    }
    // the fleet services the boxes placed here, started and stopped as
    // storage says, whatever the controller's link is doing
    if !config.copies_file.is_empty() {
        let (contracts, file) = (config.contracts.clone(), config.copies_file.clone());
        std::thread::spawn(move || {
            let mut applied: std::collections::BTreeMap<String, bool> = Default::default();
            loop {
                let text = fs::read(&file).unwrap_or_default();
                if let Some(want) = super::now().ok().and_then(|t| v2::copies_wanted(&contracts, &text, t)) {
                    for (adapter, running) in want {
                        let k = format!("{adapter:?}");
                        if applied.get(&k) == Some(&running) {
                            continue;
                        }
                        match Installed.service(adapter, running) {
                            Ok(()) => {
                                eprintln!("copies: {k} {}", if running { "started" } else { "stopped" });
                                applied.insert(k, running);
                            }
                            Err(e) => eprintln!("copies: {k}: {e}"),
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(15));
            }
        });
    }
    let mut backoff = 1_u64;
    loop {
        let mut journal: Journal = serde_json::from_slice(&fs::read(path).map_err(|e| {
            format!("durable journal unavailable; authenticated recovery required: {e}")
        })?)
        .map_err(|e| e.to_string())?;
        // a new release's configuration is taken here, from the running
        // system itself, before anything reaches the controller: otherwise a
        // refresh that fails (the controller away, a release fetched but not
        // booted yet) leaves every plan refused as for changed pins.
        // migrate refuses any change of fleet, box, epoch, controller or
        // release keys, and any service it cannot carry over.
        v2::migrate_if_changed(&config, &mut journal)?;
        v2::save(path, &journal)?;
        // a controller away never stops what this box was already given:
        // the last plan is applied whatever the refresh says
        if let Err(error) = super::enrollment::refresh(&config, &mut journal, path, &key) {
            eprintln!("box registration refresh: {error}");
        }
        v2::save(path, &journal)?;
        applied(v2::apply(&config, &mut journal, &mut Installed));
        v2::save(path, &journal)?;
        if let Err(e) = connect(&config, &mut journal, path, &key) {
            eprintln!("control reconnect: {e}")
        }
        // Stable per-box jitter prevents a fleet-wide reconnect surge. Existing
        // processes run independently of this loop and this network connection.
        let jitter = (config
            .box_id
            .wrapping_mul(17)
            .wrapping_add(journal.sequence))
            % 11;
        std::thread::sleep(Duration::from_secs(backoff + jitter));
        backoff = backoff.saturating_mul(2).min(60);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // a controller hinting after every ask (2026-12-12): the box asks at
    // most once a minute, and on its own at its usual pace
    #[test]
    fn hints_are_taken_at_most_once_a_minute() {
        // asked at start
        let mut last = 0;
        let mut asks = 0;
        for now in 1_000..1_000 + 600 {
            // hinted every second
            if hint_due(now, last, true, 3600, HINT_GAP) {
                asks += 1;
                last = now;
            }
        }
        assert_eq!(asks, 10, "ten minutes, ten asks");
        assert!(!hint_due(1_100, 1_000, false, 3600, HINT_GAP), "no hint: the hour");
        assert!(hint_due(4_600, 1_000, false, 3600, HINT_GAP));
        assert!(!hint_due(1_000 + 119, 1_000, true, 3600, 120), "a longer gap after failures");
    }
    // the brake (worker glue.rs): slow mode reports four times less often
    // and takes jobs only on a hint or while some run, until it ends
    #[test]
    fn slow_mode_reports_less_and_takes_jobs_only_on_a_hint() {
        assert_eq!(report_every(100, 0), REPORT_SECONDS);
        assert_eq!(report_every(100, 200), 4 * REPORT_SECONDS);
        assert_eq!(report_every(200, 200), REPORT_SECONDS);
        // half an hour on: taken normally, not in slow mode
        assert!(jobs_now(false, false, 5000, 3000, 10, 0));
        assert!(!jobs_now(false, false, 5000, 3000, 10, 9000));
        assert!(jobs_now(true, false, 5000, 3000, 10, 9000));
        assert!(jobs_now(false, true, 5000, 3000, 10, 9000));
        assert!(jobs_now(false, false, 9000, 3000, 10, 9000));
    }
}
