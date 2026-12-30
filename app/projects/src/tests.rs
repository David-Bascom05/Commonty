use super::*;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, typed_elsewhere, PIN};
use commonty_projects::notify::{Personal, PersonalFile};
use commonty_projects::store::Log;
use commonty_projects::testing;
use serde_json::json;
use you::YOU;

pub(crate) const WHO: &str = "ann";
const T: &str = "0123456789abcdef0123456789abcdef";

pub(crate) fn unlocked(dir: &std::path::Path) -> Device {
    // as at the app's start: whatever test runs first or alone
    register();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    d
}

pub(crate) fn again(d: &Device) {
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
}

pub(crate) fn ask(d: &Device, a: Value) -> Result<Value, String> {
    with(d, WHO, |w| w.handle(&a, now()))?
}

pub(crate) fn id(v: Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

fn put(d: &Device, name: &str, bytes: &[u8]) {
    d.with_client_mut(|c| {
        c.put(name, bytes).map_err(|e| e.to_string())?;
        c.save().map_err(|e| e.to_string())
    })
    .unwrap();
    Hooks.synced(d, &commonty_app_device::reads::services_of(name).into_iter().collect());
    read_behind(d);
}

// what a sync brought is read behind the window: until that is over
fn read_behind(d: &Device) {
    catch_up(&d.this_sitting().unwrap(), WHO);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while d.this_sitting().unwrap().memory(|o: &mut Open| o.reading).unwrap() {
        assert!(std::time::Instant::now() < until, "still reading");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn titles(d: &Device, team: &str) -> BTreeSet<String> {
    with(d, WHO, |w| w.teams.iter().find(|e| e.team.id == team).map(|e| e.team.issues().into_iter().map(|i| i.title).collect())).unwrap().unwrap_or_default()
}

fn log_on(d: &Device) -> SavedLog {
    let me = files(d).unwrap().0;
    let mut log = log_of(d, &me, T, "", false, false);
    for name in files(d).unwrap().1.keys() {
        let (parts, on) = parts(d, name).unwrap();
        for p in parts {
            log.take(name, p, on);
        }
    }
    log
}

#[test]
fn the_saved_log_holds_what_every_log_promises() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let me = peer_of(&files(&d).unwrap().0, T);
    let open = || Box::new(log_on(&d)) as Box<dyn Log>;
    testing::a_change_is_kept_once_and_found_by_its_stamp(open(), me);
    testing::changes_come_back_in_the_order_they_were_taken(open(), me);
    testing::two_changes_under_one_stamp_leave_the_same_one_in_any_order(open);
    testing::what_is_kept_is_there_again(open, me);
    assert_eq!(files(&d).unwrap().1.len(), 1, "one file goes on, sitting after sitting");
}

#[test]
fn a_long_log_is_many_files_and_comes_back_whole() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let me = peer_of(&files(&d).unwrap().0, T);
    let long = "x".repeat(20 << 10);
    let mut log = log_on(&d);
    // one by one, then many at once, as an import
    for l in 1..=8 {
        log.insert(testing::change(l, me, &long));
        log.keep().unwrap();
    }
    for l in 9..=100 {
        log.insert(testing::change(l, me, &long));
    }
    log.keep().unwrap();
    let got: BTreeSet<u64> = log_on(&d).changes().iter().map(|c| c.stamp.lamport).collect();
    assert_eq!(got, (1..=100).collect());
    let n = files(&d).unwrap().1.len();
    assert!((5..=8).contains(&n), "{n} files");
}

// core's saves take more; the other devices would pass such a file by
#[test]
fn a_file_the_others_would_not_read_is_not_written() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let me = peer_of(&files(&d).unwrap().0, T);
    let mut log = log_on(&d);
    log.insert(testing::change(1, me, &"x".repeat(log::MOST_BYTES)));
    assert!(log.keep().unwrap_err().contains("too large"));
    assert!(files(&d).unwrap().1.is_empty());
}

