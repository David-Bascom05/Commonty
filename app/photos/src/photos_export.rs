//! The library exported as zips (photos.md, Exporting the library): which
//! photos, where each lies in the zips, and the work of writing them, which
//! goes on where it stopped. What a zip holds is core/photos/core, export.
//! The list of an export is sealed on this device, so that a lock, a closed
//! app or a disk pulled out costs nothing that was written.
use crate::photos::{edited_file, library_of, whole_edit, PhotosExt, Store};
use crate::photos_albums::PhotosAlbumsExt;
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_photos_core::export::{self as form, names, original, xmp, zip::{self, Zip}, Library, Missing, Photo};
use commonty_photos_core::{fingerprint, index, library::{self, Item}};
use commonty_photos_store::library::{read_original, Blobs, Photos};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{Cursor, Error, ErrorKind, Read, Result as Io};
use std::path::PathBuf;
use std::sync::Mutex;

const KEPT: &str = "export";
// so many photos in a row that cannot be read: it is no longer the photos
const AWAY: usize = 20;
type Id = [u8; 32];

/// What the person chose.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    /// the folder the zips go to
    pub to: PathBuf,
    /// one album, one year, or these; else the whole library
    pub album: Option<String>,
    pub year: Option<i32>,
    pub ids: Vec<String>,
    /// how large a zip may be, in bytes; 0: all in one
    pub size: u64,
    /// the photos of an album in its folder, not by month
    pub folders: bool,
    pub hidden: bool,
    /// who is on a photo, beside it
    pub people: bool,
}

// one photo of the export, and its names in the zips
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Row {
    id: String,
    file: String,
    edited: String,
    xmp: String,
    /// another person's, in this shared album
    #[serde(default, skip_serializing_if = "Option::is_none")]
    album: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Plan {
    ask: Ask,
    name: String,
    made: i64,
    rows: Vec<Row>,
    // the photos of each zip that is whole, by their place in `rows`
    zips: Vec<Vec<usize>>,
    // the person stopped it: it goes on when they say so
    paused: bool,
    over: bool,
    missing: Vec<Missing>,
    // in Trash, deleted or hidden since it began
    gone: usize,
}

#[derive(Clone, Default)]
struct Now { running: bool, stop: bool, done: usize, stage: String, plan: Option<Plan>, to: Option<PathBuf> }
impl OfSitting for Now {
    const APP: &'static str = "photos";
}
/// The folder the person picked, in the system's own dialog; the page only
/// says which it is, and an export goes to no other.
pub fn picked(device: &Device, to: Option<PathBuf>) -> Result<Value, String> {
    device.photos_unlocked()?;
    let s = device.this_sitting().ok_or("locked")?;
    let to = s.memory(|n: &mut Now| { if to.is_some() { n.to = to; } n.to.clone() }).ok_or("locked")?;
    Ok(json!({ "folder": to }))
}

/// What the page asks (export.js).
pub fn asked(device: &Device, what: &str, action: &Value, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Value, String> {
    let ask = || -> Result<Ask, String> {
        let to = device.this_sitting().and_then(|s| s.memory(|n: &mut Now| n.to.clone())).flatten().unwrap_or_default();
        Ok(Ask { to, ..serde_json::from_value(action.clone()).map_err(|e| e.to_string())? })
    };
    match what {
        "exportLook" => look(device, &ask()?),
        "exportStart" => start(device, ask()?, pin).map(|n| json!({ "photos": n })),
        "exportState" => state(device),
        "exportStop" => stop(device),
        "exportAgain" => again(device),
        "exportForget" => forget(device),
        _ => Err("unknown action".into()),
    }
}

// one export at a time: the last sitting's ends at its next step
static ONE: Mutex<()> = Mutex::new(());

fn kept(device: &Device) -> Result<Option<Plan>, String> {
    let s = device.this_sitting().ok_or("locked")?;
    if let Some(p) = s.memory(|n: &mut Now| n.plan.clone()).ok_or("locked")? { return Ok(Some(p)); }
    let bytes = library_of(device)?.read().local(KEPT)?.filter(|b| !b.is_empty());
    let p: Option<Plan> = bytes.map(|b| serde_json::from_slice(&b)).transpose().map_err(|e| format!("the export's list does not read: {e}"))?;
    s.memory(|n: &mut Now| n.plan.clone_from(&p));
    Ok(p)
}
fn keep(device: &Device, p: Option<&Plan>) -> Result<(), String> {
    let bytes = p.map(serde_json::to_vec).transpose().map_err(|e| e.to_string())?.unwrap_or_default();
    library_of(device)?.read().put_local(KEPT, &bytes)?;
    device.this_sitting().ok_or("locked")?.memory(|n: &mut Now| n.plan = p.cloned()).ok_or_else(|| "locked".into())
}

// The library's own photos that were asked for, in the order they were taken.
// Trash never; Hidden only where it was ticked. A moving half goes with its
// photo, and is where that is.
fn chosen<'a>(lib: &'a Photos, ask: &Ask) -> Result<Vec<&'a Item>, String> {
    let album: Option<BTreeSet<Id>> = match &ask.album {
        Some(a) => Some(lib.albums_shown(ask.hidden).into_iter().find(|(k, _, _)| k == a).ok_or("no such album")?.2.into_iter().collect()),
        None => None,
    };
    let ids: Option<BTreeSet<Id>> = (!ask.ids.is_empty()).then(|| ask.ids.iter().filter_map(|i| fingerprint::parse(i)).collect());
    let l = lib.library();
    let mut out: Vec<&Item> = l.items.values().filter(|i| {
        let of = l.lead(i).unwrap_or(i);
        i.trashed.is_none() && of.trashed.is_none() && (ask.hidden || !i.hidden && !of.hidden)
            && album.as_ref().is_none_or(|a| a.contains(&of.id)) && ids.as_ref().is_none_or(|a| a.contains(&of.id))
            && ask.year.is_none_or(|y| year(of.taken, of.offset_minutes) == i64::from(y))
    }).collect();
    out.sort_by_key(|i| (i.taken, i.id));
    Ok(out)
}
fn year(taken: i64, offset: i16) -> i64 { index::civil(taken.saturating_add(i64::from(offset) * 60).div_euclid(86_400)).0 }

