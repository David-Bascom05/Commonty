//! Mail to people outside Commonty (docs/design/email.md, Sending to outside
//! addresses), through the mail service to a relay of ours: each has it once,
//! none learns of a Bcc, and what comes of it stands at the mail in Sent.
use super::sending::{lossy, AFTER_ONE, LOSE_ANSWER};
use super::several::{go, keep, receive, text};
use super::*;
use std::sync::atomic::Ordering;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).build().into()
}

// what the relay took: whom each went to, and its words. By name: two that wait
// together leave in either order
fn taken(mail: &str) -> Vec<(String, String)> {
    let mut a = agent().post(&format!("{mail}/test/relay")).send_empty().unwrap();
    let v: Value = serde_json::from_str(&a.body_mut().read_to_string().unwrap()).unwrap();
    let mut all: Vec<_> = v.as_array().unwrap().iter().map(|g| (g["to"][0].as_str().unwrap().to_string(), g["data"].as_str().unwrap().to_string())).collect();
    all.sort();
    all
}

fn line<'a>(data: &'a str, name: &str) -> &'a str {
    data.lines().find_map(|l| l.strip_prefix(name)).unwrap_or_default().trim()
}

#[test]
fn people_outside_each_have_a_mail_once_and_sent_says_what_came_of_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let real = w.mail.clone();
    let (proxy, lose) = lossy(real.clone());
    w.mail = proxy;
    let ann = &w.member("ann");
    w.mail = real.clone();
    let bob = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    let of = || ann.0.mail(&Mail::Outside).unwrap();
    assert_eq!((of()["on"].clone(), of()["known"].clone(), of()["mails"].clone()), (json!(true), json!(false), json!([])));

    // refused before anything goes
    for (to, why) in [("dan@example", "is not an address"), ("a@x.org b@x.org c@x.org d@x.org e@x.org f@x.org", "at most 5 people outside")] {
        let t = text(to, "", "", "hello");
        let e = go(&ann.0, &t, keep(&ann.0, &t)).unwrap_err();
        assert!(e.contains(why), "{e}");
    }

    // a member and three outside; the answer about the first of them is lost
    let t = text("bob, Dan@Example.net", "eve@example.org", "zoe@example.com", "caf\u{e9} at ten?\n.\nyes");
    lose.store(AFTER_ONE + LOSE_ANSWER, Ordering::SeqCst);
    assert_eq!(go(&ann.0, &t, keep(&ann.0, &t)).unwrap()["waits"], true);
    assert_eq!(ann.0.mail(&Mail::SendWaiting { but: vec![] }).unwrap()["sent"], 1);
    let got = taken(&real);
    assert_eq!(got.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["dan@example.net", "eve@example.org", "zoe@example.com"]);
    for (_, data) in &got {
        assert!(!data.contains("zoe@") && !data.to_lowercase().contains("bcc:"), "{data}");
        assert!(line(data, "From:").contains("ann@commonty.org") && line(data, "Cc:").contains("eve@example.org"));
        assert!(data.contains("dan@example.net") && data.contains("bob@commonty.org"));
        assert!(line(data, "Message-ID:").ends_with("@commonty.org>") && !data.contains("X-Commonty"));
    }
    receive(bob);
    let l = list(&bob.0, MailFilter::default());
    let m = bob.0.mail(&Mail::Open { id: l["entries"][0]["id"].as_str().unwrap().into(), quietly: true }).unwrap();
    assert_eq!((m["people"]["to"].clone(), m["people"]["cc"].clone(), m["people"]["bcc"].clone()), (json!(["bob", "dan@example.net"]), json!(["eve@example.org"]), json!([])));

    // Sent has one copy, and says how each stands
    let sent = list(&ann.0, MailFilter { sent: true, ..MailFilter::default() });
    assert_eq!(sent["entries"].as_array().unwrap().len(), 1);
    let id = &sent["entries"][0]["id"];
    let v = of();
    assert_eq!(v["known"], true);
    let how = |v: &Value| v["mails"].as_array().unwrap().iter().map(|m| (m["entry"] == *id, m["to"].as_str().unwrap().to_string(), m["state"].as_str().unwrap().to_string(), m["why"].clone())).collect::<Vec<_>>();
    assert_eq!(how(&v), ["dan@example.net", "eve@example.org", "zoe@example.com"].map(|to| (true, to.to_string(), "sent".to_string(), Value::Null)));
    let mid = line(&got[0].1, "Message-ID:");
    let report = json!({ "event": "bounce", "bounce": "hard", "message-id": mid, "rcpt": "dan@example.net", "context": "550 no such user" });
    let r = agent().post(&format!("{real}/outside/events")).header("authorization", &format!("Bearer {HOOK}")).send(report.to_string().as_bytes()).unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(how(&of())[0], (true, "dan@example.net".into(), "bounced".into(), json!("550 no such user")));

    // eve answers: Reply goes to her, Reply all to the others too, and what is
    // written back names hers, so that her mail program joins them
    let answer = format!("From: Eve <eve@example.org>\r\nTo: ann@commonty.org, bob@commonty.org\r\nMessage-ID: <e1@example.org>\r\nIn-Reply-To: {mid}\r\nReferences: {mid}\r\nSubject: Re: Garden\r\n\r\nGood\r\n");
    let r = agent().post(&format!("{real}/test/email")).header("x-from", "eve@example.org").header("x-to", "ann@commonty.org").send(answer.as_bytes()).unwrap();
    assert_eq!(r.status().as_u16(), 200);
    receive(ann);
    let hers = list(&ann.0, MailFilter::default())["entries"][0]["id"].as_str().unwrap().to_string();
    let m = ann.0.mail(&Mail::Open { id: hers.clone(), quietly: false }).unwrap();
    assert_eq!((m["answer"]["to"].clone(), m["answerAll"]["to"].clone()), (json!(["eve@example.org"]), json!(["eve@example.org", "bob"])));
    let mut t = text("eve@example.org", "", "", "At ten");
    (t.subject, t.answers) = ("Re: Garden".into(), Some(hers));
    let own = "cd".repeat(16);
    let saved = ann.0.mail(&Mail::DraftSave { id: own.clone(), text: t.clone(), on: None, now: true }).unwrap();
    assert_eq!(ann.0.mail(&Mail::DraftOpen { id: own.clone() }).unwrap()["answers"], json!(t.answers));
    assert_eq!(go(&ann.0, &t, DraftRef { id: own, stamp: saved["stamp"].as_str().unwrap().into() }).unwrap()["ok"], true);
    let last = taken(&real).into_iter().find(|g| g.1.contains("At ten")).unwrap();
    assert_eq!((last.0.as_str(), line(&last.1, "In-Reply-To:")), ("eve@example.org", "<e1@example.org>"));
    assert!(last.1.contains(mid));
}
