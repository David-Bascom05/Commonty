//! The person's own file (notify.rs's PersonalFile), judged through its
//! interface alone, so whatever keeps it (a file on the disk now, Records
//! later) holds two rules: a file that could not be read is never taken as
//! empty and written over, and nothing is shown as saved before it is kept
use commonty_projects::local::LocalAccess;
use commonty_projects::model::*;
use commonty_projects::notify::{NoteKind, Personal, PersonalFile, Reach, MAX_DRAFTS, MAX_DRAFT_BYTES, MAX_FILE};
use commonty_projects::store::Person;
use commonty_projects::Workspace;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const NOW: i64 = 1_766_200_000;

#[derive(Default)]
struct Disk {
    bytes: Option<Vec<u8>>,
    unreadable: bool,
    full: bool,
    writes: usize,
}

struct File(Arc<Mutex<Disk>>);

impl PersonalFile for File {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        let d = self.0.lock().unwrap();
        if d.unreadable {
            return Err("the file could not be read".into());
        }
        Ok(d.bytes.clone())
    }
    fn save(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        let mut d = self.0.lock().unwrap();
        if d.full {
            return Err("the disk is full".into());
        }
        d.bytes = Some(bytes);
        d.writes += 1;
        Ok(())
    }
}

fn ws(disk: &Arc<Mutex<Disk>>) -> Workspace {
    let acc = LocalAccess::with(vec![(Person { account: "ann".into(), name: "ann".into(), kind: Kind::Person }, Rung::Owner)]);
    let mut n = 0u64;
    let mut w = commonty_projects::in_memory_with("ann", "ann-d", acc, Box::new(move || {
        n += 1;
        format!("{n:032x}")
    }));
    w.personal_file = Box::new(File(disk.clone()));
    w
}

fn set_reach(w: &mut Workspace) -> Result<serde_json::Value, String> {
    w.handle(&json!({ "do": "setReach", "kind": "assigned", "reach": "off" }), NOW)
}

#[test]
fn a_file_that_could_not_be_read_is_not_written_over() {
    let disk = Arc::new(Mutex::new(Disk { bytes: Some(b"their notes".to_vec()), unreadable: true, ..Default::default() }));
    let mut w = ws(&disk);
    assert!(w.load_personal().is_err());
    // a change now is refused, and the file is as it was
    assert!(set_reach(&mut w).is_err());
    let d = disk.lock().unwrap();
    assert_eq!(d.bytes.as_deref(), Some(&b"their notes"[..]));
    assert_eq!(d.writes, 0);
}