/// What an export would hold: how many photos, and their size. Of the hidden
/// ones nothing is said, not how many there are: that is behind the PIN.
pub fn look(device: &Device, ask: &Ask) -> Result<Value, String> {
    device.photos_unlocked()?;
    let p = library_of(device)?;
    let lib = p.read();
    let all = chosen(&lib, &Ask { hidden: false, ..ask.clone() })?;
    let years: BTreeSet<i64> = lib.timeline().iter().map(|i| year(i.taken, i.offset_minutes)).collect();
    Ok(json!({ "photos": all.len(), "bytes": all.iter().map(|i| i.bytes).sum::<u64>(), "people": lib.timeline().iter().any(|i| i.people().next().is_some()), "years": years.into_iter().rev().collect::<Vec<_>>(),
        "albums": lib.albums_shown(false).into_iter().map(|(id, name, _)| json!({ "id": id, "name": name })).collect::<Vec<_>>() }))
}

/// Begun: how many photos there are to write. `pin` is asked for where
/// hidden ones come along.
pub fn start(device: &Device, ask: Ask, pin: &Option<zeroize::Zeroizing<String>>) -> Result<usize, String> {
    let plan = begin(device, ask, pin)?;
    let count = plan.rows.len();
    device.behind("photos", |s| run(s.device(), s));
    Ok(count)
}

