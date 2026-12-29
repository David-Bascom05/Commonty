//! Links to the person's other apps, on a device of the test's own
use super::tests::{again, ask, id, unlocked, WHO};
use super::*;
use serde_json::json;

// the person's other apps, as a test has them: what can be opened now
#[derive(Default)]
struct Shelf(std::sync::Mutex<BTreeMap<Thing, String>>, std::sync::Mutex<Vec<Repository>>);

impl Beside for &'static Shelf {
    fn titles(&self, _: &Device, of: &BTreeSet<Thing>) -> Result<BTreeMap<Thing, String>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(t, _)| of.contains(*t)).map(|(t, n)| (t.clone(), n.clone())).collect())
    }
    // the ninth version is of the file whose first is 7:1
    fn lasting(&self, _: &Device, of: &Thing) -> Result<String, String> {
        Ok(of.1.replace("7:9", "7:1"))
    }
    fn repositories(&self, _: &Device, ids: &BTreeSet<String>) -> Result<Vec<Repository>, String> {
        Ok(self.1.lock().unwrap().iter().map(|r| Repository { held: r.held.clone().filter(|_| r.id.as_ref().is_some_and(|i| ids.contains(i))), ..r.clone() }).collect())
    }
    fn identify(&self, _: &Device, name: &str) -> Result<String, String> {
        let mut all = self.1.lock().unwrap();
        let r = all.iter_mut().find(|r| r.name == name).ok_or("no such repository")?;
        Ok(r.id.get_or_insert_with(|| "ab".repeat(16)).clone())
    }
    fn offer(&self, _: &Device, text: &str) -> Result<Vec<(Thing, String)>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(_, n)| n.contains(text)).map(|(t, n)| (t.clone(), n.clone())).collect())
    }
}

static SHELF: std::sync::LazyLock<Shelf> = std::sync::LazyLock::new(Shelf::default);

#[test]
fn a_link_shows_the_title_the_page_or_file_has_now() {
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
        let a = beside::before(&d, WHO, &a)?.into_owned();
        ask(&d, a)
    };
    link(json!({ "kind": "page", "page": "p1" })).unwrap();
    link(json!({ "kind": "file", "file": "7:9", "photo": false })).unwrap();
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

#[test]
fn an_issue_follows_the_pull_requests_that_name_it() {
    use commonty_projects::links::{Pull, PullState};
    beside(Box::new(&*SHELF));
    let change = |f: &dyn Fn(&mut RepositoryHolds)| f(SHELF.1.lock().unwrap()[0].held.get_or_insert_default());
    *SHELF.1.lock().unwrap() = vec![Repository { id: None, name: "ann/gate".into(), default_branch: "main".into(), held: Some(RepositoryHolds::default()) }];
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let t = id(ask(&d, json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" })).unwrap());
    let made = ask(&d, json!({ "do": "create", "team": t, "title": "The gate", "status": "todo" })).unwrap();
    let (i, key) = (id(made.clone()), made["key"].as_str().unwrap().to_string());
    // offered by its name, and given its id as it is linked
    let offered = beside::repositories(&d).unwrap()["repos"][0].clone();
    assert_eq!(offered, json!({ "id": "name:ann/gate", "name": "ann/gate" }));
    let a = json!({ "do": "link", "team": t, "from": { "on": "team" }, "to": { "kind": "repo", "repo": offered["id"] } });
    ask(&d, beside::before(&d, WHO, &a).unwrap().into_owned()).unwrap();
    let status = || ask(&d, json!({ "do": "issue", "id": i })).unwrap()["issue"]["status"].as_str().unwrap().to_string();
    assert_eq!(status(), "todo");
    let pull = |state| Pull { number: 3, title: "Refuse old tickets".into(), text: format!("Fixes {key}"), branch: "old-tickets".into(), base: "main".into(), state, messages: vec![], checks: String::new() };
    let mut seen = vec![];
    for s in [PullState::Draft, PullState::Review, PullState::Merged] {
        change(&|h| h.pulls = vec![pull(s)]);
        assert!(beside::read_git(&d, WHO, None).unwrap());
        assert!(!beside::read_git(&d, WHO, None).unwrap(), "nothing changed since");
        seen.push(status());
    }
    assert_eq!(seen, ["doing", "review", "done"]);
    let shown = ask(&d, json!({ "do": "issueLinks", "id": i })).unwrap()["links"][0].clone();
    assert_eq!((&shown["kind"], &shown["title"], &shown["state"], &shown["repo"]), (&json!("pull"), &json!("Refuse old tickets"), &json!("merged"), &json!("ann/gate")));
    // "Link issue" on a pull request's page
    let made = id(ask(&d, json!({ "do": "create", "team": t, "title": "The hinge" })).unwrap());
    let a = json!({ "do": "linkFromGit", "repo": "ann/gate", "pull": 3, "issue": made, "closes": false });
    ask(&d, beside::before(&d, WHO, &a).unwrap().into_owned()).unwrap();
    let on = ask(&d, json!({ "do": "linkedFromGit", "repo": "ann/gate", "pull": 3 })).unwrap();
    assert_eq!(on["issues"].as_array().unwrap().len(), 2, "{on}");
    // the records not whole this time, and none read yet in a new sitting:
    // what they said stays
    change(&|h| h.pulls.clear());
    beside::read_git(&d, WHO, None).unwrap();
    assert_eq!(status(), "done");
    SHELF.1.lock().unwrap()[0].held = None;
    again(&d);
    beside::read_git(&d, WHO, None).unwrap();
    assert_eq!(status(), "done");
}