// what Projects writes is its own by name, and a folder the person had under
// the same name stays theirs: listed, readable, unchanged
#[test]
fn a_persons_own_projects_folder_is_left_to_them() {
    use commonty_app_core::apps::own_file;
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let theirs = ["music/song.mp3", "projects/house/plan.pdf", "projects/teams/house/0123456789abcdef/3", "projects/teams/house/plan.txt", "projects/teams/notes"];
    for n in &theirs[..4] {
        put(&d, n, n.as_bytes());
    }
    let seen = || {
        let mut v: Vec<String> = d.personal_things().unwrap().into_iter().map(|t| t.name).collect();
        v.sort();
        v
    };
    assert_eq!(seen(), theirs[..4], "before first use");
    let team = id(ask(&d, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": "s1" })).unwrap());
    ask(&d, json!({ "do": "create", "team": team, "title": "Paint the door" })).unwrap();
    let project = id(ask(&d, json!({ "do": "newProject", "team": team, "name": "Move" })).unwrap());
    ask(&d, json!({ "do": "addCost", "team": team, "project": project, "amount": 40, "what": "Paint" })).unwrap();
    ask(&d, json!({ "do": "setReach", "kind": "assigned", "reach": "off" })).unwrap();
    put(&d, theirs[4], theirs[4].as_bytes());
    again(&d);
    assert_eq!(titles(&d, &team), ["Paint the door".to_string()].into());
    assert_eq!(seen(), theirs);
    for n in theirs {
        assert_eq!(d.with_client(|c| c.get(n).map_err(|e| e.to_string())).unwrap(), n.as_bytes());
        assert!(Name::parse(n).is_none() && !own_file(n), "{n}");
    }
    // every name the app reads as its own, Files leaves out, and no more
    let written: Vec<Name> = files(&d).unwrap().1.into_keys().collect();
    assert!(written.iter().any(|n| n.money) && written.iter().any(|n| !n.money));
    for n in &written {
        assert!(own_file(&n.to_string()) && own_file(&format!("{n} (conflict from desk)")), "{n}");
    }
    assert!(own_file(YOU));
    for n in ["projects/teams/a/0123456789abcdef/03", "projects/teams/a/0123456789ABCDEF/3", "projects/teams/a/3/3", "projects/teams//0123456789abcdef/3", "projects/teams/a/0123456789abcdef/+3"] {
        assert!(!own_file(n) && (Name::parse(n).is_none() || n.contains("//")), "{n}");
    }
}

#[test]
fn a_team_its_money_and_the_timer_are_there_after_a_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let team = id(ask(&d, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": "s1" })).unwrap());
    let first = id(ask(&d, json!({ "do": "create", "team": team, "title": "Paint the door" })).unwrap());
    let project = id(ask(&d, json!({ "do": "newProject", "team": team, "name": "Move" })).unwrap());
    ask(&d, json!({ "do": "addCost", "team": team, "project": project, "amount": 40, "what": "Paint" })).unwrap();
    ask(&d, json!({ "do": "setReach", "kind": "assigned", "reach": "off" })).unwrap();
    ask(&d, json!({ "do": "timerStart", "issue": first })).unwrap();
    let settings = ask(&d, json!({ "do": "notifySettings" })).unwrap();
    again(&d);
    assert_eq!(titles(&d, &team), ["Paint the door".to_string()].into());
    assert_eq!(ask(&d, json!({ "do": "money", "team": team })).unwrap()["costs"][0]["what"], "Paint");
    assert_eq!(ask(&d, json!({ "do": "notifySettings" })).unwrap(), settings);
    assert_eq!(ask(&d, json!({ "do": "timer" })).unwrap()["issue"], json!(first));
    assert_eq!(with(&d, WHO, |w| w.teams[0].space.clone()).unwrap(), "s1");
    // the next number, not the first one's again
    ask(&d, json!({ "do": "create", "team": team, "title": "Second" })).unwrap();
    let mut numbers = with(&d, WHO, |w| w.teams[0].team.issues().iter().map(|i| (i.number, i.clash)).collect::<Vec<_>>()).unwrap();
    numbers.sort();
    assert_eq!(numbers, [(Some(1), false), (Some(2), false)]);
    // nothing of it is among Files' files
    assert_eq!(d.personal_things().unwrap().len(), 0);
}

#[test]
fn a_change_is_kept_at_once_while_a_sync_holds_the_storage() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let t = id(ask(&d, json!({ "do": "newTeam", "name": "House", "prefix": "HM", "space": "" })).unwrap());
    let sync = commonty_app_device::testing::hold_client(&d);
    ask(&d, json!({ "do": "create", "team": t, "title": "roof" })).unwrap();
    // the sync still has it: there after a lock all the same
    again(&d);
    assert_eq!(titles(&d, &t), ["roof".to_string()].into());
    drop(sync);
    assert_eq!(titles(&d, &t), ["roof".to_string()].into());
}

#[test]
fn another_devices_changes_come_in_and_its_numbers_are_not_given_again() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let team = id(ask(&d, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })).unwrap());
    ask(&d, json!({ "do": "create", "team": team, "title": "Here" })).unwrap();
    // the phone, which has what is here, makes an issue and a team
    let mut phone = workspace(&d, WHO, "00000000000000ff");
    phone.new_log = Box::new(|_, _, _| Box::new(commonty_projects::store::MemoryLog::default()));
    let held = with(&d, WHO, |w| w.teams[0].team.changes().to_vec()).unwrap();
    phone.join(&team, "", held, now());
    phone.handle(&json!({ "do": "create", "team": team, "title": "There" }), now()).unwrap();
    let other = id(phone.handle(&json!({ "do": "newTeam", "name": "Club", "prefix": "CL" }), now()).unwrap());
    phone.handle(&json!({ "do": "create", "team": other, "title": "Book the hall" }), now()).unwrap();
    for e in &phone.teams {
        let peer = peer_of("00000000000000ff", &e.team.id);
        let changes: Vec<_> = e.team.changes().iter().filter(|c| c.stamp.peer == peer).collect();
        let name = Name { team: e.team.id.clone(), money: false, shared: false, given: None, peer, n: 0 };
        put(&d, &name.to_string(), json!({ "v": 1, "team": e.team.id, "space": "", "changes": changes }).to_string().as_bytes());
    }
    assert_eq!(titles(&d, &team), ["Here".to_string(), "There".into()].into());
    assert_eq!(titles(&d, &other), ["Book the hall".to_string()].into());
    for i in 0..12 {
        ask(&d, json!({ "do": "create", "team": team, "title": format!("More {i}") })).unwrap();
    }
    assert!(with(&d, WHO, |w| w.teams.iter().all(|e| e.team.issues().iter().all(|i| i.number.is_some() && !i.clash))).unwrap());
    again(&d);
    assert_eq!(titles(&d, &team).len(), 14);
}

