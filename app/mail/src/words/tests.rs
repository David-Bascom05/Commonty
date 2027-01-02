// The first words of messages: what is taken of one, their file across
// devices and beside an older app, and that a device fills them in from what
// it has and never asks a box
use super::*;
use crate::lists::tests::{devices, old_release, raw, sync, take};

fn mail(body: &str) -> Vec<u8> {
    format!("From: a@example.net\r\nSubject: s\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}").into_bytes()
}

fn known(c: &Client) -> BTreeMap<String, String> {
    merged::read::<Words>(c, WORDS).unwrap().value.unwrap_or_default().words
}

fn of(raw: &[u8]) -> String {
    of_text(&message::text_of(raw))
}

fn some(words: &[(&str, &str)]) -> Words {
    Words { words: words.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }
}

#[test]
fn the_beginning_without_quotes_and_what_nobody_sees() {
    assert_eq!(of(&mail("Hello  Ann,\r\n\r\n> you wrote\r\nsee you")), "Hello Ann, see you");
    assert_eq!(of(&mail("\u{200c}\u{34f} \u{ad}\u{feff}Your \u{202e}parcel\u{200b} left")), "Your parcel left");
    let html = b"Subject: s\r\nContent-Type: text/html\r\n\r\n<style>p{color:red}</style><p>Your <b>order</b></p><script>x()</script>";
    assert_eq!(of(html), "Your order");
    let long = of(&mail(&"\u{436}".repeat(500)));
    assert_eq!((long.chars().count(), long.len()), (100, 200));
    assert_eq!(of(b"Subject: s\r\nContent-Type: image/png\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0KGgo="), "");
}

#[test]
fn both_sides_are_kept_and_what_one_let_go_stays_gone() {
    let base = some(&[("1", "one"), ("2", "two")]);
    let (a, b) = (some(&[("1", "one"), ("3", "three")]), some(&[("1", "one"), ("2", "two"), ("4", "four")]));
    let both = some(&[("1", "one"), ("3", "three"), ("4", "four")]);
    assert_eq!(Words::merge(Some(&base), &a, &b), both);
    assert_eq!(Words::merge(Some(&base), &b, &a), both);
    // not known what they were made from: nothing is taken for deleted
    assert_eq!(Words::merge(None, &a, &b).words.len(), 4);
}

#[test]
fn an_older_app_that_writes_the_list_leaves_the_words() {
    let (_dir, mut d) = devices(2);
    let one = take(&mut d[0], 1);
    add(&mut d[0], [(one.id.clone(), of(&raw(1)))].into());
    sync(&mut d);
    old_release(&mut d[1], |i| i.entries[0].read = true);
    sync(&mut d);
    for c in &d {
        assert_eq!(known(c), [(one.id.clone(), "body 1".to_string())].into());
        assert!(lists::read_index(c).unwrap().0.entries[0].read);
    }
}

#[test]
fn a_message_that_is_not_here_is_not_fetched_for_its_words() {
    let (_dir, mut d) = devices(2);
    let one = take(&mut d[0], 1);
    assert_eq!(text_here(&d[0], &one).as_deref().map(str::trim), Some("body 1"));
    sync(&mut d);
    assert_eq!(text_here(&d[1], &one), None);
    assert!(!d[1].is_here(&message_file(&one)), "it was fetched");
    assert!(d[1].get(&message_file(&one)).is_ok(), "it could have been");
    // nor taken from a message that is not the one that came in
    let other = Entry { hash: "0".repeat(64), ..one };
    d[0].put(&message_file(&other), b"Subject: x\r\n\r\nanother").unwrap();
    assert_eq!(text_here(&d[0], &other), None);
}
