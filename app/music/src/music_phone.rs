//! What plays, for the phone's own controls (music.md, Media controls): the
//! lock screen, the notification, headphones and the car's buttons. The
//! phone's media service (app/android, Media.kt) is told the queue's titles
//! and covers while Commonty is unlocked, and nothing outside the queue. It
//! asks the player what plays and passes each press to it, locked or not:
//! locked, the player itself keeps to its queue.
use crate::music_podcast::Playing;
use commonty_music_core::entry::TrackRef;
use commonty_music_play::Player;
use commonty_music_store::Music;
use serde_json::{json, Value};
use std::sync::Arc;

/// How the phone and the player name one song of the queue
fn key(r: &TrackRef) -> String { format!("{}/{}", r.space, r.id) }

/// The queue's songs as the phone shows them; one not known is left out
pub(crate) fn songs(m: &Music, queue: &[TrackRef], who: &dyn Fn(&str) -> Option<Arc<Playing>>) -> Vec<Value> {
    queue.iter().filter_map(|r| {
        if r.space == crate::music_podcast::SPACE {
            let p = who(&r.id)?;
            return Some(json!({ "id": key(r), "title": p.title, "artist": p.show, "album": "", "art": p.art }));
        }
        let t = m.track(&r.id).filter(|_| r.space == m.space())?;
        let (title, artist, album) = crate::music::text_of(&t.tags());
        Some(json!({ "id": key(r), "title": title, "artist": artist, "album": album, "art": t.art }))
    }).collect()
}

/// What plays now; no `id` when nothing is there to play
pub(crate) fn now(p: Option<&Player>) -> Value {
    let Some(s) = p.map(Player::status) else { return json!({}) };
    let Some(track) = s.track else { return json!({}) };
    json!({ "id": key(&track), "playing": s.playing, "ms": s.position_ms, "length": s.length_ms })
}

/// A press on the phone; one the player refuses changes nothing
pub(crate) fn press(p: Option<&Player>, op: &str, ms: u64) {
    let Some(p) = p else { return };
    let done = match op {
        "play" => p.play(),
        "pause" => { p.pause(); Ok(()) }
        "next" => p.next(),
        "previous" => p.previous(),
        "seek" => p.seek(ms),
        _ => Ok(()),
    };
    if let Err(e) = done { eprintln!("music: the phone's press: {e:?}"); }
}

#[cfg(target_os = "android")]
mod phone {
    use super::*;
    use commonty_app_device::{android, sitting::{OfSitting, Sitting}};

    /// Covers sent of one queue, from the song that plays on
    const COVERS: usize = 40;

    /// The queue the phone was last told, this sitting
    #[derive(Default)]
    struct Told(Vec<TrackRef>);
    impl OfSitting for Told {
        const APP: &'static str = "music";
    }

    struct Keys;
    impl android::MediaKeys for Keys {
        fn now() -> String { now(crate::music::the_player().as_deref()).to_string() }
        fn press(op: &str, ms: u64) { press(crate::music::the_player().as_deref(), op, ms); }
    }

    /// The phone looks at the player again: it plays, stopped, or was locked
    pub(crate) fn look() -> bool { android::media_look() }

    /// The phone is told the queue when it is another one, and looks
    pub(crate) fn show(sitting: &Sitting) {
        let Some(p) = crate::music::the_player() else { return };
        let snap = p.snapshot();
        let queue: Vec<TrackRef> = snap.order.iter().filter_map(|&i| snap.queue.get(i).cloned()).collect();
        let told = look() && !queue.is_empty();
        let new = sitting.memory(|t: &mut Told| { let new = t.0 != queue; if new { t.0 = queue.clone(); } new });
        if queue.is_empty() || new.is_none() || (told && new == Some(false)) { return; }
        sitting.device().behind("music", move |s| {
            let Some(list) = crate::music::songs_for_the_phone(s, &queue) else { return };
            if !s.now() { return; }
            let have = match android::media_queue::<Keys>(&Value::Array(list.clone()).to_string()) {
                Ok(have) => have,
                Err(e) => { eprintln!("music: the phone's controls: {e}"); return; }
            };
            let mut arts: Vec<&str> = Vec::new();
            for art in list.iter().cycle().skip(snap.at).take(list.len()).filter_map(|x| x["art"].as_str()) {
                if !arts.contains(&art) { arts.push(art); }
            }
            for art in arts.into_iter().take(COVERS).filter(|a| !have.iter().any(|h| h == a)) {
                if !s.now() { return; }
                if let Some(bytes) = crate::music::cover_for_the_phone(s.device(), art) {
                    if !s.now() { return; }
                    if let Err(e) = android::media_cover(art, &bytes) { eprintln!("music: a cover for the phone: {e}"); }
                }
            }
        });
    }
}
#[cfg(target_os = "android")]
pub(crate) use phone::{look, show};
