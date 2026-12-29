//! Sending (docs/design/email.md, Sending): each person's copy is sealed for
//! them on this device and handed to their hold. A draft sent again, from
//! here or another device, reaches nobody twice.
use crate::mail::{devices_in, entry_of, last_list, message_file, MailExt, Signer};
use crate::{drafts, holiday, later, lists, outside, records, words};
use commonty_accounts::users::Users;
use commonty_accounts_core::log::Key;
use commonty_app_core::commands::{DraftRef, Had, MailEntry, People, Role};
use commonty_app_core::message::{self, Attached, Called, MOST_PEOPLE};
use commonty_app_device::device::Device;
use commonty_mail::index::Entry;
use commonty_mail::keys::{mail_public, secret_for};
use commonty_mail::member::seal_for_member_as;
use commonty_mail::open::{open_mail, Me, Origin};
use commonty_mail::sealed::Id;
use commonty_mail::summary::Summary;
use commonty_mail_box::{signed, Answer, Hold};
use commonty_accounts_worker::service::State;
use commonty_app_core::spam;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::time::Duration;

pub(crate) enum Sent {
    // delivered to all; why the sender's copy was not kept, if it was not
    Done(Option<String>),
    // aliases: whose the mail service says each is, for the sender to confirm
    Aliases(BTreeMap<String, String>),
    // the mail service gave no answer: the draft waits, and goes by itself
    // (send_waiting). Sent twice, it arrives once
    Later,
    // it waits as well, for a member who has too much waiting: the service
    // answers, and other mail goes meanwhile
    Full,
    // it was discarded or changed before it went: nothing more goes
    Stopped,
}

/// A mail as it was written: the names with commas between
pub(crate) struct Letter<'a> {
    pub to: &'a str,
    pub cc: &'a str,
    pub bcc: &'a str,
    pub subject: &'a str,
    pub body: &'a str,
    /// whose each alias is, as the person confirmed it
    pub confirm: &'a BTreeMap<String, String>,
    pub files: &'a [Attached],
}

/// The names in a field
pub(crate) fn names(field: &str) -> impl Iterator<Item = &str> {
    field.split([',', ';']).flat_map(str::split_whitespace)
}

/// A name as the mail service knows it: without this fleet's domain
pub(crate) fn address(d: &Device, name: &str) -> String {
    let name = name.trim().to_lowercase();
    name.strip_suffix(&format!("@{}", d.cfg.domain)).unwrap_or(&name).to_string()
}

struct Person {
    name: String,
    role: Role,
    account: Key,
    gen: u64,
    key: Key,
}

impl Person {
    // what a draft's ids are made with: the account, or an address outside
    fn whom(&self) -> String {
        if is_outside(&self.name) { self.name.clone() } else { hex::encode(self.account) }
    }
}

/// An address as `address` leaves it: a member's has no domain
pub(crate) fn is_outside(name: &str) -> bool {
    name.contains('@')
}

// The person's own emoji that a text names, with their pictures. One that
// cannot be read now stays the name it is in the text: no mail waits for it
fn emoji_in(d: &Device, body: &str) -> Vec<message::Picture> {
    if !body.contains(':') {
        return vec![];
    }
    let list = d.own_emoji().unwrap_or_else(|e| {
        eprintln!("own emoji not read, their names are sent: {e}");
        Default::default()
    });
    let (ids, names): (Vec<_>, Vec<_>) = list.emoji.iter().map(|(id, e)| (id.as_str(), e.name.as_str())).unzip();
    let used: std::collections::BTreeSet<_> = message::with_emoji(body, &names).0.iter().filter_map(|p| p.emoji).collect();
    let picture = |id: &str| d.emoji_picture(id).map_err(|e| eprintln!("an own emoji not read, its name is sent: {e}")).ok();
    used.into_iter().filter_map(|i| picture(ids[i])).map(|(name, png)| message::Picture { name, png }).collect()
}

// whom a copy names. Someone in Bcc is named in their own copy only
fn named(d: &Device, all: &[(String, Role)], reader: &str) -> People {
    let of = |role: Role| all.iter().filter(|(n, r)| *r == role && (role != Role::Bcc || n == reader)).map(|(n, _)| full(d, n)).collect();
    // (whoever is outside has no such line: ordinary mail names no Bcc)
    People { to: of(Role::To), cc: of(Role::Cc), bcc: if is_outside(reader) { vec![] } else { of(Role::Bcc) } }
}

pub(crate) fn full(d: &Device, name: &str) -> String {
    if is_outside(name) { name.to_string() } else { format!("{name}@{}", d.cfg.domain) }
}

fn words_of(l: &Letter) -> String {
    let mut h = blake3::Hasher::new_derive_key("commonty mail 2026-12-26 the words of a mail");
    let mut part = |p: &[u8]| {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p);
    };
    part(l.subject.as_bytes());
    part(l.body.as_bytes());
    for f in l.files {
        part(f.name.as_bytes());
        part(&f.bytes);
    }
    h.finalize().to_hex().to_string()
}

