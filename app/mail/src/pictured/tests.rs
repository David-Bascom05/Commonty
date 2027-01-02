use super::*;
use crate::lists::tests::{take, take_raw};
use base64::Engine;
use commonty_app_core::commands::Mail as Act;
use commonty_app_core::lock::Why;
use commonty_app_device::find::{find, Asked, Chip, Found};
use commonty_app_device::testing::{again, alone, PIN};
use crate::mail::MailExt;

const ENGINE: &str = "pictured::tests::the_engine";
/// Not a test by itself: the engine's process of the others
#[test]
fn the_engine() {
    looks::testing::engine();
}

fn opened(dir: &std::path::Path) -> Device {
    crate::register();
    let at = alone(dir).dir.clone();
    std::fs::write(at.join(commonty_app_device::signin::BOUND), json!({ "username": "ann", "account": "07".repeat(32) }).to_string()).unwrap();
    looks::testing::made_up(&at, ENGINE);
    let d = again(dir);
    d.unlock(Some(PIN)).unwrap();
    d
}

fn jpeg(c: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95).encode_image(&image::RgbImage::from_pixel(160, 120, image::Rgb(c))).unwrap();
    out
}
fn with_files(n: u32, files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut m = format!("From: bea{n}@example.org\r\nTo: ann@commonty.org\r\nSubject: Number {n}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nhello\r\n");
    for (name, bytes) in files {
        m += &format!("--b\r\nContent-Type: application/octet-stream\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename=\"{name}\"\r\n\r\n{}\r\n", base64::engine::general_purpose::STANDARD.encode(bytes));
    }
    (m + "--b--\r\n").into_bytes()
}
fn search(d: &Device, words: &str, chips: Vec<Chip>) -> Found {
    find(d, Asked { app: "mail".into(), words: words.into(), chips, by: "t".into(), turn: 1, ..Asked::default() }).unwrap()
}
fn ids(d: &Device, words: &str) -> Vec<String> {
    search(d, words, vec![]).hits.into_iter().map(|h| h.id).collect()
}
fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
/// How many messages are known here by their pictures
fn known(d: &Device) -> usize {
    shelf::of::<Pictures>(d).map_or(0, |s| (0..s.parts()).flat_map(|p| s.ids_in(p).map(|i| message_of(i).to_string()).collect::<Vec<_>>()).collect::<HashSet<_>>().len())
}
const RED: [u8; 3] = [230, 20, 20];
const GREEN: [u8; 3] = [20, 220, 30];

/// The threats: spam or the Trash found, or looked at; what the pictures show left after the lock or the switch
#[test]
fn a_mail_is_found_by_a_picture_sent_with_it_and_never_spam_nor_the_trash() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    let (red, green) = (jpeg(RED), jpeg(GREEN));
    let all: Vec<Entry> = d.with_client_mut(|c| {
        Ok(vec![
            take_raw(c, 1, with_files(1, &[("notes.txt", b"x"), ("a.jpg", &green), ("b.JPG", &red)])),
            take_raw(c, 2, with_files(2, &[("red.jpg", &red)])),
            take_raw(c, 3, with_files(3, &[("broken.png", b"no picture")])),
            take_raw(c, 4, with_files(4, &[("list.txt", b"red")])),
            take(c, 5),
        ])
    }).unwrap();
    let trash = |id: &str, on: bool| drop(d.mail(&Act::MarkAll { ids: vec![id.into()], read: None, spam: None, archived: None, trashed: Some(on) }).unwrap());
    trash(&all[1].id, true);
    let look_now = || look(&d.this_sitting().unwrap());
    look_now();
    until("those with a file looked at", || known(&d) == 3);
    assert_eq!(ids(&d, "red"), [all[0].id.clone()]);
    assert_eq!(search(&d, "red", vec![]).hits[0].how, How::Looks);
    assert_eq!(ids(&d, "grün"), [all[0].id.clone()], "the second picture of the same message");
    assert!(ids(&d, "red from:bea1").is_empty(), "with a sign of Mail's it is no line for a picture");
    let from = |who: &str| search(&d, "red", vec![Chip { kind: "from".into(), value: who.into(), n: None }]).hits.len();
    assert_eq!((from("bea1@example.org"), from("bea2@example.org")), (1, 0));
    // out of the Trash it is found, in it again its numbers go
    trash(&all[1].id, false);
    look_now();
    until("both", || ids(&d, "red").len() == 2);
    d.mail(&Act::MarkAll { ids: vec![all[1].id.clone()], read: None, spam: Some(true), archived: None, trashed: None }).unwrap();
    assert_eq!(ids(&d, "red"), [all[0].id.clone()], "spam");
    look_now();
    until("its numbers go", || known(&d) == 3);
    let s = d.this_sitting().unwrap();
    d.lock(Why::Asked);
    assert!(kept::like::<Pictures>(&s, "red").is_empty() && known(&d) == 0);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(ids(&d, "red"), [all[0].id.clone()]);
    looks::remove(&d).unwrap();
    look_now();
    until("nothing is left", || known(&d) == 0);
}

/// The threat: a box is asked for a message, and so learns what is looked for, or sends what nobody opened
#[test]
fn no_message_is_fetched_for_its_pictures() {
    let tmp = tempfile::tempdir().unwrap();
    let d = opened(tmp.path());
    let e = d.with_client_mut(|c| {
        let mut e = take_raw(c, 1, with_files(1, &[("a.jpg", &jpeg(RED))]));
        // a message the list has and this device has not
        e.id = format!("{:032x}", 9);
        e.hash = "ab".repeat(32);
        let (mut index, from) = crate::lists::read_index(c).unwrap();
        index.add(e.clone());
        crate::lists::write_index(c, &from, &index).unwrap();
        Ok(e)
    }).unwrap();
    look(&d.this_sitting().unwrap());
    until("the one here", || ids(&d, "red").len() == 1);
    assert!(!shelf::of::<Pictures>(&d).unwrap().has(&first(&e)), "it waits until it is here");
}
