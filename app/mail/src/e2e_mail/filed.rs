// The person's own folders on whole devices (folders.rs): mail in one place
// at a time, each change taken back whole, and two devices that agree.
use super::several::second;
use super::*;
use crate::lists::tests::take;
use commonty_app_core::commands::MailMove;

fn at(d: &Device, f: MailFilter) -> Vec<String> {
    let l = d.mail(&Mail::List { filter: f }).unwrap();
    let mut all: Vec<String> = l["entries"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().into()).collect();
    all.sort();
    all
}

fn inbox(d: &Device) -> Vec<String> {
    at(d, MailFilter::default())
}

fn archive(d: &Device) -> Vec<String> {
    at(d, MailFilter { archived: true, ..MailFilter::default() })
}

fn folder(d: &Device, name: &str) -> Vec<String> {
    at(d, MailFilter { folder: Some(name.into()), ..MailFilter::default() })
}

fn names(d: &Device) -> Vec<(String, u64)> {
    let l = d.mail(&Mail::List { filter: MailFilter::default() }).unwrap();
    l["folders"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap().into(), f["unread"].as_u64().unwrap())).collect()
}

fn put(d: &Device, ids: &[&str], to: &str) -> Vec<MailMove> {
    let moves = vec![MailMove { ids: ids.iter().map(|i| i.to_string()).collect(), to: to.into() }];
    serde_json::from_value(d.mail(&Mail::Move { moves }).unwrap()["was"].clone()).unwrap()
}

fn make(d: &Device, name: &str, within: Option<&str>) -> Result<String, String> {
    d.mail(&Mail::FolderMake { name: name.into(), within: within.map(Into::into) }).map(|v| v["folder"].as_str().unwrap().into())
}

fn taken(d: &Device, n: std::ops::RangeInclusive<u32>) -> Vec<String> {
    let mut ids: Vec<String> = d.with_client_mut(|c| Ok(n.map(|n| take(c, n).id).collect())).unwrap();
    ids.sort();
    ids
}