// The id of what a draft sends one person, alone or with others: from its own
// random id and the person, and from nothing it says. So one draft is one
// message to each of them for good: another with that id is dropped where it
// arrives, whatever device sent it and whatever this one knew
fn id_for(what: &str, draft: &DraftRef, whom: &[&str]) -> Id {
    let mut h = blake3::Hasher::new_derive_key("commonty mail 2026-12-26 the id of a draft's message");
    for p in [&[what, draft.id.as_str()], whom].concat() {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    let mut id = Id::default();
    let n = id.len();
    id.copy_from_slice(&h.finalize().as_bytes()[..n]);
    id
}

// what became of one person's copy
enum Went {
    Arrived,
    Refused(String),
    // too many of this person's mails wait for them already, until one of
    // their devices takes some: it goes later
    Full(String),
    // no answer was heard: it may have arrived
    Unknown(String),
}

struct Post<'a> {
    d: &'a Device,
    account: &'a Key,
    signer: &'a Signer,
    st: &'a State,
    agent: ureq::Agent,
}

impl Post<'_> {
    // One person outside: the whole message to the mail service, open, for its
    // relay. The id is the draft's and the address's: it is taken once
    fn outside(&self, p: &Person, id: Id, called: &Called, raw: &[u8]) -> Went {
        let from = full(self.d, &self.d.bound().map(|b| b.username).unwrap_or_default());
        let fields = json!({ "account": hex::encode(self.account), "id": hex::encode(id), "mid": called.id, "from": from, "to": [p.name], "sha256": hex::encode(Sha256::digest(raw)) });
        let (status, answer) = match self.post("outside-send", fields, raw) {
            Ok(a) => a,
            Err(went) => return went,
        };
        match (status, answer.as_str()) {
            // there from an earlier try: the same mail, written at another second
            (200, _) | (409, "another mail has that id") => Went::Arrived,
            (403, "Stopped") => Went::Refused(outside::STOPPED.into()),
            (409, "TooManyWaiting") => Went::Refused("20 of your mails to people outside wait already".into()),
            (413, _) => Went::Refused("too large: to people outside at most 20 MB, files included, once encoded".into()),
            (s, why) if (400..500).contains(&s) => Went::Refused(format!("the mail service refused it: {why}")),
            (_, why) => Went::Unknown(format!("the mail service: {why}")),
        }
    }

    // a signed request with bytes: what was answered
    fn post(&self, op: &str, fields: Value, bytes: &[u8]) -> Result<(u16, String), Went> {
        let request = signed(self.signer, op, fields).map_err(Went::Refused)?;
        let url = self.d.cfg.mail_url.as_deref().unwrap_or_default();
        let sent = self.agent
            .post(&format!("{}/mail/{op}", url.trim_end_matches('/')))
            .header("x-commonty-signed", &request)
            .header("content-type", "application/octet-stream")
            .send(bytes);
        let mut a = sent.map_err(|e| Went::Unknown(format!("the mail service: {e}")))?;
        let status = a.status().as_u16();
        Ok((status, a.body_mut().read_to_string().unwrap_or_default()))
    }

    // Sealed to one person's mail key, signed by this device, and handed to
    // their hold. `again`: the id is the draft's, so one that is there is it
    fn deliver(&self, p: &Person, id: Id, again: bool, summary: &Summary, called: &str, raw: &[u8]) -> Went {
        let theirs = Summary { to: p.name.clone(), ..summary.clone() };
        let bytes = match seal_for_member_as(id, &p.key, p.gen, self.account, self.signer, theirs, raw) {
            Ok(sealed) => sealed.encode(),
            Err(e) => return Went::Refused(format!("{e:?}")),
        };
        let fields = json!({ "to": p.name, "sha256": hex::encode(Sha256::digest(&bytes)) });
        let (status, answer) = match self.post("deliver", fields, &bytes) {
            Ok(a) => a,
            Err(went) => return went,
        };
        // the hold has this very message: an earlier try arrived
        if status == 200 || (again && status == 409 && answer == "already here") {
            // they are away: said once, and the mail is there whatever comes of it
            // (an alias says nothing of whose it is)
            let away = serde_json::from_str::<Value>(&answer).ok().map(|mut v| v["away"].take()).filter(|a| a.is_object() && !p.name.contains('.'));
            if let Some(Err(e)) = away.map(|a| holiday::came(self.d, self.st, self.account, (&p.account, &p.name), (&summary.subject, called), &a)) {
                eprintln!("mail: a holiday notice is not shown: {e}");
            }
            return Went::Arrived;
        }
        let why = format!("the mail service refused it: {answer}");
        if status == 429 {
            return Went::Full(why);
        }
        // a server's own failure may be after it took the message
        if (400..500).contains(&status) { Went::Refused(why) } else { Went::Unknown(why) }
    }
}

