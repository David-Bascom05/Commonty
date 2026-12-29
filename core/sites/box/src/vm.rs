//! Running a site's server in a VM of its own (docs/design/sites.md, A site
//! with a server), at both ends of one connection. The sites program, which
//! strangers talk to, asks on a local socket and hands over the archive
//! ([`Vms`]); a program of its own for each server, confined and without
//! root, starts the VM ([`run`]). The VM lasts as long as the connection: when
//! either program is gone, so is the server.

use crate::awake::{Doing, Machine};
use crate::channel::{Channels, SOCKET};
use crate::forward::Connecting;
use commonty_sites::record::{Start, MOST_SERVER};
use commonty_vmm::ch;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{symlink, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{copy, AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::process::Command;
use tokio::time::{sleep, timeout};

/// What is before the archive on the VM's disk: how it is started, as JSON,
/// and zeros up to here.
pub const HEAD: usize = 8 << 10;
/// What the guest finds that disk by.
pub const SERIAL: &str = "commonty-site";
/// Nobody reads what the kernel says. One that fails starts anew, until the
/// starter has waited long enough. localhost is one address: a server that
/// listens there is found.
const LINE: &str = "quiet loglevel=0 panic=-1 ipv6.disable=1 rdinit=/init";
/// Said by a starter as soon as it is there: a place that is taken says nothing.
const HERE: &[u8] = b"here\n";
/// The most said of why one did not start.
const MOST_WHY: u64 = 300;

fn bad(words: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, words)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub deployment: String,
    pub start: Start,
    /// The archive's bytes, which follow.
    pub size: u64,
}

impl Ask {
    fn head(&self) -> io::Result<Vec<u8>> {
        let mut b = serde_json::to_vec(self)?;
        if b.len() > HEAD {
            return Err(bad("too long a way to start"));
        }
        b.resize(HEAD, 0);
        Ok(b)
    }

    fn read(head: &[u8]) -> io::Result<Ask> {
        let end = head.iter().position(|b| *b == 0).unwrap_or(head.len());
        let ask: Ask = serde_json::from_slice(&head[..end])?;
        if ask.start.ok() && (1..=MOST_SERVER).contains(&ask.size) { Ok(ask) } else { Err(bad("not a server to start")) }
    }
}

/// What a box gives each server.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub hypervisor: PathBuf,
    /// The guest's system, the same for all and never written: `kernel`,
    /// `first` (its first program) and `system` (its disk).
    pub guest: PathBuf,
    /// Where the VMs' folders are, for the sites program's group to reach: a
    /// folder that gives its group to what is made in it.
    pub within: PathBuf,
    /// Where the archive waits until the VM has it open, and a link says which
    /// folder is this server's: whoever clears up after one that was killed
    /// goes by it.
    pub disks: PathBuf,
    pub cpus: u64,
    pub memory_mib: u64,
    /// Free on the box beside that, or it is not started: a site's visitors take
    /// nothing from what the box is there for.
    pub spare_mib: u64,
    /// How long the archive may take to arrive, and then the server to answer.
    pub arrives_ms: u64,
    pub boots_ms: u64,
}

/// What is left of a server is gone with this.
struct Left {
    folder: PathBuf,
    disk: PathBuf,
    mark: PathBuf,
    _held: File,
}

impl Drop for Left {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.disk);
        let _ = fs::remove_dir_all(&self.folder);
        let _ = fs::remove_file(&self.mark);
    }
}

