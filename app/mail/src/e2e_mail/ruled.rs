// Filters on whole devices (rules.rs): done with a message once, as it comes
// in, whichever device takes it in, and what the person does then stands.
use super::several::second;
use super::*;
use commonty_app_core::commands::MailRule;

fn at(d: &Device, f: MailFilter) -> Vec<String> {
    let l = d.mail(&Mail::List { filter: f }).unwrap();
    let mut all: Vec<String> = l["entries"].as_array().unwrap().iter().map(|e| e["subject"].as_str().unwrap().into()).collect();
    all.sort();
    all
}

fn folder(d: &Device, name: &str) -> Vec<String> {
    at(d, MailFilter { folder: Some(name.into()), ..MailFilter::default() })
}

#[test]
fn a_filter_is_done_once_with_mail_as_it_comes_in() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = &w.member("ann");
    let (bob, _) = &w.member("bob");
    let desk = &second(&w, ann);
    pump(&w.svc, &w.mail, now());
    let send = |subject: &str, body: &str| {
        bob.mail(&Mail::Send { to: "ann".into(), cc: String::new(), bcc: String::new(), subject: subject.into(), body: body.into(), confirm: Default::default(), files: vec![], draft: None }).unwrap();
        assert_eq!(ann.test_box_fetch(ann_box), 1);
    };
    let agree = || {
        for _ in 0..3 {
            for d in [ann, desk] {
                d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
                w.sync(d);
                d.mail(&Mail::TakeIn).unwrap();
            }
        }
    };
    send("before", "about the garden");
    ann.mail(&Mail::TakeIn).unwrap();
    ann.mail(&Mail::FolderMake { name: "Garden".into(), within: None }).unwrap();
    let rule = MailRule { from: Some("bob".into()), words: Some("garden".into()), folder: Some("Garden".into()), label: Some("green".into()), read: true, ..MailRule::default() };
    for (r, why) in [(MailRule { words: None, from: Some(" ".into()), ..rule.clone() }, "Which mail"), (MailRule { from: rule.from.clone(), ..MailRule::default() }, "What is done"), (MailRule { folder: Some("None".into()), ..rule.clone() }, "no such folder"), (MailRule { label: Some("Garden".into()), ..rule.clone() }, "is a folder")] {
        assert!(ann.mail(&Mail::RuleSave { id: None, rule: r }).unwrap_err().contains(why), "{why}");
    }
    let id = ann.mail(&Mail::RuleSave { id: None, rule: rule.clone() }).unwrap()["id"].as_str().unwrap().to_string();
    // what is here already is looked at, and left alone until it is asked for
    let look = ann.mail(&Mail::RuleLook { rule: rule.clone() }).unwrap();
    assert_eq!((look["count"].as_u64(), look["entries"][0]["subject"].as_str()), (Some(1), Some("before")));
    assert_eq!(folder(ann, "Garden").len(), 0);
    send("beds", "for the Garden");
    send("lunch", "at noon");
    ann.mail(&Mail::TakeIn).unwrap();
    assert_eq!((folder(ann, "Garden"), at(ann, MailFilter::default())), (vec!["beds".to_string()], vec!["before".to_string(), "lunch".into()]));
    let l = list(ann, MailFilter { folder: Some("Garden".into()), ..MailFilter::default() });
    let e = &l["entries"][0];
    assert_eq!((e["read"].as_bool(), e["labels"].as_array().unwrap().contains(&json!("green"))), (Some(true), true));
    // put back by the person: it stays there
    let ids = vec![e["id"].as_str().unwrap().to_string()];
    ann.mail(&Mail::Move { moves: vec![commonty_app_core::commands::MailMove { ids, to: String::new() }] }).unwrap();
    agree();
    for d in [ann, desk] {
        assert_eq!((folder(d, "Garden").len(), at(d, MailFilter::default()).len()), (0, 3));
    }
    // the other device does the same, with the folder's new name
    ann.mail(&Mail::FolderRename { folder: "Garden".into(), name: "Yard".into() }).unwrap();
    agree();
    assert_eq!(desk.mail(&Mail::Rules).unwrap()[0]["folder"], "Yard");
    send("hedge", "the garden again");
    desk.mail(&Mail::TakeIn).unwrap();
    assert_eq!(folder(desk, "Yard"), ["hedge"]);
    agree();
    assert_eq!(folder(ann, "Yard"), ["hedge"]);
    // asked for: the mail here too. The one the other device took in is not
    // here, and is not fetched to be looked through
    let rule = MailRule { folder: Some("Yard".into()), ..rule };
    let look = ann.mail(&Mail::RuleLook { rule: rule.clone() }).unwrap();
    assert_eq!((look["count"].as_u64(), look["unsure"].as_u64()), (Some(2), Some(1)));
    // and taken back: each is where it was and as it was, but for what the
    // person did with one since
    let marks = |d: &Device| {
        let all = |f| list(d, f)["entries"].as_array().unwrap().iter().map(|e| (e["id"].to_string(), e["labels"].clone(), e["read"].clone())).collect::<Vec<_>>();
        (all(MailFilter::default()), all(MailFilter { folder: Some("Yard".into()), ..MailFilter::default() }))
    };
    let before = marks(ann);
    let ran = ann.mail(&Mail::RuleRun { rule: rule.clone() }).unwrap();
    assert_eq!((ran["count"].as_u64(), folder(ann, "Yard").len()), (Some(2), 3));
    let undo = |r: &Value| ann.mail(&Mail::RuleUndo { run: r["run"].as_u64().unwrap() });
    assert_eq!(undo(&ran).unwrap()["count"], 2);
    assert_eq!(marks(ann), before);
    let again = ann.mail(&Mail::RuleRun { rule }).unwrap();
    assert!(undo(&ran).is_err(), "an earlier run takes back a later one");
    let moved = list(ann, MailFilter { folder: Some("Yard".into()), ..MailFilter::default() })["entries"].as_array().unwrap().iter().find(|e| e["subject"] == "beds").unwrap()["id"].as_str().unwrap().to_string();
    ann.mail(&Mail::MarkAll { ids: vec![moved.clone()], read: None, spam: None, archived: None, trashed: Some(true) }).unwrap();
    undo(&again).unwrap();
    assert!(list(ann, MailFilter { trash: true, ..MailFilter::default() })["entries"].as_array().unwrap().iter().any(|e| e["id"] == moved.as_str()), "what was deleted since comes back");
    ann.mail(&Mail::MarkAll { ids: vec![moved], read: None, spam: None, archived: None, trashed: Some(false) }).unwrap();
    assert_eq!(folder(ann, "Yard").len(), 2);
    ann.mail(&Mail::RuleRemove { id }).unwrap();
    send("fence", "garden");
    ann.mail(&Mail::TakeIn).unwrap();
    assert_eq!(at(ann, MailFilter::default()), ["before", "fence", "lunch"]);
}
