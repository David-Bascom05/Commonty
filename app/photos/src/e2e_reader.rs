use super::*;
use crate::photos::PhotosExt;
use commonty_ai_reading::Line;
use commonty_app_device::testing::{alone, PIN};
use serde_json::{json, Value};
use std::io::Read;

/// Says what it is told to, and takes as long as it is let
#[derive(Default)]
struct StandIn { slow: AtomicBool, seen: AtomicUsize, wrong: Mutex<Option<fn() -> Blind>> }
impl Reads for StandIn {
    fn read(&self, _: usize, _: usize, _: &[u8], go_on: &dyn Fn() -> bool) -> Result<Option<Text>, Blind> {
        self.seen.fetch_add(1, Ordering::SeqCst);
        if let Some(e) = *self.wrong.lock().unwrap() { return Err(e()); }
        while self.slow.load(Ordering::SeqCst) {
            if !go_on() { return Ok(None); }
            std::thread::sleep(Duration::from_millis(5));
        }
        let text = "Total 41.20".to_string();
        Ok(Some(Text { lines: vec![Line { ends: (1..=text.len()).map(|n| n as f32 * 0.01).collect(), text, corners: [[0.1, 0.1], [0.9, 0.1], [0.9, 0.2], [0.1, 0.2]], sure: 0.9 }] }))
    }
}

struct Here { d: Device, _dir: tempfile::TempDir, ids: Vec<String>, by: Arc<StandIn> }

fn here(photos: u8) -> Here {
    crate::register();
    let dir = tempfile::tempdir().unwrap();
    let d = alone(dir.path());
    d.unlock(Some(PIN)).unwrap();
    let jpeg = |n: u8| {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, n * 50]))).unwrap();
        out
    };
    let files = (1..=photos).map(|n| (format!("p{n}.jpg"), jpeg(n), 1_700_000_000 + i64::from(n) * 100)).collect();
    let ids = d.photos_add(files).unwrap().as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
    let by = Arc::new(StandIn::default());
    parts(&d).unwrap().of::<Reader>().stand_in(by.clone());
    Here { d, _dir: dir, ids, by }
}

fn id(s: &str) -> Id { commonty_photos_core::fingerprint::parse(s).unwrap() }
impl Here {
    fn ask(&self, v: Value) -> Value { self.d.photos(&v).unwrap() }
    fn open(&self, n: usize) -> Value { self.ask(json!({ "do": "words", "id": self.ids[n], "read": true })) }
    fn look(&self, step: &mut Step, n: usize) -> Result<bool, String> {
        let p = picture(&self.d, &id(&self.ids[n])).unwrap().unwrap();
        step.look(&self.d, p.item, p.width as usize, p.height as usize, &p.rgb, &|| true)
    }
    fn seen(&self) -> usize { self.by.seen.load(Ordering::SeqCst) }
    fn until(&self, seen: usize) {
        let began = Instant::now();
        while self.seen() < seen { assert!(began.elapsed() < Duration::from_secs(20)); std::thread::sleep(Duration::from_millis(5)); }
    }
}

#[test]
fn an_open_photo_is_read_once_and_one_that_was_left_no_further() {
    let h = here(2);
    assert!(h.ask(json!({ "do": "words", "id": h.ids[0] }))["lines"].is_null() && h.seen() == 0, "only when it is asked to");
    assert_eq!(h.open(0)["lines"][0]["text"], "Total 41.20");
    assert_eq!((h.open(0)["lines"].as_array().unwrap().len(), h.seen()), (1, 1), "kept, and not read twice");
    h.by.slow.store(true, Ordering::SeqCst);
    std::thread::scope(|s| {
        let first = s.spawn(|| h.open(1));
        h.until(2);
        // the next one is opened: it is kept already, or read at once; here the same is opened anew
        let second = s.spawn(|| h.open(1));
        assert!(first.join().unwrap()["lines"].is_null(), "one that was left is read no further");
        h.until(3);
        h.by.slow.store(false, Ordering::SeqCst);
        assert!(second.join().unwrap()["lines"][0].is_object());
    });
}

