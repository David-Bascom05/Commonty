//! The box's side of carried jobs, each tick of the agent's connection
//! (docs/design/ci.md, Carrying a private job, Carrying a public job): the
//! box's CI key published, notices taken, jobs started from the store and
//! polled, and their reports sent. Only a box added to an account takes
//! private jobs; any box the controller places work on takes public ones.
use commonty_control_agent::{feed, private, private::Executor as _, v2::{Config, Journal}};
use commonty_control_worker::jobs::{JobNotice, JobReport, PublicNotice};
use ed25519_dalek::{Signer, SigningKey};
use std::{path::Path, sync::Arc};

const EXECUTOR: &str = "/run/current-system/sw/bin/commonty-ci-executor";

/// `commonty-git-box bundle`, named by the unit (os/services/control)
struct GitBox(String, String);
impl private::Bundler for GitBox {
    fn bundle(&mut self, space: &str, repo: &str, commit: &str, out: &Path) -> Result<(), String> {
        let o = std::process::Command::new(&self.0)
            .arg("bundle")
            .args([self.1.as_str(), space, repo, commit])
            .arg(out)
            .output()
            .map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&o.stderr).trim().chars().take(400).collect())
        }
    }
}

/// The images this box made ready (`images.json` beside its target key):
/// SHA-256 to name. Only those whose name is a SHA-256 count
fn ready_images(exec: &mut impl private::Executor) -> std::collections::BTreeMap<String, Ready> {
    // only images whose guest speaks this host's protocol run here
    let Ok(protocol) = exec.call("guest-protocol", b"") else { return Default::default() };
    let read: std::collections::BTreeMap<String, serde_json::Value> =
        std::fs::read(Path::new(super::enrollment::CI_INSTALLED).join("images.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
    read.into_iter()
        .filter(|(h, v)| {
            h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) && v["guest_protocol"] == protocol
        })
        .map(|(h, v)| {
            let r = Ready { name: v["name"].as_str().unwrap_or_default().to_string(), previous: v["previous"] == true };
            (h, r)
        })
        .collect()
}

/// A ready image: its name, and whether a newer one answers for the name now
struct Ready {
    name: String,
    previous: bool,
}

fn store(config: &Config, space: &str) -> Result<commonty_storage::boxes::Scoped, String> {
    let space: [u8; 32] = hex::decode(space).ok().and_then(|v| v.try_into().ok()).ok_or("space encoding")?;
    let dir = commonty_storage::boxes::DirStore::open(Path::new(&config.storage_dir)).map_err(|e| e.to_string())?;
    Ok(commonty_storage::boxes::Scoped::new(Arc::new(dir), &space))
}

/// Results written here are the storage service's to serve: owned by its user
fn hand_to_storage(config: &Config) {
    let _ = std::process::Command::new("chown")
        .args(["-R", "--from=root:root", "commonty-storage:commonty-storage", &config.storage_dir])
        .status();
}

fn soft(r: Result<(), String>) {
    if let Err(e) = r {
        eprintln!("public job report: {e}");
    }
}

/// The report sent, then the job's space told on the box's feed: the
/// submitter's devices look at once (docs/design/feed.md)
fn told(config: &Config, key: &SigningKey, space: &str, r: &JobReport) -> Result<(), String> {
    let sent = report(config, key, r);
    if let Some(name) = feed::ci_name(space, &r.job, &r.state) {
        feed::tell(Path::new(feed::SOCKET), &name);
    }
    sent
}

fn report(config: &Config, key: &SigningKey, r: &JobReport) -> Result<(), String> {
    super::enrollment::call(config, "job-report", serde_json::to_string(r).map_err(|e| e.to_string())?, key).map(|_| ())
}

/// Whether jobs run here now (their progress is reported each round)
pub fn running(journal_path: &Path) -> bool {
    ["private-jobs.json", "public-jobs.json"].iter().any(|f| {
        std::fs::read(journal_path.with_file_name(f))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<serde_json::Value>>(&b).ok())
            .is_some_and(|v| !v.is_empty())
    })
}

