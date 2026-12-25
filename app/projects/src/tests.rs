use super::*;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};
use commonty_projects::notify::{Personal, PersonalFile};
use commonty_projects::store::Log;
use commonty_projects::testing;
use serde_json::json;
use you::YOU;

const WHO: &str = "ann";
const T: &str = "0123456789abcdef0123456789abcdef";

fn unlocked(dir: &std::path::Path) -> Device {
    // as at the app's start: whatever test runs first or alone
    register();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    d
}

fn again(d: &Device) {
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
}

fn ask(d: &Device, a: Value) -> Result<Value, String> {
    with(d, WHO, |w| w.handle(&a, now()))?
}

fn id(v: Value) -> String {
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
    let mut log = log_of(d, &me, T, "", false);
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
        let name = Name { team: e.team.id.clone(), money: false, peer, n: 0 };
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
    let name = Name { team: team.clone(), money: false, peer: 5, n: 0 }.to_string();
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
    let name = Name { team: team.clone(), money: false, peer: 5, n: 0 }.to_string();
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
    let same = || {
        for (i, then) in made.iter().zip(first["issues"].as_array().unwrap()) {
            says_as_much(&ask(&d, json!({ "do": "issue", "id": i })).unwrap(), then, i);
        }
        says_as_much(&ask(&d, json!({ "do": "money", "team": team })).unwrap()["costs"], &first["costs"], "costs");
        says_as_much(&ask(&d, json!({ "do": "notifySettings" })).unwrap()["kinds"], &first["kinds"], "kinds");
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