#[test]
fn a_file_that_cannot_be_read_stops_projects_and_is_not_written_over() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let team = id(ask(&d, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })).unwrap());
    let name = Name { team: team.clone(), money: false, shared: false, given: None, peer: 5, n: 0 }.to_string();
    for bad in [json!({ "v": 2 }).to_string(), "junk".into(), json!({ "v": 1, "team": "other", "space": "", "changes": [] }).to_string(),
                json!({ "v": 1, "team": team, "space": "", "changes": [testing::change(1, 6, "a")] }).to_string()] {
        put(&d, &name, bad.as_bytes());
        again(&d);
        assert!(ask(&d, json!({ "do": "home" })).is_err(), "{bad}");
        assert_eq!(d.with_client(|c| c.get(&name).map_err(|e| e.to_string())).unwrap(), bad.as_bytes());
    }
}

#[test]
fn what_another_device_wrote_and_cannot_be_read_yet_holds_up_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let team = id(ask(&d, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })).unwrap());
    let name = Name { team: team.clone(), money: false, shared: false, given: None, peer: 5, n: 0 }.to_string();
    // named by a sync, and not to be read now
    put(&d, &name, b"junk");
    ask(&d, json!({ "do": "create", "team": team, "title": "Here" })).unwrap();
    assert_eq!(titles(&d, &team), ["Here".to_string()].into());
    // it can be read: in by itself, beside what was made meanwhile
    put(&d, &name, json!({ "v": 1, "team": team, "space": "", "changes": [testing::change(1, 5, "a")] }).to_string().as_bytes());
    read_behind(&d);
    let held = || with(&d, WHO, |w| w.teams[0].team.changes().iter().any(|c| c.stamp.peer == 5)).unwrap();
    assert!(held());
    again(&d);
    assert!(held() && titles(&d, &team).contains("Here"));
}

