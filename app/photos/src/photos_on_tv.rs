//! Photos on a TV (docs/design/tv.md, Photos): the albums it was given, their
//! pictures and videos, all of it from its list. The page is told no name of
//! the item with a file's keys.
use commonty_app_device::on_tv::OnTv;
use commonty_app_device::played::Played;
use commonty_app_device::tv_page::{Plays, TvApp};
use commonty_app_device::tvs::Listed;
use commonty_photos_store::tv::{playable, Album, Keys, List, Photo, HEAD};
use commonty_storage::shared;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const APP: &str = "photos";
/// The most of a video handed to the page at once
const MOST: u64 = 4 << 20;

type Read = (Arc<Listed>, Arc<List>);

#[derive(Default)]
pub struct TvPhotos {
    list: Mutex<Option<Read>>,
    // the keys of the album looked at last, by their item
    keys: Mutex<Option<(String, Arc<Keys>)>>,
    plays: Plays,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn find<'a>(l: &'a List, id: &str) -> Option<(&'a Album, &'a Photo)> {
    l.albums.iter().find_map(|a| Some((a, a.photos.iter().find(|p| p.id == id)?)))
}

impl TvPhotos {
    fn list(&self, tv: &OnTv) -> Result<Arc<List>, String> {
        let list = tv.shelf().ok_or("this TV has no photos yet")?.list;
        let mut kept = held(&self.list);
        if let Some((_, l)) = kept.as_ref().filter(|(of, _)| Arc::ptr_eq(of, &list)) {
            return Ok(l.clone());
        }
        let l = Arc::new(list.apps.get(APP).map_or(Ok(List::default()), List::deserialize).map_err(|e| e.to_string())?);
        *kept = Some((list, l.clone()));
        Ok(l)
    }

    fn keys(&self, tv: &OnTv, a: &Album, photo: &str) -> Result<Vec<u8>, String> {
        if let Some((_, k)) = held(&self.keys).as_ref().filter(|(of, _)| *of == a.keys) {
            return k.of(photo);
        }
        let k = Arc::new(Keys::decode(&tv.item(&a.keys, false)?)?);
        *held(&self.keys) = Some((a.keys.clone(), k.clone()));
        k.of(photo)
    }

    // the whole picture: one drawn for this TV, or the one the person keeps
    fn whole(&self, tv: &OnTv, a: &Album, p: &Photo) -> Result<Vec<u8>, String> {
        if let Some(drawn) = &p.drawn {
            return tv.item(drawn, false);
        }
        let keys = self.keys(tv, a, &p.id)?;
        let long = shared::decode(&keys).and_then(|f| shared::length(&f)).map_err(|e| e.to_string())?;
        tv.watching().ok_or("this TV is locked, or not let in")?.film(&keys)?.range(0, long)
    }

    fn part(&self, tv: &OnTv, a: &Album, p: &Photo, start: u64, len: u64) -> Result<Played, String> {
        let film = self.plays.film(tv, &p.id, || self.keys(tv, a, &p.id))?;
        let (at, total) = playable(&film.range(0, HEAD)?)?;
        if start >= total {
            return Err("past the video's end".into());
        }
        let bytes = film.range(at + start, len.min(MOST).min(total - start))?;
        if bytes.is_empty() {
            return Err("nothing there".into());
        }
        Ok(Played { bytes, start, total })
    }
}

impl TvApp for TvPhotos {
    fn keeps(&self, tv: &OnTv) -> Result<BTreeSet<String>, String> {
        Ok(self.list(tv)?.albums.iter().flat_map(|a| &a.photos).filter_map(|p| p.tile.clone()).collect())
    }

    fn answer(&self, tv: &OnTv, action: &Value) -> Option<Result<Value, String>> {
        Some(match action["do"].as_str()? {
            "albums" => self.list(tv).map(|l| {
                json!({ "albums": l.albums.iter().map(|a| json!({ "id": a.id, "name": a.name, "photos": a.photos.iter()
                    .map(|p| json!({ "id": p.id, "taken": p.taken, "offset": p.offset, "tile": p.tile, "ms": p.video_ms })).collect::<Vec<_>>() })).collect::<Vec<_>>() })
            }),
            "stopVideo" => {
                self.plays.end();
                Ok(json!({ "ok": true }))
            }
            _ => return None,
        })
    }

    fn picture(&self, tv: &OnTv, kind: &str, id: &str) -> Option<Result<Vec<u8>, String>> {
        let l = self.list(tv).ok()?;
        match kind {
            "p" => l.albums.iter().flat_map(|a| &a.photos).any(|p| p.tile.as_deref() == Some(id)).then(|| tv.item(id, true)),
            "s" => find(&l, id).filter(|(_, p)| p.video_ms.is_none()).map(|(a, p)| self.whole(tv, a, p)),
            _ => None,
        }
    }

    fn bytes(&self, tv: &OnTv, id: &str, start: u64, len: u64) -> Option<Result<Played, String>> {
        let l = self.list(tv).ok()?;
        let (a, p) = find(&l, id).filter(|(_, p)| p.video_ms.is_some())?;
        Some(self.part(tv, a, p, start, len))
    }

    fn playing(&self) -> bool {
        self.plays.any()
    }

    fn let_go(&self) {
        *held(&self.list) = None;
        *held(&self.keys) = None;
        self.plays.end();
    }
}
