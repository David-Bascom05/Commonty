//! Links to the person's other apps, on a device of the test's own
use super::tests::{again, ask, id, unlocked, WHO};
use super::*;
use serde_json::json;

// the person's other apps, as a test has them: what can be opened now
#[derive(Default)]
struct Shelf(std::sync::Mutex<std::collections::BTreeMap<Thing, String>>);

impl Beside for &'static Shelf {
    fn titles(&self, _: &Device, of: &BTreeSet<Thing>) -> Result<std::collections::BTreeMap<Thing, String>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(t, _)| of.contains(*t)).map(|(t, n)| (t.clone(), n.clone())).collect())
    }
    fn offer(&self, _: &Device, text: &str) -> Result<Vec<(Thing, String)>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(_, n)| n.contains(text)).map(|(t, n)| (t.clone(), n.clone())).collect())
    }
}

#[test]
fn a_link_shows_the_title_the_page_or_file_has_now() {
    static SHELF: std::sync::LazyLock<Shelf> = std::sync::LazyLock::new(Shelf::default);
    beside(Box::new(&*SHELF));
    let put = |kind, id: &str, name: Option<&str>| {
        let mut s = SHELF.0.lock().unwrap();
        match name {
            Some(n) => s.insert((kind, id.to_string()), n.to_string()),
            None => s.remove(&(kind, id.to_string())),
        };
    };
    put("page", "p1", Some("Gate spec"));
    put("file", "7:1", Some("Docs/timings.csv"));
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let t = id(ask(&d, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" })).unwrap());
    let i = id(ask(&d, json!({ "do": "create", "team": t, "title": "The gate" })).unwrap());
    let link = |to: Value| {
        let a = json!({ "do": "link", "from": { "on": "issue", "id": i }, "to": to });
        beside::before(&d, WHO, &a)?;
        ask(&d, a)
    };
    link(json!({ "kind": "page", "page": "p1" })).unwrap();
    link(json!({ "kind": "file", "file": "7:1", "photo": false })).unwrap();
    assert!(link(json!({ "kind": "page", "page": "p2" })).is_err(), "a page that cannot be opened is linked");
    assert_eq!(beside::offer(&d, "Gate").unwrap()["items"], json!([{ "id": "p1", "title": "Gate spec", "kind": "page" }]));
    let look = json!({ "do": "issueLinks", "id": i });
    let shown = |want: &[(&str, bool)]| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let got = ask(&d, look.clone()).unwrap();
            beside::after(&d, &look);
            let got: BTreeSet<(String, bool)> = got["links"].as_array().unwrap().iter().map(|l| (l["title"].as_str().unwrap().into(), l["open"] == true)).collect();
            if got == want.iter().map(|(t, o)| (t.to_string(), *o)).collect() {
                return;
            }
            assert!(std::time::Instant::now() < until, "{got:?}, not {want:?}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    shown(&[("Gate spec", true), ("Docs/timings.csv", true)]);
    // called something else, and deleted, in its own app
    put("page", "p1", Some("Gate plan"));
    put("file", "7:1", None);
    shown(&[("Gate plan", true), ("A file", false)]);
    // nothing of it is written in the link, and a new sitting reads it again
    again(&d);
    put("file", "7:1", Some("Old/timings.csv"));
    shown(&[("Gate plan", true), ("Old/timings.csv", true)]);
}