#[test]
fn mail_is_in_one_folder_and_comes_back_when_that_is_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = &w.member("ann");
    let ids = taken(d, 1..=4);
    let [a, b, c, e] = [&ids[0], &ids[1], &ids[2], &ids[3]].map(String::as_str);
    assert_eq!(make(d, " Work ", None).unwrap(), "Work");
    assert_eq!(make(d, "Clients", Some("Work")).unwrap(), "Work/Clients");
    for (name, within, why) in [("work", None, "already"), ("a/b", None, "without /"), ("", None, "1 to 40"), ("Inbox", None, "there already"), ("x", Some("None"), "no such")] {
        assert!(make(d, name, within).unwrap_err().contains(why), "{name}");
    }
    let was = put(d, &[a, b], "Work");
    assert_eq!((inbox(d), folder(d, "Work"), archive(d)), (vec![c.into(), e.into()], vec![a.into(), b.into()], vec![]));
    assert_eq!(names(d), [("Work".into(), 2), ("Work/Clients".into(), 0)]);
    // searched: everywhere, or in that folder alone
    let found = |folder: Option<&str>| at(d, MailFilter { folder: folder.map(Into::into), text: Some("is:unread".into()), ..MailFilter::default() }).len();
    assert_eq!((found(None), found(Some("Work")), found(Some("Work/Clients"))), (4, 2, 0));
    // from there into another: in that one alone. Each change is taken back whole
    let then = put(d, &[a, c, e], "Work/Clients");
    assert_eq!((folder(d, "Work"), folder(d, "Work/Clients").len()), (vec![b.into()], 3));
    d.mail(&Mail::Move { moves: then }).unwrap();
    assert_eq!((folder(d, "Work").len(), folder(d, "Work/Clients").len(), inbox(d).len()), (2, 0, 2));
    d.mail(&Mail::Move { moves: was }).unwrap();
    assert_eq!(inbox(d).len(), 4);
    // the archive has what is in no folder; a folder's name is no label
    put(d, &[a], "Work");
    put(d, &[a, b], " archived");
    assert_eq!((archive(d).len(), folder(d, "Work").len()), (2, 0));
    assert!(d.mail(&Mail::Label { ids: vec![c.into()], label: "Work".into(), on: true }).unwrap_err().contains("is a folder"));
    d.mail(&Mail::Label { ids: vec![c.into()], label: "todo".into(), on: true }).unwrap();
    assert!(make(d, "Todo", None).unwrap_err().contains("a label"));
    // in the Trash and back: where it was
    put(d, &[c], "Work/Clients");
    let marks = |on| d.mail(&Mail::MarkAll { ids: vec![c.into()], read: None, spam: None, archived: None, trashed: Some(on) }).unwrap();
    marks(true);
    assert_eq!((folder(d, "Work/Clients").len(), put(d, &[c], "").len()), (0, 0));
    marks(false);
    assert_eq!(folder(d, "Work/Clients"), [c]);
    // renamed: the folders in it and their mail come along
    let l = d.mail(&Mail::FolderRename { folder: "Work".into(), name: "Job".into() }).unwrap();
    assert_eq!((l["folder"].as_str(), folder(d, "Job/Clients")), (Some("Job"), vec![c.to_string()]));
    assert_eq!(names(d).iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), ["Job", "Job/Clients"]);
    // deleted: the mail is in the inbox, with its other label, and can go back
    let gone = d.mail(&Mail::FolderRemove { folder: "Job".into() }).unwrap();
    assert_eq!((gone["folders"].clone(), names(d).len(), inbox(d)), (json!(["Job", "Job/Clients"]), 0, vec![c.to_string(), e.into()]));
    assert_eq!(gone["was"], json!([{ "ids": [c], "to": "Job/Clients" }]));
    make(d, "Job", None).unwrap();
    make(d, "Clients", Some("Job")).unwrap();
    d.mail(&Mail::Move { moves: serde_json::from_value(gone["was"].clone()).unwrap() }).unwrap();
    assert_eq!(folder(d, "Job/Clients"), [c]);
    assert_eq!(at(d, MailFilter { label: Some("todo".into()), ..MailFilter::default() }), [c]);
    // the name of one deleted can be a label again, and that mail stays where it is
    d.mail(&Mail::FolderRemove { folder: "Job".into() }).unwrap();
    d.mail(&Mail::Label { ids: vec![a.into()], label: "Job".into(), on: true }).unwrap();
    d.mail(&Mail::TakeIn).unwrap();
    assert!(archive(d).contains(&a.to_string()));
}

// one device files mail in a folder the other renames, and in one it deletes
#[test]
fn two_devices_agree_on_folders_changed_apart() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let ids = taken(ann, 1..=3);
    let [a, b, c] = [&ids[0], &ids[1], &ids[2]].map(String::as_str);
    make(ann, "Work", None).unwrap();
    make(ann, "Trips", None).unwrap();
    put(ann, &[c], "Work");
    let desk = &second(&w, ann);
    list(desk, MailFilter::default());
    put(desk, &[a], "Work");
    put(desk, &[b], "Trips");
    ann.mail(&Mail::FolderRename { folder: "Work".into(), name: "Job".into() }).unwrap();
    ann.mail(&Mail::FolderRemove { folder: "Trips".into() }).unwrap();
    for _ in 0..3 {
        for d in [ann, desk] {
            d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            w.sync(d);
            d.mail(&Mail::TakeIn).unwrap();
        }
    }
    for d in [ann, desk] {
        assert_eq!((folder(d, "Job"), inbox(d), archive(d)), (vec![a.to_string(), c.into()], vec![b.to_string()], vec![]));
        assert_eq!(names(d), [("Job".into(), 2)]);
    }
}
