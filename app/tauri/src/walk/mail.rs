//! The walk's steps of mail, and what its made-up account answers them.
//! Seconds: 35
use super::*;

pub(super) const PART: Part = Part {
    desktop: &[(100, desktop)],
    phone: &[(100, phone)],
    answers,
    on_device,
    ..Part::NONE
};

fn desktop() -> Vec<Step> {
    vec![
        s("Mail", "__w.click('.home-page .app', 'Mail')", ".mail .msg"),
        s("MailRead", "{ const r = document.querySelector('.mail .msg'); r.dataset.kept = '1'; r.click() }", "=document.querySelector('.reader .text-body') && document.querySelector('.mail .msg[data-kept].on:not(.unread)')"),
        // a PDF that came with it, over the mail, with its name and a Close; leaving Mail lets go of it
        s("MailPdf", "{ const b = [...document.querySelectorAll('.file-chip')].find((c) => c.textContent.includes('lease.pdf')).querySelector('c-button button'); b.click(); b.click(); }", "=document.querySelectorAll('.pdf-over').length === 1 && document.querySelector('.pdfv-tile')?.naturalWidth > 0 && document.querySelector('.pdfv-name')?.textContent === 'lease.pdf' && [...document.querySelectorAll('.pdfv-acts button')].some((b) => b.textContent === 'Close')"),
        s("MailPdfLeft", "window.__pdf = Number(new URL(document.querySelector('.pdfv-tile').src).pathname.split('/')[1]); __w.click('c-header .home'); setTimeout(() => { const i = window.__TAURI__.core.invoke; i('pdf', { action: { do: 'info', session: window.__pdf } }).then(() => { window.__let = 'still open'; }, () => { window.__let = 'closed'; }); __w.click('.home-page .app', 'Mail'); }, 600)", "=window.__pdf > 0 && window.__let === 'closed' && !document.querySelector('.pdfv') && document.querySelector('.mail .msg')"),
        s("MailHtml", "__w.click('.mail .msg', 'Your order has shipped')", ".html-body iframe#mail-html"),
        s("MailLink", "__w.click('.mail .msg', 'Box is plugged in'); setTimeout(() => __w.click('.text-body .link'), 600)", ".ask-open"),
        s("MailWords", "", "=document.querySelector('.mail .msg .start')?.checkVisibility() && document.querySelector('.mail .msg .start').textContent.startsWith('Here are the ones from the lake')"),
        // a conversation: one row with its number, the earlier message above
        still("MailConversation", "__w.click('.mail .msg', 'Box is plugged in')", "=[...document.querySelectorAll('.mail .msg .many')].map((n) => n.textContent).join() === '2' && document.querySelector('.turn-head')?.textContent.includes('Did the box arrive?')", "MailLink opened it: a click on the open message keeps it"),
        // answered under it, with its text quoted, and sent: the message stays
        s("MailReply", "__w.click('.cmdbar .cmd', 'Reply')", "=document.querySelector('.reader .reply textarea')?.checkVisibility() && document.querySelector('.reader .text-body')?.checkVisibility()"),
        s("MailQuote", "__w.click('.reply button', 'Quote')", "=((t) => t.includes('sam wrote:') && t.includes('> It') && t.includes('in the closet now'))(document.querySelector('.reply textarea')?.value ?? '')"),
        s("MailReplySent", "__w.click('.reply .send button')", "=!document.querySelector('.reply') && document.querySelector('.reader .text-body') && [...document.querySelectorAll('.c-toast')].some((t) => t.textContent.trim().startsWith('Sent'))"),
        s("MailPicture", "__w.click('.mail .msg', 'Photos from the weekend'); setTimeout(() => __w.click('.file-chip button', 'View'), 600)", "=document.querySelector('.looked c-preview')?.dataset.state === 'done'"),
        // J, and ? for the list of keys
        s("MailKeyNext", "document.activeElement?.blur(); window.__key = (key) => document.body.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })); window.__key('j')", "=document.querySelector('.mail .msg.on')?.textContent.includes('Your order has shipped')"),
        s("MailKeys", "window.__key('?')", ".mail-keys dd"),
        // two labelled at once: the first, opened, has the label
        s("MailLabelTwo", "window.__done = false; window.__key('Escape'); setTimeout(() => { [...document.querySelectorAll('.mail .msg .pick')].slice(0, 2).forEach((p) => p.click()); setTimeout(() => { __w.click('.pick-bar button[aria-label=Label]'); setTimeout(() => { __w.click('.c-menu button', 'boxes'); setTimeout(() => { __w.click('.pick-bar button[aria-label=\"Clear selection\"]'); __w.click('.mail .msg', 'Photos from the weekend'); window.__done = true; }, 500) }, 400) }, 400) }, 400)", "=window.__done && document.querySelector('.reader h2')?.textContent.includes('Photos') && [...document.querySelectorAll('.reader .tags > *')].some((t) => t.textContent.trim() === 'boxes')"),
        // two picked, archived as one, and back by Undo
        s("MailPicked", "[...document.querySelectorAll('.mail .msg .pick')].slice(0, 2).forEach((p) => p.click())", "=document.querySelector('.pick-bar')?.checkVisibility() && document.querySelectorAll('.msg.picked').length === 2"),
        s("MailArchived", "window.__n = document.querySelectorAll('.mail .msg').length; __w.click('.pick-bar button[aria-label=Archive]')", "=document.querySelectorAll('.mail .msg').length === window.__n - 2 && [...document.querySelectorAll('.c-toast')].some((t) => t.textContent.includes('2 archived'))"),
        s("MailArchiveUndo", "__w.click('.c-toast:last-child button', 'Undo')", "=document.querySelectorAll('.mail .msg').length === window.__n"),
        s("MailCompose", "__w.click('.cmdbar .new button')", ".compose textarea"),
        // typed, left for Home, and Mail brings it back where it was
        s("MailDraftKept", "{ const t = document.querySelector('.compose textarea'); t.value = 'half a sentence'; t.dispatchEvent(new Event('input')); setTimeout(() => { __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Mail'), 500) }, 600) }", "=document.querySelector('.compose textarea')?.value === 'half a sentence'"),
        s("MailDrafts", "__w.click('.compose-bar button', 'Close'); setTimeout(() => __w.click('.folder', 'Drafts'), 600)", ".mail .msg.draft"),
        // discarded, and taken back
        s("MailDraftUndo", "__w.click('.mail .msg.draft'); setTimeout(() => { __w.click('.compose-bar button', 'Discard'); setTimeout(() => __w.click('.c-toast:last-child button', 'Undo'), 600) }, 600)", "=document.querySelector('.compose textarea')?.value === 'half a sentence'"),
        s("MailAddresses", "setTimeout(() => { __w.click('.compose-bar button', 'Discard'); setTimeout(() => { __w.click('.folder', 'Inbox'); setTimeout(() => __w.click('.folder.manage'), 300) }, 600) }, 600)", ".addresses .addr-row"),
    ]
}