/// Mail to members and to people outside: each member's mail key looked up, all of it checked before
/// anything goes (`check`: that alone), then a copy for each. From a draft it
/// waits where nothing answers, and an app that ended meanwhile goes on with it
pub(crate) fn send(d: &Device, l: &Letter, draft: Option<&DraftRef>, check: bool) -> Result<Sent, String> {
    let Some(draft) = draft.filter(|_| !check) else { return go(d, l, None, draft, check) };
    let files: Vec<_> = l.files.iter().map(|f| (f.name.clone(), blake3::hash(&f.bytes).to_hex().to_string())).collect();
    let of = drafts::content(l.to, l.cc, l.bcc, l.subject, l.body, &files);
    // a time it had is over: it goes now
    later::send_at(d, &draft.id, &of, None, &BTreeMap::new()).unwrap_or_else(|e| eprintln!("mail: still said to go by itself: {e}"));
    let noted = drafts::wait(d, &draft.id, &of, l.confirm);
    if let Err(e) = &noted {
        eprintln!("mail: that a draft waits is not written down: {e}");
    }
    let went = go(d, l, Some((&of, false)), Some(draft), false);
    // what is kept says something else: that never goes by itself
    if matches!(went, Ok(Sent::Later | Sent::Full)) && matches!(drafts::says(d, &draft.id, &of), Ok(false)) {
        drafts::settled(d, &draft.id, &of);
        return Err("The mail service did not answer: not sent".into());
    }
    // nor does what is not known to wait: the person is told, not promised
    if let (Ok(Sent::Later | Sent::Full), Err(e)) = (&went, &noted) {
        return Err(format!("The mail service did not answer: not sent. That it waits could not be saved here: {e}"));
    }
    settle(d, draft, &of, &went);
    went
}

fn settle(d: &Device, draft: &DraftRef, of: &str, went: &Result<Sent, String>) {
    if matches!(went, Ok(Sent::Later | Sent::Full)) {
        drafts::goes(d, &draft.id).unwrap_or_else(|e| eprintln!("mail: a draft that waits is not marked so: {e}"));
    }
    // locked meanwhile, it waits on
    if !matches!(went, Ok(Sent::Later | Sent::Full | Sent::Stopped)) && d.account_key().is_ok() {
        drafts::settled(d, &draft.id, of);
    }
}

/// The mails that wait, sent if the mail service answers now, and one a call:
/// the window says each time what it has in hand. How many went
/// and still wait, and what the person has to look at
pub(crate) fn send_waiting(d: &Device, but: &[String]) -> Result<Value, String> {
    // one at a time
    let sitting = d.this_sitting().ok_or("locked")?;
    let next = come(d, &sitting);
    if sitting.memory(|t: &mut Trying| std::mem::replace(&mut t.0, true)) != Some(false) {
        return Ok(json!({ "sent": 0, "waiting": 1, "problems": [] }));
    }
    let out = try_waiting(d, but);
    sitting.memory(|t: &mut Trying| t.0 = false);
    out.map(|mut v| {
        if let Some(next) = next {
            v["next"] = next.into();
        }
        v
    })
}

/// how long before its time a device may have synced last and still know what
/// the others did with a mail, and how long it waits for that sync: one that
/// cannot be had holds up nothing
const SYNCED: u64 = 600;
const AT_MOST: u64 = 180;

/// Since when what is due waits to hear of the other devices
#[derive(Default)]
struct Hears(Option<u64>);

impl commonty_app_device::sitting::OfSitting for Hears {
    const APP: &'static str = "mail";
}

#[cfg(all(test, unix))]
pub(crate) fn waited(d: &Device, secs: u64) {
    d.this_sitting().unwrap().memory(|h: &mut Hears| h.0 = h.0.map(|s| s - secs));
}

// The drafts whose time has come wait to be sent from here on; when to look
// again, if one has a time to come. Another device may have sent it, changed
// it or taken it back, so this one hears of that first. Sent by two all the
// same, it arrives once: its ids are the draft's
fn come(d: &Device, sitting: &commonty_app_device::sitting::Sitting) -> Option<u64> {
    let (now, all) = (records::now(), later::sends(d));
    let next = all.iter().map(|s| s.1).filter(|w| *w > now).min();
    let due: Vec<_> = all.into_iter().filter(|s| s.1 <= now).collect();
    let Some(latest) = due.iter().map(|s| s.1).max() else { return next };
    let synced = d.inner().synced;
    let since = sitting.memory(|h: &mut Hears| {
        if synced > 0 && synced + SYNCED >= latest {
            h.0 = None;
            return None;
        }
        Some(*h.0.get_or_insert(now))
    })?;
    if since.is_some_and(|s| now < s + AT_MOST) {
        return Some(now + 15);
    }
    for (id, _, of) in due {
        if let Err(e) = drafts::time_has_come(d, &id, &of) {
            eprintln!("mail: its time has come, not readable now: {e}");
        }
    }
    next
}