fn begin(device: &Device, ask: Ask, pin: &Option<zeroize::Zeroizing<String>>) -> Result<Plan, String> {
    device.photos_unlocked()?;
    if kept(device)?.is_some_and(|p| !p.over) { return Err("another export is not at its end".into()); }
    if !ask.to.is_absolute() || !ask.to.is_dir() { return Err("choose a folder".into()); }
    if ask.hidden { device.ask_again(pin)?; }
    let made = now() as i64;
    let mut plan = Plan { name: free(&ask, made)?, made, ..Plan::default() };
    let whole = ask.album.is_none() && ask.ids.is_empty();
    let theirs = if whole { shared_albums(device) } else { Vec::new() };
    let (p, mut told) = (library_of(device)?, names::Names::default());
    {
        let lib = p.read();
        let mut album_of: HashMap<Id, String> = HashMap::new();
        if ask.folders {
            let mut folders = names::Names::default();
            for (_, name, items) in lib.albums_shown(ask.hidden) {
                let folder = folders.apart(&format!("Albums/{}", names::folder(&name, "Album")));
                for i in items { album_of.entry(i).or_insert_with(|| folder.clone()); }
            }
        }
        for i in chosen(&lib, &ask)? {
            let of = lib.library().lead(i).unwrap_or(i);
            let folder = album_of.get(&of.id).cloned().unwrap_or_else(|| format!("Photos/{}", names::month(library::entry(of).month())));
            let folder = if i.hidden || of.hidden { format!("Hidden/{}", folder.trim_start_matches("Photos/")) } else { folder };
            let (file, edited, xmp) = names::bundle(&mut told, &folder, &i.name, i.media == 2);
            plan.rows.push(Row { id: hex::encode(i.id), file, edited, xmp, album: None });
        }
    }
    let mut seen: BTreeSet<String> = plan.rows.iter().map(|r| r.id.clone()).collect();
    for a in &theirs {
        for e in a.entries.iter().filter(|e| e.by != "You" && ask.year.is_none_or(|y| year(e.taken, 0) == i64::from(y))) {
            if p.read().library().items.contains_key(&e.id) || !seen.insert(e.id.clone()) { continue; }
            let day = index::civil(e.taken.div_euclid(86_400));
            let folder = format!("Photos/{}", names::month(day.0.clamp(0, 9999) as u32 * 100 + day.1 as u32));
            let end = match e.kind.as_str() { "jpeg" => "jpg", "video" => "mp4", "rawtiff" => "dng", "other" | "" => "bin", k => k };
            let (file, edited, xmp) = names::bundle(&mut told, &folder, &format!("{}.{end}", &e.id[..12.min(e.id.len())]), false);
            plan.rows.push(Row { id: e.id.clone(), file, edited, xmp, album: Some(a.album.clone()) });
        }
    }
    if plan.rows.is_empty() { return Err("there are no photos to export".into()); }
    plan.ask = ask;
    keep(device, Some(&plan))?;
    fresh(device);
    Ok(plan)
}

// a name none of whose files is there yet
fn free(ask: &Ask, made: i64) -> Result<String, String> {
    let day = form::when(made, 0);
    let base = format!("Commonty Photos {}", &day[..10]);
    let there = std::fs::read_dir(&ask.to).and_then(|all| all.map(|e| e.map(|e| e.file_name().to_string_lossy().to_lowercase())).collect::<std::io::Result<Vec<_>>>()).map_err(|e| format!("the folder cannot be read: {e}"))?;
    Ok((1..).map(|n| if n == 1 { base.clone() } else { format!("{base} ({n})") })
        .find(|n| { let n = n.to_lowercase(); !there.iter().any(|t| t.strip_prefix(&n).is_some_and(|r| r.starts_with('.') || r.starts_with('-'))) }).unwrap_or(base))
}

/// The albums others share with this account, as this device last saw them,
/// after a look whether that is still so.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Theirs { album: String, name: String, entries: Vec<Their> }
#[derive(Default, Deserialize)]
#[serde(default)]
struct Their { id: String, by: String, taken: i64, kind: String, width: u32, height: u32, duration: u32 }
fn shared_albums(device: &Device) -> Vec<Theirs> {
    let _ = device.shared_refresh().map_err(|e| eprintln!("photos: shared albums are exported as last seen: {e}"));
    device.shared_cache_get("albums").and_then(|l| l.as_array().cloned()).unwrap_or_default().iter()
        .filter_map(|a| a["album"].as_str().and_then(|a| device.shared_cache_get(&format!("a/{a}"))))
        .filter_map(|v| serde_json::from_value(v).ok()).collect()
}

/// It ends at its next step, and goes on when the person says so.
pub fn stop(device: &Device) -> Result<Value, String> {
    device.photos_unlocked()?;
    device.this_sitting().ok_or("locked")?.memory(|n: &mut Now| n.stop = n.running).ok_or("locked")?;
    state(device)
}

/// Gone on with, by the person; one at its end is looked through again for
/// what could not be read.
pub fn again(device: &Device) -> Result<Value, String> {
    device.photos_unlocked()?;
    let mut p = kept(device)?.ok_or("there is no export")?;
    if running(device) { return Err("it is already going on".into()); }
    if p.over { return Err("it is at its end".into()); }
    p.paused = false;
    keep(device, Some(&p))?;
    fresh(device);
    device.behind("photos", |s| run(s.device(), s));
    state(device)
}

/// Let go: what is whole stays where it is, the zip half written goes.
pub fn forget(device: &Device) -> Result<Value, String> {
    device.photos_unlocked()?;
    if running(device) { return Err("stop it first".into()); }
    if let Some(p) = kept(device)?.filter(|p| !p.over) {
        match std::fs::remove_file(part(&p)) { Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.to_string()), _ => {} }
    }
    keep(device, None)?;
    device.this_sitting().ok_or("locked")?.memory(|n: &mut Now| *n = Now { to: n.to.take(), ..Now::default() });
    state(device)
}