fn phone() -> Vec<Step> {
    vec![
        s("PhoneMail", "__w.click('.home-page .app', 'Mail')", ".mail .msg"),
        // no folder pane there: an address by the menu, and back by the tab
        s("PhoneMailPick", "setTimeout(() => { __w.click('.phone-tabs c-iconbutton button'); setTimeout(() => __w.click('.c-menu button', 'shopping'), 400) }, 400)", "=document.querySelector('.list-head h1')?.checkVisibility() && document.querySelector('.list-head h1').textContent.startsWith('shopping.')"),
        s("PhoneMailBack", "__w.click('.phone-tabs c-tabs button', 'Inbox')", "=!document.querySelector('.list-head h1').checkVisibility() && document.querySelector('.mail .msg')"),
        s("PhoneMessage", "__w.click('.mail .msg')", ".mail.reading .reader-in"),
        s("PhoneMailLabel", "setTimeout(() => { __w.click('.phone-acts c-iconbutton button'); setTimeout(() => __w.click('.c-menu button', 'Label'), 400) }, 400)", "=document.querySelector('.tags .label-field')?.checkVisibility()"),
        s("PhoneBack", "__w.click('c-header .home')", ".mail:not(.reading) .msg"),
    ]
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    match command {
        "mail" => mail(args["action"].clone()),
        _ => Err(NOT_MINE.into()),
    }
}

