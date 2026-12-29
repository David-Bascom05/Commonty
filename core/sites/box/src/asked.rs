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
    /// The most that run at once, however large the box.
    pub most: usize,
    /// The most one may take, its VM and the program that holds it.
    pub each_mib: u64,
    /// What all of them may take together, in hundredths of the box's memory.
    pub share: u64,
}

impl Servers {
    /// How many may run at once on a box with `total` MiB, and how many of one
    /// site's: as many as may all take their most, since past the share the
    /// kernel ends one, whoever's it is. A site leaves room for another's.
    pub fn at_once(&self, total: u64) -> (usize, usize) {
        let hold = (total * self.share / 100).checked_div(self.each_mib).unwrap_or(0);
        let most = self.most.min(hold as usize);
        (most, most.saturating_sub(1).clamp(1, EACH))
    }
}

/// One site's at once, its previews with them, on a box with room for more.
const EACH: usize = 4;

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

    /// The box's memory in MiB, which the share is of.
    fn memory() -> io::Result<u64> {
        let all = std::fs::read_to_string("/proc/meminfo")?;
        let kib = all.lines().find_map(|l| l.strip_prefix("MemTotal:")?.trim().strip_suffix(" kB")?.parse::<u64>().ok());
        kib.map(|k| k >> 10).ok_or_else(|| io::ErrorKind::InvalidData.into())
    }

    /// Serve it as [`commonty_sites::serve::router`]'s, inside a runtime.
    pub fn router(sites: Arc<Sites>, chunks: Arc<dyn Chunks>, c: Servers) -> axum::Router {
        let (most, each) = c.at_once(memory().unwrap_or_else(|e| {
            eprintln!("commonty-site-box: this box's memory: {e}");
            0
        }));
        if most == 0 {
            eprintln!("commonty-site-box: this box has too little memory for a site's server: sites are answered for their files alone");
            return commonty_sites::serve::router(sites, chunks);
        }
        let (of, from) = (sites.clone(), chunks.clone());
        let find = move |id: &str| {
            let found = of.server(id).map(|s| Archive { start: s.start, size: s.archive.size, bytes: Box::new(read(s.archive.chunks, from.clone())) });
            Box::pin(async move { found.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "its deployment is shown no more")) }) as _
        };
        let vms = Vms::new(c.places, Channels::new(c.within, Default::default()), Arc::new(find), Default::default());
        let awake = Awake::new(Arc::new(vms), Limits { most, each, ..Limits::default() });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_as_the_boxs_memory_holds() {
        let s = Servers { places: vec![], within: PathBuf::new(), most: 16, each_mib: 768, share: 25 };
        let boxes = [2_000, 4_000, 8_000, 16_000, 32_000, 64_000, 256_000].map(|total| (total, s.at_once(total)));
        assert_eq!(boxes, [(2_000, (0, 1)), (4_000, (1, 1)), (8_000, (2, 1)), (16_000, (5, 4)), (32_000, (10, 4)), (64_000, (16, 4)), (256_000, (16, 4))]);
        for (total, (most, _)) in boxes {
            assert!(most as u64 * s.each_mib <= total * s.share / 100, "all may take their most on {total} MiB");
        }
    }
}