/// Whether what waits is being sent now
#[derive(Default)]
struct Trying(bool);

impl commonty_app_device::sitting::OfSitting for Trying {
    const APP: &'static str = "mail";
}

fn try_waiting(d: &Device, but: &[String]) -> Result<Value, String> {
    let (mut sent, mut waiting, mut problems) = (0, 0, Vec::new());
    let mut heard = true;
    for id in drafts::waiting(d)? {
        if !heard || sent > 0 || but.contains(&id) || drafts::undo_stands(d, &id) {
            waiting += 1;
            continue;
        }
        // as it is now: the one before it may have taken long
        let (draft, t, of) = match drafts::still_waits(d, &id) {
            Ok(Some(now)) => now,
            Ok(None) => continue,
            Err(e) => {
                eprintln!("mail: waits, its draft cannot be read now: {e}");
                waiting += 1;
                continue;
            }
        };
        let mut say = |why: String| problems.push(json!({ "id": draft.id, "why": why }));
        let files = match drafts::attached(d, &t.files) {
            Ok(files) => files,
            Err(e) => {
                eprintln!("mail: waits for an attached file: {e}");
                waiting += 1;
                continue;
            }
        };
        let timed = later::sent_at(d, &draft.id, &of);
        let confirm = timed.clone().map(|t| t.1).unwrap_or_default();
        let letter = Letter { to: &t.to, cc: &t.cc, bcc: &t.bcc, subject: &t.subject, body: &t.body, confirm: &confirm, files: &files };
        let mut went = go(d, &letter, Some((&of, true)), Some(&draft), false);
        // the person said so when they pressed Send
        if let Ok(Sent::Aliases(whose)) = &went {
            if drafts::confirmed(d, &draft.id, whose) {
                let confirm = confirm.iter().chain(whose).map(|(a, w)| (a.clone(), w.clone())).collect();
                went = go(d, &Letter { confirm: &confirm, ..letter }, Some((&of, true)), Some(&draft), false);
            }
        }
        // it did not go for a reason the person has to see: not by itself again
        if timed.is_some() && matches!(went, Ok(Sent::Aliases(_)) | Err(_)) {
            later::send_at(d, &draft.id, &of, None, &BTreeMap::new()).unwrap_or_else(|e| eprintln!("mail: still said to go by itself: {e}"));
        }
        settle(d, &draft, &of, &went);
        match went {
            Ok(Sent::Stopped) => {}
            Ok(Sent::Done(kept)) => {
                sent += 1;
                if let Some(why) = kept {
                    say(format!("Sent. The copy in Sent was not kept: {why}"));
                }
            }
            Ok(Sent::Later) => {
                heard = false;
                waiting += 1;
            }
            Ok(Sent::Full) => waiting += 1,
            Ok(Sent::Aliases(whose)) => say(format!("Not sent: {}", whose.iter().map(|(a, who)| format!("{a} reaches {who}")).collect::<Vec<_>>().join(", "))),
            Err(why) => say(why),
        }
    }
    Ok(json!({ "sent": sent, "waiting": waiting, "problems": problems }))
}