#[test]
fn a_change_that_is_not_on_the_disk_is_not_said_to_be_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let team = id(ask(&d, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })).unwrap());
    let folder = d.storage_dir().join(commonty_app_device::saves::FOLDER);
    let aside = d.storage_dir().join("aside");
    // the folder of the saves cannot be written: a file stands in its place
    std::fs::rename(&folder, &aside).unwrap();
    std::fs::write(&folder, b"").unwrap();
    let e = ask(&d, json!({ "do": "create", "team": team, "title": "Kept later" })).unwrap_err();
    assert!(e.starts_with("not saved"), "{e}");
    std::fs::remove_file(&folder).unwrap();
    std::fs::rename(&aside, &folder).unwrap();
    // the next action keeps it too
    ask(&d, json!({ "do": "home" })).unwrap();
    again(&d);
    assert_eq!(titles(&d, &team), ["Kept later".to_string()].into());
}

#[test]
fn two_devices_own_files_become_one() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let put_beside = |on, p: &Personal| {
        d.with_client_mut(|c| {
            let v = c.put_on(YOU, &p.to_bytes(), on).map_err(|e| e.to_string())?;
            c.save().map_err(|e| e.to_string())?;
            Ok(v)
        })
        .unwrap()
    };
    let (mut a, mut b) = (Personal::default(), Personal::default());
    let first = put_beside(None, &a);
    a.set_sub("one", true, 10);
    b.set_sub("two", true, 20);
    put_beside(Some(first), &a);
    put_beside(Some(first), &b);
    let mut you = You::read(d.saves(APP));
    let both = Personal::from_bytes(&you.load().unwrap().unwrap()).unwrap();
    assert!(both.subscribed("one") && both.subscribed("two"));
    you.save(both.to_bytes()).unwrap();
    let left = d.saves(APP).read(YOU).unwrap().unwrap();
    assert_eq!((left.others.len(), Personal::from_bytes(&left.bytes).unwrap()), (0, both));
}

// another device's text came while this one's still waits to be sent: the next
// change is saved over both, not refused
#[test]
fn a_change_is_saved_while_the_last_one_waits_beside_another_devices() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let (mut a, mut b) = (Personal::default(), Personal::default());
    a.set_sub("one", true, 10);
    b.set_sub("two", true, 20);
    // a sync has the client: this device's text is kept beside storage, and the
    // sync brings the other's, the newer by the seconds storage tells them apart by
    d.with_client_mut(|c| {
        commonty_app_device::saves::folder(&d.storage_dir()).save(APP, YOU, &a.to_bytes(), None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        c.put_on(YOU, &b.to_bytes(), None).map(drop).map_err(|e| e.to_string())
    })
    .unwrap();
    let was = d.saves(APP).read(YOU).unwrap().unwrap();
    assert!(!was.stamp.waits() && was.others.len() == 1 && was.others[0].stamp.waits(), "the other's first, this device's beside it");
    let mut you = You::read(d.saves(APP));
    let mut both = Personal::from_bytes(&you.load().unwrap().unwrap()).unwrap();
    assert!(both.subscribed("one") && both.subscribed("two"));
    both.set_sub("three", true, 30);
    you.save(both.to_bytes()).unwrap();
    let left = d.saves(APP).read(YOU).unwrap().unwrap();
    assert_eq!((left.others.len(), Personal::from_bytes(&left.bytes).unwrap()), (0, both));
}

#[test]
fn a_locked_app_answers_nothing_and_asks_no_service() {
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    assert_eq!(handle(&d, &json!({ "do": "home" })).unwrap_err(), "locked");
    assert_eq!(import_api(&d, &json!({ "do": "importApi", "format": "github", "repo": "me/x", "token": "x" })).unwrap_err(), "locked");
}

// every word of an answer the first version gave is in today's; today's may say more
fn says_as_much(now: &Value, then: &Value, at: &str) {
    match (now, then) {
        (Value::Object(n), Value::Object(t)) => t.iter().for_each(|(k, v)| says_as_much(n.get(k).unwrap_or(&Value::Null), v, &format!("{at}.{k}"))),
        (Value::Array(n), Value::Array(t)) => {
            assert_eq!(n.len(), t.len(), "{at}");
            n.iter().zip(t).enumerate().for_each(|(i, (n, t))| says_as_much(n, t, &format!("{at}[{i}]")));
        }
        _ => assert_eq!(now, then, "{at}"),
    }
}

