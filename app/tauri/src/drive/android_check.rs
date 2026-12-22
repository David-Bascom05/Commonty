//! The emulator test's drive (tests/android/walk.sh): in a debuggable
//! build, with `drive-test` in the app's folder (only adb can put it
//! there), the provider answers from a drive over the real storage client
//! with boxes in memory that count what is read, and DriveCheck.kt walks
//! it through the system's own ContentResolver and proxy file descriptors.
//! Its calls here set the scene (locked, offline, a view-only space, a
//! version from another device) and check what storage holds after.
use super::super::fs::{Backend, Fs, Notice, Res};
use super::super::local::Host;
use super::super::worker::{commit_with, drop_staged, snapshot_with, Spaces};
use commonty_accounts_core::access::Rung;
use commonty_drive::stage::SETTLE_DELETE;
use commonty_drive::tree::{self, Id, Tree};
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const VIDEO: usize = 9_000_000;
const MASS: usize = 210;

#[derive(Default)]
struct Back {
    offline: AtomicBool,
    now: AtomicU64,
    told: Mutex<Vec<Notice>>,
}

impl Host for Back {
    fn offline(&self) -> bool {
        self.offline.load(Ordering::SeqCst)
    }
    fn tell(&self, n: Notice) {
        self.told.lock().unwrap_or_else(|e| e.into_inner()).push(n);
    }
    fn kick(&self) {}
    fn now(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
}

impl Backend for Back {
    fn pinned(&self, _: &Id) -> bool {
        false
    }
    fn pin(&self, _: &Tree, _: &Id, _: bool) -> Res<()> {
        Ok(())
    }
    fn opened(&self, _: &Id, _: u64) {}
    fn fetched(&self, _: &Id, _: u64) {}
    fn closed(&self, _: &Id) {}
}

struct World {
    dir: PathBuf,
    c: Client,
    boxes: Vec<Arc<MemStore>>,
    back: Arc<Back>,
    fs: Arc<Fs>,
    bodies: HashMap<String, Vec<u8>>,
    mark: u64,
    space: commonty_drive::store::MemStore,
}

static WORLD: Mutex<Option<World>> = Mutex::new(None);

fn world() -> MutexGuard<'static, Option<World>> {
    WORLD.lock().unwrap_or_else(|e| e.into_inner())
}

fn data(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(n + 8);
    while out.len() < n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(n);
    out
}

impl World {
    fn read_bytes(&self) -> u64 {
        self.boxes.iter().map(|b| b.read_bytes.load(Ordering::SeqCst)).sum()
    }
    fn reads(&self) -> u64 {
        self.boxes.iter().map(|b| b.reads.load(Ordering::SeqCst)).sum()
    }
    fn refresh(&self, spaces: &Spaces) {
        self.fs.swap(snapshot_with(&self.c, true, spaces));
    }
}

// the files up on the boxes, this device's own copies gone, so reads go to the boxes
fn build(dir: &Path) -> Result<Arc<Fs>, String> {
    let _ = std::fs::remove_dir_all(dir);
    let (mut c, _) = Client::init(&dir.join("dev"), "phone").map_err(|e| e.to_string())?;
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
    let mut bodies = HashMap::new();
    bodies.insert("docs/report.txt".to_string(), b"the report".to_vec());
    bodies.insert("video.bin".to_string(), data(VIDEO, 2));
    bodies.insert("away.bin".to_string(), data(700_000, 3));
    bodies.insert("edit.txt".to_string(), b"first".to_vec());
    bodies.insert("moved.txt".to_string(), b"before".to_vec());
    bodies.insert("old.txt".to_string(), b"old".to_vec());
    for i in 0..MASS {
        bodies.insert(format!("mass/m{i:03}.txt"), format!("m{i}").into_bytes());
    }
    for (n, b) in &bodies {
        c.put(n, b).map_err(|e| e.to_string())?;
    }
    c.sync().map_err(|e| e.to_string())?;
    c.reclaim_cache();
    let back = Arc::new(Back::default());
    back.now.store(commonty_app_device::device::now(), Ordering::SeqCst);
    let fs = Arc::new(super::callers(Fs::new(&dir.join("dev").join("drive"), back.clone())));
    *fs.docs() = super::super::provider::Docs::load(None);
    fs.swap(snapshot_with(&c, true, &Spaces::default()));
    *world() = Some(World { dir: dir.to_path_buf(), c, boxes, back, fs: fs.clone(), bodies, mark: 0, space: Default::default() });
    Ok(fs)
}

/// The test, when it was asked for: the drive built, the provider pointed
/// at it, and DriveCheck.kt's lines printed for walk.sh
pub(super) fn maybe_run() {
    let Some(dir) = crate::android::files_dir() else { return };
    let flag = dir.join("drive-test");
    if !flag.exists() {
        return;
    }
    let _ = std::fs::remove_file(&flag);
    if !crate::android::debuggable() {
        return;
    }
    std::thread::spawn(move || {
        let ran = build(&dir.join("drive-test-world")).and_then(|fs| {
            super::set_checked(Some(fs.clone()));
            super::tell_all(&fs, &fs.snap().tree);
            super::run_check()
        });
        match ran {
            Ok(lines) => lines.lines().for_each(|l| eprintln!("drive test: {l}")),
            Err(e) => eprintln!("drive test: FAILED {e}"),
        }
    });
}

