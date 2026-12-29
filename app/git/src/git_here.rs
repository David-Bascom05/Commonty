//! Repositories kept on this device (docs/design/git.md, Kept on this device).
//! Git says which stored files a private repository is: its packs, its records,
//! its large files. The device brings and keeps them (docs/design/storage.md,
//! Kept on this device), and the copy the pages read is made from them again
//! whenever it was cleared away.
use commonty_app_device::device::Device;

/// `id`: a repository's name. A public one is stored in the clear on the boxes
/// and not among the person's files: none of it is kept
pub(crate) fn kept_files(d: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
    let Some(under) = commonty_git::area::stored_under(id) else { return Ok(None) };
    let files: Vec<String> = d.read_copy()?.list_under(&under).into_iter().map(|f| f.path).collect();
    Ok((!files.is_empty()).then_some(files))
}
