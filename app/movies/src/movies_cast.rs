//! Movies' casts (docs/design/movies.md, Casting): a film played on a TV of
//! the home network by the part every app shares (commonty-shared-cast),
//! which sends nothing to a TV that has not proved what it is. What the TV
//! fetches is movies_cast_film.rs's: at one random address, only to the TV
//! once it has first fetched it, and only while the cast lasts; it stops
//! when the cast stops, the app locks, or after ten minutes with nothing
//! asked. Accepted: anyone on the home network who can see the traffic sees
//! that film while it is cast.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use crate::movies_cast_film::{Film, Showing};
use crate::movies_convert::{MoviesConvertExt, Tracks};
use commonty_app_device::device::Device;
use commonty_movies_convert::plan::Target;
use commonty_shared_cast::{airplay, discover, lan_address, Kind, Order, Pairings, Playing, Plays, Receiver, Subs, Tv};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

// ---- the device's one cast at a time

struct Casting {
    playing: Playing,
    receiver: Receiver,
    video: String,
    // the film served to the receiver, ended when this goes
    showing: Arc<Showing>,
}
impl Drop for Casting {
    fn drop(&mut self) { self.showing.end(); }
}
fn casting() -> &'static Mutex<Option<Casting>> {
    static C: OnceLock<Mutex<Option<Casting>>> = OnceLock::new();
    C.get_or_init(Default::default)
}
// the TVs last found on this network
#[derive(Default)]
struct Found(Vec<Receiver>);
impl commonty_app_device::sitting::OfSitting for Found {
    const APP: &'static str = "movies";
}

fn pairings() -> &'static Mutex<Pairings> {
    static P: OnceLock<Mutex<Pairings>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// Stop any cast (the app locked, or the person stopped it).
pub fn stop() {
    if let Some(c) = casting().lock().unwrap_or_else(|e| e.into_inner()).take() { let _ = c.playing.order(Order::Stop); }
}

/// The app locked: no cast, and no pairing left half done.
pub fn locked() {
    stop();
    pairings().lock().unwrap_or_else(|e| e.into_inner()).clear();
}

const TVS: &str = "tvs.sealed";

/// The subtitles the window chose: a text one by its number, or a picture one.
fn chosen(action: &Value) -> Subs {
    let n = |k: &str| action[k].as_u64().filter(|n| *n < 1000);
    let burn = n("burn").filter(|n| *n < 32).map(|n| n as u32);
    Subs { text: if burn.is_some() { None } else { n("sub").map(|n| n as usize) }, burn }
}

/// What the receivers play as it is: MP4 with H.264 or HEVC and AAC.
pub fn casts_direct(container: &str, mime: Option<&str>) -> bool {
    let Some(m) = mime else { return false };
    matches!(container, "mp4" | "m4v" | "mov") && m.starts_with("video/mp4")
        && (m.contains("avc1") || m.contains("hvc1") || m.contains("hev1"))
        && m.split("codecs=").nth(1).is_some_and(|c| c.split(',').filter(|x| !x.contains("avc1") && !x.contains("hvc1") && !x.contains("hev1")).all(|x| x.contains("mp4a.40")))
}

/// What movies_cast.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait MoviesCastExt {
    fn paired_tvs(&self) -> Result<std::collections::BTreeMap<String, airplay::Paired>, String>;
    fn keep_tvs(&self, tvs: &std::collections::BTreeMap<String, airplay::Paired>) -> Result<(), String>;
    fn airplay_proven(&self, receiver: &Receiver, action: &Value) -> Result<Result<airplay::Proven, Value>, String>;
    fn movie_cast_film(&self, app: &tauri::AppHandle, video: &str) -> Result<Film, String>;
    fn movies_cast(&self, app: &tauri::AppHandle, action: &Value) -> Result<Value, String>;
}

