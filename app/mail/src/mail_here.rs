//! All mail kept on this device (docs/design/email.md, Mail kept on this
//! device). Mail says which files its messages are, the device brings and
//! keeps them (docs/design/storage.md, Kept on this device).
use crate::lists;
use crate::mail::{last_list, message_file};
use commonty_app_device::device::Device;

/// `all`: every message, archived and sent ones too, but no spam and
/// nothing in the Trash
pub(crate) fn kept_files(d: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
    if id != "all" { return Ok(None); }
    let (list, behind) = lists::here(d, &last_list(d, &d.account_key()?))?;
    // an older list lacks what came since: what is kept would be let go of
    if behind { return Err("the list of mail is not read here yet".into()); }
    let files: Vec<String> = list.all().into_iter().filter(|e| !e.trashed() && (e.sent || e.spam != Some(true))).map(message_file).collect();
    // a deleted one stays in the list, and one still being saved is no file yet
    let c = d.read_copy()?;
    Ok(Some(files.into_iter().filter(|f| c.resolve(f).is_ok()).collect()))
}