// a view-only space beside the person's own files
fn read_space() -> Spaces {
    let file = |p: &str| tree::File { path: p.as_bytes().to_vec(), version: None, size: 3, time: 5, conflict: false };
    let space = tree::Space { record: "r1".into(), name: "Acme".into(), rung: Rung::Read, files_hidden: false, files: vec![file("plan.txt")], folders: vec![] };
    Spaces { spaces: vec![space], ..Default::default() }
}

/// One of DriveCheck.kt's calls
pub(super) fn call(a: &Value) -> Result<Value, String> {
    if !crate::android::debuggable() {
        return Err("not a test build".into());
    }
    let mut g = world();
    let w = g.as_mut().ok_or("no test drive")?;
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    Ok(match a["do"].as_str().unwrap_or("") {
        "reads" => json!({ "reads": w.reads(), "bytes": w.read_bytes() }),
        "mark" => {
            w.mark = w.read_bytes();
            json!({})
        }
        // what a program read through a proxy fd: the right bytes, and only
        // the chunks covering them fetched
        "partial" => {
            let name = s("name");
            let offset = a["offset"].as_u64().unwrap_or(0) as usize;
            let got = hex::decode(s("got")).map_err(|e| e.to_string())?;
            let body = w.bodies.get(&name).ok_or("no such file")?;
            if got.is_empty() || body.get(offset..offset + got.len()) != Some(&got[..]) {
                return Err(format!("{name}: other bytes than stored at {offset}"));
            }
            let plan = w.fs.snap().plans.get(&name).ok_or("no plan")?;
            let chunks = plan.chunks();
            let most = chunks.iter().map(|c| c.1).max().unwrap_or(0);
            let read = w.read_bytes() - w.mark;
            if chunks.len() < 3 || read >= most * 2 + (256 << 10) {
                return Err(format!("read {read} bytes from the boxes for {} chunks of at most {most}", chunks.len()));
            }
            json!({ "read": read, "chunks": chunks.len() })
        }
        // closed files committed once the folder is quiet, as the worker would
        "commit" => {
            let until = Instant::now() + Duration::from_secs(10);
            while w.fs.open_handles() > 0 && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            let now = w.back.now.fetch_add(SETTLE_DELETE + 1, Ordering::SeqCst) + SETTLE_DELETE + 1;
            let r = commit_with(&w.fs, &mut w.c, &mut w.space, now);
            drop_staged(&w.fs, &w.dir.join("dev"));
            w.refresh(&Spaces::default());
            json!({ "refused": r.refused.len() })
        }
        "stored" => match w.c.get(&s("name")) {
            Ok(b) => json!({ "text": String::from_utf8_lossy(&b) }),
            Err(_) => json!({ "text": Value::Null }),
        },
        // every stored name under a prefix, the conflicts marked
        "listed" => {
            let p = s("prefix");
            let l: Vec<Value> = w.c.list().into_iter().filter(|f| f.name.starts_with(&p)).map(|f| json!({ "name": f.name, "conflict": f.conflict })).collect();
            json!({ "files": l })
        }
        // another device's version
        "put" => {
            w.c.put(&s("name"), s("text").as_bytes()).map_err(|e| e.to_string())?;
            w.refresh(&Spaces::default());
            json!({})
        }
        "lock" => {
            w.fs.locked();
            json!({})
        }
        "unlock" => {
            w.refresh(&Spaces::default());
            json!({})
        }
        // the app's process ended: the provider holds nothing
        "forget" => {
            super::set_ended(true);
            json!({})
        }
        "hold" => {
            super::set_ended(false);
            json!({})
        }
        "offline" => {
            let on = a["on"] == true;
            w.back.offline.store(on, Ordering::SeqCst);
            for b in &w.boxes {
                b.offline.store(on, Ordering::SeqCst);
            }
            json!({})
        }
        "readOnly" => {
            w.refresh(&read_space());
            json!({ "space": super::super::provider::doc_id(&w.fs, &super::super::fs::Key::Store(commonty_drive::store::Spot::space("r1", ""))) })
        }
        "own" => {
            w.refresh(&Spaces::default());
            json!({})
        }
        "questions" => {
            let now = w.back.now();
            let qs = w.fs.stage.lock().unwrap_or_else(|e| e.into_inner()).guard.questions(now);
            json!({ "questions": qs.iter().map(|q| json!({ "program": q.program, "deletions": q.deletions, "upto": q.upto })).collect::<Vec<_>>() })
        }
        "answer" => {
            let back = w.fs.answer(&s("program"), a["delete"] == true, a["upto"].as_u64().unwrap_or(0));
            json!({ "back": back.len() })
        }
        "told" => {
            let told = w.back.told.lock().unwrap_or_else(|e| e.into_inner());
            json!({ "told": told.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>() })
        }
        other => return Err(format!("no such call: {other}")),
    })
}
