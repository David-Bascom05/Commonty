//! Each Mail action while a sync is held (app/actions.tsv), on a signed-in
//! device with one message of its own. What asks the mail service is not run
//! here
use crate::lists;
use crate::prelude::*;
use commonty_app_core::commands::{Mail, MailFilter};
use commonty_app_device::signin::{write_bound, Bound};
use commonty_app_device::testing::*;
use commonty_mail::index::Entry;

const RAW: &[u8] = b"From: Ann <ann@example.org>\r\nSubject: Plan\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nSee https://example.org/plan\r\n--b\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=plan.txt\r\n\r\nstairs\r\n--b--\r\n";

#[test]
fn what_each_mail_action_does_while_a_sync_is_held() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("laptop");
    let laptop = alone(&dir);
    write_bound(&dir, &Bound { username: "ann".into(), account: "5a".repeat(32), joining: false, guest: false }).unwrap();
    laptop.unlock(Some(PIN)).unwrap();
    let id = "ab".repeat(16);
    let hash = blake3::hash(RAW).to_hex().to_string();
    let message = Entry {
        id: id.clone(),
        received: 1,
        from: "Ann".into(),
        from_address: "ann@example.org".into(),
        to: "me".into(),
        subject: "Plan".into(),
        date: String::new(),
        size: RAW.len() as u64,
        checks: Default::default(),
        member: false,
        unverified: false,
        read: false,
        spam: None,
        labels: vec![],
        hash: hash.clone(),
        attachments: Default::default(),
        sent: Default::default(),
    };
    laptop
        .with_client_mut(|c| {
            c.put(&format!("mail/{id}.{hash}.eml"), RAW).map_err(|e| e.to_string())?;
            let (mut index, from) = lists::read_index(c)?;
            index.entries.push(message);
            lists::write_index(c, &from, &index)?;
            c.save().map_err(|e| e.to_string())
        })
        .unwrap();
    let picked = tmp.path().join("picked.txt");
    std::fs::write(&picked, b"picked").unwrap();
    let saved = tmp.path().join("saved.txt");
    let (laptop, id, picked, saved) = (&laptop, id.as_str(), picked.as_path(), saved.as_path());
    during_a_held_sync(laptop, &["mail"], |does| {
        let mail = |op: Mail| move || laptop.mail(&op).map(drop);
        does.act("mail", "list", mail(Mail::List { filter: MailFilter::default() }));
        does.act("mail", "open", mail(Mail::Open { id: id.into() }));
        does.act("mail", "mark", mail(Mail::Mark { id: id.into(), read: Some(true), spam: Some(false) }));
        does.act("mail", "label", mail(Mail::Label { id: id.into(), label: "work".into(), on: true }));
        does.act("mail", "openLink", move || laptop.mail_link(id, 0).map(drop));
        does.act("mail", "save", move || laptop.save_attachment(id, 0, saved));
        does.act("mail", "attach", move || laptop.attach(std::slice::from_ref(&picked.to_path_buf())).map(drop));
        does.act("mail", "unattach", mail(Mail::Unattach { index: 0 }));
    });
}
