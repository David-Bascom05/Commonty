// Mail put off until a time (later.rs) on whole devices: out of the inbox and
// its count, back by the clock where it came back, and the same on both.
use super::several::second;
use super::*;
use crate::lists::tests::take;
use crate::records;
use commonty_app_core::commands::MailSnooze;

fn ids(d: &Device, filter: MailFilter) -> Vec<String> {
    let l = d.mail(&Mail::List { filter }).unwrap();
    l["entries"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().into()).collect()
}

fn inbox(d: &Device) -> Vec<String> {
    ids(d, MailFilter::default())
}

fn asleep(d: &Device) -> Vec<String> {
    ids(d, MailFilter { snoozed: true, ..MailFilter::default() })
}

fn snooze(d: &Device, ids: &[&String], until: Option<u64>) -> Result<Value, String> {
    d.mail(&Mail::Snooze { emails: vec![MailSnooze { ids: ids.iter().map(|s| s.to_string()).collect(), until }] })
}

#[test]
fn mail_put_off_comes_back_by_the_clock_on_every_device() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let id: Vec<String> = (1..=4).map(|n| ann.with_client_mut(|c| Ok(take(c, n).id)).unwrap()).collect();
    let now = records::now();
    let whole = inbox(ann);
    assert_eq!(whole.len(), 4);
    let (oldest, next) = (whole[3].clone(), whole[2].clone());

    let was = snooze(ann, &[&oldest], Some(now + 9000)).unwrap()["was"].clone();
    snooze(ann, &[&next], Some(now + 5000)).unwrap();
    assert_eq!((inbox(ann), asleep(ann)), (whole[..2].to_vec(), vec![next.clone(), oldest.clone()]), "the soonest first");
    let l = ann.mail(&Mail::List { filter: MailFilter::default() }).unwrap();
    assert_eq!((l["unread"].as_u64(), l["wakes"].as_u64()), (Some(2), Some(now + 5000)));
    // Undo, as the answer says how it was
    ann.mail(&Mail::Snooze { emails: serde_json::from_value(was).unwrap() }).unwrap();
    assert_eq!(inbox(ann), [&whole[..2], std::slice::from_ref(&oldest)].concat());
    // archived meanwhile, it is in the Archive and nowhere else
    let archive = |on| ann.mail(&Mail::MarkAll { ids: vec![next.clone()], read: None, spam: None, archived: Some(on), trashed: None }).unwrap();
    archive(true);
    assert_eq!((asleep(ann).len(), ids(ann, MailFilter { archived: true, ..MailFilter::default() })), (0, vec![next.clone()]));
    assert!(snooze(ann, &[&next], Some(now + 5000)).is_err() && snooze(ann, &[&oldest], Some(u64::MAX)).is_err());
    archive(false);
    assert_eq!(asleep(ann), std::slice::from_ref(&next));

    let desk = &second(&w, ann);
    let both = || {
        for _ in 0..3 {
            for d in [ann, desk] {
                d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
                w.sync(d);
                d.mail(&Mail::TakeIn).unwrap();
            }
        }
    };
    both();
    assert_eq!(asleep(desk), std::slice::from_ref(&next));
    // apart: another message on each, and one message on both, the later choice
    let soon = records::now() + 4;
    snooze(ann, &[&whole[0]], Some(now + 7000)).unwrap();
    snooze(ann, &[&next], Some(now + 6000)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    snooze(desk, &[&oldest], Some(soon)).unwrap();
    snooze(desk, &[&next], None).unwrap();
    both();
    for d in [ann, desk] {
        assert_eq!(asleep(d), if records::now() < soon { vec![oldest.clone(), whole[0].clone()] } else { vec![whole[0].clone()] });
    }
    // its time: back at the top, on both, with nothing written for it; and a
    // page goes on after it
    while records::now() < soon {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    for d in [ann, desk] {
        assert_eq!(inbox(d), [oldest.clone(), whole[1].clone(), next.clone()]);
        let page = |after| d.mail(&Mail::List { filter: MailFilter { limit: Some(1), after, ..MailFilter::default() } }).unwrap();
        let first = page(None);
        assert_eq!(first["entries"][0]["back"], json!(soon));
        assert_eq!(page(first["next"].as_str().map(Into::into))["entries"][0]["id"], json!(whole[1]));
        assert_eq!(asleep(d), [whole[0].clone()]);
    }
    assert_eq!(id.len(), 4);
}
