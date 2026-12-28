//! The Linux this program runs on, for `still`: what the kernel says is written
//! to its disks, their filesystems frozen, and its encrypted partitions as the
//! system has them open. Needs root.
//!
//! The kernel's word are its trace events `block_rq_issue` and
//! `block_rq_complete`: disk, first sector and length of every request that is
//! given to a disk, and that is done. In between its bytes may be on the disk or
//! not, so it counts as written all that time. It is asked for in a trace of its
//! own, beside any other, that is gone with this program's end of it. A disk
//! whose driver takes no such requests (a disk array, some of the newest NVMe
//! disks with two ways to them) would write unseen, and is refused. What the
//! trace says is held against the disk's own count of what was written.
use crate::bytes::{RangeSet, ReadAt};
use crate::freeze::Freezer;
use crate::still::{Disk, Limits, Machine};
use crate::usedmap::Place;
use crate::{Error, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const TRACING: &str = "/sys/kernel/tracing";

fn refused<T>(why: impl std::fmt::Display) -> Result<T> {
    Err(Error::Refused(why.to_string()))
}

fn told(path: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// A disk read past the system's memory of it
struct Direct {
    file: std::fs::File,
    size: u64,
}

impl Direct {
    fn open(path: &Path) -> Result<Self> {
        use std::io::Seek;
        let mut file = std::fs::File::options().read(true).custom_flags(libc::O_DIRECT).open(path)?;
        let size = file.seek(std::io::SeekFrom::End(0))?;
        Ok(Direct { file, size })
    }
}

impl ReadAt for Direct {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        // whole blocks into memory that begins at one, as such a read asks for
        const BLOCK: u64 = 4096;
        const MOST: u64 = 4 << 20;
        let end = off.checked_add(buf.len() as u64).filter(|e| *e <= self.size).ok_or(std::io::ErrorKind::UnexpectedEof)?;
        let mut at = off;
        let mut memory = Vec::new();
        while at < end {
            let from = at / BLOCK * BLOCK;
            let to = (from + MOST).min(end).next_multiple_of(BLOCK).min(self.size);
            let n = (to - from) as usize;
            memory.resize(n + BLOCK as usize, 0u8);
            let skip = memory.as_ptr().align_offset(BLOCK as usize);
            let into = &mut memory[skip..skip + n];
            self.file.read_exact_at(into, from)?;
            let stop = to.min(end);
            buf[(at - off) as usize..(stop - off) as usize].copy_from_slice(&into[(at - from) as usize..(stop - from) as usize]);
            at = stop;
        }
        Ok(())
    }
    fn size(&self) -> u64 {
        self.size
    }
}

// a block device's number, and what sysfs has of it
type Number = (u32, u32);

fn number(path: &Path) -> Result<Number> {
    let m = std::fs::metadata(path)?.rdev();
    Ok((libc::major(m), libc::minor(m)))
}

fn sysfs(n: Number) -> PathBuf {
    let p = PathBuf::from(format!("/sys/dev/block/{}:{}", n.0, n.1));
    std::fs::canonicalize(&p).unwrap_or(p)
}

fn parse_number(s: &str) -> Option<Number> {
    let (a, b) = s.trim().split_once(':')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

// the disks a device lies on, through partitions, volumes and containers
fn disks_under(n: Number, into: &mut BTreeSet<Number>) {
    let at = sysfs(n);
    let slaves: Vec<Number> = std::fs::read_dir(at.join("slaves")).into_iter().flatten().flatten().filter_map(|e| parse_number(&told(e.path().join("dev"))?)).collect();
    if !slaves.is_empty() {
        slaves.into_iter().for_each(|s| disks_under(s, into));
    } else if at.join("partition").exists() {
        into.extend(at.parent().and_then(|p| parse_number(&told(p.join("dev"))?)));
    } else {
        into.insert(n);
    }
}

// a place where each filesystem on these disks is mounted
fn mounts(disks: &BTreeSet<Number>, info: &str) -> Vec<PathBuf> {
    let mut out: BTreeMap<Number, PathBuf> = BTreeMap::new();
    for line in info.lines() {
        let Some((left, right)) = line.split_once(" - ") else { continue };
        let (left, right): (Vec<&str>, Vec<&str>) = (left.split(' ').collect(), right.split(' ').collect());
        let (Some(dev), Some(at)) = (left.get(2).and_then(|s| parse_number(s)), left.get(4)) else { continue };
        // btrfs has a number of its own, and only its source says what it is on
        let dev = if dev.0 == 0 { right.get(1).filter(|s| s.starts_with('/')).and_then(|s| number(&unescaped(s)).ok()) } else { Some(dev) };
        let Some(dev) = dev else { continue };
        let mut under = BTreeSet::new();
        disks_under(dev, &mut under);
        if !under.is_disjoint(disks) {
            out.entry(dev).or_insert_with(|| unescaped(at));
        }
    }
    out.into_values().collect()
}

// spaces and such are written as \040 there
fn unescaped(s: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let code = b.get(i + 1..i + 4).filter(|_| b[i] == b'\\').and_then(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 8).ok());
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 4 } else { 1 };
    }
    std::ffi::OsString::from_vec(out).into()
}