// `of`: what Send was pressed for (drafts::content), and whether it goes by
// itself: then only while it still waits and says that
fn go(d: &Device, l: &Letter, of: Option<(&str, bool)>, draft: Option<&DraftRef>, check: bool) -> Result<Sent, String> {
    let account = &d.account_key()?;
    let key = d.with_client(|c| Ok(c.device_key()))?;
    if l.subject.chars().any(char::is_control) || l.subject.len() > 300 {
        return Err("the subject is one line".into());
    }
    let mut all: Vec<(String, Role)> = Vec::new();
    for (field, role) in [(l.to, Role::To), (l.cc, Role::Cc), (l.bcc, Role::Bcc)] {
        for name in names(field).map(|n| address(d, n)) {
            if !all.iter().any(|(n, _)| *n == name) {
                all.push((name, role));
            }
        }
    }
    let begun = draft.map(|draft| drafts::begun(d, draft)).transpose()?.unwrap_or_default();
    if all.is_empty() {
        return Err("Who is it to? A member's username or an address.".into());
    }
    let out = all.iter().filter(|(n, _)| is_outside(n)).count();
    if (all.len() > 1 || out > 0) && draft.is_none() {
        return Err("a mail to several or to people outside is sent from a saved draft, and this one is not saved".into());
    }
    let words = words_of(l);
    if !begun.words.is_empty() && begun.words != words {
        return Err(if begun.had.is_empty() {
            "This may already have been sent with other words. Write a new one."
        } else {
            "Some already have this mail with other words. Write a new one."
        }
        .into());
    }
    // those who have it stay named, whatever was changed since
    for h in &begun.had {
        match all.iter_mut().find(|(n, _)| *n == h.name) {
            Some(one) => one.1 = h.role,
            None => all.push((h.name.clone(), h.role)),
        }
    }
    if all.len() > MOST_PEOPLE {
        return Err(format!("a mail goes to at most {MOST_PEOPLE} people"));
    }

    let people = match reach(d, l, &all, &begun.had, key.clone())? {
        Reached::All(people) => people,
        Reached::Aliases(whose) => return Ok(Sent::Aliases(whose)),
        Reached::Nobody if draft.is_some() || check => return Ok(Sent::Later),
        Reached::Nobody => return Err("The mail service did not answer: not sent".into()),
    };
    let me = d.bound().map(|b| b.username).unwrap_or_default();
    let date = commonty_app_device::device::now();
    let emoji = emoji_in(d, l.body);
    let from = full(d, &me);
    let after = draft.map(|draft| drafts::answers(d, draft)).transpose()?.flatten().map(|id| outside::after(d, &id)).unwrap_or_default();
    let named_here = |id: Id| Called { id: format!("{}{}", hex::encode(id), message::WRITTEN_HERE), after: after.clone(), ..Called::default() };
    let compose = |people: &People, called: &Called| message::compose(&from, people, l.subject, date, l.body, l.files, &emoji, called);
    // too large is said before anything goes: by the longest there is
    let longest = all.iter().filter(|(_, r)| *r == Role::Bcc).max_by_key(|(n, _)| n.len()).map_or("", |(n, _)| n);
    let whole = compose(&named(d, &all, longest), &named_here(Id::default()))?;
    if out > 0 && whole.len() > outside::MOST {
        return Err("too large: to people outside at most 20 MB, files included, once encoded".into());
    }
    drop(whole);
    if check {
        return Ok(Sent::Done(None));
    }

    let signer = Signer(key);
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        // (a large mail may take long to go up a slow line)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_send_body(Some(Duration::from_secs(20 * 60)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .build()
        .into();
    let summary = Summary { subject: l.subject.to_string(), date: date.to_string(), received: date, ..Summary::default() };
    let st = d.fresh_state()?;
    let post = Post { d, account, signer: &signer, st: &st, agent };
    // the sender's copy, naming who has it; why it was not kept, if it was not
    let keep = |id: Id, had: &[(String, Role)]| -> Option<String> {
        let sent_to = had.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
        let copy = Summary { to: me.clone(), sent_to, ..summary.clone() };
        let mut people = named(d, had, "");
        people.bcc = had.iter().filter(|(_, r)| *r == Role::Bcc).map(|(n, _)| full(d, n)).collect();
        let to = |draft: &DraftRef| had.iter().filter(|(n, _)| is_outside(n)).map(|(n, _)| (hex::encode(id_for("outside", draft, &[n])), n.clone())).collect();
        let called = Called { outside: draft.map(to).unwrap_or_default(), ..named_here(id) };
        let kept = compose(&people, &called).and_then(|raw| keep_sent(d, id, account, &signer, &me, &st, copy, &raw));
        kept.inspect_err(|e| eprintln!("sent mail, the copy not kept: {e}")).err()
    };

    // no draft, one person: each send is its own
    let Some(draft) = draft else {
        let p = &people[0];
        let random = || commonty_mail::sealed::random_id().map_err(|e| format!("{e:?}"));
        let called = named_here(random()?);
        let raw = compose(&named(d, &all, &p.name), &called)?;
        return match post.deliver(p, random()?, false, &summary, &called.id, &raw) {
            Went::Arrived => Ok(Sent::Done(keep(random()?, &all))),
            Went::Refused(why) | Went::Full(why) | Went::Unknown(why) => Err(why),
        };
    };

    // That it began, and with which words, is in the draft before the first
    // copy goes, and who has it after each: sealed, and with every device
    let mut on = drafts::Going { d, draft: draft.clone(), begun };
    // (a try before this that was not heard of may have reached someone)
    let first = on.begun.words.is_empty();
    on.begun.words = words;
    on.save()?;
    drafts::sending(d, &on.draft)?;
    let mut kept = None;
    // Sent has one copy, which names all who have it: once more have, one
    // that names them too takes the place of the one before
    let mut copied = |on: &mut drafts::Going| -> Result<(), String> {
        if on.begun.had.iter().all(|h| h.copied) {
            return Ok(());
        }
        let id_of = |had: &[&Had]| {
            let mut whom: Vec<&str> = had.iter().map(|h| h.account.as_str()).collect();
            whom.sort_unstable();
            id_for("copy", draft, &whom)
        };
        let had: Vec<&Had> = on.begun.had.iter().collect();
        let before: Vec<&Had> = had.iter().copied().filter(|h| h.copied).collect();
        let all: Vec<(String, Role)> = had.iter().map(|h| (h.name.clone(), h.role)).collect();
        if let Some(why) = keep(id_of(&had), &all) {
            kept = Some(why);
            return Ok(());
        }
        if !before.is_empty() {
            let [old, new] = [&before, &had].map(|h| format!("mail/{}.", hex::encode(id_of(h))));
            // what waits here is in storage before any change of it: both are
            // there, and the one before goes only if the new one is. The list
            // knows a message is gone by its deleted file
            d.by("mail").with_client_mut(|c| {
                if !c.list().iter().any(|l| l.name.starts_with(&new)) {
                    return Err("the new copy in Sent waits yet".to_string());
                }
                let files: Vec<String> = c.list().into_iter().map(|l| l.name).filter(|n| n.starts_with(&old)).collect();
                files.iter().try_for_each(|f| c.delete(f).map(drop)).map_err(|e| e.to_string())
            })?;
        }
        on.begun.had.iter_mut().for_each(|h| h.copied = true);
        on.save()
    };
    // cut off before that the last time: the same copy, before more have it
    copied(&mut on)?;
    let mut missing: Vec<(&str, String)> = Vec::new();
    let (mut unknown, mut full, mut stopped) = (false, false, false);
    for p in &people {
        // no answer from the service: the others would wait for none either
        if unknown {
            missing.push((&p.name, "not tried".into()));
            continue;
        }
        let whom = p.whom();
        let mut called = named_here(id_for("message-id", draft, &[&whom]));
        if is_outside(&p.name) {
            // the relay and other mail programs want a real domain there
            called.id = called.id.replace(message::WRITTEN_HERE, &format!("@{}", d.cfg.domain));
        }
        let raw = compose(&named(d, &all, &p.name), &called)?;
        if let Some((of, true)) = of {
            match drafts::still_waits(d, &draft.id) {
                Ok(Some(now)) if now.2 == of => {}
                Ok(_) => {
                    stopped = true;
                    break;
                }
                Err(e) => {
                    unknown = true;
                    missing.push((&p.name, e));
                    continue;
                }
            }
        }
        let went = if is_outside(&p.name) {
            post.outside(p, id_for("outside", draft, &[&whom]), &called, &raw)
        } else {
            post.deliver(p, id_for("message", draft, &[&whom]), true, &summary, &called.id, &raw)
        };
        match went {
            Went::Arrived => {
                #[cfg(all(test, unix))]
                stop::here(d)?;
                on.begun.had.push(Had { name: p.name.clone(), role: p.role, account: whom, copied: false });
                // not written down, it would only be sent again, and dropped there
                if let Err(e) = on.save() {
                    eprintln!("mail: who has a mail is not written down: {e}");
                }
            }
            Went::Refused(why) => missing.push((&p.name, why)),
            Went::Full(why) => {
                full = true;
                missing.push((&p.name, why));
            }
            Went::Unknown(why) => {
                unknown = true;
                missing.push((&p.name, why));
            }
        }
    }
    if let Err(e) = copied(&mut on) {
        eprintln!("mail: that Sent has the copy is not written down: {e}");
    }
    if missing.is_empty() && !stopped {
        drafts::delivered(d, &on.draft, of.map_or("", |of| of.0));
        return Ok(Sent::Done(kept));
    }
    if unknown {
        eprintln!("mail: waits, no answer: {}", missing[0].1);
        return Ok(Sent::Later);
    }
    if full && !stopped {
        eprintln!("mail: waits, too many wait there: {}", missing[0].1);
        return Ok(Sent::Full);
    }
    drafts::not_sent(d, &on.draft.id);
    // nobody has it: it can be changed again
    if first && on.begun.had.is_empty() {
        on.begun = Default::default();
        on.save()?;
    }
    if stopped {
        return Ok(Sent::Stopped);
    }
    let have = on.begun.had.iter().map(|h| h.name.as_str()).collect::<Vec<_>>().join(", ");
    let why = missing[0].1.clone();
    if all.len() == 1 {
        return Err(why);
    }
    let left = missing.iter().map(|m| m.0).collect::<Vec<_>>().join(", ");
    Err(if have.is_empty() { format!("Not sent to {left}: {why}") } else { format!("Sent to {have}. Not sent to {left}: {why}") })
}

