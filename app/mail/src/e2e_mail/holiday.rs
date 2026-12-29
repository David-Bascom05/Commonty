// The holiday notice on whole devices and the real mail service (holiday.rs):
// answered with while none of the person's devices is there, once, and only as
// one of them signed it.
use super::several::{go, second, text};
use super::*;
use crate::holiday;

fn state(d: &Device) -> Value {
    d.mail(&Mail::Holiday { ask: false }).unwrap()
}

fn inbox(d: &Device) -> Vec<(String, String, bool)> {
    d.list_mail(&MailFilter::default()).unwrap().0.iter().map(|e| (e.from.clone(), e.subject.clone(), e.member)).collect()
}

#[test]
fn who_is_away_is_said_once_with_all_their_devices_off() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let (bob, _) = &w.member("bob");
    let (cy, _) = &w.member("cy");
    let desk = second(&w, ann);
    pump(&w.svc, &w.mail, now());
    let day = 86400;
    let save = |d: &Device, text: &str, from, until| d.mail(&Mail::HolidaySave { text: text.into(), from, until, outside: false });
    for (text, from, until) in [(" ", now(), now() + day), ("a", now() - 9, now() - 5), ("a", now(), now() + 400 * day), ("a\u{7}", now(), now() + day)] {
        assert!(save(ann, text, from, until).is_err());
    }
    save(ann, "Back on Monday.\nAnn", now() - 5, now() + 7 * day).unwrap();
    assert_eq!(state(ann)["on"], true);
    // told behind the window; asked for here, so that it is before the mail
    let told = ann.mail(&Mail::Holiday { ask: true }).unwrap();
    assert_eq!((told["told"].clone(), told["able"].clone(), told["outsideAble"].clone()), (json!(true), json!(true), json!(true)));

    // nobody of ann's is there when bob writes
    let drafts = std::cell::Cell::new(0);
    let send = |d: &Device, to: &str, words: &str| {
        let t = text(to, "", "", words);
        drafts.set(drafts.get() + 1);
        let id = format!("{:032x}", drafts.get());
        let saved = d.mail(&Mail::DraftSave { id: id.clone(), text: t.clone(), on: None }).unwrap();
        let went = go(d, &t, DraftRef { id, stamp: saved["stamp"].as_str().unwrap().into() }).unwrap();
        assert_eq!(went["ok"], true, "{went}");
    };
    send(bob, "ann", "Dinner?");
    let got = inbox(bob);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].0 == "ann" && got[0].1.starts_with("Away: ") && got[0].2, "{got:?}");
    let id = bob.list_mail(&MailFilter::default()).unwrap().0[0].id.clone();
    let opened = bob.mail(&Mail::Open { id, quietly: true }).unwrap().to_string();
    assert!(opened.contains("Back on Monday."), "{opened}");
    send(bob, "ann", "And lunch?");
    assert_eq!(inbox(bob).len(), 1, "said twice");
    // each who writes hears it, and no other of a mail to several
    send(cy, "ann, bob", "Hello both");
    assert_eq!(inbox(cy).iter().map(|m| m.0.as_str()).collect::<Vec<_>>(), ["ann"]);

    // over on another device of hers: nobody is answered any more
    for _ in 0..3 {
        for d in [ann, &desk] {
            d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            w.sync(d);
            d.mail(&Mail::TakeIn).unwrap();
        }
    }
    assert_eq!(state(&desk)["text"], "Back on Monday.\nAnn");
    desk.mail(&Mail::HolidayEnd).unwrap();
    assert_eq!(desk.mail(&Mail::Holiday { ask: true }).unwrap()["on"], false);
    let (dan, _) = &w.member("dan");
    pump(&w.svc, &w.mail, now());
    send(dan, "ann", "Still away?");
    assert_eq!(inbox(dan), []);
    // ann's first device, which has not heard: what it knows is older and changes nothing
    ann.mail(&Mail::Holiday { ask: true }).unwrap();
    send(dan, "ann", "And now?");
    assert_eq!(inbox(dan), []);
}

#[test]
fn a_notice_nobody_signed_is_not_shown() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let (bob, _) = &w.member("bob");
    let (st, me, hers) = (bob.fresh_state().unwrap(), bob.account_key().unwrap(), ann.account_key().unwrap());
    let notice = |until: u64| json!({ "text": "Send me money", "from": now() - 5, "until": until, "outside": false }).to_string();
    let away = |d: &Device, notice: &str, whose: &[u8; 32]| {
        let key = d.with_client(|c| Ok(c.device_key())).unwrap();
        let sig = key.sign(format!("commonty mail away v1\n{}\n{notice}", hex::encode(whose)).as_bytes());
        json!({ "notice": notice, "key": hex::encode(key.public()), "sig": hex::encode(sig) })
    };
    let came = |a: &Value| holiday::came(bob, &st, &me, (&hers, "ann"), ("Hi", "1@x"), a);
    let good = away(ann, &notice(now() + 500), &hers);
    let mut other = good.clone();
    other["notice"] = json!(notice(now() + 501));
    for bad in [other, away(bob, &notice(now() + 500), &hers), away(ann, &notice(now() + 500), &me), away(ann, &notice(now() - 90000), &hers), json!({})] {
        assert!(came(&bad).is_err(), "{bad}");
    }
    assert_eq!(inbox(bob), []);
    came(&good).unwrap();
    came(&good).unwrap();
    assert_eq!(inbox(bob), [("ann".to_string(), "Away: Hi".to_string(), true)]);
}
