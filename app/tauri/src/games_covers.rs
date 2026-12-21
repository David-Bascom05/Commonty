//! Games' covers (games.md, The Games screen): each game's Steam library
//! cover, fetched here when the page first shows it, never by the page, and
//! kept on this device within the recently viewed budget (Settings, cacheMb)
//! with Photos', Movies', the map's and Git's, least recently used first.
//! Served to the page through `photo:` as `games/gc/<store id>`.
use crate::device::Device;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// The one host covers come from (core/games/catalogue/resolve.py checks it has each).
const COVER: &str = "https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg";
// Steam's are 30 to 200 KB
const MOST: u64 = 4 << 20;
// a cover Steam does not have is asked for again after this
const MISSING_AGAIN: Duration = Duration::from_secs(3600);

fn dir(device: &Device) -> PathBuf {
    device.dir.join("games").join("covers")
}

/// What the covers take of this device, in bytes.
pub(crate) fn held(device: &Device) -> u64 {
    std::fs::read_dir(dir(device)).map_or(0, |d| d.filter_map(|e| e.ok()?.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum())
}

// the budget less what the others hold
fn cap(device: &Device) -> u64 {
    device.settings().cache_mb.saturating_mul(1 << 20)
        .saturating_sub(crate::photos::recent_held(device))
        .saturating_sub(crate::movies::recent_held(device))
        .saturating_sub(crate::map::held(device))
        .saturating_sub(crate::git::held(device))
        .saturating_sub(crate::drive::recent_held(device))
}

/// "Keep recently viewed" changed: the covers kept follow.
pub(crate) fn recap(device: &Device) {
    commonty_storage::public::trim(&dir(device), cap(device));
}

fn missing() -> &'static Mutex<HashMap<u32, Instant>> {
    static M: OnceLock<Mutex<HashMap<u32, Instant>>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// The store id in "/games/gc/<id>".
pub(crate) fn store_id(path: &str) -> Option<u32> {
    let id = path.strip_prefix("/games/gc/")?;
    (!id.is_empty() && id.len() <= 10 && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.parse().ok()).flatten()
}

/// "/games/gc/<store id>": the cover from this device, else from Steam.
pub(crate) fn cover(device: &Device, path: &str) -> Result<(Vec<u8>, &'static str, bool), String> {
    let id = store_id(path).ok_or("no such cover")?;
    let folder = dir(device);
    if let Some(b) = kept(&folder, id) {
        return Ok((b, "image/jpeg", true));
    }
    if missing().lock().unwrap_or_else(|e| e.into_inner()).get(&id).is_some_and(|at| at.elapsed() < MISSING_AGAIN) {
        return Err("Steam has no cover for it".into());
    }
    let b = fetch(id).inspect_err(|e| {
        if e == "404" { missing().lock().unwrap_or_else(|e| e.into_inner()).insert(id, Instant::now()); }
    })?;
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    commonty_storage::boxes::atomic_write(&folder, &format!("{id}.jpg"), &b, None).map_err(|e| e.to_string())?;
    commonty_storage::public::trim(&folder, cap(device));
    Ok((b, "image/jpeg", true))
}

// a cover kept here, marked used now
fn kept(folder: &Path, id: u32) -> Option<Vec<u8>> {
    let p = folder.join(format!("{id}.jpg"));
    let b = std::fs::read(&p).ok()?;
    let _ = std::fs::File::options().append(true).open(&p).and_then(|f| f.set_modified(SystemTime::now()));
    Some(b)
}

fn fetch(id: u32) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let b = agent.get(&COVER.replace("{}", &id.to_string())).call()
        .map_err(|e| match e { ureq::Error::StatusCode(404) => "404".to_string(), e => e.to_string() })?
        .body_mut().with_config().limit(MOST).read_to_vec().map_err(|e| e.to_string())?;
    if b.len() < 3 || b[..3] != [0xFF, 0xD8, 0xFF] { return Err("not a JPEG".into()); }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_store_id_names_a_cover() {
        assert_eq!(store_id("/games/gc/892970"), Some(892970));
        for bad in ["/games/gc/", "/games/gc/../x", "/games/gc/12a", "/games/gc/99999999999", "/x/gc/1", "/games/gc/1/2"] {
            assert_eq!(store_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_least_recently_used_go_first() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        for (i, age) in [(1, 30), (2, 20), (3, 10)] {
            std::fs::write(d.join(format!("{i}.jpg")), vec![0u8; 100]).unwrap();
            let f = std::fs::File::options().append(true).open(d.join(format!("{i}.jpg"))).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        }
        // the oldest, used again, stays
        assert!(kept(d, 1).is_some());
        commonty_storage::public::trim(d, 200);
        assert!(d.join("1.jpg").exists() && !d.join("2.jpg").exists() && d.join("3.jpg").exists());
    }
}
