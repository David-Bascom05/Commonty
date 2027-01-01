//! Photos kept on this device (docs/design/storage.md, Kept on this device;
//! docs/design/photos.md, Kept on this device): which stored files a photo, an
//! album or a whole view is now. The device brings and keeps them
use commonty_app_device::device::Device;
use commonty_photos_store::library::{Blobs, Kept};

pub fn kept_files(device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
    let Some(what) = Kept::parse(id) else { return Ok(None) };
    let store = crate::photos::Store(device);
    let library = crate::photos::library_of(device)?;
    let lib = library.read();
    if !lib.begun()? && !store.list("photos/o/")?.is_empty() {
        // its records are not here yet: else what is kept would be let go of as gone
        return Err("the library is not read here yet".into());
    }
    let Some(files) = lib.files_of(&what) else { return Ok(None) };
    // one not made, or not come yet, is no file: the next look has it
    let there: std::collections::HashSet<String> = ["photos/o/", "photos/s/", "photos/h/", "photos/p/"].iter().map(|p| store.list(p)).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().map(|(n, _)| n).collect();
    Ok(Some(files.into_iter().filter(|f| there.contains(f)).collect()))
}
