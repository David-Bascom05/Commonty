//! Photos on the person's TVs (docs/design/tv.md, Photos): after a sync,
//! behind it, a TV gets the albums it was given (the device's tvs.rs).
use crate::photos::{library_of, whole_edit, Store};
use commonty_app_device::device::Device;
use commonty_app_device::tvs::{Listed, TvPart};
use commonty_photos_core::library::Item;
use commonty_photos_core::pack::Size;
use commonty_photos_store::tv::{List, Making, Pictures};
use commonty_storage_net::tv_give::Giving;
use serde::Deserialize;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeSet;

/// The albums a TV was given, as they are now
pub(crate) fn part(device: &Device, given: &Value, giving: &mut Giving) -> Result<TvPart, String> {
    let albums: BTreeSet<String> = serde_json::from_value(given.clone()).map_err(|e| e.to_string())?;
    let shared = library_of(device)?;
    crate::photos_after::refresh(device, &shared)?;
    // as it stands: held by nobody
    let lib = shared.read();
    // a photo this device could not read would be taken back
    if lib.unread() > 0 {
        return Err("some photos were not read".into());
    }
    let key = giving.key();
    // what the TV has now is not drawn again. One that does not read is
    // made anew
    let before = giving.before().and_then(|b| Listed::decode(&b).ok()).and_then(|l| List::deserialize(l.apps.get("photos")?).ok()).unwrap_or_default();
    let store = Store(device);
    let pictures = |i: &Item| -> Result<Pictures, String> {
        let tile = lib.image(&store, Size::Grid, &i.id, false)?;
        match whole_edit(device, i)? {
            None => Ok((tile, None)),
            Some(r) => {
                let whole = lib.image(&store, Size::Screen, &i.id, false)?;
                Ok((crate::photos::edited_here(device, &tile, &r, None)?, Some(crate::photos::edited_here(device, &whole, &r, None)?)))
            }
        }
    };
    let giving = RefCell::new(giving);
    let shelf = lib.tv_shelf(&albums, &mut Making {
        key: &key,
        keys: &mut |n| device.with_client(|c| c.keyed_file(n).map_err(|e| e.to_string())),
        pictures: &mut { pictures },
        has: &mut |n| giving.borrow().has(n),
        put: &mut |i| giving.borrow_mut().put(i),
        before: &before,
    })?;
    Ok(TvPart {
        list: serde_json::to_value(&shelf.list).map_err(|e| e.to_string())?,
        items: shelf.items,
        objects: shelf.objects,
        whole: shelf.waiting.is_empty(),
    })
}