#[derive(Default)]
struct Heard {
    written: Vec<RangeSet>,
    // begun, and not over
    open: Vec<RangeSet>,
    // sectors of each disk, ever
    sectors: Vec<u64>,
    mark: u64,
    lost: Option<String>,
}

struct Trace {
    at: PathBuf,
    heard: Arc<(Mutex<Heard>, Condvar)>,
    stop: Arc<AtomicBool>,
    reader: Option<std::thread::JoinHandle<()>>,
    marker: std::fs::File,
    marks: u64,
    disks: Vec<Number>,
    // what each disk had counted when this began
    before: Vec<u64>,
}

const EVENTS: [&str; 2] = ["block_rq_issue", "block_rq_complete"];

struct Event {
    over: bool,
    disk: Number,
    write: bool,
    sector: u64,
    n: u64,
}

// what an event's line says
fn event(line: &str) -> Option<Event> {
    let (over, rest) = EVENTS.iter().enumerate().find_map(|(i, e)| Some((i == 1, line.split_once(e)?.1.strip_prefix(": ")?)))?;
    let mut w = rest.split(' ');
    let (dev, what) = (w.next()?, w.next()?);
    let (a, b) = dev.split_once(',')?;
    // the command in brackets is bytes in hexadecimal, or none. A program's name
    // stands at the end, and may be anything
    let (sector, n) = rest.split_once(" (")?.1.split_once(") ")?.1.split_once(" + ")?;
    let n = n.split(' ').next()?;
    // a flush before a write is told as F in front of it
    let read = what.trim_start_matches('F').starts_with('R');
    Some(Event { over, disk: (a.parse().ok()?, b.parse().ok()?), write: !read, sector: sector.parse().ok()?, n: n.parse().ok()? })
}

impl Heard {
    fn of(disks: usize) -> Self {
        Heard { written: vec![RangeSet::new(); disks], open: vec![RangeSet::new(); disks], sectors: vec![0; disks], ..Heard::default() }
    }

    fn line(&mut self, l: &str, disks: &[Number]) {
        if let Some((_, mark)) = l.split_once("tracing_mark_write: commonty ") {
            self.mark = mark.trim().parse().unwrap_or(self.mark);
        } else if EVENTS.iter().any(|e| l.contains(&format!("{e}: "))) {
            let Some(e) = event(l) else {
                self.lost.get_or_insert(format!("not understood: {l}"));
                return;
            };
            // a flush alone has a place that is none, and no length
            let Some(at) = disks.iter().position(|d| *d == e.disk).filter(|_| e.write && e.n > 0) else { return };
            let (a, b) = (e.sector * 512, (e.sector + e.n) * 512);
            self.written[at].insert(a, b);
            if e.over {
                self.open[at].remove(a, b);
                self.sectors[at] += e.n;
            } else {
                self.open[at].insert(a, b);
            }
        } else if l.contains("LOST") {
            self.lost.get_or_insert(l.trim().to_string());
        }
    }

    // since the last time, and what is not over, which is told again until it is
    fn take(&mut self) -> Vec<RangeSet> {
        self.written.iter_mut().zip(&self.open).map(|(w, open)| {
            let mut out = std::mem::take(w);
            out.union(open);
            out
        }).collect()
    }
}

