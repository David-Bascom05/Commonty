//! What may happen to a program: killed at any write, its clock wrong, its
//! boxes failing or lying. The calls that change files and tell the time are
//! functions of the C library's names, which the standard library then calls.
use commonty_storage::boxes::{page_of, PieceStore};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, c_int, c_long, c_void, CStr};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::sync::Mutex;

extern "C" {
    fn syscall(number: c_long, ...) -> c_long;
    fn __errno_location() -> *mut c_int;
}
#[cfg(target_arch = "x86_64")]
mod nr {
    pub const WRITE: i64 = 1;
    pub const OPENAT: i64 = 257;
    pub const UNLINKAT: i64 = 263;
    pub const RENAMEAT2: i64 = 316;
    pub const CLOCK_GETTIME: i64 = 228;
}
#[cfg(target_arch = "aarch64")]
mod nr {
    pub const WRITE: i64 = 64;
    pub const OPENAT: i64 = 56;
    pub const UNLINKAT: i64 = 35;
    pub const RENAMEAT2: i64 = 276;
    pub const CLOCK_GETTIME: i64 = 113;
}
const HERE: c_long = -100;

#[derive(Default)]
struct Life {
    root: String,
    /// dies at that one from now on, counted over its files and its boxes
    fuse: Option<u64>,
    dead: bool,
    open: BTreeSet<c_int>,
}
static LIFE: Mutex<Life> = Mutex::new(Life { root: String::new(), fuse: None, dead: false, open: BTreeSet::new() });
/// 0: the true time
static CLOCK: AtomicI64 = AtomicI64::new(0);

fn life() -> std::sync::MutexGuard<'static, Life> { LIFE.lock().unwrap_or_else(|e| e.into_inner()) }

/// The program of the device in `dir` runs now, and is killed at its `fuse`th change
pub fn watch(dir: &Path, fuse: Option<u64>) { let mut l = life(); l.root = dir.to_str().unwrap().into(); l.fuse = fuse; l.dead = false; }
pub fn live() { let mut l = life(); l.fuse = None; l.dead = false; }
pub fn dead() -> bool { life().dead }
pub fn set_clock(seconds: i64) { CLOCK.store(seconds, SeqCst); }

impl Life {
    fn op(&mut self) -> bool {
        if let Some(n) = &mut self.fuse { match n.checked_sub(1) { Some(left) => *n = left, None => self.dead = true } }
        self.dead
    }
    fn mine(&self, path: *const c_char) -> bool {
        // SAFETY: the callers are the C library's own: a path is a C string
        let path = unsafe { CStr::from_ptr(path) }.to_bytes();
        !self.root.is_empty() && path.starts_with(self.root.as_bytes())
    }
}
/// One more change; whether the program is dead by it
pub fn op() -> bool { life().op() }

fn refused() -> c_int {
    // SAFETY: this thread's own error number: input or output failed
    unsafe { *__errno_location() = 5 };
    -1
}

/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn open64(path: *const c_char, flags: c_int, mode: c_int) -> c_int {
    let mut l = life();
    let writes = flags & 3 != 0 && l.mine(path);
    if writes && l.op() { return refused(); }
    let fd = syscall(nr::OPENAT, HERE, path, c_long::from(flags), c_long::from(mode)) as c_int;
    if fd >= 0 { if writes { l.open.insert(fd); } else { l.open.remove(&fd); } }
    fd
}
/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn write(fd: c_int, bytes: *const c_void, len: usize) -> isize {
    if fd > 2 {
        let mut l = life();
        if l.open.contains(&fd) {
            let was = l.dead;
            if l.op() {
                // half of the one it was killed in is there
                if !was { syscall(nr::WRITE, c_long::from(fd), bytes, len / 2); }
                return refused() as isize;
            }
        }
    }
    syscall(nr::WRITE, c_long::from(fd), bytes, len) as isize
}
/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn rename(from: *const c_char, to: *const c_char) -> c_int {
    let mut l = life();
    if l.mine(to) && l.op() { return refused(); }
    syscall(nr::RENAMEAT2, HERE, from, HERE, to, 0 as c_long) as c_int
}
/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn unlink(path: *const c_char) -> c_int {
    let mut l = life();
    if l.mine(path) && l.op() { return refused(); }
    syscall(nr::UNLINKAT, HERE, path, 0 as c_long) as c_int
}
/// SAFETY: called as the C library's function of that name is
#[no_mangle]
unsafe extern "C" fn clock_gettime(which: c_int, at: *mut [i64; 2]) -> c_int {
    let done = syscall(nr::CLOCK_GETTIME, c_long::from(which), at) as c_int;
    let set = CLOCK.load(SeqCst);
    if which == 0 && set != 0 && done == 0 { *at = [set, 0]; }
    done
}