// what the real app answers from the device alone (from_device in walk.rs)
fn on_device(command: &str, what: &str) -> bool {
    match command {
        "mail" => matches!(what, "list" | "read" | "drafts" | "draftLastOpen" | "draftKeepOpen" | "draftSave"),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn entry(id: &str, from: &str, address: &str, to: &str, subject: &str, ago: u64, member: bool, read: bool, files: u32) -> Value {
    json!({
        "id": id, "from": from, "fromAddress": address, "to": to, "subject": subject, "date": "",
        "received": now() - ago, "size": 2048, "member": member,
        "label": if member { "" } else if id == "m4" { "unverified" } else { "verified" },
        "read": read, "spam": false, "labels": if id == "m3" { json!(["boxes"]) } else { json!([]) },
        "canReply": member, "sent": false, "spoofed": false, "attachments": files,
    })
}

pub(super) fn entries() -> Vec<Value> {
    if world().empty {
        return vec![];
    }
    // (the last one's words are not known on this device)
    let words = ["Here are the ones from the lake, and two of the dog", "Your order is on its way and should arrive Thursday.", "The box is plugged in and the light is green"];
    let hour = 3600;
    vec![
        entry("m1", "lingyun", "lingyun@commonty.org", "david@commonty.org", "Photos from the weekend", hour / 2, true, false, 2),
        entry("m2", "Hardware Store", "orders@store.example", "shopping.k7d2@commonty.org", "Your order has shipped", hour, false, false, 0),
        entry("m3", "sam", "sam@commonty.org", "david@commonty.org", "Box is plugged in", 26 * hour, true, true, 0),
        entry("m4", "Bank", "notices@bank.example", "bank.p4x9@commonty.org", "Your statement is ready", 4 * 24 * hour, false, true, 0),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, mut e)| {
        e["start"] = json!(words.get(i).unwrap_or(&""));
        // the third is the answer in a conversation
        if i == 2 {
            e["conversation"] = json!(["t1", "m3"]);
        }
        if labelled().iter().any(|id| e["id"] == id.as_str()) {
            e["labels"] = json!(["boxes"]);
        }
        e
    })
    .collect()
}

// the shop's mail as it arrives, shown the way the inbox shows any HTML mail
pub(super) fn shop_mail() -> String {
    "From: Hardware Store <orders@store.example>\r\nTo: shopping.k7d2@commonty.org\r\nSubject: Your order has shipped\r\n\
     MIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
     <div style=\"font-family:sans-serif\"><a href=\"https://store.example/track/8812\">Track your package</a>\
     <h2>STORE</h2><img src=\"https://track.store.example/open.gif\">\
     <p>Your order is on its way and should arrive Thursday.</p>\
     <img src=\"https://cdn.store.example/banner.png\"></div>\r\n"
        .into()
}

pub(super) fn opened(id: &str) -> Result<Value, String> {
    let e = entries().into_iter().find(|e| e["id"] == id).ok_or("no such message")?;
    let (text, html, mut links, blocked, files) = match id {
        "m1" => (
            "Hi!\n\nI put the whole album in Files, the lake ones came out really well.\n\nWant to pick the best few for the frame?".to_string(),
            None,
            vec![],
            0,
            json!([{ "index": 0, "name": "lake-sunset.jpg", "mime": "image/jpeg", "size": 4_200_000, "ext": "jpg" },
                { "index": 1, "name": "lease.pdf", "mime": "application/pdf", "size": 2_100, "ext": "pdf" }]),
        ),
        "m2" => {
            let shown = message::show(shop_mail().as_bytes());
            (shown.text, shown.html, shown.links, shown.blocked, json!([]))
        }
        "m3" => {
            let text = "It's in the closet now, lights are green. The guide I followed: https://commonty.org/docs/boxes.".to_string();
            (text, None, vec![], 0, json!([]))
        }
        _ => ("Your November statement is ready.".to_string(), None, vec![], 0, json!([])),
    };
    let member = e["member"] == true;
    let mut earlier = vec![];
    if id == "m3" {
        let mut first = entry("t1", "david", "david@commonty.org", "sam", "Box is plugged in", 27 * 3600, true, true, 0);
        first["sent"] = json!(true);
        earlier.push(json!({ "entry": first, "start": "Did the box arrive?" }));
    }
    // text mail as the inbox splits it: the page draws only these
    let mut parts = vec![];
    if html.is_none() {
        (parts, links) = message::text_parts(&text);
    }
    Ok(json!({
        "entry": e, "text": text, "html": html, "links": links, "parts": parts, "attachments": files, "blocked": blocked, "conversation": earlier,
        "note": null, "noReply": (!member).then_some(commonty_mail::summary::NO_REPLY),
    }))
}

pub(super) fn mail(action: Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or_default() {
        // slowed like anything from the network; dead when the walk says so
        "takeIn" => {
            if world().offline {
                return Err("the mail service did not answer".into());
            }
            Ok(json!({ "changed": false, "warning": null }))
        }
        "list" => {
            let f = &action["filter"];
            let text = f["text"].as_str().unwrap_or_default().to_lowercase();
            let list: Vec<Value> = entries()
                .into_iter()
                .filter(|_| f["sent"] != true && f["spam"] != true)
                .filter(|e| archived().iter().any(|id| e["id"] == id.as_str()) == (f["archived"] == true))
                .filter(|e| f["unread"] != true || e["read"] == false)
                .filter(|e| f["membersOnly"] != true || e["member"] == true)
                .filter(|e| text.is_empty() || e["subject"].as_str().unwrap_or_default().to_lowercase().contains(&text))
                .collect();
            let unread = entries().iter().filter(|e| e["read"] == false).count();
            // a search whose first page finds nothing: found further back
            let (list, next) = match text.as_str() {
                "older" if f["after"].is_null() => (Vec::new(), Some("1.a")),
                "older" => (entries().into_iter().take(1).collect(), None),
                _ => (list, None),
            };
            Ok(json!({ "next": next, "entries": list, "unread": unread, "labels": ["boxes"], "addresses": ["david", "shopping.k7d2", "bank.p4x9"] }))
        }
        "markAll" => {
            let ids: Vec<String> = action["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(String::from)).collect();
            if let Some(on) = action["archived"].as_bool() {
                let mut all = archived();
                all.retain(|id| !ids.contains(id));
                if on {
                    all.extend(ids);
                }
            }
            Ok(json!({ "ok": true }))
        }
        "open" => opened(action["id"].as_str().unwrap_or_default()),
        // the picture of m1: one dot
        "look" => Ok(json!({ "size": 68, "id": "m1 0", "data": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=" })),
        "aliases" => Ok(json!([{ "name": "shopping.k7d2", "on": true }, { "name": "bank.p4x9", "on": true }, { "name": "newsletter.m2c8", "on": false }])),
        "attach" | "attachDropped" => Ok(json!([])),
        "drafts" => Ok(json!(drafts().iter().map(|(id, text)| json!({ "id": id, "to": text["to"], "subject": text["subject"], "at": now(), "files": 0, "versions": 1 })).collect::<Vec<_>>())),
        "draftOpen" => Ok(drafts().iter().find(|(id, _)| action["id"] == id.as_str()).map_or(Value::Null, |(id, text)| {
            let mut v = text.clone();
            v["id"] = json!(id);
            v["stamp"] = json!("1");
            v["others"] = json!([]);
            v
        })),
        "draftSave" => {
            let id = action["id"].as_str().unwrap_or_default().to_string();
            let mut all = drafts();
            all.retain(|(i, _)| *i != id);
            all.push((id, action["text"].clone()));
            Ok(json!({ "stamp": "1" }))
        }
        "label" => {
            labelled().extend(action["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(String::from)));
            Ok(json!({ "ok": true }))
        }
        "send" => {
            drafts().retain(|(id, _)| action["draft"]["id"] != id.as_str());
            Ok(json!({ "ok": true }))
        }
        "draftRemove" => {
            drafts().retain(|(id, _)| action["draft"]["id"] != id.as_str());
            Ok(json!({ "ok": true }))
        }
        "draftKeepOpen" => {
            *OPEN_DRAFT.lock().unwrap_or_else(|e| e.into_inner()) = action["open"].clone();
            Ok(json!({ "ok": true }))
        }
        "draftLastOpen" => Ok(OPEN_DRAFT.lock().unwrap_or_else(|e| e.into_inner()).clone()),
        _ => Ok(json!({ "ok": true })),
    }
}

// Mail's drafts, kept while the walk runs
pub(super) static DRAFTS: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());
pub(super) static ARCHIVED: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub(super) fn archived() -> std::sync::MutexGuard<'static, Vec<String>> {
    ARCHIVED.lock().unwrap_or_else(|e| e.into_inner())
}
pub(super) static LABELLED: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub(super) fn labelled() -> std::sync::MutexGuard<'static, Vec<String>> {
    LABELLED.lock().unwrap_or_else(|e| e.into_inner())
}
pub(super) static OPEN_DRAFT: Mutex<Value> = Mutex::new(Value::Null);
pub(super) fn drafts() -> std::sync::MutexGuard<'static, Vec<(String, Value)>> {
    DRAFTS.lock().unwrap_or_else(|e| e.into_inner())
}