// Threats: a hidden photo, one in Trash, and one in front of a lock reach no model
#[test]
fn a_hidden_photo_or_one_in_trash_is_never_given_to_the_model() {
    let h = here(2);
    h.ask(json!({ "do": "hide", "id": h.ids[0] }));
    h.ask(json!({ "do": "trash", "id": h.ids[1] }));
    h.d.photos_open_hidden(&Some(PIN.to_string().into())).unwrap();
    assert!(h.open(0)["lines"].is_null());
    let _ = h.d.photos(&json!({ "do": "words", "id": h.ids[1], "read": true }));
    assert!(Step::begin(&h.d).unwrap().unwrap().wants(&h.d).unwrap().is_empty());
    assert_eq!(h.seen(), 0);
    // switched off, an open photo is not read either
    h.d.photos_close_hidden().unwrap();
    h.ask(json!({ "do": "restore", "id": h.ids[1] }));
    h.ask(json!({ "do": "switch", "key": KEY, "on": false }));
    assert!(h.open(1)["lines"].is_null() && Step::begin(&h.d).unwrap().is_none() && h.seen() == 0);
}

#[test]
fn the_background_gives_way_to_an_open_photo_and_tries_one_it_cannot_read_once() {
    let h = here(3);
    let mut step = Step::begin(&h.d).unwrap().unwrap();
    assert_eq!(step.wants(&h.d).unwrap(), [2, 1, 0].map(|n: usize| id(&h.ids[n])), "the newest first");
    h.by.slow.store(true, Ordering::SeqCst);
    std::thread::scope(|s| {
        let back = s.spawn(|| { let r = h.look(&mut step, 2); (step, r) });
        h.until(1);
        let open = s.spawn(|| h.open(0));
        let (mut step, r) = back.join().unwrap();
        assert!(!r.unwrap(), "it gave way");
        h.until(2);
        h.by.slow.store(false, Ordering::SeqCst);
        assert!(open.join().unwrap()["lines"][0].is_object());
        assert_eq!(step.wants(&h.d).unwrap().len(), 2, "and reads it another time");
        // one that cannot be read stops nothing, and is not tried for ever; no model is no fault of the photo
        *h.by.wrong.lock().unwrap() = Some(|| Blind::Gone("locked".into()));
        assert!(h.look(&mut step, 2).is_err() && step.wants(&h.d).unwrap().len() == 2);
        *h.by.wrong.lock().unwrap() = Some(|| Blind::Photo("broken".into()));
        assert!(h.look(&mut step, 2).is_err() && step.wants(&h.d).unwrap() == [id(&h.ids[1])]);
        *h.by.wrong.lock().unwrap() = None;
        assert!(h.look(&mut step, 1).unwrap());
        step.keep(&h.d).unwrap();
        assert!(Step::begin(&h.d).unwrap().unwrap().wants(&h.d).unwrap().is_empty());
        assert_eq!(h.open(2)["lines"], json!([]));
    });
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
fn the_model_that_reads_waits_for_wifi_and_is_only_the_file_the_list_names() {
    let h = here(0);
    let get = || {
        get_from(&h.d, || Box::new(Wrong), || COSTS.load(Ordering::SeqCst)).unwrap();
        let began = Instant::now();
        while getting(&h.d) { assert!(began.elapsed() < Duration::from_secs(60)); std::thread::sleep(Duration::from_millis(10)); }
    };
    get();
    assert_eq!(ASKED.load(Ordering::SeqCst), 0, "nothing goes over a network that costs money");
    COSTS.store(false, Ordering::SeqCst);
    get();
    let s = store(&h.d).unwrap();
    assert!(ASKED.load(Ordering::SeqCst) > 0 && s.held().unwrap().is_empty(), "nothing of it stays");
    // swapped on the disk: as large, and under its name
    for f in files(&used().unwrap()) { std::fs::File::create(s.dir().join(&f.sha256)).unwrap().set_len(f.size).unwrap(); }
    parts(&h.d).unwrap().of::<Reader>().end();
    assert!(ready(&h.d).is_err() && s.path(&used().unwrap().finds).is_none());
    h.ask(json!({ "do": "switch", "key": KEY, "on": false }));
    assert!(files(&used().unwrap()).iter().all(|f| s.path(f).is_none()), "off, it takes no room");
}