/// After an unlock: one that a lock or the app's end stopped goes on.
pub fn go_on(device: &Device) {
    if device.photos_unlocked().is_err() || !crate::photos::used_here(device) || running(device) { return; }
    match kept(device) {
        Ok(Some(p)) if !p.over && !p.paused => { device.behind("photos", |s| run(s.device(), s)); }
        Ok(_) => {}
        Err(e) => eprintln!("photos: {e}"),
    }
}

// how the last one ended is not said of this one
fn fresh(device: &Device) { if let Some(s) = device.this_sitting() { s.memory(|n: &mut Now| n.stage.clear()); } }
fn running(device: &Device) -> bool { device.this_sitting().and_then(|s| s.memory(|n: &mut Now| n.running)).unwrap_or(false) }

/// The same for a program: nothing of an export with hidden photos in it,
/// whose count and names would tell of them.
pub fn state_for_program(device: &Device) -> Result<Value, String> {
    device.photos_unlocked()?;
    if kept(device)?.is_some_and(|p| p.ask.hidden) { return Err("the person is exporting hidden photos: ask again when that is cleared".into()); }
    state(device)
}

pub fn state(device: &Device) -> Result<Value, String> {
    device.photos_unlocked()?;
    let p = kept(device)?;
    let n = device.this_sitting().and_then(|s| s.memory(|n: &mut Now| Now { plan: None, ..n.clone() })).unwrap_or_default();
    let Some(p) = p else { return Ok(json!({ "there": false, "running": false })) };
    let whole: usize = p.zips.iter().map(Vec::len).sum();
    Ok(json!({ "there": true, "running": n.running, "over": p.over, "total": p.rows.len(), "done": if n.running { n.done } else { whole }, "written": whole, "gone": p.gone,
        "missing": p.missing.iter().take(200).collect::<Vec<_>>(), "missed": p.missing.len(), "stage": n.stage,
        "folder": p.ask.to, "zips": (1..=p.zips.len()).map(|z| file(&p, z).file_name().map(|f| f.to_string_lossy().into_owned())).collect::<Vec<_>>() }))
}

fn file(p: &Plan, zip: usize) -> PathBuf { p.ask.to.join(if p.ask.size == 0 { format!("{}.zip", p.name) } else { format!("{}-{zip}.zip", p.name) }) }
fn part(p: &Plan) -> PathBuf {
    let mut f = file(p, p.zips.len() + 1).into_os_string();
    f.push(".part");
    f.into()
}

// what stops an export: a word for the person, and it goes on later
struct Later(String);
impl From<String> for Later { fn from(e: String) -> Later { Later(e) } }

fn run(device: &Device, s: &Sitting) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(Some(mut plan)) = kept(device) else { return };
    if plan.over || plan.paused { return; }
    let begun = s.memory(|n: &mut Now| !n.running && { (n.running, n.stop, n.stage) = (true, false, "Exporting".into()); true });
    if begun != Some(true) { return; }
    let out = write(device, s, &mut plan);
    if !s.now() || device.photos_unlocked().is_err() { return; }
    let stage = match out {
        Ok(true) => { plan.over = true; "Done".to_string() }
        Ok(false) => { plan.paused = true; "Stopped".into() }
        Err(Later(e)) => e,
    };
    if let Err(e) = keep(device, Some(&plan)) { eprintln!("photos: the export's list was not kept: {e}"); }
    s.memory(|n: &mut Now| (n.running, n.stage) = (false, stage));
}

// the zip being written: its photos so far, by their place in the plan
type Written = Vec<(usize, Photo)>;
struct Open { zip: Zip<File>, photos: Written, side: u64 }

