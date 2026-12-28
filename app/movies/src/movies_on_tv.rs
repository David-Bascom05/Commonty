//! Movies on a TV (docs/design/tv.md, On the TV): what its page draws and
//! plays, all of it from the list the TV was given. The page gets no key and
//! no name of one: it asks for a picture, a subtitle or a part of a film that
//! the list holds now, and for nothing else.
use commonty_app_device::on_tv::{OnTv, Shelf};
use commonty_app_device::played::Played;
use commonty_app_device::tvs::Listed;
use commonty_movies_store::tv::{stored_at, File, List, OnTv as Title, Stopped};
use commonty_storage_net::film::Film;
use commonty_storage_net::tv_watch::Watching;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// The most of a film handed to the page at once
const MOST: u64 = 4 << 20;
/// Its part of what the TV leaves for the person's devices
const APP: &str = "movies";

struct Playing {
    file: String,
    // it was let in by this letter: a film does not outlive a removal
    by: Arc<Watching>,
    film: Arc<Film>,
}

/// A list as it came, and as it reads: read again only once it is another
type Read = (Arc<Listed>, Arc<List>);

pub struct TvMovies {
    tv: OnTv,
    // the list opened, and the bytes it was opened from
    list: Mutex<Option<Read>>,
    playing: Mutex<Option<Playing>>,
    // the list whose titles' pictures alone are kept here
    tidied: Mutex<Option<u64>>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn pictures(l: &List) -> impl Iterator<Item = &String> {
    l.titles.iter().flat_map(|t| t.poster.iter().chain(&t.backdrop).chain(t.files.iter().filter_map(|f| f.still.as_ref())))
}

impl TvMovies {
    pub fn new(tv: OnTv) -> TvMovies {
        TvMovies { tv, list: Mutex::default(), playing: Mutex::default(), tidied: Mutex::default() }
    }

    #[cfg(test)]
    pub(crate) fn tv(&self) -> &OnTv {
        &self.tv
    }

    /// One step on (`OnTv::step`), and how long until the next. It asks over
    /// the network
    fn step(&self) -> Duration {
        // said in the log by `step`; the next one tries again
        let _ = self.tv.step();
        let now = self.tv.shelf();
        if now.is_none() {
            *held(&self.list) = None;
            *held(&self.playing) = None;
        }
        // the pictures of titles that went, once a newer list was read
        if let Some(s) = now.filter(|s| Some(s.number) != *held(&self.tidied)) {
            if let Ok(l) = self.list() {
                self.tv.keep_only(&pictures(&l).cloned().collect::<BTreeSet<_>>());
                *held(&self.tidied) = Some(s.number);
            }
        }
        self.tv.pause()
    }

    fn list(&self) -> Result<Arc<List>, String> {
        let Shelf { list, .. } = self.tv.shelf().ok_or("this TV has no films yet")?;
        let mut kept = held(&self.list);
        if let Some((_, l)) = kept.as_ref().filter(|(of, _)| Arc::ptr_eq(of, &list)) {
            return Ok(l.clone());
        }
        let l = Arc::new(List::deserialize(list.apps.get(APP).ok_or("this TV was given no films")?).map_err(|e| e.to_string())?);
        *kept = Some((list, l.clone()));
        Ok(l)
    }

    /// Whether a film is open in the player
    pub fn playing(&self) -> bool {
        held(&self.playing).is_some()
    }

