use super::*;
use crate::hooks::Service;
use crate::testing::{PIN, alone, again};
use commonty_app_core::lock::Why;

struct Memos;
impl Service for Memos {
    fn forget(&self, _: &Device, _: u64) {}
    fn finder(&self) -> Option<&'static dyn Finder> {
        Some(&Memos)
    }
}

// three memos; the last is hidden, "panic" panics and "slow" waits until it is ended
impl Finder for Memos {
    fn find(&self, ask: &Ask) -> Result<Found, String> {
        if ask.words == "panic" {
            panic!("on purpose");
        }
        while ask.words == "slow" && !ask.ended() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if ask.ended() {
            return Ok(Found::default());
        }
        let all = [("said", "a dog", How::Said), ("named", "dog", How::Named), ("second", "dog", How::Named)];
        let hits: Vec<Hit> = all.iter().filter(|a| a.1.contains(&ask.words) && ask.of("only").all(|c| c == a.0)).map(|(id, title, how)| Hit {
            id: id.to_string(), title: title.to_string(), under: String::new(), at: None, how: *how, line: None, picture: None, open: ("memos".into(), serde_json::json!({})),
        }).collect();
        let chips = vec![Chip { kind: "only".into(), value: "said".into(), n: Some(1) }];
        Ok(Found { n: Some(hits.len()), hits, chips, ..Found::default() })
    }
}

fn opened(dir: &std::path::Path) -> Device {
    hooks::register("memos", &Memos);
    let _ = alone(dir);
    let d = again(dir);
    d.unlock(Some(PIN)).unwrap();
    d
}

fn asked(words: &str, by: &str, turn: u64) -> Asked {
    Asked { app: "memos".into(), words: words.into(), by: by.into(), turn, ..Asked::default() }
}

#[test]
fn an_app_is_found_as_soon_as_it_has_a_finder_and_is_held_to_the_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    assert!(apps(&d).contains(&"memos"));
    held_to(&d, "memos", "dog", &["hidden"]);
    // what is named comes before what only says it, whatever the app answers
    let f = find(&d, asked(" dog ", "z", 1)).unwrap();
    assert_eq!(f.hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["named", "second", "said"]);
    for wrong in [Asked { app: "nowhere".into(), ..asked("dog", "a", 1) }, asked(&"a".repeat(201), "a", 1), Asked { chips: vec![Chip::default(); 17], ..asked("dog", "a", 1) }] {
        assert!(find(&d, wrong).is_err());
    }
}

#[test]
fn an_app_that_is_off_is_not_searched() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    // one of the window's apps, as only those are turned off
    hooks::register("sites", &Memos);
    let sites = || Asked { app: "sites".into(), ..asked("dog", "a", 1) };
    assert!(apps(&d).contains(&"sites") && find(&d, sites()).is_ok());
    d.apps(&serde_json::json!({ "do": "set", "app": "sites", "on": false })).unwrap();
    assert!(!apps(&d).contains(&"sites") && find(&d, sites()).is_err());
}

#[test]
fn an_app_that_panics_is_left_out_and_a_slow_one_ends_at_a_newer_key_and_at_the_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    assert!(find(&d, asked("panic", "a", 1)).unwrap_err().contains("left out"));
    let slow = |turn| {
        let d = d.clone();
        std::thread::spawn(move || find(&d, asked("slow", "a", turn)))
    };
    let one = slow(2);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(find(&d, asked("dog", "a", 3)).unwrap().hits.len(), 3, "the slow one holds nothing up");
    assert!(one.join().unwrap().unwrap().ended);
    let two = slow(4);
    std::thread::sleep(std::time::Duration::from_millis(50));
    d.lock(Why::Asked);
    assert!(two.join().unwrap().is_err());
    assert!(find(&d, asked("dog", "a", 5)).is_err(), "nothing is found while it is locked");
}