// whether it came to its end, or the person stopped it
fn write(device: &Device, s: &Sitting, plan: &mut Plan) -> Result<bool, Later> {
    let going = || s.now() && device.photos_unlocked().is_ok() && s.memory(|n: &mut Now| n.stop) == Some(false);
    if !plan.ask.to.is_dir() { return Err(Later("The folder is not there".into())); }
    let albums = Albums::of(device, plan)?;
    // the last one was whole, and the app ended before it was noted
    let whole = file(plan, plan.zips.len() + 1);
    if whole.exists() && !part(plan).exists() {
        let (_, found) = there(device, plan, &albums, File::open(&whole).map_err(disk)?, false)?;
        if found.is_empty() { return Err(Later(format!("{} is there already", whole.display()))); }
        plan.zips.push(found.into_iter().map(|(n, _)| n).collect());
        keep(device, Some(plan))?;
    }
    let mut open = resume(device, plan, &albums)?;
    let mut left: Vec<usize> = {
        let done: BTreeSet<usize> = plan.zips.iter().flatten().copied().chain(open.photos.iter().map(|p| p.0)).collect();
        (0..plan.rows.len()).filter(|n| !done.contains(n)).collect()
    };
    (plan.gone, plan.missing) = (0, Vec::new());
    let told = |plan: &Plan, open: &Open| { let d = plan.zips.iter().map(Vec::len).sum::<usize>() + open.photos.len() + plan.gone; s.memory(|n: &mut Now| n.done = d); };
    // one that is not read now is tried once more when the others are done
    for last in [false, true] {
        let (mut again, mut in_a_row) = (Vec::new(), 0);
        for n in std::mem::take(&mut left) {
            if !going() { return Ok(false); }
            let Some(one) = One::of(device, plan, &albums, n)? else { plan.gone += 1; told(plan, &open); continue };
            match one.write(device, plan, &albums, n, &mut open) {
                Ok(()) => in_a_row = 0,
                Err(No::Source(why)) => {
                    in_a_row += 1;
                    if in_a_row >= AWAY { return Err(Later("Waiting for your boxes".into())); }
                    if last { plan.missing.push(Missing { file: plan.rows[n].file.clone(), why }); } else { again.push(n); }
                }
                Err(No::There(e)) => return Err(disk(e)),
                Err(No::Stop(e)) => return Err(Later(e)),
            }
            told(plan, &open);
        }
        left = again;
    }
    if !open.photos.is_empty() || !plan.missing.is_empty() || plan.zips.is_empty() { finish(device, plan, &albums, open)?; }
    // begun for what is no longer to be written
    else { std::fs::remove_file(part(plan)).map_err(disk)?; }
    Ok(true)
}

fn disk(e: Error) -> Later {
    Later(match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "There is no room left where it goes".into(),
        ErrorKind::NotFound => "The folder is not there".into(),
        ErrorKind::FileTooLarge => "That disk takes no file of this size: choose smaller zips".into(),
        _ => format!("It was not written: {e}"),
    })
}

fn begin_zip(plan: &Plan, albums: &Albums) -> Result<Open, Later> {
    let f = File::options().create_new(true).read(true).write(true).open(part(plan)).map_err(disk)?;
    Ok(Open { zip: Zip::begin(f), photos: Vec::new(), side: albums.cost(plan) })
}

// the zip that was half way, as far as it is whole and as the library is now
fn resume(device: &Device, plan: &Plan, albums: &Albums) -> Result<Open, Later> {
    let path = part(plan);
    if !path.exists() { return begin_zip(plan, albums); }
    let f = File::options().read(true).write(true).open(&path).map_err(disk)?;
    let (zip, photos) = there(device, plan, albums, f, true)?;
    let side = albums.cost(plan) + photos.iter().map(|(_, p)| side(p)).sum::<u64>();
    Ok(Open { zip, photos, side })
}

// what is in a zip of this export: each photo with all that lies beside it.
// From the first that is not as it would be written now, it is left out
fn there(device: &Device, plan: &Plan, albums: &Albums, f: File, cut: bool) -> Result<(Zip<File>, Written), Later> {
    let mut sums: Vec<(String, Sha256)> = Vec::new();
    let mut zip = Zip::go_on(f, &mut |f, at| if cut { f.set_len(at) } else { Ok(()) }, &mut |e, b| {
        if sums.last().is_none_or(|l| l.0 != e.name) { sums.push((e.name.clone(), Sha256::new())); }
        if let Some(l) = sums.last_mut() { l.1.update(b); }
    }).map_err(disk)?;
    let mut sum: HashMap<String, String> = sums.into_iter().map(|(n, h)| (n, hex::encode(h.finalize()))).collect();
    let row_of: HashMap<&str, usize> = plan.rows.iter().enumerate().map(|(n, r)| (r.file.as_str(), n)).collect();
    let names: Vec<String> = zip.entries().iter().map(|e| e.name.clone()).collect();
    let (mut photos, mut at) = (Vec::new(), 0);
    while let Some(n) = names.get(at).and_then(|n| row_of.get(n.as_str())) {
        let row = &plan.rows[*n];
        let Some(mut one) = One::of(device, plan, albums, *n)? else { break };
        let beside: Vec<&String> = if one.photo.edits.is_some() && one.item.as_ref().is_some_and(|i| i.media != 1) { vec![&row.file, &row.edited, &row.xmp] } else { vec![&row.file, &row.xmp] };
        if !names[at..].iter().zip(&beside).all(|(a, b)| a == *b) || names.len() - at < beside.len() { break; }
        if beside.len() == 3 { one.photo.edited = Some(row.edited.clone()); }
        if sum.get(&row.xmp) != Some(&hex::encode(Sha256::digest(xmp::of(&one.photo)))) { break; }
        // (an empty file has no bytes to be seen)
        one.photo.sha256 = sum.remove(&row.file).unwrap_or_else(|| hex::encode(Sha256::digest([])));
        at += beside.len();
        photos.push((*n, one.photo));
    }
    zip.back_to(at);
    Ok((zip, photos))
}