enum Reached {
    // no answer from the services
    Nobody,
    All(Vec<Person>),
    Aliases(BTreeMap<String, String>),
}

// Each person's account from this device's own checked users log (an alias,
// which only the mail Worker knows, must name an account the log has), and
// its mail key as one of its devices signed it. The mail Worker's lookup only
// routes; it never picks the key. Everyone who cannot be reached is named
fn reach(d: &Device, l: &Letter, all: &[(String, Role)], had: &[Had], key: std::sync::Arc<dyn commonty_storage::keys::DeviceKey>) -> Result<Reached, String> {
    let mut wrong: Vec<String> = Vec::new();
    let (out, all): (Vec<_>, Vec<_>) = all.iter().cloned().partition(|(n, _)| is_outside(n));
    let (mut aliases, mut people) = (BTreeMap::new(), Vec::<Person>::new());
    let new: Vec<_> = all.iter().filter(|(n, _)| !had.iter().any(|h| h.name == *n)).collect();
    let hold = d.mail_hold(key)?;
    if !out.is_empty() && !outside::may(d, &hold, &out)? {
        return Ok(Reached::Nobody);
    }
    let users = d.users()?;
    let heard = users.answered();
    let st = match d.fresh_state() {
        Ok(st) => st,
        // (another's question can have been answered meanwhile)
        Err(e) if Users::unreachable(&e) || users.answered() == heard => {
            eprintln!("mail: waits, the users service gave no answer: {e}");
            return Ok(Reached::Nobody);
        }
        Err(e) => return Err(e),
    };
    let mut found = Vec::new();
    for (name, role) in new {
        let at = match hold.call("lookup", json!({ "address": name }), 1 << 16) {
            Ok(Answer::Json(v)) => v,
            Err(e) if hold.unheard() => {
                eprintln!("mail: waits, the mail service gave no answer: {e}");
                return Ok(Reached::Nobody);
            }
            Err(e) => return Err(e),
            Ok(Answer::Bytes(_)) => return Err("the mail service answered something else".into()),
        };
        let routed = commonty_accounts::users::hex32(at["account"].as_str().unwrap_or_default()).ok();
        let account = if name.contains('.') {
            routed.filter(|a| commonty_accounts_core::log::is_member(&st.names, a))
        } else {
            let named = st.member_named(name);
            if routed.is_some() && routed != named {
                return Err(format!("the mail service routes {name} to another account: not sent"));
            }
            named
        };
        let Some(account) = account else {
            wrong.push(name.clone());
            continue;
        };
        // An alias's owner only the mail service knows: the person confirms
        // the username it reaches before anything is sealed
        if name.contains('.') {
            let who = st.username(&account).unwrap_or_default();
            if l.confirm.get(name) != Some(&who) {
                aliases.insert(name.clone(), who);
            }
        }
        found.push((name, *role, account, at));
    }
    match &wrong[..] {
        [] => {}
        [one] => return Err(format!("{one} is not a member")),
        some => return Err(format!("{} are not members", some.join(", "))),
    }
    if !aliases.is_empty() {
        return Ok(Reached::Aliases(aliases));
    }
    d.load_seen_keys(&users)?;
    for (name, role, account, at) in found {
        // under two names: one copy
        let there = hex::encode(account);
        if people.iter().any(|p| p.account == account) || had.iter().any(|h| h.account == there) {
            continue;
        }
        let verified = users.verified_mail_key(&st, &account);
        d.save_seen_keys(&users)?;
        if let Some(e) = verified.as_ref().err().filter(|e| Users::unreachable(e)) {
            eprintln!("mail: waits, the users service gave no answer: {e}");
            return Ok(Reached::Nobody);
        }
        let (gen, key) = verified.map_err(|e| format!("{name}: {e}"))?;
        if !at["mail"].is_null() && at["mail"]["key"].as_str() != Some(hex::encode(key).as_str()) {
            return Err(format!("the mail service holds another key for {name}: not sent"));
        }
        people.push(Person { name: name.clone(), role, account, gen, key });
    }
    // after the members: their copies are the quicker ones
    let left = out.into_iter().filter(|(n, _)| !had.iter().any(|h| h.name == *n));
    people.extend(left.map(|(name, role)| Person { name, role, account: Key::default(), gen: 0, key: Key::default() }));
    Ok(Reached::All(people))
}

