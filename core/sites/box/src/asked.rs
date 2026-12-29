//! The sites a box shows with their servers (docs/design/sites.md, A site with
//! a server): a request no file answers wakes the server of the deployment it
//! is for, whose archive comes from where the site's files do.

use commonty_buckets::public::Chunks;
use commonty_sites::serve::Sites;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;

/// Where the box starts servers (os/services/sites/servers.nix).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Servers {
    /// A socket for each place.
    pub places: Vec<PathBuf>,
    /// Where the VMs' folders are.
    pub within: PathBuf,
    /// The most that run at once.
    pub most: usize,
}

/// Only a box runs them.
#[cfg(not(target_os = "linux"))]
pub fn router(sites: Arc<Sites>, chunks: Arc<dyn Chunks>, _: Servers) -> axum::Router {
    commonty_sites::serve::router(sites, chunks)
}

#[cfg(target_os = "linux")]
pub use on_linux::router;

#[cfg(target_os = "linux")]
mod on_linux {
    use super::*;
    use crate::awake::{Awake, Limits};
    use crate::channel::Channels;
    use crate::forward::{with_servers, BEGINS};
    use crate::vm::{Archive, Vms};
    use commonty_buckets::public::{checked, Chunk};
    use std::io;
    use std::time::Duration;
    use tokio::io::{duplex, AsyncWriteExt};

    /// How often it is looked which are still wanted.
    const LOOKS: Duration = Duration::from_secs(5);

    /// Serve it as [`commonty_sites::serve::router`]'s, inside a runtime.
    pub fn router(sites: Arc<Sites>, chunks: Arc<dyn Chunks>, c: Servers) -> axum::Router {
        let (of, from) = (sites.clone(), chunks.clone());
        let find = move |id: &str| {
            let found = of.server(id).map(|s| Archive { start: s.start, size: s.archive.size, bytes: Box::new(read(s.archive.chunks, from.clone())) });
            Box::pin(async move { found.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "its deployment is shown no more")) }) as _
        };
        let vms = Vms::new(c.places, Channels::new(c.within, Default::default()), Arc::new(find), Default::default());
        let awake = Awake::new(Arc::new(vms), Limits { most: c.most, ..Limits::default() });
        let (looks, shown) = (awake.clone(), sites.clone());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(LOOKS).await;
                looks.look(&shown.servers());
            }
        });
        with_servers(sites, chunks, Arc::new(awake), BEGINS)
    }

    /// The archive as it is read, a chunk at a time. It ends early at one that
    /// is not what the member signed: nothing of that is passed on.
    fn read(all: Vec<Chunk>, from: Arc<dyn Chunks>) -> impl tokio::io::AsyncRead + Send + Unpin {
        let (mut to, out) = duplex(256 << 10);
        tokio::spawn(async move {
            for chunk in all {
                let from = from.clone();
                let bytes = tokio::task::spawn_blocking(move || checked(&*from, &chunk, 0, chunk.len)).await;
                let Ok(Some(bytes)) = bytes else { return };
                if to.write_all(&bytes).await.is_err() {
                    return;
                }
            }
        });
        out
    }
}