impl Trace {
    fn begin(disks: &[Number], kib: u64) -> Result<Self> {
        let at = Path::new(TRACING).join(format!("instances/commonty-{}", std::process::id()));
        // one left by a program of the same number that ended early
        let _ = std::fs::remove_dir(&at);
        std::fs::create_dir(&at).map_err(|e| Error::Refused(format!("this system's kernel does not tell what is written to its disks ({e})")))?;
        let mut t = Trace {
            heard: Arc::new((Mutex::new(Heard::of(disks.len())), Condvar::new())),
            stop: Arc::new(AtomicBool::new(false)),
            reader: None,
            marker: std::fs::File::options().write(true).open(at.join("trace_marker"))?,
            marks: 0,
            disks: disks.to_vec(),
            before: vec![],
            at,
        };
        let set = |file: &str, what: &str| std::fs::write(t.at.join(file), what).map_err(|e| Error::Refused(format!("the kernel's trace: {file}: {e}")));
        // one clock for all processors: what was done before a mark stands before it
        set("trace_clock", "global")?;
        set("buffer_size_kb", &kib.to_string())?;
        let which: Vec<String> = disks.iter().map(|d| format!("dev == {}", (d.0 as u64) << 20 | d.1 as u64)).collect();
        for e in EVENTS {
            set(&format!("events/block/{e}/filter"), &format!("({}) && !(rwbs ~ \"R*\")", which.join(" || ")))?;
        }
        // the end of a write first: of one that began before all this, it is told
        for e in EVENTS.iter().rev() {
            set(&format!("events/block/{e}/enable"), "1")?;
        }
        let pipe = std::fs::File::options().read(true).custom_flags(libc::O_NONBLOCK).open(t.at.join("trace_pipe"))?;
        let (heard, stop, of) = (t.heard.clone(), t.stop.clone(), t.disks.clone());
        t.reader = Some(std::thread::spawn(move || listen(pipe, &heard, &stop, &of)));
        t.before = t.counted()?;
        // it is heard at all
        t.written()?;
        Ok(t)
    }

    // the disks' own count of sectors written and discarded
    fn counted(&self) -> Result<Vec<u64>> {
        self.disks.iter().map(|d| {
            let s = std::fs::read_to_string(sysfs(*d).join("stat"))?;
            let n: Vec<u64> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            // discards are counted since Linux 4.18
            let written = n.get(6).ok_or_else(|| Error::Refused("a disk's own count of what was written is not understood".into()))?;
            Ok(written + n.get(13).unwrap_or(&0))
        }).collect()
    }

    fn written(&mut self) -> Result<Vec<RangeSet>> {
        // before the mark: what these have counted, the trace has told by then
        let counted = self.counted()?;
        self.marks += 1;
        self.marker.write_all(format!("commonty {}\n", self.marks).as_bytes())?;
        let until = Instant::now() + Duration::from_secs(10);
        let (lock, ready) = &*self.heard;
        let mut h = lock.lock().expect("the trace's reader");
        while h.mark < self.marks && h.lost.is_none() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return refused("the kernel does not tell any more what is written to the disks. Nothing was saved");
            }
            h = ready.wait_timeout(h, left).expect("the trace's reader").0;
        }
        if h.lost.is_none() {
            h.lost = self.overrun()?;
        }
        let short = counted.iter().zip(&self.before).zip(&h.sectors).find(|((now, before), told)| now.saturating_sub(**before) > **told);
        if let Some(why) = short.map(|((now, before), told)| format!("{} sectors were written, and {told} told of", now - before)) {
            h.lost.get_or_insert(why);
        }
        if let Some(why) = &h.lost {
            return refused(format!("the kernel lost some of what was written to the disks ({why}). Nothing was saved; it is tried again at the next time"));
        }
        Ok(h.take())
    }

    fn overrun(&self) -> Result<Option<String>> {
        for cpu in std::fs::read_dir(self.at.join("per_cpu"))? {
            let stats = std::fs::read_to_string(cpu?.path().join("stats"))?;
            for l in stats.lines() {
                if let Some((what @ ("overrun" | "commit overrun" | "dropped events"), n)) = l.split_once(": ") {
                    if n.trim() != "0" {
                        return Ok(Some(format!("{what} {n}")));
                    }
                }
            }
        }
        Ok(None)
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        for e in EVENTS {
            let _ = std::fs::write(self.at.join(format!("events/block/{e}/enable")), "0");
        }
        self.stop.store(true, SeqCst);
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
        // the marker is still open, and holds it
        if let Ok(null) = std::fs::File::open("/dev/null") {
            self.marker = null;
        }
        let _ = std::fs::remove_dir(&self.at);
    }
}

