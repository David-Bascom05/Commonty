//! The way to a site's server inside its VM (docs/design/sites.md, A site with
//! a server): the VM's own vsock, whose host side is a Unix socket in a folder
//! of that VM's alone. No port is opened on the box.
//!
//! The box asks for a connection and never listens. The hypervisor hands a
//! guest that connects outwards to `<socket>_<port>`: no such file is ever
//! made, and a folder that has one is refused. The folder belongs to the VM's
//! user, so what is found in it is taken for a stranger's: only a socket of
//! that user's own is connected to, never what a link there leads to.

use crate::forward::{Stream, MOST_SENT};
use std::fs::{self, File, OpenOptions};
use std::future::Future;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{ready, Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::UnixStream;
use tokio::time::{sleep, timeout, Sleep};

/// The host side of a VM's vsock, in the VM's folder.
pub const SOCKET: &str = "vsock.sock";
/// The vsock port the guest passes on to its server.
pub const PORT: u32 = 8080;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// How long the VM may take to accept a connection.
    pub accepts: Duration,
    /// How long one connection, so one request, may last.
    pub lasts: Duration,
    /// The most bytes sent into the VM and taken out of it, headers with them.
    pub sent: u64,
    pub taken: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        let head = 1 << 20;
        Limits { accepts: Duration::from_secs(5), lasts: Duration::from_secs(900), sent: MOST_SENT as u64 + head, taken: (1 << 30) + head }
    }
}

/// The folders of the servers' VMs, one for each deployment that runs.
#[derive(Clone, Debug)]
pub struct Channels {
    within: PathBuf,
    limits: Limits,
}

fn refused(words: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, words)
}

impl Channels {
    pub fn new(within: PathBuf, limits: Limits) -> Channels {
        Channels { within, limits }
    }

    /// The folder of one deployment's VM. An id is a hash in hex: nothing else
    /// becomes a path.
    pub fn folder(&self, deployment: &str) -> io::Result<PathBuf> {
        let id = deployment.len() == 64 && deployment.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if id { Ok(self.within.join(deployment)) } else { Err(refused("not a deployment's id")) }
    }

    /// Makes the folder: whoever calls this starts the VM, which makes its
    /// socket there; the sites program's group may connect to it once it is
    /// `lent`, nobody else may even look. The caller must not be of that group,
    /// or it could connect to other sites' servers: the folder gets it from the
    /// one all are in, and gives it to what is made inside. Which group that is
    /// the caller cannot tell: it may be in a user namespace without it.
    pub fn make(&self, deployment: &str) -> io::Result<PathBuf> {
        let folder = self.folder(deployment)?;
        fs::DirBuilder::new().mode(0o750).create(&folder)?;
        if fs::symlink_metadata(&folder)?.mode() & 0o7777 != 0o2750 {
            let _ = fs::remove_dir(&folder);
            return Err(refused("the VM's folder is not the sites program's to reach"));
        }
        Ok(folder)
    }

    /// Lets the folder's group connect: the hypervisor makes its socket for its
    /// own user alone, whatever umask it is started with.
    pub fn lend(&self, deployment: &str) -> io::Result<()> {
        let socket = found(&self.folder(deployment)?)?;
        fs::set_permissions(format!("/proc/self/fd/{}", socket.as_raw_fd()), fs::Permissions::from_mode(0o660))
    }

    /// A new connection to the server of `deployment`, held to the limits.
    pub async fn connect(&self, deployment: &str) -> io::Result<Box<dyn Stream>> {
        let socket = found(&self.folder(deployment)?)?;
        let accepted = async {
            // by the file that was looked at, whatever its name leads to by now
            let mut s = UnixStream::connect(format!("/proc/self/fd/{}", socket.as_raw_fd())).await?;
            s.write_all(format!("CONNECT {PORT}\n").as_bytes()).await?;
            let mut line = vec![];
            // a byte at a time: what follows the line is the server's
            while line.last() != Some(&b'\n') {
                if line.len() == 32 {
                    return Err(refused("not a VM's answer"));
                }
                line.push(s.read_u8().await?);
            }
            let ok = line.strip_prefix(b"OK ").and_then(|l| std::str::from_utf8(l).ok()).is_some_and(|l| l.trim_end().parse::<u32>().is_ok());
            if ok { Ok(s) } else { Err(refused("not a VM's answer")) }
        };
        let stream = timeout(self.limits.accepts, accepted).await.map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
        let Limits { lasts, sent, taken, .. } = self.limits;
        Ok(Box::new(Held { stream, ends: Box::pin(sleep(lasts)), sent, taken }))
    }
}

/// The VM's socket, held so that it cannot be another by the time it is used.
fn found(folder: &Path) -> io::Result<File> {
    let own = fs::symlink_metadata(folder)?;
    if !own.is_dir() || own.mode() & 0o007 != 0 {
        return Err(refused("the VM's folder is open to others"));
    }
    for e in fs::read_dir(folder)? {
        if e?.file_name().as_encoded_bytes().starts_with(format!("{SOCKET}_").as_bytes()) {
            return Err(refused("something on the box listens to the VM"));
        }
    }
    let socket = OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC).open(folder.join(SOCKET))?;
    let it = socket.metadata()?;
    if !it.file_type().is_socket() || it.uid() != own.uid() {
        return Err(refused("not the VM's own socket"));
    }
    Ok(socket)
}

/// A connection that ends at its limits.
struct Held {
    stream: UnixStream,
    ends: Pin<Box<Sleep>>,
    sent: u64,
    taken: u64,
}

impl Held {
    fn over(&mut self, cx: &mut Context<'_>) -> io::Result<()> {
        if self.ends.as_mut().poll(cx).is_ready() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(()) }
    }
}

impl AsyncRead for Held {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        self.over(cx)?;
        let before = buf.filled().len();
        ready!(Pin::new(&mut self.stream).poll_read(cx, buf))?;
        let n = (buf.filled().len() - before) as u64;
        let Some(left) = self.taken.checked_sub(n) else {
            // a read that fails has read nothing
            buf.set_filled(before);
            return Poll::Ready(Err(refused("the server's answer is too long")));
        };
        self.taken = left;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Held {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        self.over(cx)?;
        if buf.len() as u64 > self.sent {
            return Poll::Ready(Err(refused("too much is sent to the server")));
        }
        let n = ready!(Pin::new(&mut self.stream).poll_write(cx, buf))?;
        self.sent -= n as u64;
        Poll::Ready(Ok(n))
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
