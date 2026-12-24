//! The map's tiles (photos.md, Map): the fleet's public planet file
//! (storage.md, Public fleet files), read by ranges from the boxes, every
//! chunk checked against its admin-signed record, kept in a sealed cache on
//! this device, and served to the page as vector tiles through `photo:`.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use commonty_photos_store::pmtiles::{PmTiles, Source};
use commonty_storage::boxes::PieceStore;
use commonty_storage::public::{self, Disk, Pack, Reader, Signed};
use commonty_storage_net::remote::{parse_spec, RemoteStore};
use commonty_app_device::sitting::OfSitting;
use std::sync::{Arc, OnceLock};

/// The public file the map is drawn from.
pub const FILE: &str = "planet.pmtiles";
/// The glyph ranges the app does not ship (every script past Latin, Greek
/// and Cyrillic), one public pack fetched on demand.
pub const GLYPHS: &str = "glyphs.pack";
/// Where the map's "© OpenStreetMap" goes (ODbL): the one address the Map
/// page can open, and only by asking for this one
pub const COPYRIGHT: &str = "https://www.openstreetmap.org/copyright";
// the one folder both files' chunks are kept in, so together they stay
// within the device's recently viewed cap (Settings, cacheMb)
const CACHE_DIR: &str = "cache";

// one budget with Photos' and Movies' recent pictures: what they hold is
// the map's less
fn cap(device: &Device) -> u64 {
    device.settings().cache_mb.saturating_mul(1 << 20).saturating_sub(commonty_app_device::hooks::held_except(device, &["map"]))
}

