//! A tool, not a test of CI: a made-up mailbox of 50,000 real messages in a
//! signed-in device with a box, and how long the commands the screen sends
//! take on it. Times are printed, nothing is asserted on them:
//!
//!   cargo test --release -p commonty-app-mail fifty_thousand_real -- --ignored --nocapture
//!
//! COMMONTY_MAIL_SCALE is the number of messages (50,000), and
//! COMMONTY_MAIL_LIST_OUT a file the first list is written to.
use super::*;
use commonty_mail::index::Entry;
use std::time::Instant;

const WORDS: [&str; 32] = [
    "meeting", "invoice", "garden", "train", "report", "coffee", "window", "letter", "budget", "harbor", "planet", "ticket", "school", "doctor", "market", "bridge",
    "friday", "parcel", "lesson", "summer", "kitchen", "license", "weather", "library", "payment", "holiday", "project", "evening", "station", "receipt", "picture", "morning",
];

// a few KB of words that differ from one message to the next
fn message(i: usize) -> Vec<u8> {
    let mut x = (i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut word = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        WORDS[(x % WORDS.len() as u64) as usize]
    };
    let mut raw = format!("From: Sender {i} <s{}@example.net>\r\nTo: ann@commonty.org\r\nSubject: {} {} {i}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n", i % 500, word(), word());
    let lines = 20 + i % 40;
    for _ in 0..lines {
        for _ in 0..10 {
            raw += word();
            raw.push(' ');
        }
        raw += "\r\n";
    }
    // one word only the oldest message has
    if i == 0 {
        raw += "aardvark\r\n";
    }
    raw.into_bytes()
}

fn timed<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let began = Instant::now();
    let out = f();
    println!("{what:<52} {:>10.1} ms", began.elapsed().as_secs_f64() * 1000.0);
    out
}

fn ask(d: &Device, command: Value) -> Value {
    d.mail(&serde_json::from_value(command).unwrap()).unwrap()
}

// every page of a search: the calls made and the entries found
fn search(d: &Device, text: &str) -> (usize, usize) {
    let (mut after, mut calls, mut found) = (Value::Null, 0, 0);
    loop {
        let l = ask(d, json!({ "do": "list", "filter": { "text": text, "limit": 100, "after": after } }));
        calls += 1;
        found += l["entries"].as_array().unwrap().len();
        after = l["next"].clone();
        // the screen asks on until it has a page to show
        if after.is_null() || found >= 100 {
            return (calls, found);
        }
    }
}

