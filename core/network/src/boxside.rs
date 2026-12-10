// The private network on a box (docs/design/compute.md, Networking): the
// router on the box's own transport, its networks rebuilt from the records
// the keeper holds whenever they change (and each minute, as placements run
// out), and the attach socket the compute service asks for a VM's link on.
// The storage service runs it beside its feed and transport; the VM test's
// box runs the same.

use crate::kept::Keeper;
use crate::router::{NetTrust, Router};
use commonty_transport::{NodeKey, Peer, Trust};
use futures_util::future::BoxFuture;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

/// Keeps the router's networks those the keeper's records make, at once on
/// every change; never returns.
pub async fn follow_records(keeper: Arc<Keeper>, router: Arc<Router>) {
    let mut seen = u64::MAX;
    let mut since = 0u32;
    loop {
        let now_changes = keeper.changes.load(Ordering::SeqCst);
        if now_changes != seen || since >= 600 {
            seen = now_changes;
            since = 0;
            let (k, r) = (keeper.clone(), router.clone());
            let _ = tokio::task::spawn_blocking(move || {
                let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                r.set(k.networks(t));
            })
            .await;
        }
        since += 1;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Serves the attach socket at `path` (made anew; its group the compute
/// service's, mode 0660) for the router's VMs.
pub fn attach_socket(path: &std::path::Path, group: Option<u32>) -> std::io::Result<tokio::net::UnixListener> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(path);
    let l = tokio::net::UnixListener::bind(path)?;
    if let Some(g) = group {
        let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).map_err(std::io::Error::other)?;
        if unsafe { libc::chown(c.as_ptr(), u32::MAX, g) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    Ok(l)
}

/// A group's id by its name.
pub fn group(name: &str) -> Option<u32> {
    let c = std::ffi::CString::new(name).ok()?;
    let g = unsafe { libc::getgrnam(c.as_ptr()) };
    (!g.is_null()).then(|| unsafe { (*g).gr_gid })
}

/// A key the box trusts already, or one the router's networks carry.
pub struct Either {
    pub first: Arc<dyn Trust>,
    pub net: Arc<NetTrust>,
}

impl Trust for Either {
    fn check<'a>(&'a self, key: &'a NodeKey) -> BoxFuture<'a, Option<Peer>> {
        Box::pin(async move {
            if let Some(p) = self.first.check(key).await {
                return Some(p);
            }
            self.net.check(key).await
        })
    }
}