// about what a photo's lines in library.json and photos.csv take
fn side(p: &Photo) -> u64 { serde_json::to_vec(p).map_or(0, |b| b.len() as u64) * 2 + 600 }

// why a photo was not written: it does not read, the disk it goes to, or
// this device itself
enum No { Source(String), There(Error), Stop(String) }

// a source's own errors told from the disk's that is written to
struct Source<'a> { r: &'a mut dyn Read, failed: Option<String>, sha: Sha256, blake: blake3::Hasher }
impl Read for Source<'_> {
    fn read(&mut self, buf: &mut [u8]) -> Io<usize> {
        let n = self.r.read(buf).inspect_err(|e| self.failed = Some(e.to_string()))?;
        self.sha.update(&buf[..n]);
        self.blake.update(&buf[..n]);
        Ok(n)
    }
}

// one photo as it is now
struct One { photo: Photo, item: Option<Item> }

impl One {
    // none: it is no longer one that was asked for
    fn of(device: &Device, plan: &Plan, albums: &Albums, n: usize) -> Result<Option<One>, Later> {
        let row = &plan.rows[n];
        let mut photo;
        let item = if row.album.is_some() {
            let Some(p) = albums.theirs.get(&row.id) else { return Ok(None) };
            photo = p.clone();
            None
        } else {
            let p = library_of(device)?;
            let lib = p.read();
            let Some(i) = fingerprint::parse(&row.id).and_then(|i| lib.library().get(&i)) else { return Ok(None) };
            let of = lib.library().lead(i).unwrap_or(i);
            if [i, of].iter().any(|i| i.trashed.is_some() || i.hidden && !plan.ask.hidden) { return Ok(None); }
            photo = Photo::of(i);
            Some(i.clone())
        };
        // names stay here unless the person ticked them (photos.md, People)
        if !plan.ask.people { photo.people.clear(); }
        photo.file.clone_from(&row.file);
        photo.albums = albums.names.get(&row.id).cloned().unwrap_or_default();
        if let Some(i) = &item {
            // whole, as the entry may hold less of it; a film's is not drawn
            photo.edits = if i.media == 1 { i.edits.clone() } else { whole_edit(device, i).unwrap_or_else(|_| i.edits.clone()) };
        }
        Ok(Some(One { photo, item }))
    }

