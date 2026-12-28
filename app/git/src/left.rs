//! What a device that left the account had signed of this account's
//! repositories (docs/design/storage.md): after a sync, behind everything a
//! person does, each device looks once at the records of one that left and
//! writes down which stay.
use commonty_app_device::device::Device;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// looked at again while a box is away or a question is open
const AGAIN: Duration = Duration::from_secs(3600);

type Looked = BTreeMap<PathBuf, (Instant, Vec<[u8; 32]>)>;
static LOOKED: Mutex<Looked> = Mutex::new(BTreeMap::new());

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
        if all.get(&device.dir).is_some_and(|(at, for_)| *for_ == who && at.elapsed() < AGAIN) {
            return Ok(());
        }
        all.insert(device.dir.clone(), (Instant::now(), who));
    }
    let had = kept(&device.dir.join("git").join("kept"));
    let judged = commonty_git::left_out::judge(&*c, &waiting, &|id| had.contains(&hex::encode(id)));
    device.with_client_mut(|c| commonty_git::left_out::write_down(c, &judged))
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