fn listen(mut pipe: std::fs::File, heard: &(Mutex<Heard>, Condvar), stop: &AtomicBool, disks: &[Number]) {
    let (lock, ready) = heard;
    let (mut text, mut buf) = (Vec::new(), vec![0u8; 64 << 10]);
    let fail = |why: String| {
        lock.lock().expect("heard").lost.get_or_insert(why);
        ready.notify_all();
    };
    while !stop.load(SeqCst) {
        match pipe.read(&mut buf) {
            Ok(n) if n > 0 => text.extend_from_slice(&buf[..n]),
            Err(e) if !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => return fail(e.to_string()),
            _ => {
                let mut p = libc::pollfd { fd: pipe.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                // SAFETY: one descriptor, open while this runs
                unsafe { libc::poll(&mut p, 1, 100) };
                continue;
            }
        }
        let Some(end) = text.iter().rposition(|b| *b == b'\n') else { continue };
        let lines = String::from_utf8_lossy(&text[..end]).into_owned();
        text.drain(..=end);
        let mut h = lock.lock().expect("heard");
        for l in lines.lines() {
            h.line(l, disks);
        }
        ready.notify_all();
    }
}

/// This computer, with some of its disks
pub struct Linux {
    disks: Vec<Disk>,
    numbers: Vec<Number>,
    trace: Trace,
    freezer: Freezer,
    began: Instant,
    limits: Limits,
}

impl Linux {
    /// The disks to save: where each is, its serial number and its model
    pub fn new(disks: &[(&Path, &str, &str)]) -> Result<Self> {
        let mut out = Vec::new();
        let mut numbers = Vec::new();
        for (path, serial, model) in disks {
            let n = number(path)?;
            let at = sysfs(n);
            if !at.join("mq").is_dir() || at.join("partition").exists() {
                return refused(format!("the kernel does not tell what is written to {model} {serial}: it cannot be saved while the computer runs"));
            }
            let sector = told(at.join("queue/logical_block_size")).and_then(|s| s.parse().ok()).ok_or_else(|| Error::Refused(format!("the sectors of {model} {serial} are not known")))?;
            out.push(Disk { serial: (*serial).into(), model: (*model).into(), sector, dev: Rc::new(Direct::open(path)?) });
            numbers.push(n);
        }
        let free = told("/proc/meminfo").and_then(|s| s.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix(" kB")?.parse::<u64>().ok())).ok_or_else(|| Error::Refused("how much memory is free is not known".into()))? << 10;
        let trace = Trace::begin(&numbers, if free < 1 << 30 { 1024 } else { 4096 })?;
        let on = mounts(&numbers.iter().copied().collect(), &std::fs::read_to_string("/proc/self/mountinfo")?);
        let freezer = Freezer::new(&on.iter().map(|p| p.as_path()).collect::<Vec<_>>())?;
        Ok(Linux { disks: out, numbers, trace, freezer, began: Instant::now(), limits: Limits::fitting(free) })
    }

    /// As much as this computer's memory allows
    pub fn limits(&self) -> Limits {
        self.limits
    }

    // the opened content of the container at a place of disk `on`
    fn mapping(&self, on: Number, at: &Place) -> Option<PathBuf> {
        std::fs::read_dir("/sys/class/block").ok()?.flatten().find_map(|e| {
            let p = e.path();
            told(p.join("dm/uuid"))?.starts_with("CRYPT-LUKS").then_some(())?;
            let mut slaves = std::fs::read_dir(p.join("slaves")).ok()?.flatten();
            let (slave, None) = (slaves.next()?, slaves.next()) else { return None };
            let under = sysfs(parse_number(&told(slave.path().join("dev"))?)?);
            let sectors = |f: &str| told(under.join(f)).and_then(|s| s.parse::<u64>().ok());
            let (disk, start) = if under.join("partition").exists() { (under.parent()?.to_path_buf(), sectors("start")?) } else { (under.clone(), 0) };
            let here = parse_number(&told(disk.join("dev"))?)? == on && start * 512 == at.start && sectors("size")? * 512 == at.len;
            here.then(|| Path::new("/dev").join(e.file_name()))
        })
    }
}

