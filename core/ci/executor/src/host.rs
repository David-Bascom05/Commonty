//! Linux installed execution host. Lifecycle is owned by the per-attempt unit,
//! independent of the controller connection or agent service's lifetime.
use crate::{
    adapter::{self, Config},
    atomic_write, guest, AttemptStore, AuthorizedInput, State,
};
use commonty_control_worker::protocol::{reference, JobAssignment};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;

pub use commonty_ci_client::transport::{Material, Stage};

struct Machine(Arc<Mutex<Child>>);
impl Machine {
    fn new(child: Child) -> Self {
        Self(Arc::new(Mutex::new(child)))
    }
    fn exited(&self) -> Result<bool, String> {
        let mut child = self.0.lock().map_err(|_| "machine lock poisoned")?;
        Ok(child.try_wait().map_err(|e| e.to_string())?.is_some())
    }
}
impl Drop for Machine {
    fn drop(&mut self) {
        if let Ok(mut child) = self.0.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// passt's own words are in the attempt unit's log, beside this
const NETWORK_ENDED: &str = "the job's network (passt) ended before the guest started; see the attempt unit's log";

/// The guest's connection for its result on Cloud Hypervisor. passt makes its
/// socket before it sandboxes itself, and the VM only retries a socket
/// nothing listens on: a passt that ended is said at once, not as a guest
/// that never came
fn result_stream(
    listener: &std::os::unix::net::UnixListener,
    machine: &Machine,
    network: Option<&Machine>,
    deadline: Instant,
) -> Result<UnixStream, String> {
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).map_err(|e| e.to_string())?;
                return Ok(stream);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => break,
        }
        if network.is_some_and(|n| n.exited().unwrap_or(true)) {
            return Err(NETWORK_ENDED.into());
        }
        if Instant::now() >= deadline || machine.exited()? {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err("guest did not start its result channel".into())
}

/// Over its cap: the overlay is larger than its share, or the dataset it is
/// on (its quota the job's scratch) is all but full
fn over_cap(disk: &Path, cap: u64) -> std::io::Result<bool> {
    let room = disk.parent().map_or(Ok(u64::MAX), |p| rustix::fs::statvfs(p).map(|s| s.f_bavail * s.f_frsize))?;
    Ok(crate::disks::written(disk)? > cap || room < 64 << 20)
}

/// A job's disk is a thin overlay on the shared image, on a dataset whose
/// quota is the job's scratch (disks.rs): that is the hard cap. This watch
/// stops the VM once the overlay's real size passes the disk's share of it,
/// or its size cannot be read, so the attempt ends saying why.
struct Watch {
    disk: PathBuf,
    over: Arc<AtomicBool>,
    unreadable: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Watch {
    fn start(disk: PathBuf, cap: u64, machine: &Machine) -> Self {
        let watched = disk.clone();
        let over = Arc::new(AtomicBool::new(false));
        let unreadable = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let child = Arc::clone(&machine.0);
        let thread = {
            let (over, unreadable, done) = (Arc::clone(&over), Arc::clone(&unreadable), Arc::clone(&done));
            std::thread::spawn(move || {
                while !done.load(Ordering::SeqCst) {
                    let stop = match over_cap(&disk, cap) {
                        Ok(over) => over,
                        Err(_) => {
                            unreadable.store(true, Ordering::SeqCst);
                            true
                        }
                    };
                    if stop {
                        over.store(true, Ordering::SeqCst);
                        if let Ok(mut child) = child.lock() {
                            let _ = child.kill();
                        }
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            })
        };
        Self { disk: watched, over, unreadable, done, thread: Some(thread) }
    }
    /// The job's error, or why it was stopped instead. ZFS counts a file's
    /// blocks only once its transaction group is written (5 s at most), so a
    /// job that met its quota between two looks is looked at again, briefly.
    fn reason<T>(&self, result: Result<T, String>, cap: u64) -> Result<T, String> {
        if result.is_err() && !self.over.load(Ordering::SeqCst) {
            let until = Instant::now() + Duration::from_secs(7);
            while Instant::now() < until {
                if over_cap(&self.disk, cap).unwrap_or(true) {
                    self.over.store(true, Ordering::SeqCst);
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        if self.unreadable.load(Ordering::SeqCst) {
            return Err("stopped: the job's disk could not be measured".into());
        }
        if self.over.load(Ordering::SeqCst) {
            return Err(format!("stopped: the job wrote more than its scratch allows ({} MiB)", cap >> 20));
        }
        result
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What a guest last sent of its log, if not written yet, and whether its
/// attempt is over
type Newest = (Option<Vec<u8>>, bool);

/// Writes what a guest last sent of its log, at most once in `every` however
/// often it sends: the newest waits its turn, those before it go unwritten.
/// Dropped, it writes no more
struct LiveLog {
    newest: Arc<(Mutex<Newest>, Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl LiveLog {
    const EVERY: Duration = Duration::from_secs(2);

    fn start(every: Duration, mut write: impl FnMut(&[u8]) + Send + 'static) -> Self {
        let newest = Arc::new((Mutex::new(Newest::default()), Condvar::new()));
        let shared = Arc::clone(&newest);
        let thread = std::thread::spawn(move || {
            let (held, told) = &*shared;
            let mut now = held.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                now = told.wait_while(now, |(sealed, over)| sealed.is_none() && !*over).unwrap_or_else(|e| e.into_inner());
                let (Some(sealed), false) = (now.0.take(), now.1) else { return };
                drop(now);
                write(&sealed);
                now = held.lock().unwrap_or_else(|e| e.into_inner());
                now = told.wait_timeout_while(now, every, |(_, over)| !*over).unwrap_or_else(|e| e.into_inner()).0;
            }
        });
        Self { newest, thread: Some(thread) }
    }

    fn say(&self, sealed: &[u8]) {
        self.newest.0.lock().unwrap_or_else(|e| e.into_inner()).0 = Some(sealed.to_vec());
        self.newest.1.notify_all();
    }
}
impl Drop for LiveLog {
    fn drop(&mut self) {
        self.newest.0.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
        self.newest.1.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Ephemeral {
    paths: Vec<PathBuf>,
}
impl Drop for Ephemeral {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = fs::remove_file(path);
        }
    }
}

struct DeadlineStream {
    stream: UnixStream,
    deadline: Instant,
}
impl Read for DeadlineStream {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        let left = self
            .deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::TimedOut, "CI deadline elapsed")
            })?;
        self.stream
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        self.stream.read(bytes)
    }
}

pub fn now() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|t| t.as_secs())
        .map_err(|e| e.to_string())
}

pub fn run(config: &Config, id: &str, credentials: &Path, runtime: &Path) -> Result<(), String> {
    if !reference(id) || config.target_key != config.start_pins.target {
        return Err("invalid installed CI identity".into());
    }
    let assignment: JobAssignment = adapter::read_json(&credentials.join("assignment"))?;
    if adapter::id(&assignment) != id {
        return Err("attempt service identity mismatch".into());
    }
    let stage: Stage = adapter::read_json(&credentials.join("stage"))?;
    stage.verify_manifest(&assignment)?;
    let authorized =
        AuthorizedInput::verify(&stage.evidence, &assignment, &config.start_pins, std::fs::read_to_string(credentials.join("owner")).ok().map(|k| k.trim().to_string()), now()?)?;
    let input = authorized.input();
    // a label's current image is chosen once, here, and named in the output
    let image = config.installed.image(input)?.0.clone();
    let mut secrets = BTreeMap::new();
    let mut references = std::collections::BTreeSet::new();
    for value in &stage.secrets {
        if !input.secrets.contains(&value.reference)
            || !references.insert(value.reference.clone())
            || secrets
                .insert(value.name.clone(), value.value.clone())
                .is_some()
        {
            return Err("staged secret is absent from the signed input".into());
        }
    }
    if stage.secrets.len() != input.secrets.len() {
        return Err("protected material is incomplete".into());
    }
    let mut store = AttemptStore::open(&config.spool, &authorized)?;
    if store.journal().state != State::Prepared {
        return Ok(());
    }
    let cancelled = config.spool.join("desired").join(format!("{id}.cancelled"));
    if cancelled.exists() {
        store.cancel_prepared()?;
        return Ok(());
    }
    // a public job's source is the bundle the box made (the guest checks the
    // commit out by its hash); a private one's the sealed bytes delivered
    let git = input.git_source();
    let source = if git {
        crate::transport::bundle_path(config, id)
    } else {
        config.spool.join("inputs").join(&input.source)
    };
    let file = File::open(&source).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let source_length = if git { size } else { stage.source_length };
    if git {
        if size == 0 || size > input.requirements.scratch_bytes / 8 {
            return Err("the job's bundle is missing or too large".into());
        }
    } else if stage.source_length == 0
        || stage.source_length > size
        || size - stage.source_length >= 512
        || guest::stream_hash(file.take(stage.source_length))? != input.source
    {
        return Err("staged encrypted source is missing or corrupt".into());
    }
    let remaining = input
        .requirements
        .scratch_bytes
        .checked_sub(size.checked_mul(2).ok_or("source size overflow")?)
        .and_then(|n| n.checked_sub(128 * 1024 * 1024))
        .ok_or("source exceeds admitted scratch capacity")?;
    // what the job's disk may take on the pool; the guest sees at least
    // that much (vm.rs: a thin overlay, never smaller than its image)
    let write_cap = (remaining / 2) / (1024 * 1024) * (1024 * 1024);
    let output_capacity = remaining / 4;
    fs::create_dir_all(runtime).map_err(|e| e.to_string())?;
    // the attempt's own dataset, admitted and made before it started
    // (disks.rs, ExecStartPre)
    let disks = config.disks.as_deref().ok_or("this box gives CI no disk directory")?;
    let attempt_data = disks.join(id);
    if crate::disks::promise(disks, id) != Some(input.requirements.scratch_bytes) {
        return Err("the attempt has no disk space made for it".into());
    }
    let disk = attempt_data.join("guest.qcow2");
    let source_disk = attempt_data.join("source.raw");
    let key = runtime.join("disk.key");
    let request_file = runtime.join("request.json");
    let socket = runtime.join("result.sock");
    // Cloud Hypervisor's: the request's disk (in memory, as fw_cfg's file),
    // the vsock socket, where the guest's result connection arrives, and
    // passt's socket
    let request_disk = runtime.join("request.disk");
    let vsock = runtime.join("vsock.sock");
    let result_listener = runtime.join(format!("vsock.sock_{}", crate::vm::RESULT_PORT));
    let net = runtime.join("net.sock");
    let _cleanup = Ephemeral {
        paths: vec![
            key.clone(),
            request_file.clone(),
            socket.clone(),
            disk.clone(),
            source_disk.clone(),
            attempt_data.join("cache.qcow2"),
            request_disk.clone(),
            vsock.clone(),
            result_listener.clone(),
            net.clone(),
        ],
    };
    let mut random = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(&mut *random).map_err(|e| e.to_string())?;
    let passphrase = Zeroizing::new(hex::encode(random.as_slice()));
    atomic_write(&key, passphrase.as_bytes())?;
    let request = guest::Request {
        signed_input: stage.evidence.input.clone(),
        assignment: assignment.clone(),
        input_digest: store.journal().input_digest.clone(),
        source_length,
        source_key: stage.source_key,
        output_key: stage.output_key,
        secrets,
        image,
    };
    let bytes = Zeroizing::new(serde_json::to_vec(&request).map_err(|e| e.to_string())?);
    atomic_write(&request_file, &bytes)?;
    let windows = config.installed.chosen(input, &request.image)?.os == commonty_ci_client::Os::Windows;
    // the engine is chosen before anything is made for the attempt: a job
    // whose image boots on no engine this box runs is refused here
    config.installed.engine(input, &request.image)?;
    // Only ciphertext is copied to persistent scratch. Padding belongs to the
    // virtual block device; the authenticated blob reader uses its exact size.
    // A Windows guest finds its disks by a first sector naming each.
    if windows {
        let mut out = File::create(&source_disk).map_err(|e| e.to_string())?;
        out.write_all(&sector(crate::vm::WINDOWS_SOURCE, source_length)).map_err(|e| e.to_string())?;
        std::io::copy(&mut File::open(&source).map_err(|e| e.to_string())?, &mut out).map_err(|e| e.to_string())?;
        out.set_len(whole_mib(crate::vm::SECTOR + size)).map_err(|e| e.to_string())?;
    } else {
        fs::copy(&source, &source_disk).map_err(|e| e.to_string())?;
        File::options()
            .write(true)
            .open(&source_disk)
            .and_then(|f| f.set_len(size.div_ceil(512) * 512))
            .map_err(|e| e.to_string())?;
    }
    let status = config
        .installed
        .create_disk(input, &request.image, &disk, &key, write_cap)?
        .stdout(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("encrypted guest disk creation failed".into());
    }
    // the owner's cache for this repository, a thin overlay of its own; a
    // job without one builds cold, so a failure here does not fail it
    let cache = match (&input.cache, &config.caches, windows) {
        (Some(wanted), Some(cfg), false) => {
            let store = crate::cache::Store { dir: &cfg.dir, qemu_img: &config.installed.qemu_img, most: cfg.gib << 30 };
            let image = config.installed.chosen(input, &request.image)?.name.clone().unwrap_or_else(|| request.image.clone());
            // a disk a job of a workflow, so jobs running side by side do not
            // replace each other's; a matrix's legs share their job's
            let key = crate::cache::Store::job_key(&crate::cache::Store::key("", &wanted.repo, &image), &input.workflow, &input.job);
            let at = attempt_data.join("cache.qcow2");
            match store.overlay(&key, &at, cfg.gib << 30) {
                Ok(base) => Some((store, key, at, base, wanted.write)),
                Err(e) => {
                    eprintln!("commonty-ci: no cache for attempt {id}: {e}");
                    None
                }
            }
        }
        _ => None,
    };
    let attached = cache.as_ref().map(|(_, _, at, base, _)| (at.as_path(), base.path()));
    // Preparation may take longer than a grant's freshness window. Never turn
    // a once-valid staged grant into authority for a delayed first execution.
    let authorized =
        AuthorizedInput::verify(&stage.evidence, &assignment, &config.start_pins, std::fs::read_to_string(credentials.join("owner")).ok().map(|k| k.trim().to_string()), now()?)?;
    if cancelled.exists() {
        store.cancel_prepared()?;
        return Ok(());
    }
    store.start(&authorized, &request.image, now()?)?;
    if windows {
        eprintln!("commonty-ci: attempt {id} runs on qemu");
        let result = run_windows(
            config,
            &authorized,
            &request.image,
            &bytes,
            &disk,
            &key,
            &source_disk,
            runtime,
            &attempt_data,
            id,
            output_capacity,
            write_cap,
        )
        .and_then(|output| store.candidate(output, &authorized));
        if result.is_err() {
            store.lost()?;
        }
        return result;
    }
    let engine = config.installed.engine(authorized.input(), &request.image)?;
    // which engine ran it, in the attempt unit's log
    eprintln!("commonty-ci: attempt {id} runs on {}", engine.label());
    let result = (|| {
        let deadline = Instant::now() + Duration::from_secs(authorized.input().timeout_seconds);
        // the guest's network on Cloud Hypervisor (passt), gone with the VM
        let mut network = None;
        let (machine, stream) = if engine == commonty_vmm::Engine::CloudHypervisor {
            let mut padded = Zeroizing::new(sector(crate::vm::WINDOWS_REQUEST, bytes.len() as u64).to_vec());
            padded.extend_from_slice(&bytes);
            let whole = whole_mib(padded.len() as u64) as usize;
            padded.resize(whole, 0);
            atomic_write(&request_disk, &padded)?;
            // the guest's connection to vsock port RESULT_PORT arrives here
            let listener = std::os::unix::net::UnixListener::bind(&result_listener).map_err(|e| e.to_string())?;
            listener.set_nonblocking(true).map_err(|e| e.to_string())?;
            let launch = config.installed.launch_ch(
                authorized.input(),
                &request.image,
                &disk,
                &request_disk,
                &source_disk,
                &vsock,
                &net,
                attached,
            )?;
            if let Some((mut passt, socket)) = launch.passt {
                let started = Machine::new(passt.stdout(Stdio::null()).spawn().map_err(|e| e.to_string())?);
                while !socket.exists() {
                    if started.exited()? || Instant::now() > deadline {
                        return Err(NETWORK_ENDED.into());
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                network = Some(started);
            }
            let mut vm = launch.vm;
            let machine = Machine::new(vm.stdout(Stdio::null()).spawn().map_err(|e| e.to_string())?);
            let watch = Watch::start(disk.clone(), write_cap, &machine);
            let stream = match result_stream(&listener, &machine, network.as_ref(), deadline) {
                Ok(stream) => stream,
                Err(why) => return watch.reason(Err(why), write_cap),
            };
            (machine, (stream, watch))
        } else {
            let mut command = config
                    .installed
                    .launch(
                        authorized.input(),
                        &request.image,
                        &disk,
                        &key,
                        &request_file,
                        &source_disk,
                        &socket,
                    )?;
            if let Some((at, _)) = attached {
                crate::vm::attach_cache(&mut command, at)?;
            }
            let machine = Machine::new(command.stdout(Stdio::null()).spawn().map_err(|e| e.to_string())?);
            let watch = Watch::start(disk.clone(), write_cap, &machine);
            let stream = loop {
                match UnixStream::connect(&socket) {
                    Ok(stream) => break stream,
                    Err(_)
                        if Instant::now() < deadline && !machine.exited()? =>
                    {
                        std::thread::sleep(Duration::from_millis(50))
                    }
                    Err(_) => return watch.reason(Err("guest did not start its result channel".into()), write_cap),
                }
            };
            (machine, (stream, watch))
        };
        let (stream, watch) = stream;
        let (live, partial) = (adapter::live_log(config, id), adapter::live_partial(config, id));
        // whole or not at all, for the agent reading it meanwhile
        let log = LiveLog::start(LiveLog::EVERY, move |sealed| {
            let _ = fs::write(&partial, sealed).and_then(|_| fs::rename(&partial, &live));
        });
        let output = watch.reason(
            guest::receive_telling(
                DeadlineStream { stream, deadline },
                &config.spool.join("outputs").join(id),
                output_capacity,
                &mut |ahead| {
                    match ahead {
                        guest::Ahead::Failing => {
                            let _ = fs::write(adapter::failing_mark(config, id), b"");
                        }
                        guest::Ahead::Live(sealed) => log.say(sealed),
                    }
                },
            ),
            write_cap,
        )?;
        // Terminate the whole VM before releasing disk keys or reporting final
        // output. Guest background processes cannot outlive the attempt.
        drop(machine);
        drop(network);
        // only a run that may write, and passed, leaves its disk behind
        if let Some((caches, key, at, _, true)) = &cache {
            if output.verdict == commonty_ci_client::Verdict::Verified {
                if let Err(e) = caches.keep(key, at) {
                    eprintln!("commonty-ci: the cache was not kept: {e}");
                }
            }
        }
        store.candidate(output, &authorized)
    })();
    adapter::drop_live(config, id);
    if result.is_err() {
        store.lost()?;
    }
    result
}

/// A Windows guest's disks are whole MiB: QEMU's IDE disk crashed on an odd
/// number of sectors, and Windows lists no disk of a few sectors
fn whole_mib(bytes: u64) -> u64 {
    bytes.div_ceil(1 << 20).max(1) << 20
}

/// The first sector of a disk given to a Windows guest: what it is, and the
/// length of what follows
fn sector(kind: &[u8; 8], length: u64) -> [u8; 512] {
    let mut head = [0u8; 512];
    head[..8].copy_from_slice(kind);
    head[8..16].copy_from_slice(&length.to_le_bytes());
    head
}

/// A Windows job: the request on a disk in the runtime directory (memory,
/// like the fw_cfg file of a Linux guest), the TPM's state there too, a copy
/// of the firmware's variables, and the result read from the output disk
/// once the guest has powered off
#[allow(clippy::too_many_arguments)]
fn run_windows(
    config: &Config,
    authorized: &AuthorizedInput,
    image: &str,
    request: &[u8],
    disk: &Path,
    key: &Path,
    source_disk: &Path,
    runtime: &Path,
    attempt_data: &Path,
    id: &str,
    output_capacity: u64,
    write_cap: u64,
) -> Result<commonty_ci_client::Output, String> {
    let firmware = config.installed.windows.as_ref().ok_or("this box runs no Windows guests")?;
    let request_disk = runtime.join("request.disk");
    let vars = runtime.join("vars.fd");
    let tpm_dir = runtime.join("tpm");
    let tpm = runtime.join("tpm.sock");
    let output_disk = attempt_data.join("output.raw");
    struct Cleanup(Vec<PathBuf>, PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            for path in &self.0 {
                let _ = fs::remove_file(path);
            }
            let _ = fs::remove_dir_all(&self.1);
        }
    }
    let _cleanup = Cleanup(vec![request_disk.clone(), vars.clone(), tpm.clone(), output_disk.clone()], tpm_dir.clone());
    let mut padded = Zeroizing::new(sector(crate::vm::WINDOWS_REQUEST, request.len() as u64).to_vec());
    padded.extend_from_slice(request);
    let whole = whole_mib(padded.len() as u64) as usize;
    padded.resize(whole, 0);
    atomic_write(&request_disk, &padded)?;
    // the store's copy is read-only; the firmware writes its variables
    fs::write(&vars, fs::read(&firmware.vars).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::create_dir_all(&tpm_dir).map_err(|e| e.to_string())?;
    let mut output = File::create(&output_disk).map_err(|e| e.to_string())?;
    output.write_all(&sector(crate::vm::WINDOWS_OUTPUT, output_capacity)).map_err(|e| e.to_string())?;
    output.set_len(whole_mib(crate::vm::SECTOR + output_capacity)).map_err(|e| e.to_string())?;
    drop(output);
    // a TPM for this job only, gone with it
    let _tpm = Machine::new(
        std::process::Command::new(&firmware.swtpm)
            .env_clear()
            .args(["socket", "--tpm2", "--tpmstate"])
            .arg(format!("dir={}", tpm_dir.display()))
            .arg("--ctrl")
            .arg(format!("type=unixio,path={}", tpm.display()))
            .args(["--flags", "startup-clear"])
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?,
    );
    let deadline = Instant::now() + Duration::from_secs(authorized.input().timeout_seconds);
    while !tpm.exists() {
        if Instant::now() > deadline {
            return Err("the job's TPM did not start".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let machine = Machine::new(
        config
            .installed
            .launch_windows(authorized.input(), image, disk, key, &request_disk, source_disk, &output_disk, &vars, &tpm)?
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?,
    );
    let watch = Watch::start(disk.to_path_buf(), write_cap, &machine);
    // the guest powers off when its output is written
    loop {
        if machine.exited()? {
            break;
        }
        if Instant::now() > deadline {
            return Err("the Windows job ran out of time".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    drop(machine);
    let result = (|| {
        let mut file = File::open(&output_disk).map_err(|e| e.to_string())?;
        file.seek(SeekFrom::Start(crate::vm::SECTOR)).map_err(|e| e.to_string())?;
        // a guest that failed says why (the executor's own message, bounded)
        let mut head = [0u8; 12];
        file.read_exact(&mut head).map_err(|e| e.to_string())?;
        if &head[..8] == b"CMTCIERR" {
            let length = (u32::from_le_bytes(head[8..].try_into().unwrap()) as usize).min(512);
            let mut message = vec![0u8; length];
            file.read_exact(&mut message).map_err(|e| e.to_string())?;
            let text: String = String::from_utf8_lossy(&message).chars().filter(|c| !c.is_control()).collect();
            return Err(format!("the Windows guest failed: {text}"));
        }
        file.seek(SeekFrom::Start(crate::vm::SECTOR)).map_err(|e| e.to_string())?;
        guest::receive(file.take(output_capacity), &config.spool.join("outputs").join(id), output_capacity)
    })();
    watch.reason(result, write_cap)
}

#[cfg(test)]
mod tests {
    // a network that died is the answer at once, though the VM still runs and
    // the job has hours left
    #[test]
    fn a_live_log_is_written_at_most_once_in_its_time_and_its_newest_always() {
        let every = Duration::from_millis(50);
        let wrote = Arc::new(Mutex::new(Vec::new()));
        let log = LiveLog::start(every, {
            let wrote = Arc::clone(&wrote);
            move |b: &[u8]| wrote.lock().unwrap().push((Instant::now(), b.to_vec()))
        });
        // a guest that sends without pause, then nothing more
        let began = Instant::now();
        let mut n = 0u64;
        while began.elapsed() < every * 6 {
            n += 1;
            log.say(&n.to_le_bytes());
        }
        let until = Instant::now() + Duration::from_secs(20);
        while wrote.lock().unwrap().last().is_none_or(|(_, b)| *b != n.to_le_bytes()) {
            assert!(Instant::now() < until, "the newest was never written");
            std::thread::sleep(Duration::from_millis(5));
        }
        {
            let wrote = wrote.lock().unwrap();
            assert!(wrote.len() > 1 && (wrote.len() as u64) < n);
            assert!(wrote.windows(2).all(|w| w[1].0 - w[0].0 >= every), "two within its time");
        }
        // over: what waits for its turn is not written after
        log.say(b"a");
        log.say(b"b");
        drop(log);
        let left = wrote.lock().unwrap().len();
        std::thread::sleep(every * 3);
        assert_eq!(wrote.lock().unwrap().len(), left);
        assert_eq!(Arc::strong_count(&wrote), 1, "its thread is gone");
    }

    #[test]
    fn a_network_that_ended_is_said_at_once() {
        use super::{result_stream, Machine, NETWORK_ENDED};
        use std::process::Command;
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let listener = std::os::unix::net::UnixListener::bind(dir.path().join("result")).unwrap();
        listener.set_nonblocking(true).unwrap();
        let vm = Machine::new(Command::new("sleep").arg("60").spawn().unwrap());
        let ended = Machine::new(Command::new("false").spawn().unwrap());
        let hour = Instant::now() + Duration::from_secs(3600);
        let start = Instant::now();
        assert_eq!(result_stream(&listener, &vm, Some(&ended), hour).unwrap_err(), NETWORK_ENDED);
        assert!(start.elapsed() < Duration::from_secs(10));
        // with its network up, or none, the guest's connection is taken
        let up = Machine::new(Command::new("sleep").arg("60").spawn().unwrap());
        let _guest = std::os::unix::net::UnixStream::connect(dir.path().join("result")).unwrap();
        assert!(result_stream(&listener, &vm, Some(&up), hour).is_ok());
    }

    use super::*;

    // a job writing past its cap: its VM is stopped and the attempt says why
    #[test]
    fn a_job_writing_past_its_cap_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let disk = dir.path().join("guest.qcow2");
        fs::write(&disk, vec![1u8; 1 << 20]).unwrap();
        let machine = Machine::new(std::process::Command::new("sleep").arg("60").spawn().unwrap());
        let watch = Watch::start(disk.clone(), 4 << 20, &machine);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!machine.exited().unwrap(), "stopped under its cap");
        fs::write(&disk, vec![1u8; 8 << 20]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !machine.exited().unwrap() {
            assert!(Instant::now() < deadline, "not stopped over its cap");
            std::thread::sleep(Duration::from_millis(20));
        }
        let error = watch.reason(Err::<(), _>("guest closed".into()), 4 << 20).unwrap_err();
        assert!(error.contains("wrote more than its scratch allows (4 MiB)"), "{error}");
    }

    // a job under its cap keeps its own result
    #[test]
    fn a_job_under_its_cap_runs() {
        let dir = tempfile::tempdir().unwrap();
        let disk = dir.path().join("guest.qcow2");
        fs::write(&disk, vec![1u8; 1 << 20]).unwrap();
        let machine = Machine::new(std::process::Command::new("sleep").arg("60").spawn().unwrap());
        let watch = Watch::start(disk, 64 << 20, &machine);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!machine.exited().unwrap());
        assert_eq!(watch.reason(Ok(7), 64 << 20), Ok(7));
    }

    // a disk that cannot be measured counts as over its cap
    #[test]
    fn an_unreadable_disk_stops_the_job() {
        let dir = tempfile::tempdir().unwrap();
        let machine = Machine::new(std::process::Command::new("sleep").arg("60").spawn().unwrap());
        let watch = Watch::start(dir.path().join("gone.qcow2"), 64 << 20, &machine);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !machine.exited().unwrap() {
            assert!(Instant::now() < deadline, "not stopped");
            std::thread::sleep(Duration::from_millis(20));
        }
        let error = watch.reason(Ok(()), 64 << 20).unwrap_err();
        assert!(error.contains("could not be measured"), "{error}");
    }

    // a writer going as fast as it can is stopped soon after its cap
    #[test]
    fn a_fast_writer_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let disk = dir.path().join("guest.qcow2");
        fs::write(&disk, b"").unwrap();
        let machine = Machine::new(std::process::Command::new("sleep").arg("60").spawn().unwrap());
        let watch = Watch::start(disk.clone(), 8 << 20, &machine);
        let stop = Arc::new(AtomicBool::new(false));
        let writer = {
            let (disk, stop) = (disk.clone(), Arc::clone(&stop));
            std::thread::spawn(move || {
                let mut f = File::options().append(true).open(&disk).unwrap();
                while !stop.load(Ordering::SeqCst) {
                    f.write_all(&[1u8; 1 << 16]).unwrap();
                }
            })
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while !machine.exited().unwrap() {
            assert!(Instant::now() < deadline, "not stopped");
            std::thread::sleep(Duration::from_millis(5));
        }
        stop.store(true, Ordering::SeqCst);
        writer.join().unwrap();
        assert!(watch.reason(Ok(()), 8 << 20).unwrap_err().contains("wrote more than"));
    }
}
