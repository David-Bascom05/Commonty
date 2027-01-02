use super::*;
use commonty_ai_device::worker;
use commonty_ai_runtime::list::ModelFile;
use commonty_ai_runtime::store::Store;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::find::{find, Asked, Found, How};
use commonty_app_device::testing::{again, alone, PIN};
use commonty_looks::models::Files;
use serde_json::json;

const ENGINE: &str = "COMMONTY_TEST_LOOKS";
/// Not a test by itself: the engine's process of the others
#[test]
fn the_engine() {
    if std::env::var_os(ENGINE).is_some() {
        let mut out = std::fs::OpenOptions::new().write(true).open("/dev/fd/3").unwrap();
        std::process::exit(worker::serve_to(&mut out));
    }
}
fn as_engine() -> std::process::Command {
    let mut c = std::process::Command::new("sh");
    c.args(["-c", "exec \"$0\" \"$@\" 3>&1 1>&2"]).arg(std::env::current_exe().unwrap());
    c.args(["--exact", "pictures::tests::the_engine", "--nocapture"]).env(ENGINE, "1");
    c
}

/// A device with a model made up by hand, which knows red, green and blue
fn opened(dir: &std::path::Path) -> Device {
    crate::register();
    let at = alone(dir).dir.clone();
    std::fs::write(at.join(commonty_app_device::signin::BOUND), json!({ "username": "ann", "account": "07".repeat(32) }).to_string()).unwrap();
    static M: std::sync::OnceLock<[(ModelFile, std::path::PathBuf); 2]> = std::sync::OnceLock::new();
    let of = |p: std::path::PathBuf| {
        let b = std::fs::read(&p).unwrap();
        (ModelFile { quant: "t".into(), url: p.display().to_string(), sha256: commonty_ai_runtime::sha256_hex(&b), size: b.len() as u64, projector: None }, p)
    };
    let all = M.get_or_init(|| {
        let (p, w) = commonty_looks::made_up::model(&tempfile::tempdir().unwrap().keep());
        let all = [of(p), of(w)];
        let _ = looks::INSTEAD.set(Files { pictures: all[0].0.clone(), words: all[1].0.clone(), wide: 32 });
        let _ = worker::INSTEAD.set(std::sync::Arc::new(as_engine));
        all
    });
    let store = Store::new(&at.join("models")).unwrap();
    for (f, p) in all {
        store.receive(f, &mut std::fs::File::open(p).unwrap(), &mut |_| ()).unwrap();
    }
    let d = again(dir);
    d.unlock(Some(PIN)).unwrap();
    d
}

fn save(d: &Device, name: &str, bytes: &[u8]) {
    d.with_client_mut(|c| c.put(name, bytes).map(drop).map_err(|e| e.to_string())).unwrap();
    crate::search::look(d);
}
fn jpeg(c: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95).encode_image(&image::RgbImage::from_pixel(160, 120, image::Rgb(c))).unwrap();
    out
}
fn search(d: &Device, words: &str) -> Found {
    find(d, Asked { app: "files".into(), words: words.into(), by: "t".into(), turn: 1, ..Asked::default() }).unwrap()
}
fn names(d: &Device, words: &str) -> Vec<String> {
    search(d, words).hits.iter().map(|h| h.open.1["name"].as_str().unwrap().to_string()).collect()
}
fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_picture_among_the_files_is_found_by_what_it_shows_after_names_and_texts() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    save(&d, "trip/IMG_1.jpg", &jpeg([230, 20, 20]));
    save(&d, "trip/IMG_2.JPG", &jpeg([20, 220, 30]));
    save(&d, "broken.png", b"red, and no picture");
    save(&d, "red.txt", b"a list");
    save(&d, "notes.txt", b"the red one");
    until("looked at", || names(&d, "red").len() == 3 && names(&d, "grün").len() == 1);
    assert_eq!(names(&d, "red"), ["red.txt", "notes.txt", "trip/IMG_1.jpg"]);
    assert_eq!(search(&d, "red").hits.iter().map(|h| h.how).collect::<Vec<_>>(), [How::Named, How::Said, How::Looks]);
    assert_eq!(names(&d, "grün"), ["trip/IMG_2.JPG"]);
    // Files' own page has it too, with no line
    let own = crate::search(&d, "red").unwrap();
    assert_eq!(own["hits"].as_array().unwrap().last().unwrap()["name"], "trip/IMG_1.jpg");
    assert!(own["hits"].as_array().unwrap().last().unwrap()["line"].is_null());
    // renamed: found under its new name; gone: found by nothing, and its numbers go
    d.with_client_mut(|c| c.rename("trip/IMG_1.jpg", "trip/wall.jpg").map(drop).map_err(|e| e.to_string())).unwrap();
    assert_eq!(names(&d, "red")[2], "trip/wall.jpg");
    let kept = || shelf::of::<Pictures>(&d).unwrap();
    let id = kept::id_of(&blake3::hash(&jpeg([230, 20, 20])).to_hex());
    let there = || listed(&d.this_sitting().unwrap()).unwrap().contains_key(&id);
    assert_eq!(there(), kept().has(&id), "known by what is in it");
    d.with_client_mut(|c| c.delete("trip/wall.jpg").map(drop).map_err(|e| e.to_string())).unwrap();
    assert_eq!(names(&d, "red"), ["red.txt", "notes.txt"]);
    crate::search::look(&d);
    until("its numbers go", || (0..kept().parts()).map(|p| kept().ids_in(p).count()).sum::<usize>() == 2);
}

/// The threats: who reads the disk or comes to a locked device; what is left once the model was switched off
#[test]
fn what_the_pictures_show_is_sealed_goes_with_the_lock_and_with_the_model() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    save(&d, "a.jpg", &jpeg([230, 20, 20]));
    until("looked at", || names(&d, "red") == ["a.jpg"]);
    let file = d.dir.join(format!("files-pictures-{}", hex::encode(d.account_key().unwrap()))).join("texts");
    let bytes = std::fs::read(&file).unwrap();
    let shelf = shelf::of::<Pictures>(&d).unwrap();
    let mut clear = Vec::new();
    shelf.each(0, &mut |id, text| clear.push((id.to_string(), text.to_string())));
    assert_eq!(clear.len(), 1);
    for part in [clear[0].0.as_bytes()[..16].to_vec(), clear[0].1.as_bytes()[..16].to_vec()] {
        assert!(!bytes.windows(16).any(|w| w == part), "in clear on the disk");
    }
    let s = d.this_sitting().unwrap();
    d.lock(Why::Asked);
    assert!(like(&s, "red", &HashSet::new()).is_empty() && shelf::of::<Pictures>(&d).is_none());
    d.unlock(Some(PIN)).unwrap();
    until("as before", || names(&d, "red") == ["a.jpg"]);
    looks::remove(&d).unwrap();
    crate::search::look(&d);
    until("nothing is left", || shelf::of::<Pictures>(&d).is_some_and(|s| (0..s.parts()).all(|p| s.ids_in(p).count() == 0)));
    assert!(names(&d, "red").is_empty());
    // and nothing at all once this device is no longer the account's
    d.lock(Why::Asked);
    assert!(file.exists());
    commonty_app_device::hooks::revoked(&d);
    assert!(!file.exists());
}
