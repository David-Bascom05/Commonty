// The private network on a box (docs/design/compute.md, Networking): the
// router on the box's own transport, its networks rebuilt from the records
// the keeper holds whenever they change (and each minute, as placements run
// out), and the attach socket the compute service asks for a VM's link on.
// The storage service runs it beside its feed and transport; the VM test's
// box runs the same.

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

pub use crate::router::{follow_records, Either};
