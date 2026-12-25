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
#[allow(unused_imports)]
use crate::services::prelude::*;
use commonty_agent::gate::Row;
use commonty_agent::peer::Program;
use commonty_agent::proto::{Grant, Level, Service};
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
    /// each service's level, where the person set one (cli.md, Levels)
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub levels: BTreeMap<Service, Level>,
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
    // every change made, counted: what Developer settings shows is read
    // again once this moves (agent.rs, Shown)
    changes: std::sync::atomic::AtomicU64,
}

// counts a change as it ends, while the lock is still held
struct Changed<'a>(&'a std::sync::atomic::AtomicU64);
impl Drop for Changed<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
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

/// The kept list: programs, and Developer settings' service switches
/// (cli.md), under one MAC. `switches` None: never set on this device (one
/// with Developer settings on before the switches)
#[derive(Default, Clone)]
pub struct List {
    pub programs: Vec<KeptProgram>,
    pub switches: Option<Vec<String>>,
}

// the key that checks now, with the stored generation, and whether storage
// has one at all: None when there is no key, or it is not of the stored
// generation. A storage error is an error
fn current(k: &dyn Keep) -> Result<(Option<MacKey>, u64, bool), String> {
    let stored = k.stored().map_err(|e| format!("the remembered programs' generation is not read: {e}"))?;
    let g = stored.unwrap_or(0);
    Ok(match k.sealed()? {
        Some((key, sg)) if sg == g => (Some(key), g, stored.is_some()),
        _ => (None, g, stored.is_some()),
    })
}

// what the MAC covers: the programs, and the switches once set
fn body(programs: &Value, switches: &Option<Vec<String>>) -> String {
    match switches {
        None => programs.to_string(),
        Some(s) => format!("{programs}\n{}", json!(s)),
    }
}

// the list as kept; one that does not check is nothing kept
fn read(k: &dyn Keep) -> Result<Vec<KeptProgram>, String> {
    Ok(checked(k)?.map(|l| l.programs).unwrap_or_default())
}

// the list, or None when it cannot be trusted: a key missing or of another
// generation, a MAC wrong, or the file gone once storage had a generation
// (a Stop that failed, turning off). Only a device that never kept anything
// starts empty
fn checked(k: &dyn Keep) -> Result<Option<List>, String> {
    let there = k.dir().join("kept").exists();
    let (key, generation, stored) = current(k)?;
    let Some(key) = key else { return Ok((!there && !stored).then(List::default)) };
    let b = match std::fs::read(k.dir().join("kept")) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((!stored).then(List::default)),
        Err(e) => return Err(e.to_string()),
    };
    let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
    let switches: Option<Vec<String>> = serde_json::from_value(v["switches"].clone()).unwrap_or(None);
    if v["mac"].as_str() != Some(mac(&key, generation, &body(&v["programs"], &switches)).as_str()) {
        eprintln!("developer settings: the kept Allows do not check; none kept");
        return Ok(None);
    }
    Ok(Some(List { programs: serde_json::from_value(v["programs"].clone()).unwrap_or_default(), switches }))
}

// the list to change: as kept, or, when it cannot be trusted, begun again
// under a new key with every switch off (only a device that never kept
// anything keeps the switches it had before them)
fn for_change(k: &dyn Keep) -> Result<(MacKey, u64, List), String> {
    let (key, generation, stored) = current(k)?;
    match (key, checked(k)?) {
        (Some(key), Some(list)) => Ok((key, generation, list)),
        (_, fresh) => {
            let switches = if fresh.is_some() && !stored { None } else { Some(Vec::new()) };
            Ok((k.rotate(generation)?, generation, List { programs: Vec::new(), switches }))
        }
    }
}