    fn write(mut self, device: &Device, plan: &mut Plan, albums: &Albums, n: usize, open: &mut Open) -> Result<(), No> {
        let row = plan.rows[n].clone();
        let store = Store(device);
        let range: Box<dyn Fn(u64, u64) -> Result<Vec<u8>, String> + '_> = match (&row.album, &self.item) {
            (Some(a), _) => device.shared_kept(a, &row.id).map_err(No::Source)?,
            (None, Some(i)) => {
                let at = library_of(device).and_then(|p| p.read().original_at(&i.id, true)).map_err(No::Source)?;
                Box::new(move |from, len| store.get_range(&at, from, len))
            }
            (None, None) => return Err(No::Source("no such photo".into())),
        };
        let edit = match &self.item {
            Some(i) if i.media != 1 => whole_edit(device, i).map_err(No::Source)?,
            _ => None,
        };
        let in_parts = original::open(&*range).map_err(No::Source)?;
        // one that is drawn on, or that is only rebuilt whole, is held
        let mut held: Option<Vec<u8>> = None;
        let (len, hash, mut reader): (u64, Id, Box<dyn Read + '_>) = match in_parts {
            Some(mut o) if edit.is_some() => {
                let mut b = Vec::new();
                o.read_to_end(&mut b).map_err(|e| No::Source(e.to_string()))?;
                let (len, hash) = (o.len, o.hash);
                held = Some(b);
                (len, hash, Box::new(std::io::empty()))
            }
            Some(o) => (o.len, o.hash, Box::new(o)),
            None => {
                // (it is compared with its own hash as it is rebuilt)
                let b = match (&row.album, &self.item) {
                    (Some(a), _) => device.shared_original(a, &row.id).map(|x| x.1),
                    (None, Some(i)) => library_of(device).and_then(|p| p.read().original_at(&i.id, true)).and_then(|at| read_original(&Store(device), &at)),
                    (None, None) => Err("no such photo".into()),
                }.map_err(No::Source)?;
                let x = (b.len() as u64, *blake3::hash(&b).as_bytes());
                held = Some(b);
                (x.0, x.1, Box::new(std::io::empty()))
            }
        };
        let edited = match (&edit, &self.item, &held) {
            (Some(r), Some(i), Some(b)) => match edited_file(device, i, b, r) {
                Ok(e) => { self.photo.edited = Some(row.edited.clone()); Some(e) }
                // the photo itself comes along all the same
                Err(e) => { plan.missing.push(Missing { file: row.edited.clone(), why: e }); None }
            },
            _ => None,
        };
        self.photo.bytes = len;
        let beside = xmp::of(&self.photo);
        let more = zip::cost(&row.file, len) + edited.as_ref().map_or(0, |e| zip::cost(&row.edited, e.len() as u64)) + zip::cost(&row.xmp, beside.len() as u64) + side(&self.photo);
        // it would not fit: the zip is at its end, and this one in the next
        if plan.ask.size > 0 && !open.photos.is_empty() && open.zip.len() + open.side + more > plan.ask.size {
            let missing = std::mem::take(&mut plan.missing);
            let next = Plan { zips: plan.zips.iter().cloned().chain([Vec::new()]).collect(), rows: plan.rows.clone(), ask: plan.ask.clone(), name: plan.name.clone(), ..Plan::default() };
            let full = std::mem::replace(open, begin_zip(&next, albums).map_err(|e| No::Stop(e.0))?);
            let done = finish(device, plan, albums, full);
            plan.missing = missing;
            done.map_err(|e| No::Stop(e.0))?;
        }
        let (count, taken, offset) = (open.zip.entries().len(), self.photo.taken_seconds, self.photo.offset_minutes);
        let mut whole = held.as_ref().map(Cursor::new);
        let r: &mut dyn Read = match &mut whole { Some(c) => c, None => &mut *reader };
        let mut from = Source { r, failed: None, sha: Sha256::new(), blake: blake3::Hasher::new() };
        if let Err(e) = open.zip.add(&row.file, taken, offset, len, &mut from) {
            return Err(from.failed.map_or(No::There(e), No::Source));
        }
        if from.blake.finalize().as_bytes() != &hash { open.zip.back_to(count); return Err(No::Source("it is damaged where it is kept".into())); }
        self.photo.sha256 = hex::encode(from.sha.finalize());
        let all = [edited.map(|e| (&row.edited, e)), Some((&row.xmp, beside))];
        for (name, b) in all.into_iter().flatten() {
            if let Err(e) = open.zip.add(name, taken, offset, b.len() as u64, &mut &b[..]) { open.zip.back_to(count); return Err(No::There(e)); }
        }
        open.side += side(&self.photo);
        open.photos.push((n, self.photo));
        Ok(())
    }
}

