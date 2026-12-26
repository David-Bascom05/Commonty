//! The control agent (docs/design/control-plane.md): on each box, it joins
//! the fleet by the code it shows on the screen, keeps an outward connection
//! to the control Worker, and starts and stops the installed services and CI
//! attempts it is assigned. Nothing reaches it from outside.
use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
};
/// Atomic rename plus fsync of file and parent. A journal loss cannot safely be
/// treated as a fresh enrolment: the service requires an explicit init command.
pub fn save_value(path: &Path, journal: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(journal).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("new");
    let mut out = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    out.write_all(&bytes).map_err(|e| e.to_string())?;
    out.sync_all().map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    File::open(path.parent().ok_or("journal parent")?)
        .and_then(|d| d.sync_all())
        .map_err(|e| e.to_string())
}

pub mod compute;
pub mod doors;
pub mod feed;
pub mod observe;
pub mod private;
pub mod v2;