// older.json: one team's files as two older versions of this app left them (by
// commit: the first one, and the one before members, icons, milestones on
// views, templates, favourites and initiatives), each after it opened and saved
// an issue and a project that carry those. `after`: made on a newer device;
// `between`: made on the older, added to on the newer, saved on the older
// again; `at_once`: each wrote, not knowing of the other (what the newer
// wrote, what the older wrote); `taken_in`: the older then took in the newer's and saved.
// Release 0.14 has no Projects and writes none of these files
#[test]
fn an_older_app_between_loses_nothing_of_the_newer() {
    let older: Value = serde_json::from_str(include_str!("older.json")).unwrap();
    for (version, cases) in older.as_object().unwrap() {
        for (case, was) in cases.as_object().unwrap() {
            let sides = was["files"].as_array().unwrap();
            // both at once: whichever is taken in last, it comes out the same
            let turns: Vec<Vec<&Value>> = if sides.len() == 2 { vec![vec![&sides[0], &sides[1]], vec![&sides[1], &sides[0]]] } else { vec![vec![&sides[0]]] };
            let mut gate = BTreeSet::new();
            for (turn, sides) in turns.iter().enumerate() {
                let tmp = tempfile::tempdir().unwrap();
                let d = unlocked(tmp.path());
                for (i, side) in sides.iter().enumerate() {
                    for (name, text) in side.as_object().unwrap() {
                        let text = serde_json::to_vec(text).unwrap();
                        if i > 0 && name == YOU {
                            typed_elsewhere(&d, name, &text);
                        } else {
                            put(&d, name, &text);
                        }
                    }
                }
                let met = case == "at_once" || case == "taken_in";
                for _ in 0..2 {
                    again(&d);
                    all_there(&d, &was["ids"], met, &format!("{version}, {case}, {turn}"));
                }
                gate.insert(ask(&d, json!({ "do": "issue", "id": was["ids"]["gate"] })).unwrap()["issue"]["title"].to_string());
            }
            // one title typed on both: one of the two, the same one either way
            assert_eq!(gate.len(), 1, "{version}, {case}: {gate:?}");
        }
    }
}

// what the newer wrote and what the older wrote on the same issue and project;
// `met`: the newer changed its own once more while the older wrote
fn all_there(d: &Device, ids: &Value, met: bool, at: &str) {
    let tell = |a: Value| ask(d, a.clone()).unwrap_or_else(|e| panic!("{at}: {a}: {e}"));
    let i = |n: &str| ids[n].as_str().unwrap_or_else(|| panic!("{at}: {n}"));
    let (page, said) = (tell(json!({ "do": "project", "id": i("project") })), tell(json!({ "do": "issue", "id": i("door") })));
    let (p, q) = (&page["project"], &said["issue"]);
    let team = tell(json!({ "do": "team", "team": i("team") }));
    let (text, goal, title) = if met { ("All in boxes", "Our new home", "Broken again") } else { ("Everything in boxes", "A new home", "Broken") };
    // the newer's
    assert_eq!((&p["members"], &p["lead"], &p["icon"], &p["description"], &p["initiative"]), (&json!(["ann"]), &json!("ann"), &json!("home"), &json!(text), &ids["goal"]), "{at}");
    let goals = tell(json!({ "do": "roadmap" }))["initiatives"].clone();
    says_as_much(&goals, &json!([{ "id": i("goal"), "name": goal, "description": "By spring", "target": "2027-03-01" }]), at);
    assert_eq!((&q["project"], &q["milestone"]), (&ids["project"], &ids["stage"]), "{at}");
    says_as_much(&page["milestones"], &json!([{ "id": i("stage"), "name": "Keys", "issues": 1 }]), at);
    says_as_much(&team["issueTemplates"], &json!([{ "id": i("fault"), "name": "Fault", "title": title, "description": "Where?", "priority": 2, "project": i("project"),
        "milestone": i("stage"), "estimate": 3, "labels": [i("label")] }]), at);
    let views: BTreeSet<(&str, &str)> = team["views"].as_array().unwrap().iter().map(|v| (v["name"].as_str().unwrap(), v["group"].as_str().unwrap())).collect();
    assert_eq!(views, [("By milestone", "milestone"), ("Mine by milestone", "milestone")].into(), "{at}");
    let stars: BTreeSet<String> = tell(json!({ "do": "home" }))["favourites"].as_array().unwrap().iter().map(|f| f["kind"].as_str().unwrap().to_string()).collect();
    assert_eq!(stars, ["issue", "project", "view"].map(String::from).into(), "{at}");
    // the older's
    assert_eq!(said["description"], "Two coats", "{at}");
    says_as_much(q, &json!({ "title": "Paint the front door", "priority": 1, "estimate": 5, "due": "2027-01-20", "assignee": "ann" }), at);
    says_as_much(p, &json!({ "name": "Move house", "state": "started", "start": "2027-01-04", "target": "2027-03-10" }), at);
    assert!(said["comments"].to_string().contains("Green, please") && page["updates"].to_string().contains("Boxes came"), "{at}");
    let kinds = tell(json!({ "do": "notifySettings" }))["kinds"].clone();
    assert!(kinds.as_array().unwrap().contains(&json!({ "kind": "assigned", "reach": "off" })), "{at}: {kinds}");
}