pub struct Rng(pub u64);
impl Rng {
    pub fn below(&mut self, n: u64) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        (z ^ (z >> 31)) % n.max(1)
    }
    /// Counts down instead: [`Rng::fails`] says yes from the `n`th on, and with 0 never
    pub fn failing(self, n: u64) -> Rng { Rng(n) }
    pub fn fails(&mut self) -> bool {
        match self.0 { 0 => false, 1 => true, _ => { self.0 -= 1; false } }
    }
}

/// How a box behaves
#[derive(Clone, Default)]
enum Fate {
    #[default]
    Honest,
    /// fails from so many calls on
    Fails(u64),
    /// shows what it held then, and says it took what it drops
    Lies(BTreeMap<String, Vec<u8>>),
}
#[derive(Default)]
struct Held { now: BTreeMap<String, Vec<u8>>, earlier: BTreeMap<String, Vec<u8>>, fate: Fate }

/// A box in memory
#[derive(Default)]
pub struct Place(Mutex<Held>);

impl Place {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }
    /// How it will behave from now on; whether that is badly
    pub fn fate(&self, rng: &mut Rng, lies: bool) -> bool {
        let mut h = self.held();
        h.fate = match rng.below(10) {
            0 | 1 => Fate::Fails(rng.below(25)),
            2 | 3 if lies => Fate::Lies(h.earlier.clone()),
            _ => Fate::Honest,
        };
        if rng.below(6) == 0 { h.earlier = h.now.clone(); }
        !matches!(h.fate, Fate::Honest)
    }
    pub fn mend(&self) { self.held().fate = Fate::Honest; }
    pub fn honest(&self) -> bool { !matches!(self.held().fate, Fate::Lies(_)) }
    fn ask<T>(&self, f: impl FnOnce(&BTreeMap<String, Vec<u8>>) -> io::Result<T>) -> io::Result<T> {
        if life().dead { return Err(io::Error::other("killed")); }
        let mut h = self.held();
        h.turn()?;
        match &h.fate { Fate::Lies(shown) => f(shown), _ => f(&h.now) }
    }
}
impl Held {
    fn turn(&mut self) -> io::Result<()> {
        match &mut self.fate {
            Fate::Fails(0) => Err(io::ErrorKind::TimedOut.into()),
            Fate::Fails(n) => { *n -= 1; Ok(()) }
            _ => Ok(()),
        }
    }
}

impl PieceStore for Place {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        if op() { return Err(io::Error::other("killed")); }
        let mut h = self.held();
        h.turn()?;
        if matches!(h.fate, Fate::Lies(_)) { return Ok(()); }
        match h.now.get(n) {
            Some(was) if was == b => Ok(()),
            Some(_) => Err(io::ErrorKind::AlreadyExists.into()),
            None => { h.now.insert(n.into(), b.to_vec()); Ok(()) }
        }
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.ask(|m| m.get(n).cloned().ok_or_else(|| io::ErrorKind::NotFound.into())) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { Ok(self.get(n)?.into_iter().skip(o as usize).take(l as usize).collect()) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.ask(|m| Ok(m.contains_key(n))) }
    fn delete(&self, n: &str) -> io::Result<()> {
        if op() { return Err(io::Error::other("killed")); }
        let mut h = self.held();
        h.turn()?;
        if !matches!(h.fate, Fate::Lies(_)) { h.now.remove(n); }
        Ok(())
    }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.ask(|m| Ok(m.keys().filter(|k| k.starts_with(p)).cloned().collect())) }
    fn free(&self) -> io::Result<u64> { Ok(1 << 40) }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> { page_of(self.list(prefix)?, after, limit) }
    fn space(&self) -> io::Result<(u64, u64)> { Ok((1 << 40, 0)) }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { Ok(Vec::new()) }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    fn takes_records(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}
