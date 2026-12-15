//! Remembered (docs/design/agent.md): an Allow kept past the lock, for a
//! program known by its file and bytes. The list is a file on this device
//! (`agent/kept`) with a MAC under a key sealed to the device key; the MAC
//! also covers a generation kept in the account's sealed storage, raised on
//! every Stop and turn-off, so an older copy of the file put back never
//! checks; a sealed high-water mark on the device refuses a generation that
//! went back or went missing, and any error reading it is nothing kept. Every read-modify-write holds one lock; Stop and turn-off fail
//! closed: what cannot be made final is all forgotten, and the error is said
use commonty_agent::gate::Row;
use commonty_agent::peer::Program;
use commonty_agent::proto::{Grant, Service};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use zeroize::Zeroizing;

/// Programs remembered at once: the oldest goes first
pub const MOST_KEPT: usize = 100;
const KEPT_MAC: &str = "commonty agent kept allows v1";

/// Where the kept list lives and what it is checked against
pub trait Keep {
    /// the folder of `kept` and `key.sealed`
    fn dir(&self) -> PathBuf;
    /// the MAC key, opened with the device key; Err while locked
    fn key(&self) -> Result<Zeroizing<[u8; 32]>, String>;
    /// the generation in sealed storage, 0 when none was kept
    fn generation(&self) -> Result<u64, String>;
    /// the generation raised by one and kept; the new one
    fn raise(&self) -> Result<u64, String>;
}

/// The generation to check against, from what storage says (`Ok(None)`: a
/// definite not-found) and this device's own high-water mark (`None`: none
/// written yet). Fails closed: a storage error, a generation lower than one
/// this device wrote, or one missing after one was written, is an error, and
/// nothing kept is taken (security review, 2026-12-15)
pub fn checked_generation(stored: Result<Option<u64>, String>, high: Option<u64>) -> Result<u64, String> {
    let stored = stored.map_err(|e| format!("the remembered programs' generation is not read: {e}"))?;
    match (stored, high) {
        (None, None) => Ok(0),
        (None, Some(_)) => Err("the remembered programs' generation is gone".into()),
        (Some(g), Some(h)) if g < h => Err("the remembered programs' generation went back".into()),
        (Some(g), _) => Ok(g),
    }
}

/// The high-water mark's file body: the generation and a MAC under the key
pub fn high_body(key: &[u8; 32], generation: u64) -> String {
    format!("{generation} {}", mac(key, generation, "high-water"))
}