impl Machine for Linux {
    fn disks(&self) -> &[Disk] {
        &self.disks
    }
    fn content(&mut self, at: &Place) -> Result<Option<Rc<dyn ReadAt>>> {
        let Some(i) = self.disks.iter().position(|d| (&d.serial, &d.model) == (&at.serial, &at.model)) else { return Ok(None) };
        match self.mapping(self.numbers[i], at) {
            Some(p) => Ok(Some(Rc::new(Direct::open(&p)?))),
            None => Ok(None),
        }
    }
    fn written(&mut self) -> Result<Vec<RangeSet>> {
        self.trace.written()
    }
    fn freeze(&mut self) -> Result<()> {
        // those that Linux cannot freeze show in `written`, if they are not still
        self.freezer.freeze().map(|_| ())
    }
    fn thaw(&mut self) -> Result<bool> {
        self.freezer.thaw()
    }
    fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernels_lines_are_read() {
        let l = |s: &str| event(&format!("  kworker/0:1-12 [000] ..s1. 12.5: block_rq_{s}")).map(|e| (e.over, e.disk, e.write, e.sector, e.n));
        assert_eq!(l("complete: 254,16 WSM () 120 + 8 be,0,3 [0]"), Some((true, (254, 16), true, 120, 8)));
        assert_eq!(l("complete: 8,0 FWFS () 4096 + 16 [0]"), Some((true, (8, 0), true, 4096, 16)));
        assert_eq!(l("complete: 8,0 DS (42 00 00) 2048 + 1024 none,0,0 [0]"), Some((true, (8, 0), true, 2048, 1024)));
        assert_eq!(l("complete: 8,0 RA () 1 + 8 be,0,4 [0]").map(|e| e.2), Some(false));
        assert_eq!(l("complete: 7,0 FF () 18446744073709551615 + 0 none,0,0 [0]"), Some((true, (7, 0), true, u64::MAX, 0)));
        // with how many bytes, and a program that has an odd name
        assert_eq!(l("issue: 8,0 WS 4096 () 120 + 8 be,0,4 [(a) 9 + 9]"), Some((false, (8, 0), true, 120, 8)));
        assert!(event("something else").is_none());
    }

    // Its bytes may be on the disk before its end is told: read then, and asked
    // for only by its end, they would pass for what was there before
    #[test]
    fn a_write_counts_from_its_beginning_to_its_end() {
        let mut h = Heard::of(1);
        let mut told = |l: &str| {
            h.line(&format!("x: block_rq_{l}"), &[(8, 0)]);
            h.take()[0].iter().map(|(a, b)| (a / 512, b / 512)).collect::<Vec<_>>()
        };
        assert_eq!(told("issue: 8,0 W 8192 () 100 + 16 be,0,4 [x]"), [(100, 116)]);
        // however often it is asked, until it is over, and then once more
        assert_eq!(told("issue: 8,0 R 4096 () 500 + 8 be,0,4 [x]"), [(100, 116)]);
        assert_eq!(told("complete: 8,0 W () 100 + 8 be,0,4 [0]"), [(100, 116)]);
        assert_eq!(told("complete: 8,0 W () 108 + 8 be,0,4 [0]"), [(108, 116)]);
        assert_eq!(told("complete: 8,0 R () 500 + 8 be,0,4 [0]"), []);
        // begun before anybody asked
        assert_eq!(told("complete: 8,0 W () 700 + 8 be,0,4 [0]"), [(700, 708)]);
        // the disk's own count is of what is over
        assert_eq!(h.sectors, [24]);
    }

    #[test]
    fn mounts_are_told_apart() {
        let none = BTreeSet::new();
        assert!(mounts(&none, "36 35 98:0 / /mnt1 rw,noatime master:1 - ext3 /dev/root rw\n").is_empty());
        let info = "36 35 9998:5 / /a\\040b rw - ext4 /dev/x rw\n37 35 9998:5 /sub /c rw - ext4 /dev/x rw\n38 35 0:22 / /proc rw - proc proc rw\nnonsense\n";
        assert_eq!(mounts(&[(9998, 5)].into(), info), [PathBuf::from("/a b")]);
    }
}
