//! Opening a photo shows its screen picture fitted to the viewer, one for
//! one (photos.md, Browsing). Fitting is a decode and a resize, so it is
//! done ahead on background threads for what the grid shows and what is near
//! it, and kept here within a budget in bytes: a tap finds it made, and the
//! window only receives and decodes a small picture.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_photos_core::pack::Size;
use commonty_photos_store::cache::Memory;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

// how many fitted pictures wait in line at most: the oldest asks go first
const MOST_WAITING: usize = 400;
// threads fitting at once, beside the window's own
const WORKERS: usize = 2;

type Source = dyn Fn(&str, Size) -> Option<Arc<Vec<u8>>> + Send + Sync;

/// What a fitted picture is made from: the screen's picture at half when
/// the box is within it, a quarter of the decoding; else the whole one.
pub fn from_size((w, h): (u32, u32)) -> Size {
    if w <= Size::Half.pixels() && h <= Size::Half.pixels() { Size::Half } else { Size::Screen }
}

pub struct Fitted {
    made: Memory,
    // the viewer's box in device pixels, as the window last said
    size: Mutex<Option<(u32, u32)>>,
    waiting: Mutex<(VecDeque<String>, HashSet<String>)>,
    working: AtomicUsize,
    // locked: nothing more is asked or made
    over: AtomicBool,
    // pictures being opened now: the threads fitting ahead wait for them
    opening: AtomicUsize,
    // a photo's screen picture in that size, if this device holds it
    // without the network
    source: Box<Source>,
}

fn key(id: &str, (w, h): (u32, u32)) -> String { format!("{w}x{h}/{id}") }

impl Fitted {
    pub fn new(most_bytes: usize, source: Box<Source>) -> Arc<Fitted> {
        Arc::new(Fitted { made: Memory::new(most_bytes), size: Mutex::new(None), waiting: Mutex::default(), working: AtomicUsize::new(0), over: AtomicBool::new(false), opening: AtomicUsize::new(0), source })
    }

    /// The picture fitted in `size`, made now if it is not made yet.
    pub fn get(&self, id: &str, size: (u32, u32), screen: impl FnOnce(Size) -> Result<Vec<u8>, String>) -> Result<Arc<Vec<u8>>, String> {
        let k = key(id, size);
        if let Some(hit) = self.made.get(&k) { return Ok(hit); }
        self.opening.fetch_add(1, Ordering::SeqCst);
        let made = screen(from_size(size)).and_then(|s| commonty_photos_render::fit(&s, size.0, size.1));
        self.opening.fetch_sub(1, Ordering::SeqCst);
        let made = Arc::new(made?);
        self.made.put(&k, made.clone());
        Ok(made)
    }

    /// Locked: what waits is dropped, and it is back once no thread makes one
    pub fn close(&self) {
        self.over.store(true, Ordering::SeqCst);
        *self.waiting.lock().unwrap_or_else(|e| e.into_inner()) = Default::default();
        while self.working.load(Ordering::SeqCst) > 0 { std::thread::sleep(std::time::Duration::from_millis(1)); }
    }

    /// Fit these next, before anything asked earlier, in the size the
    /// window last said; the first of them first.
    pub fn ahead(self: &Arc<Self>, ids: &[String], size: Option<(u32, u32)>) {
        if let Some(s) = size { *self.size.lock().unwrap_or_else(|e| e.into_inner()) = Some(s); }
        let Some(size) = *self.size.lock().unwrap_or_else(|e| e.into_inner()) else { return };
        {
            let mut w = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
            if self.over.load(Ordering::SeqCst) { return; }
            for id in ids.iter().rev() {
                let k = key(id, size);
                if self.made.has(&k) { continue; }
                if w.1.contains(&k) { w.0.retain(|x| *x != k); } else { w.1.insert(k.clone()); }
                w.0.push_front(k);
            }
            while w.0.len() > MOST_WAITING {
                if let Some(old) = w.0.pop_back() { w.1.remove(&old); }
            }
        }
        while self.working.load(Ordering::SeqCst) < WORKERS {
            self.working.fetch_add(1, Ordering::SeqCst);
            let me = self.clone();
            std::thread::spawn(move || me.work());
        }
    }