// before.json: a project with a summary and a web page and a list with its
// layout, made by this version (a key and two values a still newer one might
// write put in by hand), then opened, edited and saved by the last version that
// knew of none of them (named by its commit)
#[test]
fn the_version_before_keeps_a_summary_web_pages_and_layouts() {
    let before: Value = serde_json::from_str(include_str!("before.json")).unwrap();
    for (version, was) in before.as_object().unwrap() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked(tmp.path());
        for (name, text) in was["files"].as_object().unwrap() {
            put(&d, name, &serde_json::to_vec(text).unwrap());
        }
        let (team, project, link) = (&was["ids"]["team"], &was["ids"]["project"], &was["ids"]["link"]);
        let place = format!("list {} all", team.as_str().unwrap());
        let there = |title: &str, group: &str| {
            let page = ask(&d, json!({ "do": "project", "id": project })).unwrap();
            says_as_much(&page["project"], &json!({ "name": "Move house", "description": "Everything in boxes", "state": "started", "summary": "Out by spring" }), version);
            let links = ask(&d, json!({ "do": "projectLinks", "id": project })).unwrap()["links"].clone();
            says_as_much(&links, &json!([{ "id": link, "kind": "web", "url": "https://example.com/plan", "title": title, "icon": "home" }]), version);
            let home = ask(&d, json!({ "do": "home" })).unwrap();
            assert_eq!(home["shapes"][&place][1], json!({ "layout": "newer", "group": group, "lanes": "", "order": "due", "filter": "is:open", "hide": ["due", "newer"] }), "{version}");
            assert_eq!(home["teams"][0]["views"].as_array().unwrap().iter().map(|v| &v["name"]).collect::<Vec<_>>(), ["Very soon"], "{version}: a layout is no saved view");
        };
        again(&d);
        there("Floor plan", "priority");
        // written on by this one, which keeps what it does not know
        ask(&d, json!({ "do": "resource", "project": project, "id": link, "url": "https://example.com/plan", "title": "The plan" })).unwrap();
        ask(&d, json!({ "do": "shape", "place": place, "shape": { "layout": "newer", "group": "assignee", "lanes": "", "order": "due", "filter": "is:open", "hide": ["due", "newer"] } })).unwrap();
        again(&d);
        there("The plan", "assignee");
        let raw = with(&d, WHO, |w| w.teams[0].team.projects()[0].resources[0].more.clone()).unwrap();
        assert_eq!(raw["later"], json!({ "x": 1 }), "{version}");
    }
}

