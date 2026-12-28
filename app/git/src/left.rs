//! What a device that left the account had signed of this account's
//! repositories (docs/design/storage.md): after a sync, behind everything a
//! person does, each device looks once at the records of one that left and
//! writes down which stay.
use commonty_app_device::device::Device;
use commonty_git::left_out::Judged;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// looked at again while a box is away or a question is open
const AGAIN: Duration = Duration::from_secs(3600);

struct Look {
    at: Instant,
    who: Vec<[u8; 32]>,
    // those with something to ask about
    asks: Vec<Judged>,
}
static LOOKED: Mutex<BTreeMap<PathBuf, Look>> = Mutex::new(BTreeMap::new());

pub fn look(device: &Device) {
    if let Err(e) = looked(device) {
        eprintln!("git: what a device that left had signed was not written down: {e}");
    }
}

fn looked(device: &Device) -> Result<(), String> {
    let c = device.read_copy()?;
    let waiting = c.left_waiting("git").map_err(|e| e.to_string())?;
    if waiting.is_empty() {
        return Ok(());
    }
    let who: Vec<[u8; 32]> = waiting.iter().map(|w| w.device).collect();
    {
        let mut all = LOOKED.lock().unwrap_or_else(|e| e.into_inner());
        if all.get(&device.dir).is_some_and(|l| l.who == who && l.at.elapsed() < AGAIN) {
            return Ok(());
        }
        all.insert(device.dir.clone(), Look { at: Instant::now(), who, asks: Vec::new() });
    }
    let had = kept(&device.dir.join("git").join("kept"));
    let judged = commonty_git::left_out::judge(&*c, &waiting, &|id| had.contains(&hex::encode(id)));
    device.with_client_mut(|c| commonty_git::left_out::write_down(c, &judged))?;
    let asks: Vec<Judged> = judged.into_iter().filter(|j| !j.ask.is_empty()).collect();
    let any = !asks.is_empty();
    if let Some(l) = LOOKED.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&device.dir) {
        l.asks = asks;
    }
    if any {
        device.tell_page("git");
    }
    Ok(())
}

/// What is asked about, each by what it is; with an answer, that done first.
/// What the person leaves out stays stored and is not asked about here again
pub fn answer(device: &Device, keep: Option<bool>) -> Result<Value, String> {
    let taken = |l: &mut BTreeMap<PathBuf, Look>| l.get_mut(&device.dir).map(|l| std::mem::take(&mut l.asks)).unwrap_or_default();
    let Some(keep) = keep else {
        let all = LOOKED.lock().unwrap_or_else(|e| e.into_inner());
        let mut what: Vec<&String> = all.get(&device.dir).into_iter().flat_map(|l| &l.asks).flat_map(|j| j.ask.values()).collect();
        what.sort();
        return Ok(json!({ "asks": what }));
    };
    let asks = taken(&mut LOOKED.lock().unwrap_or_else(|e| e.into_inner()));
    let done = device.with_client_mut(|c| {
        for j in &asks {
            if keep {
                c.keep_left(j.device, &j.ask.keys().copied().collect()).map_err(|e| e.to_string())?;
            }
            if j.whole {
                c.left_done(&j.device, "git").map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    });
    if let Err(e) = done {
        // asked again
        if let Some(l) = LOOKED.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&device.dir) {
            l.asks = asks;
        }
        return Err(e);
    }
    device.sync_behind();
    Ok(json!({ "asks": [] }))
}

// the records this device kept as it saw them, by their hashes
fn kept(dir: &Path) -> BTreeSet<String> {
    let under = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten();
    under(dir.to_path_buf())
        .flat_map(|repo| ["tips", "meta"].map(|s| repo.path().join("records").join(s)))
        .flat_map(under)
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .collect()
}
