use super::*;
use commonty_ai_reading::Line;
use commonty_app_device::testing::{alone, PIN};
use serde_json::{json, Value};
use crate::photos::PhotosExt;
use commonty_app_reading::Reads;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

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
    commonty_app_reading::register();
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
    commonty_app_reading::of(&d).unwrap().stand_in(by.clone());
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
    // (nor by a step that had begun)
    let mut began = Step::begin(&h.d).unwrap().unwrap();
    h.ask(json!({ "do": "switch", "key": KEY, "on": false }));
    assert!(h.look(&mut began, 1).is_err());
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
        *h.by.wrong.lock().unwrap() = Some(|| Blind::Picture("broken".into()));
        assert!(h.look(&mut step, 2).is_err() && step.wants(&h.d).unwrap() == [id(&h.ids[1])]);
        *h.by.wrong.lock().unwrap() = None;
        assert!(h.look(&mut step, 1).unwrap());
        step.keep(&h.d).unwrap();
        assert!(Step::begin(&h.d).unwrap().unwrap().wants(&h.d).unwrap().is_empty());
        assert_eq!(h.open(2)["lines"], json!([]));
    });
}

// The one look at the library reads too, and the one search finds by it, under what is called so and with the line
#[test]
fn the_look_at_the_library_reads_and_the_one_search_says_the_line() {
    use commonty_app_device::find::{find, Asked, How};
    let h = here(3);
    h.ask(json!({ "do": "hide", "id": h.ids[2] }));
    let s = h.d.this_sitting().unwrap();
    turn(&s).unwrap();
    assert_eq!(h.seen(), 2, "each once, and none that is hidden");
    turn(&s).unwrap();
    assert_eq!(h.seen(), 2);
    h.ask(json!({ "do": "caption", "id": h.ids[0], "text": "Total eclipse" }));
    let hits = |words: &str| find(&h.d, Asked { app: "photos".into(), words: words.into(), by: "t".into(), turn: 1, ..Asked::default() }).unwrap().hits.into_iter().map(|h| (h.id, h.how, h.line.map(|l| l.line))).collect::<Vec<_>>();
    assert_eq!(hits("total"), [(h.ids[0].clone(), How::Named, None), (h.ids[1].clone(), How::Said, Some("Total 41.20".into()))]);
    h.ask(json!({ "do": "trash", "id": h.ids[1] }));
    assert!(hits("41.20").iter().all(|(id, ..)| *id == h.ids[0]), "gone with its photo");
}

// A picture the window asks for ends the reading, and that photo is read another time
#[test]
fn the_look_at_the_library_gives_way_to_the_window() {
    let h = here(1);
    let s = h.d.this_sitting().unwrap();
    h.by.slow.store(true, Ordering::SeqCst);
    std::thread::scope(|t| {
        let look = t.spawn(|| turn(&s));
        h.until(1);
        parts(&h.d).unwrap().of::<Glances>().asked();
        look.join().unwrap().unwrap();
    });
    h.by.slow.store(false, Ordering::SeqCst);
    assert!(h.ask(json!({ "do": "words", "id": h.ids[0] }))["lines"].is_null());
    turn(&s).unwrap();
    assert!(h.ask(json!({ "do": "words", "id": h.ids[0] }))["lines"][0].is_object());
}
