use super::*;
use commonty_app_device::testing::{alone, PIN};
use std::io::Read;

/// Says what it is told to, and takes as long as it is let
#[derive(Default)]
struct StandIn {
    slow: AtomicBool,
    seen: AtomicUsize,
    size: Mutex<(usize, usize)>,
}
impl Reads for StandIn {
    fn read(&self, w: usize, h: usize, rgb: &[u8], go_on: &dyn Fn() -> bool) -> Result<Option<Text>, Blind> {
        assert_eq!(rgb.len(), w * h * 3);
        self.seen.fetch_add(1, Ordering::SeqCst);
        *self.size.lock().unwrap() = (w, h);
        while self.slow.load(Ordering::SeqCst) {
            if !go_on() {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let text = "Call 020 7946 0018".to_string();
        let ends = (1..=text.len()).map(|n| n as f32 * 0.05).collect();
        Ok(Some(Text { lines: vec![Line { ends, text, corners: [[0.1, 0.1], [0.9, 0.1], [0.9, 0.2], [0.1, 0.2]], sure: 0.9 }] }))
    }
}

fn here() -> (Device, Arc<Reader>, tempfile::TempDir) {
    register();
    let dir = tempfile::tempdir().unwrap();
    let d = alone(dir.path());
    d.unlock(Some(PIN)).unwrap();
    let r = of(&d).unwrap();
    (d, r, dir)
}

fn png(w: u32, h: u32) -> String {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(w, h, image::Rgb([250; 3])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    base64::engine::general_purpose::STANDARD.encode(out.into_inner())
}

fn until(f: impl Fn() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_open_picture_is_read_and_one_that_was_closed_no_further() {
    let (_d, r, _dir) = here();
    let by = Arc::new(StandIn::default());
    r.stand_in(by.clone());
    let ask = |v: Value| r.handle(&v);
    let read = ask(json!({ "do": "picture", "picture": png(40, 30) })).unwrap();
    assert_eq!((read["lines"][0]["fits"][0]["kind"].as_str(), *by.size.lock().unwrap()), (Some("phone"), (40, 30)));
    by.slow.store(true, Ordering::SeqCst);
    std::thread::scope(|s| {
        let open = s.spawn(|| r.handle(&json!({ "do": "picture", "picture": png(40, 30) })));
        until(|| by.seen.load(Ordering::SeqCst) == 2);
        ask(json!({ "do": "stop" })).unwrap();
        assert!(open.join().unwrap().unwrap()["lines"].is_null());
    });
    // the background gives way to one that is open
    std::thread::scope(|s| {
        let back = s.spawn(|| r.behind(1, 1, &[0; 3], &|| true));
        until(|| by.seen.load(Ordering::SeqCst) == 3);
        let open = s.spawn(|| r.handle(&json!({ "do": "picture", "picture": png(40, 30) })));
        assert!(back.join().unwrap().unwrap().is_none(), "it gave way");
        by.slow.store(false, Ordering::SeqCst);
        assert!(open.join().unwrap().unwrap()["lines"][0].is_object());
    });
}

// Threat: what a window hands over is no picture, or one that fills the memory
#[test]
fn what_is_no_picture_or_too_large_a_one_reaches_no_model() {
    let (_d, r, _dir) = here();
    let by = Arc::new(StandIn::default());
    r.stand_in(by.clone());
    for p in ["".into(), "%%%".into(), "aGVsbG8=".into(), png(SIDE + 1, 1), "A".repeat(MOST + 4)] {
        assert!(r.handle(&json!({ "do": "picture", "picture": p })).is_err());
    }
    assert_eq!(by.seen.load(Ordering::SeqCst), 0);
}

// Threat: a lock while a picture is read, or after it
#[test]
fn a_lock_ends_it_and_nothing_reads_after_it() {
    let (d, r, _dir) = here();
    let by = Arc::new(StandIn::default());
    r.stand_in(by.clone());
    by.slow.store(true, Ordering::SeqCst);
    std::thread::scope(|s| {
        let open = s.spawn(|| r.first(1, 1, &[0; 3], &|| true));
        until(|| by.seen.load(Ordering::SeqCst) == 1);
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(!matches!(open.join().unwrap(), Ok(Some(_))));
    });
    assert!(of(&d).is_err());
    assert!(matches!(r.first(1, 1, &[0; 3], &|| true), Err(Blind::Gone(_))) && by.seen.load(Ordering::SeqCst) == 1);
}

static ASKED: AtomicUsize = AtomicUsize::new(0);
static COSTS: AtomicBool = AtomicBool::new(true);

/// Says it is every file, and never ends
struct Wrong;
impl Fetch for Wrong {
    fn open(&self, _: &str, _: u64) -> std::io::Result<Box<dyn Read + Send>> {
        ASKED.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(std::io::repeat(7)))
    }
}

// Threats: a model that is another file than the list names, and one fetched over a network that costs money
#[test]
fn the_model_waits_for_wifi_and_is_only_the_file_the_list_names() {
    let (_d, r, _dir) = here();
    // a picture that was only opened fetches nothing
    assert!(r.handle(&json!({ "do": "picture", "picture": png(4, 4) })).unwrap()["lines"].is_null() && !r.getting());
    let get = || {
        r.get(|| Box::new(Wrong), || COSTS.load(Ordering::SeqCst)).unwrap();
        until(|| !r.getting());
    };
    get();
    assert_eq!(ASKED.load(Ordering::SeqCst), 0, "nothing goes over a network that costs money");
    COSTS.store(false, Ordering::SeqCst);
    get();
    let (s, m) = (r.store().unwrap(), used().unwrap());
    assert!(ASKED.load(Ordering::SeqCst) > 0 && s.held().unwrap().is_empty(), "nothing of it stays");
    // swapped on the disk: as large, and under its name
    for f in files(&m) {
        std::fs::File::create(s.dir().join(&f.sha256)).unwrap().set_len(f.size).unwrap();
    }
    assert!(r.ready().is_err() && s.path(&m.finds).is_none());
    r.forget().unwrap();
    assert!(files(&m).iter().all(|f| s.path(f).is_none()), "not wanted, it takes no room");
}
