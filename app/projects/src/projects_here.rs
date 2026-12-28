//! Projects kept on this device (docs/design/projects.md, Offline). Projects
//! says which stored files are its, the device brings and keeps them
//! (docs/design/storage.md, Kept on this device).
use crate::APP;
use commonty_app_core::names::keeper;
use commonty_app_device::device::Device;

/// `all`: every team's changes and pictures, and the person's own file. No
/// team alone: Projects opens with every team's changes read, or not at all
pub(crate) fn kept_files(device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
    if id != "all" { return Ok(None); }
    // by its path: what two devices saved of one file is listed under two names
    Ok(Some(device.read_copy()?.list().into_iter().filter(|l| keeper(&l.path) == Some(APP)).map(|l| l.name).collect()))
}