// first.json: the files the version David tried first (70805d665) wrote, with
// the answers it gave. They are read whole, written on, and read again
#[test]
fn what_the_first_version_wrote_is_read_whole_and_written_on() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let first: Value = serde_json::from_str(include_str!("first.json")).unwrap();
    let team = first["team"].as_str().unwrap();
    let files = first["files"].as_object().unwrap();
    for (name, text) in files {
        assert!(commonty_app_core::apps::own_file(name), "{name}");
        put(&d, name, &serde_json::to_vec(text).unwrap());
    }
    let made: Vec<&str> = first["issues"].as_array().unwrap().iter().map(|v| v["issue"]["id"].as_str().unwrap()).collect();
    // what they chose stands; of two kinds they chose nothing for, more is told since
    assert_eq!(files.values().filter_map(|f| f["settings"]["reach"].as_object()).flatten().collect::<Vec<_>>(), [(&"assigned".to_string(), &json!("off"))]);
    let mut kinds = first["kinds"].clone();
    for k in kinds.as_array_mut().unwrap().iter_mut().filter(|k| k["kind"] == "comments" || k["kind"] == "status") {
        assert_eq!(k["reach"], "inbox");
        k["reach"] = json!("popup");
    }
    let same = || {
        for (i, then) in made.iter().zip(first["issues"].as_array().unwrap()) {
            says_as_much(&ask(&d, json!({ "do": "issue", "id": i })).unwrap(), then, i);
        }
        says_as_much(&ask(&d, json!({ "do": "money", "team": team })).unwrap()["costs"], &first["costs"], "costs");
        says_as_much(&ask(&d, json!({ "do": "notifySettings" })).unwrap()["kinds"], &kinds, "kinds");
    };
    same();
    again(&d);
    same();
    let new = id(ask(&d, json!({ "do": "create", "team": team, "title": "Hang the lamp" })).unwrap());
    ask(&d, json!({ "do": "set", "ids": [made[2]], "field": "title", "value": "Order the tiles" })).unwrap();
    again(&d);
    let keys: BTreeSet<String> = made.iter().copied().chain([&*new]).map(|i| ask(&d, json!({ "do": "issue", "id": i })).unwrap()["issue"]["key"].as_str().unwrap().to_string()).collect();
    assert_eq!(keys.len(), made.len() + 1, "{keys:?}");
    assert_eq!(titles(&d, team), ["Paint the door", "Mend the gate", "Order the tiles", "Hang the lamp"].map(String::from).into());
}

// a picture is there at once and after a lock, is no file of the person's, and
// nothing else of theirs is read by an address
#[test]
fn what_is_due_today_is_told_once_that_day_across_locks() {
    use commonty_shared_notify::{Board, Shown, System};
    struct Screen(std::sync::mpsc::Sender<Shown>);
    impl System for Screen {
        fn show(&mut self, n: &Shown) {
            self.0.send(n.clone()).unwrap();
        }
        fn take(&mut self, _: &[String]) {}
    }
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let (tx, rx) = std::sync::mpsc::channel();
    assert!(d.notes.set(Board::new(move || Some(Box::new(Screen(tx))))).is_ok());
    d.locks_with_computer.store(true, std::sync::atomic::Ordering::SeqCst);
    let none = || rx.recv_timeout(std::time::Duration::from_millis(80)).is_err();
    let news = || tell::news(&d.this_sitting().unwrap());

    // the day where the person is: far enough ahead of UTC that it is tomorrow's
    let ahead = 24 * 60;
    let day = commonty_projects::date::Date::from_unix(now() + ahead * 60).to_string();
    let team = id(ask(&d, json!({ "do": "newTeam", "name": "Home", "prefix": "HM" })).unwrap());
    let gate = id(ask(&d, json!({ "do": "create", "team": team, "title": "Fix the gate", "assignee": WHO, "due": day })).unwrap());
    news();
    assert!(none(), "said before the day is known");
    d.notices(&json!({ "do": "screen", "app": "", "ahead": ahead })).unwrap();
    news();
    let s = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    assert_eq!((s.title.as_str(), s.text.as_str()), ("HM-1 is due today", "Fix the gate"));
    assert!(d.notes.get().unwrap().press(&s.key));
    assert_eq!(d.notices(&json!({ "do": "pressed" })).unwrap(), json!({ "app": "projects", "place": { "place": { "kind": "issue", "id": gate } } }));
    news();
    again(&d);
    news();
    assert!(none(), "told again the same day");
}

