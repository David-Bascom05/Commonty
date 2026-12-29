use super::*;

fn entry(from: &str, address: &str, subject: &str) -> Entry {
    serde_json::from_value(serde_json::json!({ "id": "1", "received": 1, "from": from, "from_address": address, "to": "shopping.ab2c", "subject": subject, "date": "", "size": 1,
        "checks": commonty_mail::summary::Checks { dmarc: "pass".into(), ..Default::default() }, "member": address.is_empty(), "attachments": 1 })).unwrap()
}

fn takes(rule: MailRule, e: &Entry) -> bool {
    ready(rule, "commonty.org").left(e) == Some(0)
}

#[test]
fn a_filter_takes_all_it_asks_for_and_no_name_within_another() {
    let e = entry("The Shop", "news@shop.example", "Your order 12");
    let from = |f: &str| MailRule { from: Some(f.into()), ..Default::default() };
    for f in ["news@shop.example", "@shop.example", "the shop", "SHOP"] {
        assert!(takes(from(f), &e), "{f}");
    }
    for f in ["ews@shop.example", "news@shop", "@shop.ex", "sho", "bob"] {
        assert!(!takes(from(f), &e), "{f}");
    }
    assert!(takes(from("bob"), &entry("bob", "", "x")) && !takes(from("bob"), &entry("bobby", "", "x")));
    let all = MailRule { from: Some("@shop.example".into()), to: Some("shopping.ab2c@commonty.org".into()), subject: Some("order \"12\"".into()), file: true, ..Default::default() };
    assert!(!takes(all.clone(), &e), "quotes are read as spaces: a phrase that is not there");
    assert!(takes(MailRule { subject: Some("Your Order".into()), ..all.clone() }, &e));
    assert!(!takes(MailRule { subject: Some("order".into()), to: Some("other".into()), ..all }, &e));
    // the text decides what the list does not say
    assert_eq!(ready(MailRule { words: Some("order receipt".into()), ..Default::default() }, "commonty.org").left(&e).map(u32::count_ones), Some(1));
    let mut sent = e.clone();
    sent.sent = true;
    assert!(!takes(from("SHOP"), &sent));
}

// the list has a member without an address: the whole one means them, and nobody
// outside who has the same name
#[test]
fn a_members_whole_address_is_that_member_alone() {
    let from = |f: &str| MailRule { from: Some(f.into()), ..Default::default() };
    let bob = entry("bob", "", "x");
    for f in ["bob@commonty.org", " Bob@Commonty.org ", "@commonty.org"] {
        assert!(takes(from(f), &bob), "{f}");
    }
    for f in ["bob@example.org", "bobby@commonty.org", "ob@commonty.org", "bob@notcommonty.org", "commonty.org"] {
        assert!(!takes(from(f), &bob), "{f}");
    }
    assert!(!takes(from("bob@commonty.org"), &entry("bob", "bob@example.org", "x")));
    assert!(!takes(from("@commonty.org"), &entry("bob", "bob@example.org", "x")));
}

#[test]
fn what_is_done_is_done_once_and_no_forged_sender_leaves_spam() {
    let there: Folders = serde_json::from_value(serde_json::json!({ "folders": { "Work": "Work", "Old": "Work", "Home": "Home" } })).unwrap();
    let rule = |id: &str, r: MailRule| (id.to_string(), MailRule { from: Some("shop".into()), ..r });
    let rules = Rules { rules: [
        rule("1", MailRule { folder: Some("Old".into()), read: true, ..Default::default() }),
        rule("2", MailRule { folder: Some("Home".into()), label: Some("buys".into()), not_spam: true, ..Default::default() }),
        rule("3", MailRule { from: None, words: Some("receipt".into()), label: Some("paid".into()), ..Default::default() }),
    ].into() };
    let now = Now { rules: rules.rules.values().cloned().map(|r| ready(r, "commonty.org")).collect(), folders: Arc::new(there) };
    let mut e = entry("Shop", "a@shop.example", "Hello");
    (e.spam, e.labels) = (Some(true), vec!["filtered".into()]);
    let mut forged = e.clone();
    forged.checks.dmarc = "fail".into();
    now.act(&mut e, b"Subject: Hello\r\n\r\nno words\r\n");
    assert_eq!((e.labels.iter().map(String::as_str).collect::<Vec<_>>(), e.read, e.spam), (vec![" archived", "Work", "buys"], true, None));
    now.act(&mut forged, b"Subject: Hello\r\n\r\nyour RECEIPT\r\n");
    assert_eq!(forged.spam, Some(true));
    assert!(forged.labels.contains(&"paid".to_string()));
}

#[test]
fn filters_changed_on_two_devices_are_joined() {
    let r = |f: &str| MailRule { from: Some(f.into()), read: true, ..Default::default() };
    let of = |all: &[(&str, &str)]| Rules { rules: all.iter().map(|(id, f)| (id.to_string(), r(f))).collect() };
    let (base, a, b) = (of(&[("1", "x"), ("2", "y")]), of(&[("1", "z"), ("2", "y"), ("3", "c")]), of(&[("1", "x")]));
    assert_eq!(Rules::merge(Some(&base), &a, &b), of(&[("1", "z"), ("3", "c")]));
    assert_eq!(Rules::merge(Some(&base), &a, &b), Rules::merge(Some(&base), &b, &a));
    assert_eq!(Rules::merge(Some(&base), &a, &of(&[])), of(&[("1", "z"), ("3", "c")]), "changed here, deleted there: it stays");
}