/// Whom a message went to, whom Reply goes to, and Reply all where that is
/// more than one. Nobody in Bcc is answered by either, but where a sent mail
/// has no one else
pub(crate) fn people_of(d: &Device, account: &Key, e: &MailEntry, raw: &[u8]) -> (People, People, Option<People>) {
    if e.spam {
        return Default::default();
    }
    let short = |l: Vec<String>| l.iter().map(|n| address(d, n)).collect::<Vec<_>>();
    let there = message::people(raw);
    let there = People { to: short(there.to), cc: short(there.cc), bcc: short(there.bcc) };
    let mine: Vec<String> = d.addresses(account).iter().map(|n| n.to_lowercase()).collect();
    let mut met = std::collections::BTreeSet::new();
    let mut new = |l: Vec<String>, sent: bool| -> Vec<String> { l.into_iter().filter(|n| (sent || !mine.contains(n)) && met.insert(n.clone())).collect() };
    let (answer, all) = if e.sent {
        let all = People { to: new(there.to.clone(), true), cc: new(there.cc.clone(), true), bcc: vec![] };
        match (all.to.is_empty(), all.cc.is_empty()) {
            (true, true) => (People { bcc: there.bcc.clone(), ..People::default() }, None),
            (true, false) => (all, None),
            _ => (People { to: all.to.clone(), ..People::default() }, Some(all)),
        }
    } else {
        let from = new(if e.member || e.label == "removed" { vec![e.from.clone()] } else { short(message::answer_to(raw)) }, true);
        let to = [from.clone(), new(there.to.clone(), false)].concat();
        (People { to: from, ..People::default() }, Some(People { to, cc: new(there.cc.clone(), false), bcc: vec![] }))
    };
    let more = |a: &People| if e.sent { !a.cc.is_empty() } else { a.to.len() + a.cc.len() > 1 };
    (there, answer, all.filter(more))
}

