use super::*;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{again, alone, PIN};

fn save(d: &Device, name: &str, text: &str) {
    d.with_client_mut(|c| c.put(name, text.as_bytes()).map(drop).map_err(|e| e.to_string())).unwrap();
}

fn within(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn quiet(d: &Device) -> bool {
    d.this_sitting().and_then(|s| s.memory(|r: &mut Reading| !r.going)).unwrap_or(false)
}

fn read_all(d: &Device) {
    look(d);
    within("the files are not read", || quiet(d));
}

fn names(d: &Device, q: &str) -> Vec<String> {
    let a = search(d, q).unwrap();
    a["hits"].as_array().unwrap().iter().map(|h| h["name"].as_str().unwrap().to_string()).collect()
}

fn file(d: &Device) -> std::path::PathBuf {
    d.dir.join(format!("files-search-{}", hex::encode(d.account_key().unwrap()))).join("texts")
}

fn opened(dir: &std::path::Path) -> Device {
    // signed in, as the texts are an account's
    let at = alone(dir).dir.clone();
    std::fs::write(at.join(commonty_app_device::signin::BOUND), json!({ "username": "ann", "account": "07".repeat(32) }).to_string()).unwrap();
    let d = again(dir);
    d.unlock(Some(PIN)).unwrap();
    d
}

#[test]
fn a_word_in_a_file_finds_it_with_its_line_and_the_index_follows_the_files() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    save(&d, "notes.txt", "first\nThe Garden wall\n");
    save(&d, "plans/budget.csv", "what,cost\npaint,12\n");
    save(&d, "picture.jpg", "garden");
    read_all(&d);
    let a = search(&d, "garden").unwrap();
    assert_eq!((a["hits"].as_array().unwrap().len(), &a["hits"][0]["name"], &a["hits"][0]["line"], &a["hits"][0]["number"], &a["left"]),
        (1, &json!("notes.txt"), &json!("The Garden wall"), &json!(2), &json!(0)));
    // some words in the name, the others in the text; and typed on
    assert_eq!(names(&d, "budget pai"), ["plans/budget.csv"]);
    assert_eq!(names(&d, "budget paint"), ["plans/budget.csv"]);
    assert_eq!(names(&d, "budget garden"), [""; 0]);
    assert_eq!(names(&d, " "), [""; 0]);
    // renamed: found under its new name at once, and nothing read for it
    let size = || std::fs::metadata(file(&d)).unwrap().len();
    let before = size();
    d.files(&serde_json::from_value(json!({ "do": "rename", "name": "notes.txt", "to": "wall.txt" })).unwrap()).or_else(|_| {
        d.with_client_mut(|c| c.rename("notes.txt", "wall.txt").map(drop).map_err(|e| e.to_string())).map(|()| json!(null))
    }).unwrap();
    assert_eq!(names(&d, "garden"), ["wall.txt"]);
    within("not quiet", || quiet(&d));
    assert_eq!(size(), before);
    // changed: what it said is gone, what it says is there
    save(&d, "wall.txt", "a fence");
    read_all(&d);
    assert_eq!((names(&d, "garden"), names(&d, "fence")), (vec![], vec!["wall.txt".to_string()]));
    // deleted: its text leaves the device too
    d.with_client_mut(|c| c.delete("wall.txt").map(drop).map_err(|e| e.to_string())).unwrap();
    assert_eq!(names(&d, "fence"), [""; 0]);
    read_all(&d);
    let shelf = shelf::of::<Files>(&d).unwrap();
    assert_eq!((0..shelf.parts()).map(|n| shelf.ids_in(n).count()).sum::<usize>(), 1);
}

#[test]
fn the_texts_are_sealed_and_go_with_the_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    save(&d, "notes.txt", &"a very secret garden ".repeat(50));
    read_all(&d);
    assert_eq!(names(&d, "secret"), ["notes.txt"]);
    let raw = std::fs::read(file(&d)).unwrap();
    for word in [&b"secret"[..], b"notes", b"text1"] {
        assert!(!raw.windows(word.len()).any(|w| w == word), "{}", String::from_utf8_lossy(word));
    }
    d.lock(Why::Asked);
    assert!(search(&d, "secret").is_err());
    d.unlock(Some(PIN)).unwrap();
    // there from before, nothing read again
    let before = std::fs::metadata(file(&d)).unwrap().len();
    assert_eq!(names(&d, "secret"), ["notes.txt"]);
    read_all(&d);
    assert_eq!(std::fs::metadata(file(&d)).unwrap().len(), before);
}

#[test]
fn texts_damaged_on_the_disk_are_read_again_from_their_files() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    save(&d, "notes.txt", "the garden");
    read_all(&d);
    let mut raw = std::fs::read(file(&d)).unwrap();
    let last = raw.len() - 1;
    raw[last] ^= 1;
    std::fs::write(file(&d), &raw).unwrap();
    // nothing, or the file already where it was read anew while this looked
    within("not read again", || names(&d, "garden") == ["notes.txt"]);
    assert_ne!(std::fs::read(file(&d)).unwrap(), raw);
    // the file gone altogether, before the next unlock
    d.lock(Why::Asked);
    std::fs::remove_file(file(&d)).unwrap();
    d.unlock(Some(PIN)).unwrap();
    within("not made again", || names(&d, "garden") == ["notes.txt"]);
}