#[test]
fn a_file_of_a_newer_version_is_not_written_over_either() {
    let disk = Arc::new(Mutex::new(Disk { bytes: Some(br#"{"v":999}"#.to_vec()), ..Default::default() }));
    let mut w = ws(&disk);
    assert!(w.load_personal().is_err());
    assert!(set_reach(&mut w).is_err());
    assert_eq!(disk.lock().unwrap().bytes.as_deref(), Some(&br#"{"v":999}"#[..]));
}

#[test]
fn no_file_yet_is_empty_and_the_first_change_makes_it() {
    let disk = Arc::new(Mutex::new(Disk::default()));
    let mut w = ws(&disk);
    w.load_personal().unwrap();
    set_reach(&mut w).unwrap();
    assert_eq!(disk.lock().unwrap().writes, 1);
    // read back by a fresh workspace
    let mut again = ws(&disk);
    again.load_personal().unwrap();
    assert_eq!(again.handle(&json!({ "do": "notifySettings" }), NOW).unwrap(), w.handle(&json!({ "do": "notifySettings" }), NOW).unwrap());
}

#[test]
fn nothing_is_shown_as_saved_before_it_is_on_the_disk() {
    let disk = Arc::new(Mutex::new(Disk { full: true, ..Default::default() }));
    let mut w = ws(&disk);
    w.load_personal().unwrap();
    assert!(set_reach(&mut w).is_err(), "the answer says it was saved though the disk refused it");
    assert_eq!(disk.lock().unwrap().writes, 0);
    // once the disk takes it, the change is kept without asking again
    disk.lock().unwrap().full = false;
    w.handle(&json!({ "do": "inbox" }), NOW).unwrap();
    w.notice();
    assert_eq!(disk.lock().unwrap().writes, 1);
}

fn shape(w: &mut Workspace, place: &str, group: &str, now: i64) -> i64 {
    let shape = json!({ "layout": "board", "group": group, "lanes": "", "order": "due", "filter": "is:open", "hide": ["due"] });
    w.handle(&json!({ "do": "shape", "place": place, "shape": shape }), now).unwrap()["at"].as_i64().unwrap()
}

fn folded(w: &mut Workspace) -> Value {
    w.handle(&json!({ "do": "home" }), NOW).unwrap()["shapes"]["list t"][1]["folded"].clone()
}

// folded.json: which groups of a list are folded, by this version; then the
// one before (main at c10d516c8), which knows nothing of it, grouped the list
// by something else
#[test]
fn the_version_before_keeps_which_groups_are_folded() {
    let disk = Arc::new(Mutex::new(Disk { bytes: Some(include_bytes!("folded.json").to_vec()), ..Default::default() }));
    let mut w = ws(&disk);
    w.load_personal().unwrap();
    assert_eq!(w.handle(&json!({ "do": "home" }), NOW).unwrap()["shapes"]["list t"][1]["group"], "label");
    assert_eq!(folded(&mut w), json!({ "status": ["done", "todo"] }));
}

#[test]
fn which_groups_are_folded_is_kept_with_the_list() {
    let disk = Arc::new(Mutex::new(Disk::default()));
    let mut w = ws(&disk);
    let set = |w: &mut Workspace, folded: Value| w.handle(&json!({ "do": "shape", "place": "list t", "shape": { "layout": "list", "group": "status", "lanes": "", "order": "manual", "filter": "", "hide": [], "folded": folded } }), NOW).unwrap();
    set(&mut w, json!({ "status": ["done", 4, "x".repeat(201)], "assignee": [], "label": "home", "priority": ["1"] }));
    let mut again = ws(&disk);
    again.load_personal().unwrap();
    assert_eq!(folded(&mut again), json!({ "status": ["done"], "priority": ["1"] }));
    // opened again, nothing is left of it in the file
    set(&mut w, json!({}));
    assert_eq!(folded(&mut w), Value::Null);
    assert!(!String::from_utf8_lossy(disk.lock().unwrap().bytes.as_ref().unwrap()).contains("folded"));
    // and never more than a list has use for
    set(&mut w, json!({ "status": (0..500).map(|n| n.to_string()).collect::<Vec<_>>() }));
    assert_eq!(folded(&mut w)["status"].as_array().unwrap().len(), 200);
}

#[test]
fn how_a_list_is_shown_is_kept_and_the_later_choice_stands() {
    let disk = Arc::new(Mutex::new(Disk::default()));
    let mut w = ws(&disk);
    let first = shape(&mut w, "list t", "priority", NOW);
    assert!(shape(&mut w, "list t", "assignee", NOW) > first, "chosen again within a second is later");
    let mut again = ws(&disk);
    again.load_personal().unwrap();
    let kept = again.handle(&json!({ "do": "home" }), NOW).unwrap()["shapes"]["list t"].clone();
    assert_eq!(kept[1], json!({ "layout": "board", "group": "assignee", "lanes": "", "order": "due", "filter": "is:open", "hide": ["due"] }));
    // another device's later one is taken, whichever way round they meet
    let mut other = ws(&Arc::new(Mutex::new(Disk::default())));
    shape(&mut other, "list t", "label", NOW + 60);
    shape(&mut other, "mine", "none", NOW);
    let (mut ab, mut ba) = (again.personal.clone(), other.personal.clone());
    ab.merge(&other.personal);
    ba.merge(&again.personal);
    assert_eq!(ab, ba);
    assert_eq!(ab.shapes().map(|(place, _, v)| (place, v.group.as_str())).collect::<Vec<_>>(), [("list t", "label"), ("mine", "none")]);
    // it is no change to take back
    assert!(w.handle(&json!({ "do": "undo" }), NOW).map_or(true, |a| a["did"].is_null()));
    for n in 0..commonty_projects::notify::MAX_SHAPES as i64 + 5 {
        shape(&mut w, &format!("list {n}"), "none", NOW + 100 + n);
    }
    assert_eq!(w.personal.shapes().count(), commonty_projects::notify::MAX_SHAPES);
    assert!(w.personal.shapes().all(|(place, ..)| place != "list t"), "the oldest go");
    assert!(w.handle(&json!({ "do": "shape", "place": "", "shape": {} }), NOW).is_err());
}

#[test]
fn what_a_newer_app_wrote_in_the_file_is_kept() {
    let extra = json!({ "x": { "a": [5, "five"] } });
    let file = |at: i64| json!({
        "v": 1, "newThing": { "a": [at, "of a newer app"], format!("only{at}"): true },
        "subs": { "i1": { "on": true, "manual": false, "at": 1, "later": extra } }, "projects": {},
        "inbox": [{ "id": "n", "kind": "assigned", "what": "assigned", "team": "t", "project": null, "issue": "i1", "by": "bo", "at": 1, "detail": "", "popup": false, "later": extra }],
        "state": { "n": { "read": false, "snoozed": null, "archived": false, "later": extra } },
        "settings": { "reach": {}, "muted": [], "off": [], "at": 1, "later": extra },
        "views": { "shape:mine": [1, "", { "id": "", "name": "", "filter": "", "group": "", "swimlane": "", "order": "", "layout": "list", "later": extra }] },
    });
    let disk = Arc::new(Mutex::new(Disk { bytes: Some(file(1).to_string().into_bytes()), ..Default::default() }));
    let mut w = ws(&disk);
    w.load_personal().unwrap();
    // each part is changed by this app, and taken together with another copy
    set_reach(&mut w).unwrap();
    shape(&mut w, "mine", "status", NOW);
    w.handle(&json!({ "do": "note", "id": "n", "action": "read" }), NOW).unwrap();
    w.personal.set_sub("i1", false, NOW);
    w.personal.merge(&commonty_projects::notify::Personal::from_bytes(file(2).to_string().as_bytes()).unwrap());
    set_reach(&mut w).unwrap();
    let kept: serde_json::Value = serde_json::from_slice(disk.lock().unwrap().bytes.as_deref().unwrap()).unwrap();
    assert_eq!(kept["newThing"], json!({ "a": [2, "of a newer app"], "only1": true, "only2": true }));
    for (what, part) in [("a subscription", &kept["subs"]["i1"]), ("a note", &kept["inbox"][0]), ("a note's state", &kept["state"]["n"]), ("the settings", &kept["settings"]), ("a shape", &kept["views"]["shape:mine"][2])] {
        assert_eq!(part["later"], extra, "{what} lost what a newer app wrote");
    }
    assert_eq!((&kept["subs"]["i1"]["on"], &kept["state"]["n"]["read"], &kept["views"]["shape:mine"][2]["group"]), (&json!(false), &json!(true), &json!("status")));
}

// A choice made while a device's clock was a year ahead: the next one, made
// under a right clock on a device that has it, stands on both
#[test]
fn a_clock_that_was_ahead_does_not_hold_a_choice_for_a_year() {
    let ahead = NOW + 365 * 86_400;
    let (first, second) = (Arc::new(Mutex::new(Disk::default())), Arc::new(Mutex::new(Disk::default())));
    let mut w = ws(&first);
    let team = w.handle(&json!({ "do": "newTeam", "name": "Eng", "prefix": "ENG" }), NOW).unwrap()["id"].as_str().unwrap().to_string();
    let issue = w.handle(&json!({ "do": "create", "team": team, "title": "Gate" }), NOW).unwrap()["id"].as_str().unwrap().to_string();
    let project = w.handle(&json!({ "do": "newProject", "team": team, "name": "Fence" }), NOW).unwrap()["id"].as_str().unwrap().to_string();
    let muted = json!({ "on": "team", "id": team });
    let choices = |on: bool| {
        [
            json!({ "do": "setReach", "kind": "assigned", "reach": if on { "popup" } else { "off" } }),
            json!({ "do": "mute", "scope": muted, "on": !on }),
            json!({ "do": "subscribe", "issue": issue, "on": on }),
            json!({ "do": "subscribeProject", "project": project, "on": on }),
        ]
    };
    let file = |d: &Arc<Mutex<Disk>>| Personal::from_bytes(d.lock().unwrap().bytes.as_ref().unwrap()).unwrap();
    for (n, _) in choices(false).iter().enumerate() {
        w.handle(&choices(false)[n], ahead).unwrap();
        // the other device's file, with that choice in it
        second.lock().unwrap().bytes = first.lock().unwrap().bytes.clone();
        w.personal_file = Box::new(File(second.clone()));
        w.handle(&choices(true)[n], NOW + 60).unwrap();
        let mut back = file(&first);
        back.merge(&file(&second));
        let said = [back.settings.reach_of(NoteKind::Assigned) == Reach::Popup, back.settings.muted.is_empty(), back.subscribed(&issue), back.projects.get(&project).is_some_and(|p| p.on)];
        assert!(said[n], "{}", choices(true)[n]);
        w.personal_file = Box::new(File(first.clone()));
    }
}

fn half(w: &mut Workspace, of: &str, words: Value, at: i64) -> Result<Value, String> {
    w.handle(&json!({ "do": "draft", "of": of, "words": words }), at)
}

// Words begun and not sent are there after the app was shut, and on another
// device; sent on one they are gone on both, whatever the clocks say
#[test]
fn what_is_begun_and_not_sent_is_kept() {
    let (one, two) = (Arc::new(Mutex::new(Disk::default())), Arc::new(Mutex::new(Disk::default())));
    let issue = json!({ "title": "Hang the door", "description": "Both hinges", "labels": ["l1"] });
    half(&mut ws(&one), "say i1", json!("lost"), NOW).unwrap();
    let mut w = ws(&one);
    w.load_personal().unwrap();
    let there = |w: &mut Workspace| w.handle(&json!({ "do": "home" }), NOW).unwrap()["drafts"].clone();
    assert_eq!(there(&mut w), json!({ "say i1": [NOW, "lost"] }));
    half(&mut w, "new ", issue.clone(), NOW + 5000).unwrap();
    assert_eq!(there(&mut w)["new "], json!([NOW + 5000, issue]));

    two.lock().unwrap().bytes = one.lock().unwrap().bytes.clone();
    let mut other = ws(&two);
    other.load_personal().unwrap();
    let at = half(&mut other, "new ", Value::Null, NOW).unwrap()["at"].clone();
    assert_eq!(at, NOW + 5001, "later than what it takes away");
    let file = |d: &Arc<Mutex<Disk>>| Personal::from_bytes(d.lock().unwrap().bytes.as_ref().unwrap()).unwrap();
    for (a, b) in [(&one, &two), (&two, &one)] {
        let mut both = file(a);
        both.merge(&file(b));
        assert_eq!(both.drafts().map(|d| (d.0.to_string(), d.2.clone())).collect::<Vec<_>>(), [("new ".into(), Value::Null), ("say i1".into(), json!("lost"))]);
    }
    // it is no step for Undo to take back
    assert_eq!(w.handle(&json!({ "do": "undo" }), NOW), Err("Nothing to undo".into()));
    for (of, words) in [("", json!("x")), ("say i1", json!(3))] {
        assert!(half(&mut w, of, words, NOW).is_err());
    }
}

// The file never grows past what is read back, and what was written last stays
#[test]
fn drafts_have_a_limit_and_the_oldest_go() {
    let disk = Arc::new(Mutex::new(Disk::default()));
    let mut w = ws(&disk);
    for n in 0..30 {
        half(&mut w, &format!("say {n}"), json!("a".repeat(20_000)), NOW + n).unwrap();
    }
    let file = || Personal::from_bytes(disk.lock().unwrap().bytes.as_ref().unwrap()).unwrap();
    let left: Vec<i64> = file().drafts().map(|d| d.1 - NOW).collect();
    assert!((8..10).contains(&left.len()) && left.contains(&29) && !left.contains(&0), "{left:?}");
    // one too long is refused, and the others stay
    assert!(half(&mut w, "say long", json!("a".repeat(MAX_DRAFT_BYTES)), NOW + 99).is_err());
    assert_eq!(file().drafts().count(), left.len());
    for n in 0..300 {
        half(&mut w, &format!("new {n}"), json!("b"), NOW + 100 + n).unwrap();
    }
    assert_eq!(file().drafts().count(), MAX_DRAFTS);
    // a file that is full all the same lets drafts go, not notes
    let mut full = file();
    full.more.insert("later".into(), json!("c".repeat(MAX_FILE - 3_000)));
    let kept = Personal::from_bytes(&full.to_bytes()).unwrap();
    assert!(kept.drafts().count() < MAX_DRAFTS && kept.more["later"] == full.more["later"]);
}

#[test]
fn a_reminder_is_told_once_at_its_time_on_each_device() {
    let disk = Arc::new(Mutex::new(Disk::default()));
    let mut w = ws(&disk);
    let ask = |w: &mut Workspace, a: Value, now: i64| w.handle(&a, now);
    let team = ask(&mut w, json!({ "do": "newTeam", "name": "House", "prefix": "HM" }), NOW).unwrap()["id"].clone();
    let door = ask(&mut w, json!({ "do": "create", "team": team, "title": "Paint the door" }), NOW).unwrap()["id"].clone();
    // nothing to be told, whatever a kind's setting says of due dates
    ask(&mut w, json!({ "do": "setReach", "kind": "due", "reach": "off" }), NOW).unwrap();
    assert!(w.to_say(NOW).is_empty());
    assert!(ask(&mut w, json!({ "do": "remind", "id": door, "at": NOW }), NOW).is_err(), "a time that is past");
    ask(&mut w, json!({ "do": "remind", "id": door, "at": NOW + 3600 }), NOW).unwrap();
    assert_eq!(ask(&mut w, json!({ "do": "issue", "id": door }), NOW).unwrap()["reminder"], NOW + 3600);
    assert_eq!(w.next_reminder(NOW), Some(NOW + 3600));
    assert!(w.to_say(NOW + 3599).is_empty());
    let mut other = w.personal.clone();
    let said = w.to_say(NOW + 3600);
    assert_eq!(said.iter().map(|n| (n.title.as_str(), n.text.as_str())).collect::<Vec<_>>(), [("Reminder: HM-1", "Paint the door")]);
    assert!(w.to_say(NOW + 3700).is_empty(), "told once");
    assert_eq!(w.next_reminder(NOW + 3600), None);
    assert_eq!(ask(&mut w, json!({ "do": "issue", "id": door }), NOW + 3700).unwrap()["reminder"], Value::Null);
    // in the inbox as one note, read and archived as any other
    let inbox = ask(&mut w, json!({ "do": "inbox" }), NOW + 3700).unwrap();
    let id = inbox["notes"][0]["id"].clone();
    assert_eq!((inbox["notes"].as_array().unwrap().len(), &inbox["notes"][0]["what"]), (1, &json!("reminder")));
    ask(&mut w, json!({ "do": "note", "id": id, "action": "archive" }), NOW + 3700).unwrap();
    assert!(w.to_say(NOW + 7200).is_empty());

    // what another device made of the same one is the same note
    other.merge(&w.personal);
    assert_eq!(other.inbox.iter().filter(|n| n.what == "reminder").count(), 1);

    // taken back there later: the later choice stands on both
    ask(&mut w, json!({ "do": "remind", "id": door, "at": NOW + 9000 }), NOW + 7300).unwrap();
    let mut back = w.personal.clone();
    ask(&mut w, json!({ "do": "remind", "id": door, "at": null }), NOW + 7300).unwrap();
    back.merge(&w.personal);
    assert_eq!(back.reminders().count(), 0);
    assert!(w.to_say(NOW + 9001).is_empty());
    assert_eq!(Personal::from_bytes(&back.to_bytes()).unwrap(), back);
}