/// Held while running jobs' logs are put in their senders' spaces, and while
/// those of jobs that ended are taken out: none is put back after it
static FOLLOWING: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Whether a thread follows the jobs running now
static FOLLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const FOLLOW_EVERY: std::time::Duration = std::time::Duration::from_secs(3);

/// Each running job's assignment and its sender's space; an error when a list
/// of them cannot be read
fn assignments(journal_path: &Path) -> Result<Vec<(commonty_control_worker::protocol::JobAssignment, String)>, String> {
    fn list<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Vec<T>, String> {
        let kept = commonty_storage::kept::read(path).map_err(|e| e.to_string())?;
        kept.map_or(Ok(vec![]), |b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    }
    let private: Vec<private::Running> = list(&journal_path.with_file_name("private-jobs.json"))?;
    let public: Vec<private::PublicRunning> = list(&journal_path.with_file_name("public-jobs.json"))?;
    Ok(private.into_iter().map(|r| (r.assignment, r.notice.space)).chain(public.into_iter().map(|r| (r.assignment, r.notice.space))).collect())
}

/// The same; of a list that cannot be read, none is followed or taken away
fn followed(journal_path: &Path) -> Vec<(commonty_control_worker::protocol::JobAssignment, String)> {
    assignments(journal_path).unwrap_or_else(|e| {
        eprintln!("the running jobs not read: {e}");
        vec![]
    })
}

/// While jobs run here, the end of each one's log is put where its sender
/// reads it, sealed as the guest sent it: on a thread of its own, as the
/// agent's own rounds are minutes apart
pub fn follow(config: &Config, journal_path: &Path) {
    use std::sync::atomic::Ordering::SeqCst;
    if config.storage_dir.is_empty() || !running(journal_path) || FOLLOWED.swap(true, SeqCst) {
        return;
    }
    let (config, journal_path) = (config.clone(), journal_path.to_path_buf());
    std::thread::spawn(move || {
        let mut exec = super::Installed(EXECUTOR.into());
        let mut last = std::collections::BTreeMap::<String, String>::new();
        while running(&journal_path) {
            let held = FOLLOWING.lock().unwrap_or_else(|e| e.into_inner());
            for (a, space) in followed(&journal_path) {
                let put = store(&config, &space).and_then(|s| private::follow(&a, last.entry(a.job.clone()).or_default(), &s, &mut exec));
                match put {
                    // the storage service's to serve; root here, in folders it owns
                    Ok(true) => {
                        let parts = ["o", space.as_str(), "ci", "live", a.job.as_str()];
                        if let Err(e) = commonty_storage::nofollow::give(Path::new(&config.storage_dir), &parts) {
                            eprintln!("the log of job {} not given to storage: {e}", &a.job[..12]);
                        }
                    }
                    Ok(false) => {}
                    Err(e) => eprintln!("the log of job {} not followed: {e}", &a.job[..12]),
                }
            }
            drop(held);
            std::thread::sleep(FOLLOW_EVERY);
        }
        FOLLOWED.store(false, SeqCst);
    });
}

/// Takes out the logs so far of the jobs of `before` that run no more
fn unfollow(config: &Config, runs: &std::collections::BTreeSet<String>, before: &[(commonty_control_worker::protocol::JobAssignment, String)]) {
    let _held = FOLLOWING.lock().unwrap_or_else(|e| e.into_inner());
    for (a, space) in before.iter().filter(|(a, _)| !runs.contains(&a.job)) {
        if let Ok(s) = store(config, space) {
            private::unfollow(&a.job, &s);
        }
    }
}

/// Whether one of them ended and was not told of yet (private.rs)
pub fn ended(journal_path: &Path, told: &mut std::collections::BTreeSet<String>) -> bool {
    let running: Vec<_> = followed(journal_path).into_iter().map(|(a, _)| a).collect();
    private::ended(&running, told, &mut super::Installed(EXECUTOR.into()))
}

pub fn tick(config: &Config, journal: &Journal, journal_path: &Path, key: &SigningKey) -> Result<(), String> {
    if config.storage_dir.is_empty() || !Path::new(EXECUTOR).exists() {
        return Ok(());
    }
    // an unclaimed box (never joined, or left) takes public jobs only
    let claimed = private::claimed(journal.owner.is_some(), journal.left);
    let before = followed(journal_path);
    let running_path = journal_path.with_file_name("private-jobs.json");
    let mut running: Vec<private::Running> = std::fs::read(&running_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let public_path = journal_path.with_file_name("public-jobs.json");
    let mut public_running: Vec<private::PublicRunning> = std::fs::read(&public_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut exec = super::Installed(EXECUTOR.into());
    publish(config, journal, &journal_path.with_file_name("ci-transport.json"), key, &mut exec)?;
    let took: serde_json::Value =
        serde_json::from_str(&super::enrollment::call(config, "job-take", "\"public\"".into(), key)?).map_err(|e| e.to_string())?;
    let waiting: Vec<JobNotice> = if claimed {
        serde_json::from_value(took["private"].clone()).unwrap_or_default()
    } else {
        vec![]
    };
    let public: Vec<PublicNotice> = serde_json::from_value(took["public"].clone()).unwrap_or_default();
    // what a job may name: an image's hash, or the label of a current one
    let ready: std::collections::BTreeSet<String> = ready_images(&mut exec)
        .into_iter()
        .flat_map(|(hash, r)| if r.previous { vec![hash] } else { vec![hash, r.name] })
        .collect();
    for notice in waiting.into_iter().take(4) {
        if running.iter().any(|r| r.notice.job == notice.job) {
            continue;
        }
        // the owner's space, for its events on the feed (feed.rs), when its
        // device sealed none to this box at joining
        let kept = journal_path.with_file_name("owner-space.json");
        if let Some((owner, _)) = journal.owner.as_ref().filter(|(o, _)| feed::owner_space(&kept, Some(o)).is_none()) {
            if let Err(e) = feed::keep_owner_space(&kept, owner, &notice.space) {
                eprintln!("owner space not kept: {e}");
            }
        }
        match store(config, &notice.space).and_then(|s| private::start(&notice, &s, &mut exec, Some(&ready))) {
            Err(e) if e == private::IMAGE_NOT_READY => continue,
            Ok(mut r) => {
                told(config, key, &notice.space, &JobReport { job: notice.job.clone(), state: "running".into(), outputs: vec![], at: 0, ran_seconds: None })?;
                r.started = super::now()?;
                running.push(r);
            }
            Err(e) => {
                eprintln!("private job {}: {e}", &notice.job[..12]);
                told(config, key, &notice.space, &JobReport { job: notice.job.clone(), state: "failed".into(), outputs: vec![], at: 0, ran_seconds: None })?;
            }
        }
    }
    let me = hex::encode(key.verifying_key().to_bytes());
    let mut bundler = GitBox(
        std::env::var("COMMONTY_GIT_BOX").unwrap_or_else(|_| "/run/current-system/sw/bin/commonty-git-box".into()),
        config.storage_dir.clone(),
    );
    let work = journal_path.with_file_name("ci-bundles");
    for notice in public.into_iter().filter(|n| n.box_key == me).take(4) {
        if public_running.iter().any(|r| r.notice.job == notice.job) {
            continue;
        }
        let now = super::now()?;
        match store(config, &notice.space)
            .and_then(|s| private::start_public(&notice, &s, &mut exec, &mut bundler, &work, Some(&ready), now))
        {
            Err(e) if e == private::IMAGE_NOT_READY => continue,
            Ok(r) => {
                soft(told(config, key, &notice.space, &JobReport { job: notice.job.clone(), state: "running".into(), outputs: vec![], at: 0, ran_seconds: None }));
                public_running.push(r);
            }
            Err(e) => {
                eprintln!("public job {}: {e}", &notice.job[..12]);
                soft(told(config, key, &notice.space, &JobReport { job: notice.job.clone(), state: "failed".into(), outputs: vec![], at: 0, ran_seconds: None }));
            }
        }
    }
    // jobs their owner stopped: ended at once, their results not wanted
    let stop: std::collections::BTreeSet<String> = if claimed { serde_json::from_value(took["stop"].clone()).unwrap_or_default() } else { Default::default() };
    let mut still = Vec::new();
    for mut job in running {
        if stop.contains(&job.notice.job) {
            match private::stop(&job.assignment, &mut exec) {
                Ok(()) => soft(told(config, key, &job.notice.space, &JobReport { job: job.notice.job.clone(), state: "failed".into(), outputs: vec![], at: 0, ran_seconds: None })),
                Err(e) => {
                    eprintln!("private job {}: {e}", &job.notice.job[..12]);
                    still.push(job);
                }
            }
            continue;
        }
        let now = super::now()?;
        match store(config, &job.notice.space).and_then(|s| match private::poll(&job, &s, &mut exec)? {
            Some(r) => private::checked(&job, r, &s, key, now).map(Some),
            None => Ok(None),
        }) {
            Ok(Some(r)) => {
                hand_to_storage(config);
                told(config, key, &job.notice.space, &r)?;
            }
            Ok(None) => {
                if let Some(r) = private::failing(&job.assignment, &job.notice.job, &mut job.failing, &mut exec) {
                    soft(told(config, key, &job.notice.space, &r));
                }
                still.push(job)
            }
            Err(e) => {
                eprintln!("private job {}: {e}", &job.notice.job[..12]);
                still.push(job);
            }
        }
    }
    commonty_control_agent::save_value(&running_path, &still)?;
    let mut runs: std::collections::BTreeSet<String> = still.into_iter().map(|r| r.assignment.job).collect();
    let mut still = Vec::new();
    for mut job in public_running {
        let now = super::now()?;
        match store(config, &job.notice.space).and_then(|s| private::poll_public(&job, &s, &mut exec, key, now)) {
            Ok(Some(r)) => {
                hand_to_storage(config);
                // a job placed elsewhere since is refused: it goes either way
                soft(told(config, key, &job.notice.space, &r));
            }
            Ok(None) => {
                if let Some(r) = private::failing(&job.assignment, &job.notice.job, &mut job.failing, &mut exec) {
                    soft(told(config, key, &job.notice.space, &r));
                }
                still.push(job)
            }
            Err(e) => {
                eprintln!("public job {}: {e}", &job.notice.job[..12]);
                still.push(job);
            }
        }
    }
    commonty_control_agent::save_value(&public_path, &still)?;
    runs.extend(still.into_iter().map(|r| r.assignment.job));
    unfollow(config, &runs, &before);
    Ok(())
}

/// The box's CI transport record, signed with the box's key, for its owner's
/// app to seal jobs to (with the CI images it has)
/// Sent again only when it changes, or every ten minutes (the controller
/// keeps the last)
fn publish(config: &Config, journal: &Journal, sent: &Path, key: &SigningKey, exec: &mut impl private::Executor) -> Result<(), String> {
    let info = exec.call("transport-info", b"")?;
    let release = journal
        .releases
        .admitted
        .get(&config.box_name)
        .map(|r| r.release.clone())
        .ok_or("no release of this box yet")?;
    let mut t = commonty_control_jobs::TransportInfo {
        fleet: config.fleet.clone(),
        box_key: hex::encode(key.verifying_key().to_bytes()),
        box_epoch: config.box_epoch,
        release,
        encryption_key: info["encryption_key"].as_str().ok_or("no CI key")?.into(),
        protocol: info["protocol"].as_u64().unwrap_or(1) as u32,
        signature: String::new(),
    };
    t.signature = hex::encode(key.sign(&t.bytes()?).to_bytes());
    // the images ready here, by name (the app picks one by the job's runs-on)
    let named: std::collections::BTreeMap<String, String> =
        ready_images(exec).into_iter().filter(|(_, r)| !r.previous).map(|(hash, r)| (r.name, hash)).collect();
    let mut images: Vec<String> = named.values().cloned().collect();
    images.extend(config.capabilities.iter().filter_map(|c| c.strip_prefix("ci-image:").map(str::to_string)));
    images.sort();
    images.dedup();
    // "limits": the most one job may ask of this box (absent: an older release)
    let payload = serde_json::json!({ "info": t, "images": images, "named": named, "limits": info.get("limits"), "capacity": info.get("capacity") }).to_string();
    let now = super::now()?;
    let last: Option<(String, u64)> = std::fs::read(sent).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some((was, at)) = last {
        if was == payload && now < at.saturating_add(600) {
            return Ok(());
        }
    }
    super::enrollment::call(config, "ci-transport", payload.clone(), key)?;
    commonty_control_agent::save_value(sent, &(payload, now))
}

/// One public job without the plan's connection (tests and recovery, as
/// private-run is): the box's CI record published under `release`, the
/// first public notice for this box taken, run, and reported; the report
/// printed
pub fn public_run(config: &Config, key: &SigningKey, release: &str) -> Result<JobReport, String> {
    let mut exec = super::Installed(std::env::var("COMMONTY_CI_EXECUTOR").unwrap_or_else(|_| EXECUTOR.into()));
    eprintln!("public-run: the box's CI key");
    let info = exec.call("transport-info", b"")?;
    eprintln!("public-run: publishing it");
    let mut t = commonty_control_jobs::TransportInfo {
        fleet: config.fleet.clone(),
        box_key: hex::encode(key.verifying_key().to_bytes()),
        box_epoch: config.box_epoch,
        release: release.into(),
        encryption_key: info["encryption_key"].as_str().ok_or("no CI key")?.into(),
        protocol: info["protocol"].as_u64().unwrap_or(1) as u32,
        signature: String::new(),
    };
    t.signature = hex::encode(key.sign(&t.bytes()?).to_bytes());
    super::enrollment::call(config, "ci-transport", serde_json::json!({ "info": t, "images": [], "named": {} }).to_string(), key)?;
    let me = hex::encode(key.verifying_key().to_bytes());
    let mut bundler = GitBox(
        std::env::var("COMMONTY_GIT_BOX").unwrap_or_else(|_| "/run/current-system/sw/bin/commonty-git-box".into()),
        config.storage_dir.clone(),
    );
    let work = std::env::temp_dir().join("commonty-ci-bundles");
    for _ in 0..120 {
        let took: serde_json::Value =
            serde_json::from_str(&super::enrollment::call(config, "job-take", "\"public\"".into(), key)?).map_err(|e| e.to_string())?;
        let public: Vec<PublicNotice> = serde_json::from_value(took["public"].clone()).unwrap_or_default();
        let Some(notice) = public.into_iter().find(|n| n.box_key == me) else {
            std::thread::sleep(std::time::Duration::from_secs(5));
            continue;
        };
        eprintln!("public-run: notice for {}", &notice.job[..12]);
        let s = store(config, &notice.space)?;
        let running = private::start_public(&notice, &s, &mut exec, &mut bundler, &work, None, super::now()?)?;
        report(config, key, &JobReport { job: notice.job.clone(), state: "running".into(), outputs: vec![], at: 0, ran_seconds: None })?;
        for _ in 0..720 {
            if let Some(r) = private::poll_public(&running, &s, &mut exec, key, super::now()?)? {
                report(config, key, &r)?;
                return Ok(r);
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
        return Err("the job did not end within an hour".into());
    }
    Err("no public job came within ten minutes".into())
}
