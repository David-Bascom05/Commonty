//! A phone has no second process to be had: it looks, and reads words, within
//! the app. So it opens only the files of Commonty's own list, checked against
//! their hash, and only pictures of the person's own library (`APART`). The
//! words' network goes a minute after the last search: it is some 100 MB.
use crate::{files, of, store, Blind};
use commonty_app_device::sitting::Sitting;
use commonty_looks::model::{Pictures, Words};
use commonty_looks::vectors::Small;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};

const THREADS: usize = 4;
const UNUSED: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(60) };

#[derive(Default)]
pub(crate) struct Processes {
    words: Mutex<Option<(Words, Instant)>>,
    /// whoever drops the words once nobody searches is there
    watched: AtomicBool,
    /// how often all was ended: what began before gives no answer
    ended: AtomicU64,
}

impl Processes {
    /// It waits for nothing: one that reads just now drops them itself
    pub fn end(&self) {
        self.ended.fetch_add(1, Ordering::SeqCst);
        match self.words.try_lock() {
            Ok(mut w) => *w = None,
            Err(TryLockError::Poisoned(w)) => *w.into_inner() = None,
            Err(TryLockError::WouldBlock) => {}
        }
    }
    #[cfg(test)]
    pub fn kept(&self) -> bool {
        of(&self.words).is_some()
    }
}

fn threads() -> usize {
    (commonty_ai_runtime::cores() as usize).clamp(1, THREADS)
}

fn with<T>(s: &Sitting, p: &Arc<Processes>, f: impl FnOnce(&mut Words) -> T) -> Result<T, String> {
    let mut words = of(&p.words);
    // after its turn: a lock while it waited has ended it
    let began = p.ended.load(Ordering::SeqCst);
    let over = || !s.now() || p.ended.load(Ordering::SeqCst) != began;
    if over() {
        *words = None;
        return Err("locked".into());
    }
    if words.is_none() {
        let file = store(s.device())?.checked(&files().words).map_err(|e| e.to_string())?;
        *words = Some((Words::open(&file, threads())?, Instant::now()));
        watch(s, p);
    }
    let Some((net, used)) = words.as_mut() else { return Err("no model is loaded".into()) };
    let said = f(net);
    *used = Instant::now();
    if over() {
        *words = None;
        return Err("locked".into());
    }
    Ok(said)
}

fn watch(s: &Sitting, p: &Arc<Processes>) {
    if p.watched.swap(true, Ordering::SeqCst) {
        return;
    }
    let mine = p.clone();
    let began = s.device().behind(crate::APP, move |s| loop {
        std::thread::sleep(UNUSED / 10);
        let mut words = of(&mine.words);
        if !s.now() || words.as_ref().is_none_or(|(_, used)| used.elapsed() > UNUSED) {
            *words = None;
            // said while the words are held: who opens them next sees it
            mine.watched.store(false, Ordering::SeqCst);
            return;
        }
    });
    if !began {
        p.watched.store(false, Ordering::SeqCst);
    }
}

pub(crate) fn open(s: &Sitting, p: &Arc<Processes>) -> Result<(), String> {
    with(s, p, |_| ())
}

pub(crate) fn read(s: &Sitting, p: &Arc<Processes>, line: &str) -> Result<Option<Small>, String> {
    // (a line that says nothing looks for nothing)
    with(s, p, |w| w.vector(line).ok())
}

/// What looks at pictures
pub struct Eyes {
    net: Mutex<Pictures>,
    sitting: Sitting,
    processes: Arc<Processes>,
    began: u64,
}

pub(crate) fn eyes(s: &Sitting, p: Arc<Processes>) -> Result<Option<Eyes>, String> {
    let began = p.ended.load(Ordering::SeqCst);
    let file = store(s.device())?.checked(&files().pictures).map_err(|e| e.to_string())?;
    // this thread and those it starts: whatever else the phone does goes first
    #[cfg(target_os = "android")]
    let _ = rustix::process::nice(19);
    Ok(Some(Eyes { net: Mutex::new(Pictures::open(&file, false, threads())?), sitting: s.clone(), processes: p, began }))
}

impl Eyes {
    /// What one picture's file (JPEG, PNG, WebP, GIF) shows
    pub fn look(&self, file: &[u8]) -> Result<Small, Blind> {
        let over = || !self.sitting.now() || self.processes.ended.load(Ordering::SeqCst) != self.began;
        let gone = || Err(Blind::Gone("locked".into()));
        if over() {
            return gone();
        }
        let said = of(&self.net).vector(file);
        if over() {
            return gone();
        }
        said.map_err(Blind::This)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_app_core::lock::Why;
    use commonty_app_device::testing::{alone, PIN};

    fn jpeg(c: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95).encode_image(&image::RgbImage::from_pixel(160, 120, image::Rgb(c))).expect("a picture");
        out
    }
    fn until(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !f() {
            assert!(Instant::now() < end, "never: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The threats: a phone's look, or the words, go on after the lock; a file that is not the list's is opened
    #[test]
    fn what_looks_within_the_app_ends_with_the_lock_and_opens_no_file_but_the_lists() {
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        crate::testing::made_up(&d.dir, "");
        d.unlock(Some(PIN)).unwrap();
        let s = d.this_sitting().unwrap();
        let p = Arc::new(Processes::default());
        let e = eyes(&s, p.clone()).unwrap().unwrap();
        let (red, green) = (e.look(&jpeg([230, 20, 20])).unwrap(), e.look(&jpeg([20, 220, 30])).unwrap());
        assert!(matches!(e.look(b"no picture"), Err(Blind::This(_))), "the next is looked at all the same");
        let line = read(&s, &p, "red").unwrap().unwrap();
        let near = |v: &Small| v.of.iter().zip(&line.of).map(|(a, b)| f32::from(*a) * f32::from(*b)).sum::<f32>() * v.by * line.by;
        assert!(near(&red) > near(&green));
        // nobody searches: its memory goes, and it comes again
        until("the words go", || !p.kept());
        read(&s, &p, "red").unwrap().unwrap();
        assert!(p.kept());
        // switched off: the same, in the same sitting
        p.end();
        assert!(!p.kept() && matches!(e.look(&jpeg([230, 20, 20])), Err(Blind::Gone(_))));
        let e = eyes(&s, p.clone()).unwrap().unwrap();
        open(&s, &p).unwrap();
        assert!(p.kept() && e.look(&jpeg([230, 20, 20])).is_ok());
        d.lock(Why::Asked);
        assert_eq!(e.look(&jpeg([230, 20, 20])), Err(Blind::Gone("locked".into())));
        assert!(read(&s, &p, "red").is_err() && !p.kept());
        // the next sitting, and a file that was changed
        d.unlock(Some(PIN)).unwrap();
        let s = d.this_sitting().unwrap();
        assert_eq!(e.look(&jpeg([230, 20, 20])), Err(Blind::Gone("locked".into())), "those of the sitting before see no more");
        for f in [files().words, files().pictures] {
            std::fs::write(store(&d).unwrap().path(&f).unwrap(), b"another").unwrap();
        }
        assert!(read(&s, &p, "red").is_err() && eyes(&s, p).is_err());
    }
}
