//! Remembered (docs/design/agent.md): an Allow kept past the lock, for a
//! program known by its file and bytes. The list is a file on this device
//! (`agent/kept`) with a MAC under a key sealed to the device key
//! (`agent/key.sealed`). Sealed with the key is a generation, which must equal
//! the one in the account's sealed storage; every Stop and turn-off raises
//! that one and seals a new key with it, so no older file checks, and no
//! older key either. A key missing, of another generation, or any error
//! reading the generation, is nothing kept: the program is asked, and only a
//! fresh Allow starts a list again. Every read-modify-write holds one lock;
//! Stop and turn-off fail closed: what cannot be made final is all
//! forgotten, and the error is said (security review, 2026-12-15)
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

/// The list's MAC key
pub type MacKey = Zeroizing<[u8; 32]>;
/// A MAC key and the generation sealed with it
pub type Sealed = (MacKey, u64);

/// Where the kept list lives and what it is checked against
pub trait Keep {
    /// the folder of `kept` and `key.sealed`
    fn dir(&self) -> PathBuf;
    /// the MAC key and the generation sealed with it; None when there is no
    /// key, or one that does not open as one; Err while locked
    fn sealed(&self) -> Result<Option<Sealed>, String>;
    /// a new key sealed with `generation`, in the old one's place
    fn rotate(&self, generation: u64) -> Result<Zeroizing<[u8; 32]>, String>;
    /// the generation in the account's sealed storage; Ok(None) only when
    /// storage says there is none
    fn stored(&self) -> Result<Option<u64>, String>;
    /// the stored generation raised by one; the new one
    fn raise(&self) -> Result<u64, String>;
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

// the key that checks now, with its generation: None when there is none, or
// it is not of the stored generation. A storage error is an error
fn current(k: &dyn Keep) -> Result<(Option<MacKey>, u64), String> {
    let stored = k.stored().map_err(|e| format!("the remembered programs' generation is not read: {e}"))?.unwrap_or(0);
    Ok(match k.sealed()? {
        Some((key, g)) if g == stored => (Some(key), stored),
        _ => (None, stored),
    })
}

// the list as kept; with no key that checks, or a file that does not, it is
// nothing kept
fn read(k: &dyn Keep) -> Result<Vec<KeptProgram>, String> {
    let (Some(key), generation) = current(k)? else { return Ok(Vec::new()) };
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

fn write(k: &dyn Keep, key: &[u8; 32], programs: &[KeptProgram], generation: u64) -> Result<(), String> {
    let programs = serde_json::to_value(programs).map_err(|e| e.to_string())?;
    let m = mac(key, generation, &programs.to_string());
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

    /// `p` kept for `s`, the person's fresh Allow: with no key that checks,
    /// a new list is begun under a new key, with this program alone
    pub fn remember(&self, k: &dyn Keep, p: &Program, s: Service, g: Option<&Grant>) -> Result<(), String> {
        if p.process.is_some() || p.digest.is_empty() {
            return Ok(());
        }
        let _one = guard(&self.lock);
        let (key, generation) = current(k)?;
        let (key, mut programs) = match key {
            Some(key) => (key, read(k)?),
            None => (k.rotate(generation)?, Vec::new()),
        };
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
        write(k, &key, &programs, generation)
    }

    /// Stop: the program (by its key) forgotten; the generation raised and a
    /// new key sealed with it, so no older file or key checks. True when it
    /// was kept. Fails closed: when that cannot be made final, the whole
    /// list goes and the error is said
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
        let made = k.raise().and_then(|g| Ok((k.rotate(g)?, g))).and_then(|(new, g)| write(k, &new, &rest, g));
        if let Err(e) = made {
            remove(k)?;
            return Err(format!("Stop could not be made final, so every remembered program was forgotten: {e}"));
        }
        Ok(was)
    }

    /// Developer settings turned off: nothing kept, and no older file or key checks
    pub fn clear(&self, k: &dyn Keep) -> Result<(), String> {
        let _one = guard(&self.lock);
        remove(k)?;
        let g = k.raise()?;
        k.rotate(g).map(|_| ())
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

    // the device's side: the key "sealed" in a plain file (the device key's
    // own seal is not what is tested), the stored generation in memory, as
    // the account's storage that copying this device's files does not touch
    struct Fake {
        dir: tempfile::TempDir,
        stored: Mutex<Option<u64>>,
        next: AtomicU64,
        fail_raise: AtomicBool,
        fail_read: AtomicBool,
    }
    impl Keep for Fake {
        fn dir(&self) -> PathBuf {
            self.dir.path().join("agent")
        }
        fn sealed(&self) -> Result<Option<Sealed>, String> {
            let Ok(b) = std::fs::read(self.dir().join("key.sealed")) else { return Ok(None) };
            if b.len() != 40 {
                return Ok(None);
            }
            let key: [u8; 32] = b[..32].try_into().unwrap();
            Ok(Some((Zeroizing::new(key), u64::from_le_bytes(b[32..].try_into().unwrap()))))
        }
        fn rotate(&self, generation: u64) -> Result<Zeroizing<[u8; 32]>, String> {
            let key = [self.next.fetch_add(1, Ordering::SeqCst) as u8 + 1; 32];
            std::fs::create_dir_all(self.dir()).unwrap();
            std::fs::write(self.dir().join("key.sealed"), [&key[..], &generation.to_le_bytes()].concat()).unwrap();
            Ok(Zeroizing::new(key))
        }
        fn stored(&self) -> Result<Option<u64>, String> {
            if self.fail_read.load(Ordering::SeqCst) {
                return Err("storage is not reached".into());
            }
            Ok(*guard(&self.stored))
        }
        fn raise(&self) -> Result<u64, String> {
            if self.fail_raise.load(Ordering::SeqCst) {
                return Err("storage is not reached".into());
            }
            let mut s = guard(&self.stored);
            let g = s.unwrap_or(0) + 1;
            *s = Some(g);
            Ok(g)
        }
    }

    fn fake() -> Fake {
        Fake { dir: tempfile::tempdir().unwrap(), stored: Mutex::new(None), next: AtomicU64::new(0),
            fail_raise: AtomicBool::new(false), fail_read: AtomicBool::new(false) }
    }

    fn prog(n: u8) -> Program {
        Program { path: PathBuf::from(format!("/usr/bin/term{n}")), digest: format!("{n:02x}").repeat(32), process: None }
    }

    fn copy(k: &Fake) -> (Vec<u8>, Vec<u8>) {
        (std::fs::read(k.dir().join("kept")).unwrap(), std::fs::read(k.dir().join("key.sealed")).unwrap())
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

    // security review: older copies put back after Stop or turning off, the
    // list alone or with its key, bring nothing back
    #[test]
    fn older_copies_put_back_do_not_check() {
        let (k, kept, a, b) = (fake(), Kept::default(), prog(1), prog(2));
        kept.remember(&k, &a, Service::Git, None).unwrap();
        kept.remember(&k, &b, Service::Git, None).unwrap();
        let (old_list, old_key) = copy(&k);
        assert!(kept.forget(&k, &a.key()).unwrap());
        std::fs::write(k.dir().join("kept"), &old_list).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), None, "the old list under the new key");
        std::fs::write(k.dir().join("key.sealed"), &old_key).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), None, "the old list with its old key: of an older generation");
        assert_eq!(kept.remembered(&k, &b, Service::Git), None);
        kept.remember(&k, &b, Service::Git, None).unwrap();
        let (old_list, old_key) = copy(&k);
        kept.clear(&k).unwrap();
        assert!(!k.dir().join("kept").exists(), "turned off: the list is gone");
        std::fs::write(k.dir().join("kept"), &old_list).unwrap();
        assert_eq!(kept.remembered(&k, &b, Service::Git), None, "turning off holds against the old list");
        std::fs::write(k.dir().join("key.sealed"), &old_key).unwrap();
        assert_eq!(kept.remembered(&k, &b, Service::Git), None, "and against the old list with its old key");
    }

    // security review: the key deleted and an old list put back: every
    // program is asked again, and only a fresh Allow begins a list
    #[test]
    fn a_missing_key_is_nothing_kept() {
        let (k, kept, a, b) = (fake(), Kept::default(), prog(1), prog(2));
        kept.remember(&k, &a, Service::Git, None).unwrap();
        kept.remember(&k, &b, Service::Git, None).unwrap();
        let (old_list, _) = copy(&k);
        std::fs::remove_file(k.dir().join("key.sealed")).unwrap();
        std::fs::write(k.dir().join("kept"), &old_list).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), None);
        assert_eq!(kept.remembered(&k, &b, Service::Git), None);
        assert!(kept.rows(&k).is_empty());
        kept.remember(&k, &a, Service::Git, None).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), Some(None), "a fresh Allow");
        assert_eq!(kept.remembered(&k, &b, Service::Git), None, "and that one alone");
    }

    // a file written by anyone without the key is nothing kept
    #[test]
    fn a_forged_file_is_nothing_kept() {
        let (k, kept, a) = (fake(), Kept::default(), prog(1));
        kept.remember(&k, &prog(2), Service::Git, None).unwrap();
        let programs = serde_json::to_value(vec![KeptProgram {
            path: a.path.clone(), digest: a.digest.clone(), services: BTreeMap::from([(Service::Git, None)]),
        }]).unwrap();
        std::fs::write(k.dir().join("kept"), json!({ "programs": programs, "mac": "00".repeat(32) }).to_string()).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), None);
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

    // Stop and turning off fail closed: what cannot be made final is all
    // forgotten, and the error is said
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