#[test]
fn a_picture_in_a_text_is_kept_and_read_by_its_address() {
    use base64::Engine as _;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked(tmp.path());
    let team = id(ask(&d, json!({ "do": "newTeam", "name": "Home", "prefix": "HM" })).unwrap());
    let png = b64(b"\x89PNG\r\n\x1a\nthe rest");
    let add = |team: &str, what: &str| pictures::add(&d, WHO, &json!({ "team": team, "base64": what }));
    let url = add(&team, &png).unwrap()["url"].as_str().unwrap().to_string();
    let show = |name: &str| pictures::show(&d, &json!({ "name": name }));
    let here = || pictures::kept(&d).at(&url).is_some();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while here() {
        assert!(std::time::Instant::now() < until, "it does not go to storage");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for _ in 0..2 {
        assert_eq!(show(&url).unwrap(), json!({ "mime": "image/png", "base64": png }));
        assert!(commonty_app_core::apps::hidden_from_files(&url), "{url}");
        again(&d);
    }
    assert!(add("another", &png).is_err() && add(&team, &b64(b"<svg onload=x>")).is_err() && add(&team, "?").is_err());
    put(&d, "secret.png", b"\x89PNG mine");
    for other in ["secret.png", "projects/you", ".commonty/apps", &format!("{url}/../x"), &format!(".commonty/projects/{team}/f/{}", "0".repeat(32))] {
        assert!(show(other).is_err(), "{other}");
    }
    d.lock(Why::Asked);
    assert!(show(&url).is_err() && add(&team, &png).is_err());
}

// what is due is told of once a day, after a new start too
#[test]
fn a_due_date_is_told_of_once_that_day() {
    use commonty_shared_notify::{Board, Shown, System};
    struct Screen(std::sync::mpsc::Sender<Shown>);
    impl System for Screen {
        fn show(&mut self, n: &Shown) {
            let _ = self.0.send(n.clone());
        }
        fn take(&mut self, _: &[String]) {}
    }
    register();
    let tmp = tempfile::tempdir().unwrap();
    let start = |d: Device| {
        d.unlock(Some(PIN)).unwrap();
        // noon there, whenever this runs
        let ahead = 720 - now() / 60 % 1440;
        d.notices(&json!({ "do": "screen", "app": "files", "ahead": ahead })).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(d.notes.set(Board::new(move || Some(Box::new(Screen(tx))))).is_ok());
        (d, rx)
    };
    let told = |d: &Device, rx: &std::sync::mpsc::Receiver<Shown>| {
        with(d, "ann", |_| ()).unwrap();
        tell::news(&d.this_sitting().unwrap());
        rx.recv_timeout(std::time::Duration::from_secs(2)).is_ok()
    };
    let (d, rx) = start(alone(tmp.path()));
    let ask = |a: Value| with(&d, "ann", |w| w.handle(&a, now())).unwrap().unwrap();
    let team = ask(json!({ "do": "newTeam", "name": "House", "prefix": "HM" }))["id"].clone();
    let door = ask(json!({ "do": "create", "team": team, "title": "Paint the door", "assignee": "ann" }))["id"].clone();
    let today = commonty_projects::date::Date::from_unix(d.local_now().unwrap()).to_string();
    ask(json!({ "do": "set", "id": door, "field": "due", "value": today }));
    assert!(told(&d, &rx));
    drop((d, rx));
    let (d, rx) = start(commonty_app_device::testing::again(tmp.path()));
    assert!(!told(&d, &rx), "told of again after a new start");
}

#[test]
fn a_reminder_is_told_at_its_time_with_nothing_else_happening() {
    use commonty_shared_notify::{Board, Shown, System};
    struct Screen(std::sync::mpsc::Sender<Shown>);
    impl System for Screen {
        fn show(&mut self, n: &Shown) {
            let _ = self.0.send(n.clone());
        }
        fn take(&mut self, _: &[String]) {}
    }
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    assert!(d.notes.set(Board::new(move || Some(Box::new(Screen(tx))))).is_ok());
    let team = ask(&d, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })).unwrap()["id"].clone();
    let door = ask(&d, json!({ "do": "create", "team": team, "title": "Paint the door" })).unwrap()["id"].clone();
    tell::news(&d.this_sitting().unwrap());
    let at = now() + 3;
    ask(&d, json!({ "do": "remind", "id": door, "at": at })).unwrap();
    tell::wait(&d);
    rx.recv_timeout(std::time::Duration::from_secs(60)).expect("told by itself");
    assert!(now() >= at);
    assert_eq!(ask(&d, json!({ "do": "inbox" })).unwrap()["notes"][0]["what"], "reminder");
}