#[test]
#[ignore]
fn fifty_thousand_real_messages() {
    let n: usize = std::env::var("COMMONTY_MAIL_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(50_000);
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = &w.member("ann");
    pump(&w.svc, &w.mail, now());
    let at = now();
    let bytes: usize = timed(&format!("made {n} messages"), || {
        ann.with_client_mut(|c| {
            let (mut index, from) = crate::lists::read_index(c)?;
            let mut bytes = 0;
            for i in 0..n {
                let raw = message(i);
                bytes += raw.len();
                let subject = String::from_utf8_lossy(&raw).lines().nth(2).unwrap_or_default().trim_start_matches("Subject: ").to_string();
                let labels = if i % 50 == 0 { vec!["shops"] } else { vec![] };
                let e: Entry = serde_json::from_value(json!({
                    "id": format!("{i:032}"), "hash": blake3::hash(&raw).to_hex().to_string(), "from": format!("Sender {i}"),
                    "from_address": format!("s{}@example.net", i % 500), "to": "ann", "subject": subject, "received": at - (n - i) as u64,
                    "date": "", "size": raw.len(), "checks": commonty_mail::summary::Checks::default(), "member": false,
                    "read": i % 97 != 0, "labels": labels,
                }))
                .map_err(|e| e.to_string())?;
                c.put(&crate::mail::message_file(&e), &raw).map_err(|e| e.to_string())?;
                index.entries.push(e);
            }
            index.entries.reverse();
            crate::lists::write_index(c, &from, &index)?;
            c.save().map_err(|e| e.to_string())?;
            Ok(bytes)
        })
        .unwrap()
    });
    println!("{} MB of messages", bytes >> 20);

    // as it starts: nothing kept in memory
    let first = timed("list, first after the unlock", || ask(ann, json!({ "do": "list", "filter": { "limit": 100 } })));
    if let Some(out) = std::env::var_os("COMMONTY_MAIL_LIST_OUT") {
        std::fs::write(out, serde_json::to_vec(&first).unwrap()).unwrap();
    }
    println!("rows returned: {}", first["entries"].as_array().unwrap().len());
    let words = || crate::drafts::saves(ann).record::<crate::words::Words>(crate::words::WORDS).unwrap();
    timed("the first words of all, behind the window", || {
        while words().map_or(0, |w| w.words.len()) < n {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    });
    println!("  {} KB of them", commonty_storage::merged::Mergeable::encode(words().unwrap().as_ref()).len() >> 10);
    timed("list, again", || ask(ann, json!({ "do": "list", "filter": { "limit": 100 } })));
    let id = |i: usize| format!("{i:032}");
    timed("open an unread message (as the screen does)", || ask(ann, json!({ "do": "open", "id": id((n - 1) / 97 * 97), "quietly": true })));
    timed("mark it read", || ask(ann, json!({ "do": "mark", "id": id((n - 1) / 97 * 97), "read": true, "spam": null })));
    for (what, text) in [("search: a common word, first page", "garden"), ("search: only the oldest message has it", "aardvark"), ("search: nothing has it", "zyzzyva")] {
        let (calls, found) = timed(what, || search(ann, text));
        println!("  {calls} calls, {found} found");
    }
    // Select all, and what is done with them
    let all = timed("list, every row", || ask(ann, json!({ "do": "list", "filter": {} })));
    let ids: Vec<&str> = all["entries"].as_array().unwrap().iter().flat_map(|e| e["conversation"].as_array().filter(|c| !c.is_empty()).map_or(vec![e["id"].as_str().unwrap()], |c| c.iter().map(|i| i.as_str().unwrap()).collect())).collect();
    println!("  {} rows, {} KB, {} messages", all["entries"].as_array().unwrap().len(), all.to_string().len() >> 10, ids.len());
    timed("all of them marked read", || ask(ann, json!({ "do": "markAll", "ids": ids, "read": true })));
    timed("all of them given a label", || ask(ann, json!({ "do": "label", "ids": ids, "label": "old", "on": true })));
    timed("and it taken off", || ask(ann, json!({ "do": "label", "ids": ids, "label": "old", "on": false })));
    for on in [true, false] {
        timed(&format!("all of them archived: {on}"), || ask(ann, json!({ "do": "markAll", "ids": ids, "archived": on })));
    }
    // folder after folder, then what is done with a message
    for folder in ["sent", "spam", "archived", "unread"] {
        timed(&format!("folder: {folder}"), || ask(ann, json!({ "do": "list", "filter": { folder: true, "limit": 100 } })));
    }
    timed("folder: a label", || ask(ann, json!({ "do": "list", "filter": { "label": "shops", "limit": 100 } })));
    timed("drafts", || ask(ann, json!({ "do": "drafts" })));
    timed("archive one", || ask(ann, json!({ "do": "markAll", "ids": [id(3)], "archived": true })));
    timed("and back by Undo", || ask(ann, json!({ "do": "markAll", "ids": [id(3)], "archived": false })));
    timed("archive a hundred", || ask(ann, json!({ "do": "markAll", "ids": (10..110).map(id).collect::<Vec<_>>(), "archived": true })));
    timed("inbox after it", || ask(ann, json!({ "do": "list", "filter": { "limit": 100 } })));
    timed("label one", || ask(ann, json!({ "do": "label", "ids": [id(4)], "label": "bills", "on": true })));
    // the person's folders, their filters and the Trash
    let half: Vec<&str> = ids.iter().copied().step_by(2).collect();
    timed("a folder made", || ask(ann, json!({ "do": "folderMake", "name": "Work", "within": null })));
    timed("half of all moved into it", || ask(ann, json!({ "do": "move", "moves": [{ "ids": half, "to": "Work" }] })));
    timed("one moved into it", || ask(ann, json!({ "do": "move", "moves": [{ "ids": [id(5)], "to": "Work" }] })));
    timed("it is opened", || ask(ann, json!({ "do": "list", "filter": { "folder": "Work", "limit": 100 } })));
    timed("it is renamed", || ask(ann, json!({ "do": "folderRename", "folder": "Work", "name": "Office" })));
    let gone = timed("it is deleted", || ask(ann, json!({ "do": "folderRemove", "folder": "Office" })));
    ask(ann, json!({ "do": "folderMake", "name": "Office", "within": null }));
    timed("and back by Undo", || ask(ann, json!({ "do": "move", "moves": gone["was"] })));
    let rule = |more: Value| {
        let mut r = json!({ "from": null, "to": null, "subject": null, "words": null, "file": false, "folder": null, "archive": false, "label": null, "read": false, "notSpam": false, "trash": false });
        r.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        r
    };
    for (what, more) in [("from somebody", json!({ "from": "s7@example.net" })), ("a word in the subject", json!({ "subject": "garden" })), ("a word anywhere", json!({ "words": "harbor" })), ("another word", json!({ "words": "zyzzyvd" }))] {
        let l = timed(&format!("a filter looked at: {what}"), || ask(ann, json!({ "do": "ruleLook", "rule": rule(more) })));
        println!("  {} match, {} unsure", l["count"], l["unsure"]);
    }
    let labels = rule(json!({ "words": "garden", "label": "green" }));
    timed("a filter saved", || ask(ann, json!({ "do": "ruleSave", "id": null, "rule": labels })));
    timed("and done with the mail here", || ask(ann, json!({ "do": "ruleRun", "rule": labels })));
    timed("half of all into the Trash", || ask(ann, json!({ "do": "markAll", "ids": half, "trashed": true })));
    timed("the Trash", || ask(ann, json!({ "do": "list", "filter": { "trash": true, "limit": 100 } })));
    timed("a search in the Trash", || ask(ann, json!({ "do": "list", "filter": { "trash": true, "text": "garden", "limit": 100 } })));
    timed("one put back", || ask(ann, json!({ "do": "markAll", "ids": [half[0]], "trashed": false })));
    timed("all put back", || ask(ann, json!({ "do": "markAll", "ids": half, "trashed": false })));
    timed("new mail: the first look, none there", || ask(ann, json!({ "do": "takeIn" })));
    timed("new mail: a second look, none there", || ask(ann, json!({ "do": "takeIn" })));

    let arrive = |subject: &str| {
        let raw = format!("From: Shop <shop@example.net>\r\nTo: ann@commonty.org\r\nSubject: {subject}\r\n\r\nhello\r\n");
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let r = agent.post(&format!("{}/test/email", w.mail)).header("x-from", "shop@example.net").header("x-to", "ann@commonty.org").send(raw.as_bytes()).unwrap();
        assert_eq!(r.status().as_u16(), 200);
        assert_eq!(ann.test_box_fetch(ann_box), 1);
    };

    // as in the app: the uploader sends the bundles, a sync does not (it would
    // for its whole budget of 10 s, whatever it was asked for)
    ann.with_client_mut(|c| {
        c.upload_elsewhere = true;
        Ok(())
    })
    .unwrap();
    let waiting = || ann.with_client(|c| Ok(c.cat.bundles.values().filter(|b| b.state == commonty_storage::catalog::BundleState::Sealed).count())).unwrap();
    // what the person can do during the first sync, with new mail waiting
    arrive("one");
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            timed("the first sync of the whole mailbox", || assert!(ann.sync_if_due(Some("a new network".into()))));
            done.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        std::thread::sleep(std::time::Duration::from_millis(500));
        timed("during the sync: list", || ask(ann, json!({ "do": "list", "filter": { "limit": 100 } })));
        timed("during the sync: open a message", || ann.mail(&serde_json::from_value(json!({ "do": "open", "id": id(1), "quietly": true })).unwrap()).map(drop).unwrap_or_else(|e| println!("  refused: {e}")));
        timed("during the sync: take new mail in", || ann.mail(&Mail::TakeIn).map(drop).unwrap_or_else(|e| println!("  refused: {e}")));
        timed("during the sync: mark a message", || ann.mail(&serde_json::from_value(json!({ "do": "mark", "id": id(2), "read": false, "spam": null })).unwrap()).map(drop).unwrap_or_else(|e| println!("  refused: {e}")));
        println!("sync still running: {}", !done.load(std::sync::atomic::Ordering::SeqCst));
    });
    std::thread::scope(|s| {
        s.spawn(|| ann.upload_loop());
        arrive("two");
        while !ann.uploading() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        timed(&format!("new mail: one message, {} bundles still to go up", waiting()), || ask(ann, json!({ "do": "takeIn" })));
        timed("the rest of the mailbox goes up", || {
            while waiting() > 0 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        });
        // most messages left this device now: no search fetches them again
        for (what, text) in [("search after it: a common word", "garden"), ("search after it: only the oldest", "aardvark"), ("search after it: nothing", "zyzzyva"), ("search after it: nothing, another", "zyzzyvb"), ("search after it: three words", "garden zyzzyvc market"), ("search after it: a sender's, nothing", "from:nobody")] {
            let (calls, found) = timed(what, || search(ann, text));
            println!("  {calls} calls, {found} found");
        }
        timed("first results of a word in few", || ask(ann, json!({ "do": "list", "filter": { "text": "sender 1", "limit": 1 } })));
        arrive("three");
        let began = Instant::now();
        s.spawn(move || {
            while ask(ann, json!({ "do": "list", "filter": { "limit": 100 } }))["entries"].as_array().unwrap().iter().all(|e| e["subject"] != "three") {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            println!("new mail: in the list after {:.1} ms", began.elapsed().as_secs_f64() * 1000.0);
        });
        timed("new mail: one message, all on the box", || ask(ann, json!({ "do": "takeIn" })));
        timed("list after it", || ask(ann, json!({ "do": "list", "filter": { "limit": 100 } })));
        // the uploader ends with the sitting
        ann.lock(Why::Asked);
    });
}