    fn stopped(&self) -> Stopped {
        self.tv.note(APP).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    // where a film is now, kept here
    fn stop_at(&self, action: &Value) -> Result<(), String> {
        let (l, file) = (self.list()?, action["file"].as_str().unwrap_or_default());
        let at = action["at"].as_u64().and_then(|a| u32::try_from(a).ok()).ok_or("say where")?;
        if !l.titles.iter().flat_map(|t| &t.files).any(|f| f.id == file) {
            return Err("no such film".into());
        }
        self.tv.write_note(APP, |had| {
            let mut stopped: Stopped = had.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
            stopped.stop(&l, file, at, commonty_app_device::device::now() as i64);
            json!(stopped)
        })
    }

    fn send(&self) {
        if let Err(e) = self.tv.send_note() {
            eprintln!("tv: where a film was stopped goes later: {e}");
        }
    }

    /// The page's one question. All but "shows" and "films" may wait for the
    /// network: never on the window's thread
    pub fn answer(&self, action: &Value) -> Result<Value, String> {
        match action["do"].as_str().unwrap_or_default() {
            // from memory: the page asks often
            "shows" => {
                let mut v = serde_json::to_value(self.tv.shows()).map_err(|e| e.to_string())?;
                v["number"] = json!(self.tv.shelf().map(|s| s.number));
                Ok(v)
            }
            // the page asks again after `ms`; one that is under way goes on
            "step" => Ok(json!({ "ms": self.step().as_millis() as u64 })),
            "films" => {
                let (list, stopped) = (self.list()?, self.stopped());
                Ok(json!({ "titles": list.titles.iter().map(|t| title(t, &stopped)).collect::<Vec<_>>() }))
            }
            // where a film is now: kept at once, then brought to the boxes. One
            // that does not get there goes with a later step
            "place" => {
                self.stop_at(action)?;
                self.send();
                Ok(json!({ "ok": true }))
            }
            // nobody is at the TV any more. Where a film was goes with it, as
            // nothing is taken once it is locked
            "lock" => {
                if action["file"].is_string() {
                    if let Err(e) = self.stop_at(action) {
                        eprintln!("tv: where a film was stopped is not kept: {e}");
                    }
                }
                self.tv.lock();
                if self.tv.shelf().is_none() {
                    *held(&self.list) = None;
                    *held(&self.playing) = None;
                }
                self.send();
                Ok(json!({ "ok": true }))
            }
            "unlock" => Ok(json!({ "ok": self.tv.unlock(action["pin"].as_str().unwrap_or_default())? })),
            "subtitles" => {
                let (l, want) = (self.list()?, action["item"].as_str().unwrap_or_default());
                if !l.titles.iter().flat_map(|t| &t.files).any(|f| f.subtitles.iter().any(|(_, i)| i == want)) {
                    return Err("no such subtitles".into());
                }
                Ok(json!({ "vtt": String::from_utf8_lossy(&self.tv.item(want, false)?) }))
            }
            "stop" => {
                *held(&self.playing) = None;
                Ok(json!({ "ok": true }))
            }
            _ => Err("a TV has no such thing".into()),
        }
    }

    /// A picture the list names
    pub fn picture(&self, item: &str) -> Result<Vec<u8>, String> {
        if !pictures(&*self.list()?).any(|p| p == item) {
            return Err("no such picture".into());
        }
        self.tv.item(item, true)
    }

    /// A part of a film the list names
    pub fn bytes(&self, file: &str, start: u64, len: u64) -> Result<Played, String> {
        let l = self.list()?;
        let f = l.titles.iter().flat_map(|t| &t.files).find(|f| f.id == file).ok_or("no such film")?;
        if start >= f.size {
            return Err("past the film's end".into());
        }
        let film = self.film(f)?;
        let bytes = film.range(stored_at(start), len.min(MOST).min(f.size - start))?;
        if bytes.is_empty() {
            return Err("nothing there".into());
        }
        // removed while it was read
        self.tv.shelf().ok_or("this TV was removed")?;
        Ok(Played { bytes, start, total: f.size })
    }

    fn film(&self, f: &File) -> Result<Arc<Film>, String> {
        let by = self.tv.watching().ok_or("this TV is not let in")?;
        let same = |p: &&Playing| p.file == f.id && Arc::ptr_eq(&p.by, &by);
        if let Some(p) = held(&self.playing).as_ref().filter(same) {
            return Ok(p.film.clone());
        }
        // asked for without holding up a film that plays; of two at once the
        // later is kept, and either reads the same
        let film = Arc::new(by.film(&self.tv.item(&f.keys, false)?)?);
        *held(&self.playing) = Some(Playing { file: f.id.clone(), by, film: film.clone() });
        Ok(film)
    }
}

// no item of keys: the page has no use for its name
fn title(t: &Title, stopped: &Stopped) -> Value {
    json!({ "id": t.id, "kind": t.kind, "name": t.name, "year": t.year, "added": t.added, "overview": t.overview, "poster": t.poster, "backdrop": t.backdrop,
        "files": t.files.iter().map(|f| json!({ "id": f.id, "name": f.name, "overview": f.overview, "season": f.season, "episode": f.episode, "still": f.still,
            "ms": f.duration_ms, "container": f.container, "subtitles": f.subtitles,
            "place": stopped.place(f).map(|p| json!({ "at": p.at, "of": p.of, "when": p.when, "done": p.done, "started": p.started() })) })).collect::<Vec<_>>() })
}