fn write(k: &dyn Keep, key: &[u8; 32], list: &List, generation: u64) -> Result<(), String> {
    let programs = serde_json::to_value(&list.programs).map_err(|e| e.to_string())?;
    let m = mac(key, generation, &body(&programs, &list.switches));
    let dir = k.dir();
    commonty_agent::server::private_dir(&dir).map_err(|e| e.to_string())?;
    let mut v = json!({ "programs": programs, "mac": m });
    if let Some(s) = &list.switches {
        v["switches"] = json!(s);
    }
    let bytes = serde_json::to_vec(&v).map_err(|e| e.to_string())?;
    commonty_storage::boxes::atomic_write(&dir, "kept", &bytes, None).map_err(|e| e.to_string())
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

    /// The program's level in `s` (cli.md, Levels): Default where none was
    /// set. Fails closed: when the list cannot be read, or one there does not
    /// check, a level set to ask may be hidden, so it is Ask
    pub fn level(&self, k: &dyn Keep, p: &Program, s: Service) -> Level {
        let _one = guard(&self.lock);
        match checked(k) {
            Ok(Some(list)) => list.programs.iter().find(|x| x.is(p)).and_then(|x| x.levels.get(&s).copied()).unwrap_or_default(),
            _ => Level::Ask,
        }
    }

    /// The person set `p`'s level in `s`, in Developer settings
    pub fn set_level(&self, k: &dyn Keep, p: &Program, s: Service, level: Level) -> Result<(), String> {
        if p.process.is_some() || p.digest.is_empty() {
            return Err("a program known only while it runs keeps no level: it is asked as each run".into());
        }
        let _one = guard(&self.lock);
        let _changed = Changed(&self.changes);
        let (key, generation, mut list) = for_change(k)?;
        let programs = &mut list.programs;
        match programs.iter_mut().find(|x| x.is(p)) {
            Some(x) => {
                x.levels.insert(s, level);
            }
            None => {
                if programs.len() >= MOST_KEPT {
                    programs.remove(0);
                }
                programs.push(KeptProgram { path: p.path.clone(), digest: p.digest.clone(), services: BTreeMap::new(), levels: BTreeMap::from([(s, level)]) });
            }
        }
        write(k, &key, &list, generation)
    }

    /// `p` kept for `s`, the person's fresh Allow, with the level chosen with
    /// it in the same write (Default too: the newest choice wins): with no
    /// key that checks, a new list is begun under a new key, with this program alone
    pub fn remember(&self, k: &dyn Keep, p: &Program, s: Service, g: Option<&Grant>, level: Level) -> Result<(), String> {
        if p.process.is_some() || p.digest.is_empty() {
            return Ok(());
        }
        let _one = guard(&self.lock);
        let _changed = Changed(&self.changes);
        let (key, generation, mut list) = for_change(k)?;
        let programs = &mut list.programs;
        // a browser allowed again after its update: the Allow of the one
        // before it, which runs no more, goes
        if s == Service::Passwords {
            programs.retain(|x| !(x.services.keys().eq([&Service::Passwords]) && x.program().updated(p)));
        }
        match programs.iter_mut().find(|x| x.is(p)) {
            Some(x) => {
                x.services.insert(s, g.cloned());
                x.levels.insert(s, level);
            }
            None => {
                if programs.len() >= MOST_KEPT {
                    programs.remove(0);
                }
                programs.push(KeptProgram { path: p.path.clone(), digest: p.digest.clone(), services: BTreeMap::from([(s, g.cloned())]), levels: BTreeMap::from([(s, level)]) });
            }
        }
        write(k, &key, &list, generation)
    }

    /// Stop: the program (by its key) forgotten; the generation raised and a
    /// new key sealed with it, so no older file or key checks. True when it
    /// was kept. Fails closed: when that cannot be made final, the whole
    /// list goes and the error is said
    pub fn forget(&self, k: &dyn Keep, key: &str) -> Result<bool, String> {
        let _one = guard(&self.lock);
        let _changed = Changed(&self.changes);
        let list = match checked(k) {
            Ok(Some(l)) => l,
            Ok(None) => List { programs: Vec::new(), switches: Some(Vec::new()) },
            Err(e) => {
                remove(k)?;
                return Err(format!("the remembered programs could not be read, so all were forgotten: {e}"));
            }
        };
        let was = list.programs.iter().any(|x| x.program().key() == key);
        let rest = List { programs: list.programs.into_iter().filter(|x| x.program().key() != key).collect(), switches: list.switches };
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
        let _changed = Changed(&self.changes);
        remove(k)?;
        let g = k.raise()?;
        k.rotate(g).map(|_| ())
    }

    /// Developer settings' service switches as kept (cli.md): Some(None)
    /// when never set on this device; None when the list cannot be trusted,
    /// which is every switch off
    pub fn switches(&self, k: &dyn Keep) -> Option<Option<Vec<String>>> {
        let _one = guard(&self.lock);
        checked(k).ok().flatten().map(|l| l.switches)
    }

    /// The switches set; storage given a generation when it had none, so a
    /// list deleted from here on cannot pass for one never kept
    pub fn set_switches(&self, k: &dyn Keep, on: Vec<String>) -> Result<(), String> {
        let _one = guard(&self.lock);
        let _changed = Changed(&self.changes);
        let (key, generation, mut list) = for_change(k)?;
        list.switches = Some(on);
        let (_, _, stored) = current(k)?;
        if stored {
            return write(k, &key, &list, generation);
        }
        let g = k.raise()?;
        let new = k.rotate(g)?;
        write(k, &new, &list, g)
    }

    /// A kept program, by its key
    pub fn program(&self, k: &dyn Keep, key: &str) -> Option<Program> {
        let _one = guard(&self.lock);
        read(k).ok()?.into_iter().map(|x| x.program()).find(|p| p.key() == key)
    }

    /// The programs allowed in `s`
    pub fn programs(&self, k: &dyn Keep, s: Service) -> Vec<Program> {
        let _one = guard(&self.lock);
        read(k).unwrap_or_default().iter().filter(|x| x.services.contains_key(&s)).map(|x| x.program()).collect()
    }

    /// Changes made so far
    pub fn changes(&self) -> u64 {
        self.changes.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Developer settings' rows for kept programs
    #[cfg(test)]
    pub fn rows(&self, k: &dyn Keep) -> Vec<Row> {
        self.try_rows(k).unwrap_or_default()
    }

    /// The same, or why they could not be read
    pub fn try_rows(&self, k: &dyn Keep) -> Result<Vec<Row>, String> {
        let _one = guard(&self.lock);
        Ok(read(k)?.iter().map(|x| {
            let p = x.program();
            Row {
                key: p.key(), name: p.name(), path: p.shown_path(),
                services: x.services.keys().map(|s| s.name().to_string()).collect(),
                last: 0, allowed: false, remembered: true,
                levels: x.levels.iter().map(|(s, l)| (s.name().to_string(), *l)).collect(),
                photos: x.services.get(&Service::Photos).cloned().flatten().map(|g| g.words()),
            }
        }).collect())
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
        kept.remember(&k, &a, Service::Computers, None, Level::Default).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Computers), Some(None));
        assert_eq!(kept.remembered(&k, &a, Service::Git), None, "one service at a time");
        assert_eq!(kept.rows(&k).len(), 1);
        assert!(kept.forget(&k, &a.key()).unwrap());
        assert_eq!(kept.remembered(&k, &a, Service::Computers), None);
    }

    // cli.md: the switches ride under the list's MAC. Deleting the list and
    // its key does not pass for a device that never set them (all would be
    // on as before the switches): it is every switch off
    // extension.md, The browsers allowed: one Allow after each update, and
    // one started otherwise never takes or loses the other's
    #[test]
    fn an_updated_browser_takes_the_place_of_the_one_before() {
        let (f, k) = (fake(), Kept::default());
        let p = |d: &str| Program { path: "/opt/chrome".into(), digest: d.into(), process: None };
        let s = Service::Passwords;
        k.remember(&f, &p("aa"), s, None, Level::Default).unwrap();
        assert!(k.remembered(&f, &p("aa:own-1"), s).is_none(), "started otherwise: asked");
        k.remember(&f, &p("aa:own-1"), s, None, Level::Default).unwrap();
        assert_eq!(k.programs(&f, s).len(), 2);
        k.remember(&f, &p("bb"), s, None, Level::Default).unwrap();
        assert_eq!(k.programs(&f, s), [p("aa:own-1"), p("bb")]);
        // one with an Allow elsewhere keeps it
        k.remember(&f, &p("bb"), Service::Git, None, Level::Default).unwrap();
        k.remember(&f, &p("cc"), s, None, Level::Default).unwrap();
        assert!(k.remembered(&f, &p("bb"), Service::Git).is_some());
    }

    #[test]
    fn switches_are_kept_and_fail_closed() {
        let (k, kept, a) = (fake(), Kept::default(), prog(1));
        assert_eq!(kept.switches(&k), Some(None), "never set");
        kept.set_switches(&k, vec!["git".into()]).unwrap();
        assert_eq!(kept.switches(&k), Some(Some(vec!["git".to_string()])));
        kept.remember(&k, &a, Service::Git, None, Level::Default).unwrap();
        assert_eq!(kept.switches(&k), Some(Some(vec!["git".to_string()])), "kept beside the programs");
        let list = std::fs::read_to_string(k.dir().join("kept")).unwrap();
        std::fs::write(k.dir().join("kept"), list.replace("[\"git\"]", "[\"git\",\"mail\"]")).unwrap();
        assert_eq!(kept.switches(&k), None, "a switch added by hand: nothing checks");
        std::fs::remove_file(k.dir().join("kept")).unwrap();
        std::fs::remove_file(k.dir().join("key.sealed")).unwrap();
        assert_eq!(kept.switches(&k), None, "list and key deleted: every switch off");
        kept.remember(&k, &a, Service::Git, None, Level::Default).unwrap();
        assert_eq!(kept.switches(&k), Some(Some(vec![])), "begun again: every switch off");
    }

    // cli.md, Levels: set and kept; a list that does not check makes every
    // program Ask, so a level set to ask is never lost to a deleted key
    #[test]
    fn levels_are_kept_and_fail_closed() {
        let (k, kept, a) = (fake(), Kept::default(), prog(1));
        assert_eq!(kept.level(&k, &a, Service::Mail), Level::Default);
        kept.set_level(&k, &a, Service::Mail, Level::Read).unwrap();
        assert_eq!(kept.level(&k, &a, Service::Mail), Level::Read);
        assert_eq!(kept.level(&k, &a, Service::Git), Level::Default);
        assert_eq!(kept.rows(&k)[0].levels.get("Mail"), Some(&Level::Read));
        std::fs::remove_file(k.dir().join("key.sealed")).unwrap();
        assert_eq!(kept.level(&k, &a, Service::Git), Level::Ask, "a list that does not check: Ask");
        k.fail_read.store(true, Ordering::SeqCst);
        assert_eq!(kept.level(&k, &a, Service::Git), Level::Ask, "storage not read: Ask");
    }

    // security review: the level chosen with an Allow is kept with it, and
    // the newest choice wins, Default over an older, higher one too
    #[test]
    fn the_newest_level_wins() {
        let (k, kept, a) = (fake(), Kept::default(), prog(1));
        kept.set_level(&k, &a, Service::Git, Level::All).unwrap();
        kept.remember(&k, &a, Service::Git, None, Level::Default).unwrap();
        assert_eq!(kept.level(&k, &a, Service::Git), Level::Default);
        kept.remember(&k, &a, Service::Mail, None, Level::Read).unwrap();
        assert_eq!(kept.level(&k, &a, Service::Mail), Level::Read);
        assert_eq!(kept.remembered(&k, &a, Service::Mail), Some(None), "kept with its Allow");
    }

    #[test]
    fn a_program_known_by_its_process_is_never_kept() {
        let (k, kept) = (fake(), Kept::default());
        let mut p = prog(1);
        p.process = Some(commonty_agent::peer::Process { pid: 9, start: 1 });
        kept.remember(&k, &p, Service::Git, None, Level::Default).unwrap();
        assert!(kept.rows(&k).is_empty());
    }

    // security review: older copies put back after Stop or turning off, the
    // list alone or with its key, bring nothing back
    #[test]
    fn older_copies_put_back_do_not_check() {
        let (k, kept, a, b) = (fake(), Kept::default(), prog(1), prog(2));
        kept.remember(&k, &a, Service::Git, None, Level::Default).unwrap();
        kept.remember(&k, &b, Service::Git, None, Level::Default).unwrap();
        let (old_list, old_key) = copy(&k);
        assert!(kept.forget(&k, &a.key()).unwrap());
        std::fs::write(k.dir().join("kept"), &old_list).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), None, "the old list under the new key");
        std::fs::write(k.dir().join("key.sealed"), &old_key).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), None, "the old list with its old key: of an older generation");
        assert_eq!(kept.remembered(&k, &b, Service::Git), None);
        kept.remember(&k, &b, Service::Git, None, Level::Default).unwrap();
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
        kept.remember(&k, &a, Service::Git, None, Level::Default).unwrap();
        kept.remember(&k, &b, Service::Git, None, Level::Default).unwrap();
        let (old_list, _) = copy(&k);
        std::fs::remove_file(k.dir().join("key.sealed")).unwrap();
        std::fs::write(k.dir().join("kept"), &old_list).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), None);
        assert_eq!(kept.remembered(&k, &b, Service::Git), None);
        assert!(kept.rows(&k).is_empty());
        kept.remember(&k, &a, Service::Git, None, Level::Default).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), Some(None), "a fresh Allow");
        assert_eq!(kept.remembered(&k, &b, Service::Git), None, "and that one alone");
    }

    // a file written by anyone without the key is nothing kept
    #[test]
    fn a_forged_file_is_nothing_kept() {
        let (k, kept, a) = (fake(), Kept::default(), prog(1));
        kept.remember(&k, &prog(2), Service::Git, None, Level::Default).unwrap();
        let programs = serde_json::to_value(vec![KeptProgram {
            path: a.path.clone(), digest: a.digest.clone(), services: BTreeMap::from([(Service::Git, None)]), levels: BTreeMap::new(),
        }]).unwrap();
        std::fs::write(k.dir().join("kept"), json!({ "programs": programs, "mac": "00".repeat(32) }).to_string()).unwrap();
        assert_eq!(kept.remembered(&k, &a, Service::Git), None);
    }

    // a storage error while the generation is looked up: no kept Allow, and
    // Stop takes its fail-closed path
    #[test]
    fn a_storage_error_means_nothing_kept() {
        let (k, kept, a) = (fake(), Kept::default(), prog(1));
        kept.remember(&k, &a, Service::Git, None, Level::Default).unwrap();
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
        kept.remember(&k, &a, Service::Git, None, Level::Default).unwrap();
        kept.remember(&k, &b, Service::Git, None, Level::Default).unwrap();
        k.fail_raise.store(true, Ordering::SeqCst);
        assert!(kept.forget(&k, &a.key()).is_err(), "Stop says it failed");
        assert_eq!(kept.remembered(&k, &a, Service::Git), None, "and the program is forgotten all the same");
        assert_eq!(kept.remembered(&k, &b, Service::Git), None, "with every other");
        k.fail_raise.store(false, Ordering::SeqCst);
        kept.remember(&k, &a, Service::Git, None, Level::Default).unwrap();
        k.fail_raise.store(true, Ordering::SeqCst);
        assert!(kept.clear(&k).is_err(), "turning off says it failed");
        assert!(!k.dir().join("kept").exists(), "and nothing is kept");
    }
}