/// The high-water mark read back; Err when it does not check
pub fn high_read(key: &[u8; 32], body: &str) -> Result<u64, String> {
    let (g, m) = body.trim().split_once(' ').ok_or("a damaged high-water mark")?;
    let g: u64 = g.parse().map_err(|_| "a damaged high-water mark")?;
    if m != mac(key, g, "high-water") {
        return Err("the high-water mark does not check".into());
    }
    Ok(g)
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct KeptProgram {
    pub path: PathBuf,
    pub digest: String,
    /// each service allowed, with what Photos was allowed
    pub services: BTreeMap<Service, Option<Grant>>,
}

impl KeptProgram {
    pub fn program(&self) -> Program {
        Program { path: self.path.clone(), digest: self.digest.clone(), process: None }
    }
    fn is(&self, p: &Program) -> bool {
        p.process.is_none() && !p.digest.is_empty() && p.path == self.path && p.digest == self.digest
    }
}

/// The one lock every read-modify-write of the list holds
#[derive(Default)]
pub struct Kept {
    lock: Mutex<()>,
}

fn guard<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn mac(key: &[u8; 32], generation: u64, programs: &str) -> String {
    let k = blake3::derive_key(KEPT_MAC, key);
    let mut h = blake3::Hasher::new_keyed(&k);
    h.update(&generation.to_le_bytes());
    h.update(programs.as_bytes());
    h.finalize().to_hex().to_string()
}

// the list as kept; a file that does not check, or of another generation,
// is nothing kept
fn read(k: &dyn Keep) -> Result<Vec<KeptProgram>, String> {
    let key = k.key()?;
    let generation = k.generation()?;
    let b = match std::fs::read(k.dir().join("kept")) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
    let body = v["programs"].to_string();
    if v["mac"].as_str() != Some(mac(&key, generation, &body).as_str()) {
        eprintln!("developer settings: the kept Allows do not check; none kept");
        return Ok(Vec::new());
    }
    Ok(serde_json::from_value(v["programs"].clone()).unwrap_or_default())
}

fn write(k: &dyn Keep, programs: &[KeptProgram], generation: u64) -> Result<(), String> {
    let key = k.key()?;
    let programs = serde_json::to_value(programs).map_err(|e| e.to_string())?;
    let m = mac(&key, generation, &programs.to_string());
    let dir = k.dir();
    commonty_agent::server::private_dir(&dir).map_err(|e| e.to_string())?;
    let body = serde_json::to_vec(&json!({ "programs": programs, "mac": m })).map_err(|e| e.to_string())?;
    commonty_storage::boxes::atomic_write(&dir, "kept", &body, None).map_err(|e| e.to_string())
}

// the file gone: nothing kept, whatever generation
fn remove(k: &dyn Keep) -> Result<(), String> {
    match std::fs::remove_file(k.dir().join("kept")) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

impl Kept {
    /// What was kept for `p` in `s`: Some with Photos' grant (None elsewhere)
    pub fn remembered(&self, k: &dyn Keep, p: &Program, s: Service) -> Option<Option<Grant>> {
        let _one = guard(&self.lock);
        read(k).ok()?.into_iter().find(|x| x.is(p))?.services.remove(&s)
    }

    /// `p` kept for `s`
    pub fn remember(&self, k: &dyn Keep, p: &Program, s: Service, g: Option<&Grant>) -> Result<(), String> {
        if p.process.is_some() || p.digest.is_empty() {
            return Ok(());
        }
        let _one = guard(&self.lock);
        let mut programs = read(k)?;
        match programs.iter_mut().find(|x| x.is(p)) {
            Some(x) => {
                x.services.insert(s, g.cloned());
            }
            None => {
                if programs.len() >= MOST_KEPT {
                    programs.remove(0);
                }
                programs.push(KeptProgram { path: p.path.clone(), digest: p.digest.clone(), services: BTreeMap::from([(s, g.cloned())]) });
            }
        }
        write(k, &programs, k.generation()?)
    }

    /// Stop: the program (by its key) forgotten, and the generation raised so
    /// no older copy checks. True when it was kept. Fails closed: when the
    /// list cannot be read or the generation not raised, the whole list goes
    /// and the error is said
    pub fn forget(&self, k: &dyn Keep, key: &str) -> Result<bool, String> {
        let _one = guard(&self.lock);
        let programs = match read(k) {
            Ok(p) => p,
            Err(e) => {
                remove(k)?;
                return Err(format!("the remembered programs could not be read, so all were forgotten: {e}"));
            }
        };
        let was = programs.iter().any(|x| x.program().key() == key);
        let rest: Vec<KeptProgram> = programs.into_iter().filter(|x| x.program().key() != key).collect();
        let generation = match k.raise() {
            Ok(g) => g,
            Err(e) => {
                remove(k)?;
                return Err(format!("Stop could not be made final, so every remembered program was forgotten: {e}"));
            }
        };
        if let Err(e) = write(k, &rest, generation) {
            remove(k)?;
            return Err(format!("every remembered program was forgotten: {e}"));
        }
        Ok(was)
    }

    /// Developer settings turned off: nothing kept, and no older copy checks
    pub fn clear(&self, k: &dyn Keep) -> Result<(), String> {
        let _one = guard(&self.lock);
        remove(k)?;
        k.raise().map(|_| ())
    }

    /// Developer settings' rows for kept programs
    pub fn rows(&self, k: &dyn Keep) -> Vec<Row> {
        let _one = guard(&self.lock);
        read(k).unwrap_or_default().iter().map(|x| {
            let p = x.program();
            Row {
                key: p.key(), name: p.name(), path: p.shown_path(),
                services: x.services.keys().map(|s| s.name().to_string()).collect(),
                last: 0, allowed: false, remembered: true,
                photos: x.services.get(&Service::Photos).cloned().flatten().map(|g| g.words()),
            }
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    // the device's side, in memory: the generation stands for the account's
    // sealed storage, which a program of this user cannot put back
    struct Fake {
        dir: tempfile::TempDir,
        generation: AtomicU64,
        fail_raise: AtomicBool,
        fail_read: AtomicBool,
    }
    impl Keep for Fake {
        fn dir(&self) -> PathBuf {
            self.dir.path().join("agent")
        }
        fn key(&self) -> Result<Zeroizing<[u8; 32]>, String> {
            Ok(Zeroizing::new([7; 32]))
        }
        fn generation(&self) -> Result<u64, String> {
            if self.fail_read.load(Ordering::SeqCst) {
                return Err("storage is not reached".into());
            }
            Ok(self.generation.load(Ordering::SeqCst))
        }
        fn raise(&self) -> Result<u64, String> {
            if self.fail_raise.load(Ordering::SeqCst) {
                return Err("storage is not reached".into());
            }
            Ok(self.generation.fetch_add(1, Ordering::SeqCst) + 1)
        }
    }

    fn fake() -> Fake {
        Fake { dir: tempfile::tempdir().unwrap(), generation: AtomicU64::new(0), fail_raise: AtomicBool::new(false), fail_read: AtomicBool::new(false) }
    }

    fn prog(n: u8) -> Program {
        Program { path: PathBuf::from(format!("/usr/bin/term{n}")), digest: format!("{n:02x}").repeat(32), process: None }
    }

    #[test]
    fn generation_reads_fail_closed() {
        assert_eq!(checked_generation(Ok(None), None), Ok(0), "never written: 0");
        assert_eq!(checked_generation(Ok(Some(3)), Some(3)), Ok(3));
        assert_eq!(checked_generation(Ok(Some(4)), Some(3)), Ok(4), "raised on another write");
        assert!(checked_generation(Err("box unreachable".into()), None).is_err(), "a storage error is not 0");
        assert!(checked_generation(Err("box unreachable".into()), Some(2)).is_err());
        assert!(checked_generation(Ok(None), Some(2)).is_err(), "gone after it was written");
        assert!(checked_generation(Ok(Some(1)), Some(2)).is_err(), "went back");
        let key = [9; 32];
        assert_eq!(high_read(&key, &high_body(&key, 5)), Ok(5));
        assert!(high_read(&key, &high_body(&key, 5).replacen('5', "6", 1)).is_err(), "edited");
        assert!(high_read(&[1; 32], &high_body(&key, 5)).is_err(), "another key");
    }

    // a storage error while the generation is looked up: no kept Allow, and
    // Stop takes its fail-closed path
    #[test]
    fn a_storage_error_means_nothing_kept() {
        let (k, kept, a) = (fake(), Kept::default(), prog(1));
        kept.remember(&k, &a, Service::Git, None).unwrap();
        k.fail_read.store(true, Ordering::SeqCst);
        assert_eq!(kept.remembered(&k, &a, Service::Git), None);
        assert!(kept.rows(&k).is_empty());
        assert!(kept.forget(&k, &a.key()).is_err());
        assert!(!k.dir().join("kept").exists(), "all forgotten");
    }

    #[test]
    fn kept_across_sittings_until_stop() {
        let (k, kept, a) = (fake(), Kept::default(), prog(1));
        assert_eq!(kept.remembered(&k, &a, Service::Computers), None);
        kept.remember(&k, &a, Service::Computers, None).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Computers), Some(None));
        assert_eq!(kept.remembered(&k, &a, Service::Git), None, "one service at a time");
        assert_eq!(kept.rows(&k).len(), 1);
        assert!(kept.forget(&k, &a.key()).unwrap());
        assert_eq!(kept.remembered(&k, &a, Service::Computers), None);
    }

    #[test]
    fn a_program_known_by_its_process_is_never_kept() {
        let (k, kept) = (fake(), Kept::default());
        let mut p = prog(1);
        p.process = Some(commonty_agent::peer::Process { pid: 9, start: 1 });
        kept.remember(&k, &p, Service::Git, None).unwrap();
        assert!(kept.rows(&k).is_empty());
    }

    // security review 1: an older copy of the file put back after Stop or
    // turning off does not bring the Allow back
    #[test]
    fn an_older_copy_put_back_does_not_check() {
        let (k, kept, a, b) = (fake(), Kept::default(), prog(1), prog(2));
        kept.remember(&k, &a, Service::Git, None).unwrap();
        kept.remember(&k, &b, Service::Git, None).unwrap();
        let old = std::fs::read(k.dir().join("kept")).unwrap();
        assert!(kept.forget(&k, &a.key()).unwrap());
        std::fs::write(k.dir().join("kept"), &old).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), None, "Stop holds against the old file");
        assert_eq!(kept.remembered(&k, &b, Service::Git), None, "the old file checks for nothing");
        kept.remember(&k, &b, Service::Git, None).unwrap();
        let old = std::fs::read(k.dir().join("kept")).unwrap();
        kept.clear(&k).unwrap();
        assert!(!k.dir().join("kept").exists(), "turned off: the file is gone");
        std::fs::write(k.dir().join("kept"), &old).unwrap();
        assert_eq!(kept.remembered(&k, &b, Service::Git), None, "turning off holds against the old file");
    }

    // a file written by anyone without the key is nothing kept
    #[test]
    fn a_forged_file_is_nothing_kept() {
        let (k, kept, a) = (fake(), Kept::default(), prog(1));
        let programs = serde_json::to_value(vec![KeptProgram {
            path: a.path.clone(), digest: a.digest.clone(), services: BTreeMap::from([(Service::Git, None)]),
        }]).unwrap();
        std::fs::create_dir_all(k.dir()).unwrap();
        std::fs::write(k.dir().join("kept"), json!({ "programs": programs, "mac": "00".repeat(32) }).to_string()).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), None);
    }

    // security review 2 and 3: Stop and turning off fail closed: what cannot
    // be made final is all forgotten, and the error is said
    #[test]
    fn stop_and_turning_off_fail_closed() {
        let (k, kept, a, b) = (fake(), Kept::default(), prog(1), prog(2));
        kept.remember(&k, &a, Service::Git, None).unwrap();
        kept.remember(&k, &b, Service::Git, None).unwrap();
        k.fail_raise.store(true, Ordering::SeqCst);
        assert!(kept.forget(&k, &a.key()).is_err(), "Stop says it failed");
        assert_eq!(kept.remembered(&k, &a, Service::Git), None, "and the program is forgotten all the same");
        assert_eq!(kept.remembered(&k, &b, Service::Git), None, "with every other");
        k.fail_raise.store(false, Ordering::SeqCst);
        kept.remember(&k, &a, Service::Git, None).unwrap();
        k.fail_raise.store(true, Ordering::SeqCst);
        assert!(kept.clear(&k).is_err(), "turning off says it failed");
        assert!(!k.dir().join("kept").exists(), "and nothing is kept");
    }
}