// A copy of member mail this device sent: sealed to the account's own
// mail key of its current generation, signed by this device as the
// recipient's copy is, then opened and kept as any message is, as sent.
// Kept in the account's own files, so every device of it has it
#[allow(clippy::too_many_arguments)]
fn keep_sent(d: &Device, id: Id, account: &Key, signer: &Signer, me: &str, st: &State, copy: Summary, raw: &[u8]) -> Result<(), String> {
    let devices_of = |a: &Key| devices_in(Some(st), a);
    let opened = d.with_client(|c| {
        let (gen, keys) = c.ring().current();
        let public = mail_public(keys);
        let secret = secret_for(c.ring(), gen).ok_or("no mail key")?;
        let sealed = seal_for_member_as(id, &public, gen, account, signer, copy, raw).map_err(|e| format!("{e:?}"))?;
        let addresses = [me.to_string()];
        let mine = Me { public, addresses: &addresses, hold_keys: &[] };
        let opened = open_mail(&secret, &sealed, &mine, devices_of).map_err(|e| format!("{e:?}"))?;
        if opened.origin != Origin::Member(*account) {
            return Err("the copy did not open as this account's own".into());
        }
        Ok(opened)
    })?;
    file(d, account, entry_of(&spam::Filter::default(), &opened, Some(me), account), &opened.raw)
}

/// A message written here put into this account's own mail and its list, once
pub(crate) fn file(d: &Device, account: &Key, mut entry: Entry, raw: &[u8]) -> Result<(), String> {
    let said = [(entry.id.clone(), message::searched(raw))].into();
    // a send tried again: the copy is there
    if lists::here(d, &last_list(d, account)).is_ok_and(|(index, _)| index.all().iter().any(|e| e.id == entry.id)) {
        return Ok(());
    }
    // or it is there and the app stopped before it was listed: under this
    // message's own id, the same but for its date, so that one is listed
    let of = format!("mail/{}.", entry.id);
    let there = drafts::saves(d).names(&of)?.into_iter().find_map(|n| Some(n.strip_prefix(&of)?.strip_suffix(".eml")?.to_string()));
    match there {
        Some(hash) => entry.hash = hash,
        None => drafts::keep_whole(d, &message_file(&entry), raw)?,
    }
    words::seen(d, said);
    lists::change(d, |index| {
        index.add(entry.clone());
        Ok(())
    }).or_else(|e| {
        // the list cannot be read yet: held here until it can
        eprintln!("mail: the sent message is listed later: {e}");
        match d.with_client(|c| Ok(lists::hold_here(d, c, &last_list(d, account), [entry])))? {
            true => Ok(()),
            false => Err("this device could not list it under Sent".into()),
        }
    })
}

/// The app stopped right after a copy arrived, for a test
#[cfg(all(test, unix))]
pub(crate) mod stop {
    use super::Device;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::Mutex;
    type Then = Box<dyn FnOnce() -> Result<(), String> + Send>;
    // after how many copies, and what happens there, by the device's folder
    static AT: Mutex<BTreeMap<PathBuf, (usize, Then)>> = Mutex::new(BTreeMap::new());
    pub(crate) fn after(d: &Device, copies: usize) {
        then(d, copies, Box::new(|| Err("stopped".into())));
    }
    pub(crate) fn then(d: &Device, copies: usize, what: Then) {
        AT.lock().unwrap().insert(d.dir.clone(), (copies, what));
    }
    pub(super) fn here(d: &Device) -> Result<(), String> {
        let mut at = AT.lock().unwrap();
        let Some((n, _)) = at.get_mut(&d.dir) else { return Ok(()) };
        *n -= 1;
        if *n > 0 {
            return Ok(());
        }
        let (_, what) = at.remove(&d.dir).unwrap();
        drop(at);
        what()
    }
}
