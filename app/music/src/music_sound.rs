//! How this device sounds (docs/design/music.md, Gaps 4): the crossfade and
//! the equalizer. They are of its own speakers or headphones, so they are kept
//! on it, sealed, and go nowhere else.
use commonty_app_device::device::Device;
use commonty_music_play::equalizer::{Curve, BANDS, MOST};
use commonty_music_play::player::FADE_MOST_MS;
use commonty_music_play::stretch::{SPEED_LEAST, SPEED_MOST};
use commonty_music_play::Player;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const FILE: &str = "sound.sealed";

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Sound {
    /// seconds, 0: no fade
    fade: u8,
    on: bool,
    /// tenths of a decibel, kept while it is off
    bands: Curve,
    /// how fast an episode is said, in hundredths, 0: as it was recorded
    speed: u32,
}

/// Changed by one at a time
#[derive(Default)]
struct Turn(Arc<Mutex<()>>);
impl commonty_app_device::sitting::OfSitting for Turn {
    const APP: &'static str = "music";
}

fn kept(device: &Device) -> Result<Sound, String> {
    match std::fs::read(device.dir.join("music").join(FILE)) {
        Ok(b) => {
            let open = device.with_client(|c| c.device_key().unseal(&b).map_err(|e| e.to_string()))?;
            serde_json::from_slice(&open).map_err(|e| format!("this device's sound settings do not read: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Sound::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn tell(p: &Player, s: &Sound) {
    p.set_speed(crate::music_podcast::SPACE, if s.speed == 0 { 100 } else { s.speed });
    p.set_fade(u64::from(s.fade) * 1000);
    p.set_equalizer(if s.on { s.bands } else { Curve::default() });
}

/// The player as this device is set. What does not read is as if nothing was set.
pub(crate) fn apply(device: &Device, p: &Player) {
    match kept(device) {
        Ok(s) => tell(p, &s),
        Err(e) => eprintln!("music: {e}"),
    }
}

/// The settings, after what `action` changes of them; `player`: the one that plays, heard at once
pub(crate) fn sound(device: &Device, action: &Value, player: Option<Arc<Player>>) -> Result<Value, String> {
    let turn = device.this_sitting().and_then(|s| s.memory(|t: &mut Turn| t.0.clone())).ok_or("Commonty is locked")?;
    let _mine = turn.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = kept(device)?;
    let mut changed = false;
    if let Some(f) = action["fade"].as_u64() {
        s.fade = f.min(FADE_MOST_MS / 1000) as u8;
        changed = true;
    }
    if let Some(on) = action["on"].as_bool() {
        s.on = on;
        changed = true;
    }
    if let Some(f) = action["speed"].as_u64() {
        s.speed = (f.min(1000) as u32).clamp(SPEED_LEAST, SPEED_MOST);
        changed = true;
    }
    if !action["bands"].is_null() {
        let bands: Curve = serde_json::from_value(action["bands"].clone()).map_err(|_| "not an equalizer's bands")?;
        s.bands = bands.map(|b| b.clamp(-MOST, MOST));
        changed = true;
    }
    if changed {
        let text = serde_json::to_vec(&s).map_err(|e| e.to_string())?;
        let sealed = device.with_client(|c| commonty_storage::keys::seal_to(&c.device_key().seal_public(), &text).map_err(|e| e.to_string()))?;
        let dir = device.dir.join("music");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        commonty_storage::boxes::atomic_write(&dir, FILE, &sealed, None).map_err(|e| e.to_string())?;
        if let Some(p) = player { tell(&p, &s); }
    }
    Ok(json!({ "fade": s.fade, "fadeMost": FADE_MOST_MS / 1000, "on": s.on, "bands": s.bands, "hz": BANDS, "most": MOST }))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_sound_is_kept_sealed_on_this_device() {
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::turn_test::alone(tmp.path());
        d.unlock(Some(crate::turn_test::PIN)).unwrap();
        assert_eq!(sound(&d, &json!({}), None).unwrap()["fade"], 0);
        assert!(!d.dir.join("music").join(FILE).exists(), "asked only: nothing is written");
        sound(&d, &json!({ "speed": 150 }), None).unwrap();
        assert_eq!(kept(&d).unwrap().speed, 150);
        sound(&d, &json!({ "fade": 99, "on": true, "bands": [500, -30, 0, 0, 0, 0, 0, 0, 0, 0] }), None).unwrap();
        let s = sound(&d, &json!({}), None).unwrap();
        assert_eq!((&s["fade"], &s["on"], &s["bands"][0], &s["bands"][1]), (&json!(12), &json!(true), &json!(MOST), &json!(-30)), "no more than there is");
        assert!(sound(&d, &json!({ "bands": [1, 2] }), None).is_err());
        let raw = std::fs::read(d.dir.join("music").join(FILE)).unwrap();
        assert!(!raw.windows(5).any(|w| w == b"bands"), "sealed");
        assert_eq!(sound(&d, &json!({ "on": false }), None).unwrap()["bands"][1], -30, "off, the bands stay");
    }
}