#[test]
fn a_file_no_reader_can_read_is_asked_once_and_holds_no_other_up() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    save(&d, "a.txt", "garden");
    for name in ["broken.pdf", "broken.docx", "broken.xlsx", "broken.ods"] {
        save(&d, name, &format!("not what its name says {name}"));
    }
    read_all(&d);
    assert_eq!(names(&d, "garden"), ["a.txt"]);
    let shelf = shelf::of::<Files>(&d).unwrap();
    assert_eq!((0..shelf.parts()).map(|n| shelf.ids_in(n).count()).sum::<usize>(), 5);
}

#[test]
#[ignore = "prints how long a search takes: cargo test --release -- --ignored --nocapture"]
fn how_long_a_search_of_many_files_takes() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    let words = ["garden", "wall", "paint", "invoice", "house", "river", "window", "letter", "number", "summer", "contract", "kitchen"];
    let mut x = 7u64;
    let mut any = || { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (x >> 33) as usize };
    d.with_client_mut(|c| {
        for n in 0..5_000 {
            let text: String = (0..3_000).map(|i| format!("{}{} {}", words[any() % words.len()], any() % 1000, if i % 12 == 0 { "\n" } else { "" })).collect();
            c.put(&format!("folder {}/file {n}.txt", n % 50), text.as_bytes()).map_err(|e| e.to_string())?;
        }
        Ok(())
    }).unwrap();
    let began = Instant::now();
    look(&d);
    while !quiet(&d) { std::thread::sleep(Duration::from_millis(50)); }
    let shelf = shelf::of::<Files>(&d).unwrap();
    println!("5,000 files read in {:?}: {} MB kept in {} parts", began.elapsed(), shelf.size() >> 20, shelf.parts());
    for q in ["g", "ga", "garden9", "garden999", "nothing at all", "file 77 river"] {
        let began = Instant::now();
        let n = names(&d, q).len();
        println!("{q:16} {n:4} files in {:?}", began.elapsed());
    }
}

#[test]
fn a_question_is_given_the_files_texts_as_they_are_named_now() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    save(&d, "notes.txt", "The Garden wall\n");
    save(&d, "plans/budget.csv", "paint,12\n");
    save(&d, "gone.txt", "an old secret");
    read_all(&d);
    d.with_client_mut(|c| c.delete("gone.txt").map(drop).map_err(|e| e.to_string())).unwrap();
    let given = |wanted: Option<&HashSet<String>>, most: usize| {
        let mut all = vec![];
        texts(&d, wanted, &mut |t| {
            all.push((t.id.to_string(), t.title.to_string(), t.text.trim().to_string()));
            all.len() < most
        })
        .unwrap();
        all.sort();
        all
    };
    let of = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    let (notes, budget) = (of("notes.txt", "notes.txt", "The Garden wall"), of("plans/budget.csv", "budget.csv", "paint,12"));
    assert_eq!(given(None, 9), [notes, budget.clone()], "a deleted file says nothing more");
    assert_eq!(given(Some(&["plans/budget.csv".to_string()].into()), 9), [budget]);
    assert_eq!(given(None, 1).len(), 1, "no more once it is enough");
    d.lock(Why::Asked);
    assert!(texts(&d, None, &mut |_| panic!("locked")).is_err());
}

#[test]
fn files_are_found_by_name_then_by_what_they_say_and_narrowed() {
    use commonty_app_device::find::{find, held_to, Asked, Chip, How};
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    save(&d, "plans/Garden wall.pdf", "no pdf");
    save(&d, "notes.txt", "first\nthe garden gate\n");
    save(&d, "plans/seeds.csv", "garden,12\n");
    let own = format!("photos/e/{}", "ab".repeat(32));
    save(&d, &own, "the garden, as an app keeps it");
    read_all(&d);
    held_to(&d, "files", "garden", &[&own]);
    let ask = |words: &str, chips: Vec<Chip>| find(&d, Asked { app: "files".into(), words: words.into(), chips, by: "t".into(), turn: 1, ..Asked::default() }).unwrap();
    let f = ask("garden", vec![]);
    assert_eq!((f.hits[0].title.as_str(), f.hits[0].under.as_str(), f.hits[0].how, f.n), ("Garden wall.pdf", "plans", How::Named, Some(3)));
    let notes = f.hits.iter().find(|h| h.id == "notes.txt").unwrap();
    assert_eq!((notes.how, notes.line.as_ref().unwrap().line.as_str(), &notes.open.1["found"]["query"]), (How::Said, "the garden gate", &json!("garden")));
    let chip = |kind: &str, value: &str| Chip { kind: kind.into(), value: value.into(), n: None };
    assert_eq!(ask("garden", vec![chip("folder", "plans")]).n, Some(2));
    assert_eq!(ask("", vec![chip("folder", "plans"), chip("kind", "PDF")]).hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["plans/Garden wall.pdf"]);
    // Files' own page searches at the same time: both are answered
    std::thread::scope(|s| {
        let page = s.spawn(|| (0..50).for_each(|_| drop(search(&d, "gate"))));
        (0..50).for_each(|_| assert_eq!(ask("garden", vec![]).n, Some(3)));
        page.join().unwrap();
    });
}