    fn work(&self) {
        loop {
            while let Some(k) = self.next() {
                // a picture being opened has the machine first
                while self.opening.load(Ordering::SeqCst) > 0 { std::thread::sleep(std::time::Duration::from_millis(1)); }
                self.make(&k);
            }
            self.working.fetch_sub(1, Ordering::SeqCst);
            // stay for an ask that came in as this thread was leaving
            if self.waiting.lock().unwrap_or_else(|e| e.into_inner()).0.is_empty() { return; }
            if self.working.fetch_add(1, Ordering::SeqCst) >= WORKERS {
                self.working.fetch_sub(1, Ordering::SeqCst);
                return;
            }
        }
    }

    fn next(&self) -> Option<String> {
        let mut w = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        let n = w.0.pop_front();
        if let Some(k) = &n { w.1.remove(k); }
        n
    }

    fn make(&self, k: &str) {
        let Some((dims, id)) = k.split_once('/') else { return };
        let Some(size) = crate::photos::fit_size(dims) else { return };
        if self.made.has(k) { return; }
        if let Some(screen) = (self.source)(id, from_size(size)) {
            if let Ok(made) = commonty_photos_render::fit(&screen, size.0, size.1) { self.made.put(k, Arc::new(made)); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Arc<Vec<u8>> { Arc::new(commonty_photos_render::sample(640, 480, 9)) }

    // Closed in the middle of its line: nothing is made after, whatever waited
    #[test]
    fn once_closed_nothing_more_is_made() {
        let made = Arc::new(AtomicUsize::new(0));
        let m = made.clone();
        let f = Fitted::new(64 << 20, Box::new(move |_, _| { m.fetch_add(1, Ordering::SeqCst); std::thread::sleep(std::time::Duration::from_millis(2)); Some(sample()) }));
        let ids: Vec<String> = (0..200).map(|i| format!("{i:064x}")).collect();
        f.ahead(&ids, Some((320, 200)));
        while made.load(Ordering::SeqCst) == 0 { std::thread::yield_now(); }
        f.close();
        let n = made.load(Ordering::SeqCst);
        assert!(n < 200, "all made before it closed: nothing tested");
        f.ahead(&ids, None);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(made.load(Ordering::SeqCst), n);
        assert_eq!(f.working.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn asked_ahead_is_made_before_it_is_opened() {
        let f = Fitted::new(64 << 20, Box::new(|id, s| (id != "none" && s == Size::Half).then(sample)));
        let ids: Vec<String> = (0..6).map(|i| format!("{i:064x}")).chain(["none".to_string()]).collect();
        f.ahead(&ids, Some((320, 200)));
        let t = std::time::Instant::now();
        while ids[..6].iter().any(|i| !f.made.has(&key(i, (320, 200)))) {
            assert!(t.elapsed().as_secs() < 20, "fitting ahead never finished");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // made, so opening it does not fit again
        let got = f.get(&ids[0], (320, 200), |_| Err("fitted again".into())).unwrap();
        assert_eq!(from_size((1281, 10)), Size::Screen);
        let img = image::load_from_memory(&got).unwrap();
        assert_eq!((img.width(), img.height()), (267, 200));
        // what this device does not hold is never made, and asking is no error
        assert!(!f.made.has(&key("none", (320, 200))));
        // nothing is fitted before the window says its size
        let g = Fitted::new(64 << 20, Box::new(|_, _| Some(sample())));
        g.ahead(&ids, None);
        assert!(g.waiting.lock().unwrap().0.is_empty());
    }

    #[test]
    fn the_line_keeps_the_newest_asks() {
        let f = Fitted::new(64 << 20, Box::new(|_, _| None));
        *f.size.lock().unwrap() = Some((10, 10));
        // no worker takes from the line while it is filled by hand
        f.working.store(WORKERS, Ordering::SeqCst);
        let ids: Vec<String> = (0..MOST_WAITING + 50).map(|i| i.to_string()).collect();
        f.ahead(&ids[..MOST_WAITING], None);
        f.ahead(&ids[MOST_WAITING..], None);
        let w = f.waiting.lock().unwrap();
        assert_eq!(w.0.len(), MOST_WAITING);
        assert_eq!(w.0.front().unwrap(), &key(&ids[MOST_WAITING], (10, 10)));
        assert!(!w.1.contains(&key(&ids[MOST_WAITING - 1], (10, 10))), "the oldest asks went");
    }
}