// The zip at its end: its lists written, all of it read back and each photo
// compared with its hash, and only then given its name
fn finish(device: &Device, plan: &mut Plan, albums: &Albums, mut open: Open) -> Result<(), Later> {
    let (n, path) = (plan.zips.len() + 1, part(plan));
    let l = Library {
        form: form::FORM.into(), version: form::VERSION, made: form::when(plan.made, 0), zip: n as u32,
        photos: open.photos.iter().map(|p| p.1.clone()).collect(), albums: albums.all.clone(), missing: plan.missing.clone(),
    };
    for (name, b) in form::side_files(&l, &|id| albums.files.get(id).cloned())? { open.zip.add(&name, plan.made, 0, b.len() as u64, &mut &b[..]).map_err(disk)?; }
    let wrote = open.zip.entries().len();
    let (mut f, len) = open.zip.finish().map_err(disk)?;
    f.set_len(len).and_then(|()| f.sync_all()).map_err(disk)?;
    let want: HashMap<&str, &str> = l.photos.iter().map(|p| (p.file.as_str(), p.sha256.as_str())).collect();
    let mut sums: HashMap<String, Sha256> = HashMap::new();
    let back = zip::walk(&mut f, &mut |e, b| if want.contains_key(e.name.as_str()) { sums.entry(e.name.clone()).or_default().update(b); }).map_err(disk)?.0.len();
    let same = |(file, sha): (&&str, &&str)| hex::encode(sums.get(*file).cloned().unwrap_or_default().finalize()) == **sha;
    // what is whole of it stays, the rest is written again when it goes on
    if back != wrote || !want.iter().all(same) { return Err(Later("The disk did not keep what was written to it".into())); }
    drop(f);
    let to = file(plan, n);
    // never over another's
    if to.exists() { return Err(Later(format!("{} is there already", to.display()))); }
    std::fs::rename(&path, &to).map_err(disk)?;
    plan.zips.push(open.photos.into_iter().map(|p| p.0).collect());
    Ok(keep(device, Some(plan))?)
}

// The albums as they are now, of the photos that are exported, each photo's
// albums by name, and what is known of other people's photos
struct Albums { all: Vec<form::Album>, names: BTreeMap<String, Vec<String>>, files: HashMap<String, String>, theirs: HashMap<String, Photo> }

impl Albums {
    fn of(device: &Device, plan: &Plan) -> Result<Albums, String> {
        let files: HashMap<String, String> = plan.rows.iter().map(|r| (r.id.clone(), r.file.clone())).collect();
        let mut all = Vec::new();
        {
            let p = library_of(device)?;
            let lib = p.read();
            for (id, name, items) in lib.albums_shown(plan.ask.hidden) {
                let Some((kept, more)) = lib.album_kept(&id) else { continue };
                if plan.ask.album.as_ref().is_some_and(|a| *a != id) { continue; }
                let photos: Vec<String> = items.iter().map(hex::encode).filter(|i| files.contains_key(i)).collect();
                if photos.is_empty() && !items.is_empty() { continue; }
                all.push(form::Album { id, name, about: more.about, created_seconds: kept.created, by_hand: more.by_hand, cover: more.cover.filter(|c| files.contains_key(c)), photos });
            }
        }
        let mut theirs = HashMap::new();
        if plan.rows.iter().any(|r| r.album.is_some()) {
            for a in shared_seen(device, plan) {
                for e in &a.entries { theirs.entry(e.id.clone()).or_insert_with(|| their(e)); }
                let photos: Vec<String> = a.entries.iter().map(|e| e.id.clone()).filter(|i| files.contains_key(i)).collect();
                let id = hex::encode(&blake3::hash(format!("commonty photos exported shared album v1 {}", a.album).as_bytes()).as_bytes()[..16]);
                if !photos.is_empty() { all.push(form::Album { id, name: a.name, photos, ..form::Album::default() }); }
            }
        }
        let mut names: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for a in &all { for p in &a.photos { names.entry(p.clone()).or_default().push(a.name.clone()); } }
        Ok(Albums { all, names, files, theirs })
    }
    // what the lists take of each zip, without its own photos
    fn cost(&self, plan: &Plan) -> u64 {
        let l = Library { albums: self.all.clone(), ..Library::default() };
        let all = form::side_files(&l, &|id| self.files.get(id).cloned()).unwrap_or_default();
        all.iter().map(|(n, b)| zip::cost(n, b.len() as u64)).sum::<u64>() + 4096 + plan.name.len() as u64
    }
}

// the shared albums this export has photos of, as last seen
fn shared_seen(device: &Device, plan: &Plan) -> Vec<Theirs> {
    let all: BTreeSet<&String> = plan.rows.iter().filter_map(|r| r.album.as_ref()).collect();
    all.into_iter().filter_map(|a| device.shared_cache_get(&format!("a/{a}"))).filter_map(|v| serde_json::from_value(v).ok()).collect()
}

// Another person's photo, as the album shows it to everyone in it: its place,
// edits and all else that only its owner's library knows is not in there
fn their(e: &Their) -> Photo {
    Photo {
        id: e.id.clone(), name: e.id.chars().take(12).collect(), kind: e.kind.clone(), taken: form::when(e.taken, 0), taken_seconds: e.taken,
        width: e.width, height: e.height, duration_ms: e.duration, shared_by: Some(e.by.clone()), ..Photo::default()
    }
}

#[cfg(all(test, unix))]
pub(crate) mod tests;