/// Held until it is closed, or refused where another program holds it.
fn hold(folder: &File) -> io::Result<()> {
    // SAFETY: a descriptor that is open for the whole call
    match unsafe { libc::flock(folder.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } {
        0 => Ok(()),
        _ => Err(io::Error::new(io::ErrorKind::AlreadyExists, "it runs already")),
    }
}

fn gone(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The VM's folder, and its disk's name. What one that was killed left behind
/// is cleared away; one whose program still runs is not touched.
fn place(config: &Config, channels: &Channels, id: &str) -> io::Result<Left> {
    let folder = channels.folder(id)?;
    let disk = config.disks.join(format!("{id}.disk"));
    match File::open(&folder) {
        Ok(old) => {
            hold(&old)?;
            fs::remove_dir_all(&folder)?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mark = config.disks.join(format!("{id}.folder"));
    gone(&mark)?;
    symlink(&folder, &mark)?;
    channels.make(id)?;
    let held = File::open(&folder)?;
    hold(&held)?;
    gone(&disk)?;
    Ok(Left { folder, disk, mark, _held: held })
}

/// Whether the box has `mib` to give, by the kernel's own estimate.
fn free(mib: u64) -> io::Result<()> {
    let all = fs::read_to_string("/proc/meminfo")?;
    let kib = all.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix(" kB")?.parse::<u64>().ok());
    if kib.is_some_and(|k| k >> 10 >= mib) { Ok(()) } else { Err(io::Error::new(io::ErrorKind::OutOfMemory, "the box has no memory free for it")) }
}

async fn take(asked: &mut UnixStream, head: &[u8], size: u64, disk: &Path) -> io::Result<()> {
    let file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(disk)?;
    let mut file = tokio::fs::File::from_std(file);
    file.write_all(head).await?;
    if copy(&mut asked.take(size), &mut file).await? != size {
        return Err(bad("the archive ended early"));
    }
    file.flush().await?;
    // a disk is of whole blocks
    file.set_len((HEAD as u64 + size).next_multiple_of(4096)).await
}

fn machine(config: &Config, left: &Left) -> io::Result<Command> {
    let of = |name: &str| config.guest.join(name);
    let (kernel, first, system) = (of("kernel"), of("first"), of("system"));
    let args = ch::Machine {
        boot: ch::Boot::Kernel { kernel: &kernel, initramfs: &first, line: LINE },
        cpus: config.cpus,
        nested: false,
        memory_mib: config.memory_mib,
        disks: vec![
            ch::Disk { path: &system, format: ch::Format::Raw, readonly: true, serial: None },
            ch::Disk { path: &left.disk, format: ch::Format::Raw, readonly: true, serial: Some(SERIAL) },
        ],
        // no way out yet: it answers, and reaches nothing
        net: None,
        vsock: Some(ch::Vsock { cid: 3, socket: &left.folder.join(SOCKET) }),
        serial: None,
        reads: vec![],
        api: None,
        balloon: true,
    }
    .args()
    .map_err(io::Error::other)?;
    let mut c = Command::new(&config.hypervisor);
    c.args(args).env_clear().stdin(Stdio::null()).stdout(Stdio::null()).kill_on_drop(true);
    Ok(c)
}

/// Starts what `asked` asks for and keeps it until that connection ends or it
/// does.
pub async fn run(config: &Config, mut asked: UnixStream) -> io::Result<()> {
    asked.write_all(HERE).await?;
    let done = one(config, &mut asked).await;
    if let Err(e) = &done {
        let _ = asked.write_all(format!("no {e}\n").as_bytes()).await;
    }
    done
}

async fn one(config: &Config, asked: &mut UnixStream) -> io::Result<()> {
    let late = |what: &'static str| move |_| io::Error::new(io::ErrorKind::TimedOut, what);
    let channels = Channels::new(config.within.clone(), Default::default());
    let (left, id, mut vm) = timeout(Duration::from_millis(config.arrives_ms), async {
        let mut head = vec![0; HEAD];
        asked.read_exact(&mut head).await?;
        let ask = Ask::read(&head)?;
        free(config.memory_mib + config.spare_mib)?;
        let left = place(config, &channels, &ask.deployment)?;
        take(asked, &head, ask.size, &left.disk).await?;
        let vm = machine(config, &left)?.spawn()?;
        io::Result::Ok((left, ask.deployment, vm))
    })
    .await
    .map_err(late("the archive took too long"))??;
    let up = async {
        // the guest takes connections once its server does
        while channels.connect(&id).await.is_err() {
            sleep(Duration::from_millis(50)).await;
        }
    };
    let mut more = [0];
    let started = tokio::select! {
        up = timeout(Duration::from_millis(config.boots_ms), up) => up.map_err(late("it did not answer in time")),
        _ = vm.wait() => Err(io::Error::other("it ended before it answered")),
        _ = asked.read(&mut more) => Err(io::Error::other("nobody waits for it")),
    };
    let started = started.and_then(|()| channels.lend(&id));
    if started.is_ok() {
        // the VM has it open: the space goes when the VM does
        let _ = fs::remove_file(&left.disk);
        asked.write_all(b"up\n").await?;
        tokio::select! {
            _ = vm.wait() => {}
            _ = asked.read(&mut more) => {}
        }
    }
    // the connection ends only when nothing of it runs
    vm.kill().await?;
    drop(left);
    started
}

/// The archive of a deployment's server, and how it is started.
pub struct Archive {
    pub start: Start,
    pub size: u64,
    pub bytes: Box<dyn AsyncRead + Send + Unpin>,
}

pub type Find = dyn Fn(&str) -> Doing<io::Result<Archive>> + Send + Sync;

#[derive(Clone, Copy, Debug)]
pub struct Waits {
    /// Longer than the starter's own, so that it can say what went wrong.
    pub starts: Duration,
    pub stops: Duration,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits { starts: Duration::from_secs(150), stops: Duration::from_secs(20) }
    }
}

/// The servers' VMs, as the sites program has them: a connection for each.
pub struct Vms {
    /// Where to ask, a socket for each place: each place's starter is a user of
    /// its own.
    places: Vec<PathBuf>,
    channels: Channels,
    find: Arc<Find>,
    waits: Waits,
    held: Arc<Mutex<HashMap<String, UnixStream>>>,
}

impl Vms {
    pub fn new(places: Vec<PathBuf>, channels: Channels, find: Arc<Find>, waits: Waits) -> Vms {
        Vms { places, channels, find, waits, held: Arc::default() }
    }
}

async fn line(from: &mut UnixStream) -> Vec<u8> {
    let mut line = vec![];
    while line.last() != Some(&b'\n') && (line.len() as u64) < MOST_WHY {
        match from.read_u8().await {
            Ok(b) => line.push(b),
            Err(_) => break,
        }
    }
    line
}

/// The first place that is free. One where a server still runs, or is just
/// ending, closes the connection without a word.
async fn free_place(places: &[PathBuf]) -> io::Result<UnixStream> {
    for at in places {
        let mut to = UnixStream::connect(at).await?;
        if line(&mut to).await == HERE {
            return Ok(to);
        }
    }
    Err(io::Error::new(io::ErrorKind::ResourceBusy, "every place for a server is taken"))
}

async fn ask(to: &mut UnixStream, deployment: String, archive: Archive) -> io::Result<()> {
    let Archive { start, size, bytes } = archive;
    let sends = async {
        to.write_all(&Ask { deployment, start, size }.head()?).await?;
        copy(&mut bytes.take(size), to).await
    };
    // one that refused says why, so what it says is read either way
    let sent = sends.await;
    if sent.as_ref().is_ok_and(|n| *n < size) {
        // it would wait for the rest
        return Err(bad("the archive could not be read whole"));
    }
    let line = line(to).await;
    if line == b"up\n" {
        return Ok(());
    }
    let why: String = String::from_utf8_lossy(&line).chars().filter(|c| !c.is_control()).collect();
    match why.strip_prefix("no ") {
        Some(why) => Err(io::Error::other(why.to_string())),
        None => Err(sent.err().unwrap_or_else(|| io::ErrorKind::UnexpectedEof.into())),
    }
}

impl Machine for Vms {
    fn start(&self, deployment: &str) -> Doing<io::Result<()>> {
        let (id, find, held, places, waits) = (deployment.to_string(), self.find.clone(), self.held.clone(), self.places.clone(), self.waits);
        Box::pin(async move {
            let archive = find(&id).await?;
            let mut to = timeout(waits.stops, free_place(&places)).await??;
            let done = timeout(waits.starts, ask(&mut to, id.clone(), archive)).await;
            // kept also when it failed: `stop` waits for its end
            held.lock().unwrap_or_else(PoisonError::into_inner).insert(id, to);
            done.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
        })
    }

    fn connect(&self, deployment: &str) -> Connecting {
        let (channels, id) = (self.channels.clone(), deployment.to_string());
        Box::pin(async move { channels.connect(&id).await })
    }

    fn stop(&self, deployment: &str) -> Doing<()> {
        let to = self.held.lock().unwrap_or_else(PoisonError::into_inner).remove(deployment);
        let stops = self.waits.stops;
        Box::pin(async move {
            let Some(mut to) = to else { return };
            let _ = to.shutdown().await;
            let mut rest = [0; 64];
            let _ = timeout(stops, async { while let Ok(1..) = to.read(&mut rest).await {} }).await;
        })
    }
}