/// What the map's cache holds on this device, in bytes.
pub fn held(device: &Device) -> u64 {
    std::fs::read_dir(device.dir.join("map").join(CACHE_DIR)).map_or(0, |d| d.filter_map(|e| e.ok()?.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum())
}

struct Src(Arc<Reader>);

impl Source for Src {
    fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, String> { self.0.read(offset, len) }
}

#[derive(Default)]
struct Opened {
    tiles: Option<Arc<PmTiles<Src>>>,
    glyphs: Option<Arc<(Arc<Reader>, Pack)>>,
    // whether the fleet's planet opened, and when that was last asked: a
    // fleet without one is asked again after a while, not at every look
    planet: Option<(bool, std::time::Instant)>,
    // files a newer version of was found while the older was being opened:
    // that opening is used once and not kept
    older: Vec<String>,
}
impl Opened {
    fn newest(&mut self, file: &str) -> bool {
        let had = self.older.len();
        self.older.retain(|f| f != file);
        self.older.len() == had
    }
}
impl OfSitting for Opened {
    const APP: &'static str = "map";
}

/// The admin keys fleet.json lists: the only signers of public records.
pub fn admins() -> Vec<String> {
    let fleet: serde_json::Value = serde_json::from_str(include_str!("../../../fleet/fleet.json")).unwrap_or_default();
    fleet["adminKeys"].as_array().into_iter().flatten().filter_map(|k| k.as_str().map(String::from)).collect()
}

// every box of the fleet, reached as this device, outside any owner's space
fn boxes_of(c: &commonty_storage::client::Client) -> Vec<(String, Arc<dyn PieceStore>)> {
    let signer = c.access().signer;
    c.cat.boxes.iter().filter_map(|b| parse_spec(&b.path))
        .map(|(k, routes)| (hex::encode(k), Arc::new(RemoteStore::new(k, signer.clone(), routes)) as Arc<dyn PieceStore>))
        .collect()
}

fn keep(dir: &std::path::Path, file: &str, s: &Signed) -> Result<(), String> {
    let b = serde_json::to_vec(s).map_err(|e| e.to_string())?;
    commonty_storage::boxes::atomic_write(dir, &format!("{file}.record"), &b, None).map_err(|e| e.to_string())
}

// a public file, read from the boxes through a cache sealed to this device
fn reader(device: &Device, file: &str) -> Result<Arc<Reader>, String> {
    let dir = device.dir.join("map");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (boxes, key) = device.with_client(|c| {
        let boxes = boxes_of(c);
        // the cache's key, sealed to this device's key
        let key = commonty_storage::keys::key_in(&dir, c.device_key().as_ref()).map_err(|e| e.to_string())?;
        Ok((boxes, key))
    })?;
    let admins = admins();
    // the record last read, checked again
    let kept = std::fs::read(dir.join(format!("{file}.record"))).ok()
        .and_then(|b| serde_json::from_slice::<Signed>(&b).ok())
        .and_then(|s| s.open(&admins).ok().map(|r| (s, r)))
        .filter(|(_, r)| r.name == file);
    let record = match kept {
        // drawn from at once; whether the boxes have a newer one is asked
        // behind it, and the next part asked for opens that one
        Some((_, r)) => {
            let (dir, file, version, boxes, sitting) = (dir.clone(), file.to_string(), r.version, boxes.clone(), device.this_sitting());
            std::thread::spawn(move || {
                let Ok((s, n)) = public::newest(&file, &admins, &boxes) else { return };
                if n.version > version && keep(&dir, &file, &s).is_ok() {
                    if let Some(s) = sitting { s.memory(|o: &mut Opened| { o.tiles = None; o.glyphs = None; o.older.push(file); }); }
                }
            });
            r
        }
        None => {
            let (s, r) = public::newest(file, &admins, &boxes).map_err(|e| format!("{file} is not on this fleet yet: {e}"))?;
            keep(&dir, file, &s)?;
            r
        }
    };
    Ok(Arc::new(Reader::new(record, &boxes, Some(Disk { dir: dir.join(CACHE_DIR), cap: cap(device), key: *key }))))
}

fn tiles(device: &Device) -> Result<Arc<PmTiles<Src>>, String> {
    let s = device.this_sitting().ok_or("locked")?;
    if let Some(t) = s.memory(|o: &mut Opened| o.tiles.clone()).ok_or("locked")? {
        return Ok(t);
    }
    let t = Arc::new(PmTiles::open(Src(reader(device, FILE)?))?);
    s.memory(|o: &mut Opened| if o.newest(FILE) { o.tiles = Some(t.clone()) }).ok_or("locked")?;
    Ok(t)
}

fn glyphs(device: &Device) -> Result<Arc<(Arc<Reader>, Pack)>, String> {
    let s = device.this_sitting().ok_or("locked")?;
    if let Some(g) = s.memory(|o: &mut Opened| o.glyphs.clone()).ok_or("locked")? {
        return Ok(g);
    }
    let r = reader(device, GLYPHS)?;
    let g = Arc::new((r.clone(), Pack::open(&r)?));
    s.memory(|o: &mut Opened| if o.newest(GLYPHS) { o.glyphs = Some(g.clone()) }).ok_or("locked")?;
    Ok(g)
}

/// The person changed how much is kept: the cache trimmed to it now, and
/// the map opened again with it.
pub fn recap(device: &Device) {
    if let Some(s) = device.this_sitting() { s.memory(|o: &mut Opened| *o = Opened::default()); }
    public::trim(&device.dir.join("map").join(CACHE_DIR), cap(device));
}

fn zxy(path: &str) -> Result<(u8, u32, u32), String> {
    let mut it = path.split('/');
    let mut num = || it.next().and_then(|s| s.parse::<u32>().ok()).ok_or("no such tile");
    let (z, x, y) = (num()?, num()?, num()?);
    Ok((u8::try_from(z).map_err(|_| "no such tile")?, x, y))
}

/// "<z>/<x>/<y>": that vector tile, empty where the map has none.
pub fn tile(device: &Device, path: &str) -> Result<Vec<u8>, String> {
    let (z, x, y) = zxy(path)?;
    Ok(tiles(device)?.tile(z, x, y)?.unwrap_or_default())
}

// The world at zooms 0 to 4, built in (map/VENDOR): the map the page draws
// while the fleet has no signed planet, so there is always one to pan and
// zoom
static WORLD_FILE: &[u8] = include_bytes!("../map/world.pmtiles");
/// The built-in world's deepest zoom; MapLibre draws past it from these.
pub const WORLD_ZOOM: u8 = 4;
struct World(&'static [u8]);
impl Source for World {
    fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        let at = usize::try_from(offset).map_err(|_| "past the world")?;
        let end = at.checked_add(usize::try_from(len).map_err(|_| "past the world")?).ok_or("past the world")?;
        self.0.get(at..end).map(<[u8]>::to_vec).ok_or_else(|| "past the world".into())
    }
}
fn world() -> Result<&'static PmTiles<World>, String> {
    static W: OnceLock<Result<PmTiles<World>, String>> = OnceLock::new();
    W.get_or_init(|| PmTiles::open(World(WORLD_FILE))).as_ref().map_err(Clone::clone)
}

/// "<z>/<x>/<y>" of the built-in world, empty where it has none.
pub fn world_tile(path: &str) -> Result<Vec<u8>, String> {
    let (z, x, y) = zxy(path)?;
    if z > WORLD_ZOOM { return Ok(Vec::new()); }
    Ok(world()?.tile(z, x, y)?.unwrap_or_default())
}

const PLANET_ASKED_AGAIN: std::time::Duration = std::time::Duration::from_secs(300);

/// Whether the fleet's signed planet is there to draw from; if not, the
/// page draws the built-in world.
pub fn planet(device: &Device) -> bool {
    let Some(s) = device.this_sitting() else { return false };
    if let Some((had, at)) = s.memory(|o: &mut Opened| o.planet).flatten() {
        if had || at.elapsed() < PLANET_ASKED_AGAIN { return had; }
    }
    let has = tiles(device).is_ok();
    s.memory(|o: &mut Opened| o.planet = Some((has, std::time::Instant::now())));
    has
}

