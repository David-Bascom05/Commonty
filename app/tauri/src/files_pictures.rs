//! Pictures of Files (docs/design/files.md, Opening): a person's picture at the
//! size it is shown, drawn here as Photos draws them (photos-render), kept in
//! this sitting's memory. "/<token>/ft/<state>/<name>" is the grid's, "fp" the screen's.
use commonty_app_device::{device::Device, sitting::OfSitting};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};

/// A larger file is not read for its picture
const MOST: u64 = 100 << 20;
/// Pictures kept, in bytes: the oldest goes first
const KEPT: usize = 64 << 20;
/// Drawn at once: each holds a whole picture in memory
const AT_ONCE: usize = 2;

#[derive(Default)]
struct Pictures {
    kept: VecDeque<(String, Arc<Vec<u8>>)>,
    size: usize,
    drawing: Arc<(Mutex<usize>, Condvar)>,
}
impl OfSitting for Pictures {
    const APP: &'static str = "files";
}

impl Pictures {
    fn get(&self, path: &str) -> Option<Arc<Vec<u8>>> {
        self.kept.iter().find(|(p, _)| p == path).map(|(_, b)| b.clone())
    }
    fn keep(&mut self, path: String, b: Vec<u8>) {
        if self.get(&path).is_some() { return; }
        self.size += b.len();
        self.kept.push_back((path, Arc::new(b)));
        while self.size > KEPT {
            let Some((_, old)) = self.kept.pop_front() else { break };
            self.size -= old.len();
        }
    }
}

// one of the places to draw in, given back when dropped
struct Place(Arc<(Mutex<usize>, Condvar)>);
impl Place {
    fn take(of: Arc<(Mutex<usize>, Condvar)>) -> Place {
        let mut n = of.0.lock().unwrap_or_else(|e| e.into_inner());
        while *n >= AT_ONCE { n = of.1.wait(n).unwrap_or_else(|e| e.into_inner()); }
        *n += 1;
        drop(n);
        Place(of)
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        *self.0.0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.0.1.notify_one();
    }
}

pub fn picture(device: &Device, path: &str) -> Result<Vec<u8>, String> {
    let (kind, name) = device.files_address(path)?;
    let s = device.this_sitting().ok_or("locked")?;
    let kept = || s.memory(|p: &mut Pictures| (p.get(path), p.drawing.clone())).ok_or("locked");
    let (had, drawing) = kept()?;
    if let Some(b) = had { return Ok(b.to_vec()); }
    let _place = Place::take(drawing);
    // drawn while this one waited, or locked since
    if let Some(b) = kept()?.0 { return Ok(b.to_vec()); }
    let r = commonty_photos_render::make(&device.file_whole(&name, MOST)?)?;
    let b = match kind.as_str() { "ft" => r.grid2x, "fp" => r.screen, _ => return Err("no such picture".into()) };
    s.memory(|p: &mut Pictures| p.keep(path.into(), b.clone())).ok_or("locked")?;
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_pictures_go_first_and_the_bound_holds() {
        let mut p = Pictures::default();
        for i in 0..5 { p.keep(i.to_string(), vec![0; KEPT / 4]); }
        p.keep("4".into(), vec![0; KEPT / 4]);
        assert!(p.get("0").is_none() && p.get("1").is_some() && p.get("4").is_some());
        assert_eq!(p.size, KEPT);
    }

    #[test]
    fn no_more_are_drawn_at_once_than_there_are_places() {
        let of = Arc::new((Mutex::new(0), Condvar::new()));
        let most = Arc::new(Mutex::new(0));
        let all: Vec<_> = (0..8).map(|_| { let (of, most) = (of.clone(), most.clone()); std::thread::spawn(move || {
            let p = Place::take(of);
            let now = *p.0.0.lock().unwrap();
            let mut m = most.lock().unwrap();
            *m = now.max(*m);
            drop(m);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }) }).collect();
        for t in all { t.join().unwrap(); }
        assert!((1..=AT_ONCE).contains(&*most.lock().unwrap()));
        assert_eq!(*of.0.lock().unwrap(), 0);
    }
}
