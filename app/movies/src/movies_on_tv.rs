//! Movies on a TV (docs/design/tv.md, On the TV): what its page draws and
//! plays, all of it from the list the TV was given. The page gets no key and
//! no name of one: it asks for a picture, a subtitle or a part of a film that
//! the list holds now, and for nothing else.
use commonty_app_device::on_tv::{OnTv, Shelf};
use commonty_app_device::played::Played;
use commonty_app_device::tv_page::{Plays, TvApp};
use commonty_app_device::tvs::Listed;
use commonty_movies_store::tv::{stored_at, File, List, OnTv as Title, Stopped};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

/// The most of a film handed to the page at once
const MOST: u64 = 4 << 20;
/// Its part of what the TV leaves for the person's devices
const APP: &str = "movies";

/// A list as it came, and as it reads: read again only once it is another
type Read = (Arc<Listed>, Arc<List>);

#[derive(Default)]
pub struct TvMovies {
    list: Mutex<Option<Read>>,
    plays: Plays,
}

fn pictures(l: &List) -> impl Iterator<Item = &String> {
    l.titles.iter().flat_map(|t| t.poster.iter().chain(&t.backdrop).chain(t.files.iter().filter_map(|f| f.still.as_ref())))
}
fn files(l: &List) -> impl Iterator<Item = &File> {
    l.titles.iter().flat_map(|t| &t.files)
}

fn stopped(tv: &OnTv) -> Stopped {
    tv.note(APP).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

impl TvMovies {
    fn list(&self, tv: &OnTv) -> Result<Arc<List>, String> {
        let Shelf { list, .. } = tv.shelf().ok_or("this TV has no films yet")?;
        let mut kept = self.list.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, l)) = kept.as_ref().filter(|(of, _)| Arc::ptr_eq(of, &list)) {
            return Ok(l.clone());
        }
        // a TV that was given none has none
        let l = Arc::new(list.apps.get(APP).map_or(Ok(List::default()), List::deserialize).map_err(|e| e.to_string())?);
        *kept = Some((list, l.clone()));
        Ok(l)
    }

    // where a film is now, kept here
    fn stop_at(&self, tv: &OnTv, action: &Value) -> Result<(), String> {
        let (l, file) = (self.list(tv)?, action["file"].as_str().unwrap_or_default());
        let at = action["at"].as_u64().and_then(|a| u32::try_from(a).ok()).ok_or("say where")?;
        if !files(&l).any(|f| f.id == file) {
            return Err("no such film".into());
        }
        tv.write_note(APP, |had| {
            let mut stopped: Stopped = had.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
            stopped.stop(&l, file, at, commonty_app_device::device::now() as i64);
            json!(stopped)
        })
    }

    fn subtitles(&self, tv: &OnTv, item: &str) -> Result<Value, String> {
        if !files(&*self.list(tv)?).any(|f| f.subtitles.iter().any(|(_, i)| i == item)) {
            return Err("no such subtitles".into());
        }
        Ok(json!({ "vtt": String::from_utf8_lossy(&tv.item(item, false)?) }))
    }

    fn part(&self, tv: &OnTv, f: &File, start: u64, len: u64) -> Result<Played, String> {
        if start >= f.size {
            return Err("past the film's end".into());
        }
        let film = self.plays.film(tv, &f.id, || tv.item(&f.keys, false))?;
        let bytes = film.range(stored_at(start), len.min(MOST).min(f.size - start))?;
        if bytes.is_empty() {
            return Err("nothing there".into());
        }
        Ok(Played { bytes, start, total: f.size })
    }
}

impl TvApp for TvMovies {
    fn keeps(&self, tv: &OnTv) -> Result<BTreeSet<String>, String> {
        Ok(pictures(&*self.list(tv)?).cloned().collect())
    }

    fn answer(&self, tv: &OnTv, action: &Value) -> Option<Result<Value, String>> {
        Some(match action["do"].as_str()? {
            "films" => self.list(tv).map(|l| {
                let stopped = stopped(tv);
                json!({ "titles": l.titles.iter().map(|t| title(t, &stopped)).collect::<Vec<_>>() })
            }),
            // where a film is now: kept at once, then brought to the boxes. One
            // that does not get there goes with a later step
            "place" => self.stop_at(tv, action).map(|()| {
                tv.send_note_or_later();
                json!({ "ok": true })
            }),
            "subtitles" => self.subtitles(tv, action["item"].as_str().unwrap_or_default()),
            "stop" => {
                self.plays.end();
                Ok(json!({ "ok": true }))
            }
            _ => return None,
        })
    }

    fn picture(&self, tv: &OnTv, kind: &str, id: &str) -> Option<Result<Vec<u8>, String>> {
        let l = self.list(tv).ok().filter(|_| kind == "p")?;
        let there = pictures(&l).any(|p| p == id);
        there.then(|| tv.item(id, true))
    }

    fn bytes(&self, tv: &OnTv, id: &str, start: u64, len: u64) -> Option<Result<Played, String>> {
        let l = self.list(tv).ok()?;
        let f = files(&l).find(|f| f.id == id)?;
        Some(self.part(tv, f, start, len))
    }

    fn left(&self, tv: &OnTv, action: &Value) {
        if action["file"].is_string() {
            if let Err(e) = self.stop_at(tv, action) {
                eprintln!("tv: where a film was stopped is not kept: {e}");
            }
        }
    }

    fn playing(&self) -> bool {
        self.plays.any()
    }

    fn let_go(&self) {
        *self.list.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.plays.end();
    }
}

// no item of keys: the page has no use for its name
fn title(t: &Title, stopped: &Stopped) -> Value {
    json!({ "id": t.id, "kind": t.kind, "name": t.name, "year": t.year, "added": t.added, "overview": t.overview, "poster": t.poster, "backdrop": t.backdrop,
        "files": t.files.iter().map(|f| json!({ "id": f.id, "name": f.name, "overview": f.overview, "season": f.season, "episode": f.episode, "still": f.still,
            "ms": f.duration_ms, "container": f.container, "subtitles": f.subtitles,
            "place": stopped.place(f).map(|p| json!({ "at": p.at, "of": p.of, "when": p.when, "done": p.done, "started": p.started() })) })).collect::<Vec<_>>() })
}