impl MoviesCastExt for Device {
    // the AirPlay TVs paired here, by their own id, sealed to this device's key
    fn paired_tvs(&self) -> Result<std::collections::BTreeMap<String, airplay::Paired>, String> {
        let key = self.with_client(|c| Ok(c.device_key()))?;
        match std::fs::read(self.dir.join("movies").join(TVS)) {
            Ok(b) => serde_json::from_slice(&key.unseal(&b).map_err(|e| e.to_string())?).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn keep_tvs(&self, tvs: &std::collections::BTreeMap<String, airplay::Paired>) -> Result<(), String> {
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let sealed = commonty_storage::keys::seal_to(&key.seal_public(), &serde_json::to_vec(tvs).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let dir = self.dir.join("movies");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        commonty_storage::boxes::atomic_write(&dir, TVS, &sealed, None).map_err(|e| e.to_string())
    }

    // an AirPlay TV's proof: pair-verify against the key paired here; a TV not
    // paired yet goes through Pairings, each step the person's own
    fn airplay_proven(&self, receiver: &Receiver, action: &Value) -> Result<Result<airplay::Proven, Value>, String> {
        let mut tvs = self.paired_tvs()?;
        let paired = match tvs.get(&receiver.tv) {
            Some(p) => p.clone(),
            None => {
                let pin = action["pin"].as_str().filter(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit()));
                if action["approve"] == true {
                    let p = Pairings::approve(pairings(), receiver)?;
                    tvs.insert(receiver.tv.clone(), p.clone());
                    self.keep_tvs(&tvs)?;
                    p
                } else if let Some(pin) = pin {
                    return Ok(Err(json!({ "fingerprint": Pairings::pin(pairings(), receiver, pin)? })));
                } else {
                    Pairings::start(pairings(), receiver)?;
                    return Ok(Err(json!({ "pin": true, "device": receiver.tv })));
                }
            }
        };
        airplay::pair_verify(airplay::Http::connect(receiver.addr)?, &paired).map(Ok)
    }

    // a film to be cast: what it is, and how it is read and converted here
    fn movie_cast_film(&self, app: &tauri::AppHandle, video: &str) -> Result<Film, String> {
        let v = self.movie_cast_info(video)?;
        let track = |kind: &str| v.tracks.iter().find(|t| t.kind == kind).map(|t| t.codec.clone());
        let of = |app: &tauri::AppHandle| (app.clone(), video.to_string());
        let ((a1, v1), (a2, v2), (a3, v3)) = (of(app), of(app), of(app));
        Ok(Film {
            size: v.size,
            mime: commonty_movies_core::probe::mime(&v.tracks, v.container == "webm"),
            picture: track("video").unwrap_or_default(),
            sound: track("audio"),
            ms: v.duration_ms,
            subs: v.subtitles.iter().map(|(lang, _)| lang.clone()).collect(),
            read: Arc::new(move |at, len| tauri::Manager::state::<Device>(&a1).movie_range(&v1, at, len)),
            subtitle: Arc::new(move |n| {
                let got = tauri::Manager::state::<Device>(&a2).movies(&json!({ "do": "subtitle", "video": v2, "n": n }))?;
                got["vtt"].as_str().map(str::to_string).ok_or_else(|| "no such subtitle".into())
            }),
            convert: Arc::new(move |from, copy, burn| tauri::Manager::state::<Device>(&a3).movie_convert_begin(&a3, &v3, from, Target::for_link(12_000), copy, Tracks { sound: 0, burn }).map(|c| (c.0, c.1))),
            container: v.container,
        })
    }

    /// The window's cast requests: `castFind`, `castStart` (an AirPlay TV not
    /// paired yet answers `pin` and its `device` id, then takes `pin` and
    /// answers the key's `fingerprint`, then takes `approve`; one whose key
    /// changed answers `changed`), `castAbort`, `castForget`, `castControl`,
    /// `castStop`, `castState`.
    fn movies_cast(&self, app: &tauri::AppHandle, action: &Value) -> Result<Value, String> {
        self.movies_unlocked()?;
        let sitting = self.this_sitting().ok_or("locked")?;
        let known = |id: &str| sitting.memory(|f: &mut Found| f.0.iter().find(|r| r.id() == id).cloned()).flatten();
        match action["do"].as_str().unwrap_or_default() {
            "castFind" => {
                let list = discover(Duration::from_millis(1500));
                sitting.memory(|f: &mut Found| f.0 = list.clone()).ok_or("locked")?;
                Ok(json!({ "receivers": list.iter().map(|r| json!({ "id": r.id(), "name": r.name, "kind": if r.kind == Kind::Cast { "cast" } else { "airplay" } })).collect::<Vec<_>>() }))
            }
            "castStart" => {
                let id = action["receiver"].as_str().ok_or("say which TV")?;
                let receiver = known(id).ok_or("that TV is not here now")?;
                let video = action["video"].as_str().filter(|v| commonty_movies_core::progress::ok_id(v)).ok_or("say which video")?.to_string();
                let from = action["from"].as_f64().unwrap_or(0.0).max(0.0);
                let subs = chosen(action);
                let film = self.movie_cast_film(app, &video)?;
                let (itself, secs) = (casts_direct(&film.container, film.mime.as_deref()), film.ms as f64 / 1000.0);
                let to = lan_address(receiver.addr)?;
                stop();
                // begun here, when it must be converted; nothing is served yet
                let ready = |film| Showing::new(film, itself, to, receiver.kind == Kind::Cast, subs, from).map(Arc::new);
                // the TV proves what it is before anything of the film is served or sent
                let (tv, showing) = match receiver.kind {
                    // a Chromecast's connection does not wait for a conversion to begin
                    Kind::Cast => { let showing = ready(film)?; (Tv::chromecast(receiver.addr)?, showing) }
                    Kind::AirPlay => match self.airplay_proven(&receiver, action) {
                        Ok(Ok(tv)) => (Tv::AirPlay(tv), ready(film)?),
                        Ok(Err(ask)) => return Ok(ask),
                        Err(e) if e == airplay::KEY_CHANGED => return Ok(json!({ "changed": true })),
                        Err(e) => return Err(e),
                    },
                };
                // the film, decrypted here, served on this device's LAN address to the TV alone
                let playing = tv.play(showing.serve()?, showing.clone(), from, secs)?;
                let mut on = casting().lock().unwrap_or_else(|e| e.into_inner());
                // locked meanwhile: `locked` found none to stop, so this one is
                if !sitting.now() { showing.end(); let _ = playing.order(Order::Stop); return Err("locked".into()); }
                *on = Some(Casting { playing, receiver, video, showing });
                Ok(json!({ "ok": true }))
            }
            "castControl" => {
                let order = match action["what"].as_str().unwrap_or_default() {
                    "play" => Order::Play,
                    "pause" => Order::Pause,
                    "seek" => Order::Seek(action["at"].as_f64().ok_or("say where")?.max(0.0)),
                    "subtitles" => Order::Subtitles(chosen(action)),
                    _ => return Err("not a cast order".into()),
                };
                let c = casting().lock().unwrap_or_else(|e| e.into_inner());
                c.as_ref().ok_or("nothing is cast")?.playing.order(order)?;
                Ok(json!({ "ok": true }))
            }
            "castStop" => { stop(); Ok(json!({ "ok": true })) }
            "castAbort" => {
                // no PIN appeared on the TV, or the person turned its key down
                let id = action["receiver"].as_str().ok_or("say which TV")?;
                if let Some(r) = known(id) {
                    Pairings::abort(pairings(), &r);
                }
                Ok(json!({ "ok": true }))
            }
            "castForget" => {
                // the person's choice, after a TV's key changed: pair it again from scratch
                let id = action["receiver"].as_str().ok_or("say which TV")?;
                let receiver = known(id).ok_or("that TV is not here now")?;
                let mut tvs = self.paired_tvs()?;
                if tvs.remove(&receiver.tv).is_some() { self.keep_tvs(&tvs)?; }
                Ok(json!({ "ok": true }))
            }
            "castState" => {
                let c = casting().lock().unwrap_or_else(|e| e.into_inner());
                Ok(match c.as_ref() {
                    Some(c) => {
                        let s = c.playing.state();
                        json!({ "on": c.receiver.name, "video": c.video, "at": s.at, "playing": s.playing, "ended": s.ended, "error": s.error })
                    }
                    None => json!({ "on": null }),
                })
            }
            _ => Err("not a cast request".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_mp4_with_h264_or_hevc_and_aac_casts_direct() {
        assert!(casts_direct("mp4", Some("video/mp4; codecs=\"avc1.640028, mp4a.40.2\"")));
        assert!(casts_direct("mov", Some("video/mp4; codecs=\"hvc1.1.6.L120.90, mp4a.40.2\"")));
        assert!(!casts_direct("mkv", Some("video/mp4; codecs=\"avc1.640028, mp4a.40.2\"")));
        assert!(!casts_direct("mp4", Some("video/mp4; codecs=\"avc1.640028, ac-3\"")));
        assert!(!casts_direct("mp4", Some("video/mp4; codecs=\"av01.0.08M.08, mp4a.40.2\"")));
        assert!(!casts_direct("mp4", None));
    }
}