// %XX back to bytes, for a font's name in an address
fn unescape(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// "<font stack>/<from>-<to>.pbf": that glyph range from the pack, empty
/// where it has none (MapLibre then leaves those labels out).
pub fn glyph(device: &Device, path: &str) -> Result<Vec<u8>, String> {
    let name = unescape(path).ok_or("no such glyphs")?;
    let g = glyphs(device)?;
    Ok(g.1.get(&g.0, &name)?.unwrap_or_default())
}

const WEEK: u64 = 7 * 86400;
static CHECKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the last weekly check found, kept in map/checked.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Checked {
    at: u64,
    // each file: its version, pieces put back, chunks not whole
    files: Vec<(String, u64, usize, usize)>,
    #[serde(default)]
    error: Option<String>,
}

fn checked(device: &Device) -> Option<Checked> {
    serde_json::from_slice(&std::fs::read(device.dir.join("map").join("checked")).ok()?).ok()
}

/// The weekly check of the fleet's public files (storage.md, Public fleet
/// files: Repair), on a computer, after an unlock, needing no key: every
/// piece's presence on the box its record names, and any missing one put
/// back from the other two. What it found shows on the Map page.
pub fn weekly(device: &Device, now: u64) {
    if cfg!(mobile) || checked(device).is_some_and(|c| now.saturating_sub(c.at) < WEEK) { return; }
    if CHECKING.swap(true, std::sync::atomic::Ordering::SeqCst) { return; }
    let Ok(boxes) = device.with_client(|c| Ok(boxes_of(c))) else { CHECKING.store(false, std::sync::atomic::Ordering::SeqCst); return };
    let dir = device.dir.join("map");
    std::thread::spawn(move || {
        let admins = admins();
        let mut found = Checked { at: now, ..Default::default() };
        for file in [FILE, GLYPHS] {
            match public::newest(file, &admins, &boxes) {
                Ok((signed, r)) => {
                    let (fixed, bad) = public::recheck(&signed, false, &boxes, &|_| {});
                    if bad > 0 { eprintln!("map: {bad} chunks of {file} could not be made whole"); }
                    found.files.push((file.to_string(), r.version, fixed, bad));
                }
                // not put up yet is not a fault of the boxes
                Err(e) => found.error = Some(e),
            }
        }
        if let Ok(b) = serde_json::to_vec(&found) {
            let _ = std::fs::create_dir_all(&dir).and_then(|_| commonty_storage::boxes::atomic_write(&dir, "checked", &b, None));
        }
        CHECKING.store(false, std::sync::atomic::Ordering::SeqCst);
    });
}

/// For the Map page: what the last weekly check found, and whether the
/// fleet's planet is there. The map comes with the release (storage.md,
/// Public fleet files: Delivery); nothing about it is signed here.
pub fn status(device: &Device) -> Result<serde_json::Value, String> {
    let check = checked(device).map(|c| {
        let bad: usize = c.files.iter().map(|f| f.3).sum();
        serde_json::json!({ "at": c.at, "bad": bad, "fixed": c.files.iter().map(|f| f.2).sum::<usize>() })
    });
    Ok(serde_json::json!({ "check": check, "planet": planet(device) }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn font_names_come_back_from_addresses() {
        assert_eq!(super::unescape("Noto%20Sans%20Regular/19968-20223.pbf").as_deref(), Some("Noto Sans Regular/19968-20223.pbf"));
        assert_eq!(super::unescape("bad%2"), None);
        assert_eq!(super::unescape("bad%zz"), None);
    }
}

#[cfg(test)]
mod world_tests {
    // the Map page with no planet on the fleet (David 2026-12-14: a blank
    // map in 0.13): the built-in world has every tile from zoom 0 to 4,
    // land drawn in each, and nothing past it
    #[test]
    fn the_built_in_world_draws_with_no_planet() {
        let w = super::world().unwrap();
        assert_eq!((w.header.min_zoom, w.header.max_zoom, w.header.tile_type), (0, super::WORLD_ZOOM, 1));
        for z in 0..=super::WORLD_ZOOM {
            for x in 0..1u32 << z {
                for y in 0..1u32 << z {
                    let t = super::world_tile(&format!("{z}/{x}/{y}")).unwrap();
                    // every tile's layers are named in it; the world's has earth and water
                    assert!(t.windows(5).any(|w| w == b"earth") || t.windows(5).any(|w| w == b"water"), "{z}/{x}/{y}");
                }
            }
        }
        let top = super::world_tile("0/0/0").unwrap();
        assert!(top.windows(5).any(|w| w == b"earth") && top.windows(5).any(|w| w == b"water"));
        assert!(super::world_tile("5/0/0").unwrap().is_empty());
        for bad in ["", "0/0", "x/0/0", "0/1/0", "300/0/0"] { assert!(super::world_tile(bad).map_or(true, |t| t.is_empty()), "{bad}"); }
    }
}
