//! The contact's side: an invitation answered with a key of one's own, asking,
//! and once it is open, looking and saving copies. Nothing here can change,
//! delete or send a thing of the person's.
use crate::{unhex, Key, Known, Letter, APP};
use commonty_accounts::contacts::Who;
use commonty_accounts::Speaker;
use commonty_accounts_contacts::deal::{self, Given};
use commonty_accounts_contacts::facts::{Facts, SCREEN, WHOLE};
use commonty_accounts_contacts::space::{Entry, Of};
use commonty_accounts_core::signin;
use commonty_accounts_worker::recovery_contacts::{who, Change, Named, Phase};
use commonty_accounts_worker::service::State;
use commonty_app_device::device::now;
use commonty_app_device::signin::Speak;
use commonty_app_device::sitting::Sitting;
use commonty_storage::boxes::PieceStore;
use commonty_storage::crypto::random_bytes;
use commonty_storage::shared::{self, RefReader, SharedFile};
use commonty_storage_net::config::place_id;
use commonty_storage_net::contacts::{shown_bytes, Shown};
use commonty_storage_net::contacts_ask::{files, At};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const FOLDER: &str = ".commonty/recovery/for/";
/// An invitation the log never named is let go after this long
const UNNAMED: u64 = 30 * 24 * 60 * 60;
/// What was opened is read from the boxes again after this long
const HELD: u64 = 60;
/// The most invitations of one person that wait
const MOST: usize = 8;

/// What this account holds as the contact of one person, never changed once
/// written. Two devices that answered one invitation each have a file: the
/// log says which of the keys counts
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Held {
    person: String,
    salt: String,
    /// the one-off key of the invitation, and the two made here
    invited: String,
    own: String,
    seal: String,
    at: u64,
}

fn signing(hex: &str) -> Result<SigningKey, String> {
    Ok(SigningKey::from_bytes(&unhex(hex)?))
}

impl Held {
    fn person(&self) -> Result<Key, String> {
        unhex(&self.person)
    }
    fn invited(&self) -> Result<SigningKey, String> {
        signing(&self.invited)
    }
    fn own(&self) -> Result<SigningKey, String> {
        signing(&self.own)
    }
    fn seal(&self) -> Result<crypto_box::SecretKey, String> {
        Ok(crypto_box::SecretKey::from_bytes(unhex(&self.seal)?))
    }
    // whether it is this one's key that the log goes by
    fn counts(&self, d: &Named) -> bool {
        self.own().is_ok_and(|k| d.contact() == Some(Speaker::public(&k)))
    }
}

fn held(s: &Sitting) -> Result<Vec<(String, Held)>, String> {
    let d = s.device();
    let names: Vec<String> = d.with_client(|c| Ok(c.list().into_iter().map(|l| l.name).filter(|n| n.starts_with(FOLDER)).collect()))?;
    let mut out = Vec::with_capacity(names.len());
    for n in names {
        // one that doesn't read hides no other
        match d.get_file(&n).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())) {
            Ok(h) => out.push((n, h)),
            Err(e) => eprintln!("recovery: what is held as somebody's contact doesn't read: {e}"),
        }
    }
    Ok(out)
}

/// A friend's words: if they are an invitation, kept with new keys of this
/// account's own. Answered only once storage has them (`turn`): a key lost
/// after that could not be made again
pub(crate) fn letter(s: &Sitting, from: &Key, text: &[u8]) -> Result<(), String> {
    let Ok(l) = serde_json::from_slice::<Letter>(text) else { return Ok(()) };
    if l.contact_of != hex::encode(from) || unhex(&l.secret).is_err() || unhex(&l.salt).is_err() {
        return Ok(());
    }
    let all = held(s)?;
    let theirs: Vec<_> = all.iter().filter(|(_, h)| h.person == l.contact_of).collect();
    if theirs.iter().any(|(_, h)| h.invited == l.secret) {
        return Ok(());
    }
    // one who sends more means no good by it
    if theirs.len() >= MOST {
        return Ok(());
    }
    let new = || random_bytes::<32>().map(hex::encode).map_err(|e| e.to_string());
    let h = Held { person: l.contact_of, salt: l.salt, invited: l.secret, own: new()?, seal: new()?, at: now() };
    let name = format!("{FOLDER}{}-{}", &h.person[..32], &hex::encode(Speaker::public(&h.own()?))[..32]);
    s.device().saves(APP).write(&name, &serde_json::to_vec(&h).map_err(|e| e.to_string())?)?;
    s.device().sync_soon();
    Ok(())
}

/// Whether anything here waits for the log
pub(crate) fn any(s: &Sitting) -> Result<bool, String> {
    s.device().with_client(|c| Ok(c.list().iter().any(|l| l.name.starts_with(FOLDER))))
}

/// Invitations the log names by now are answered; those nothing came of go
pub(crate) fn turn(s: &Sitting, st: &State) -> Result<(), String> {
    let d = s.device();
    let (me, users, key) = (d.account_key()?, d.users()?, d.with_client(|c| Ok(c.device_key()))?);
    // when the last sync that took things in began: what was written before it
    // went out with it
    let synced = d.view_age().map_or(0, |age| now().saturating_sub(age));
    for (name, h) in held(s)? {
        let person = h.person()?;
        let named = st.contact(&person).named;
        let invited = h.invited()?;
        match named.filter(|n| n.key == Speaker::public(&invited)) {
            Some(n) if n.accepted.is_none() => {
                // only to who it was for, and once the keys are in storage
                let salt = unhex(&h.salt)?;
                if n.who != who(&users.owner(), &person, &me, &salt) || h.at >= synced || d.saves(APP).kept(&name)?.is_some() {
                    continue;
                }
                let shown = Who { account: me, salt, device: &Speak(key.as_ref()) };
                users.accept_contact(&person, &invited, &h.own()?, h.seal()?.public_key().as_bytes(), &shown)?;
                d.fresh_state()?;
                d.tell_page(APP);
            }
            Some(n) if h.counts(&n) => {}
            _ if now() > h.at.saturating_add(UNNAMED) => d.saves(APP).delete(&name)?,
            _ => {}
        }
    }
    Ok(())
}

/// Whom this account is the contact of, as the log has it
pub(crate) fn all(s: &Sitting, st: &State) -> Result<Vec<(Key, Named)>, String> {
    let mut out: Vec<(Key, Named)> = vec![];
    for (_, h) in held(s)? {
        let person = h.person()?;
        if let Some(n) = st.contact(&person).named.filter(|n| h.counts(n)) {
            out.push((person, n));
        }
    }
    out.sort_by_key(|p| p.0);
    Ok(out)
}

fn mine(s: &Sitting, st: &State, person: &Key) -> Result<(Held, Named), String> {
    let named = st.contact(person).named.ok_or("You are not their recovery contact.")?;
    let h = held(s)?.into_iter().map(|(_, h)| h).find(|h| h.person() == Ok(*person) && h.counts(&named));
    Ok((h.ok_or("You are not their recovery contact.")?, named))
}

fn act(s: &Sitting, person: &Key, h: &Held, change: Change) -> Result<(), String> {
    let d = s.device();
    let (me, users, key) = (d.account_key()?, d.users()?, d.with_client(|c| Ok(c.device_key()))?);
    let (own, device) = (h.own()?, Speak(key.as_ref()));
    let shown = Who { account: me, salt: unhex(&h.salt)?, device: &device };
    crate::raced(|| users.contact_act(person, &own, &shown, change))?;
    d.fresh_state().map(drop)
}

/// The contact asks: the person is told, and the wait begins
pub(crate) fn ask(s: &Sitting, person: &Key) -> Result<(), String> {
    let st = s.device().fresh_state()?;
    let (h, n) = mine(s, &st, person)?;
    let Phase::Idle { not_before } = n.phase else { return Err("You asked already.".into()) };
    if s.device().users()?.worker_time()? < not_before.max(n.counts_from()) {
        return Err("You can't ask yet.".into());
    }
    act(s, person, &h, Change::Ask)
}

/// What was opened of one app of one person's
pub(crate) struct Opened {
    at: u64,
    pub entries: Vec<Entry>,
    reader: RefReader,
}

/// What `person` lets this account see of `app`; None: nothing of it is in.
/// The wait over, it is opened first
pub(crate) fn opened(s: &Sitting, person: &Key, app: &'static str) -> Result<Option<Arc<Opened>>, String> {
    let d = s.device();
    let (me, users) = (d.account_key()?, d.users()?);
    let before = s.memory(|k: &mut Known| k.opened.get(&(*person, app)).cloned()).ok_or("locked")?;
    if let Some(o) = before.filter(|o| now() < o.at.saturating_add(HELD)) {
        return Ok(Some(o));
    }
    let mut st = d.fresh_state()?;
    let (h, mut n) = mine(s, &st, person)?;
    // by the Worker's time, which decides it: this device's may be wrong
    if n.due().is_some_and(|t| users.worker_time().is_ok_and(|now| now >= t)) {
        act(s, person, &h, Change::Take)?;
        st = d.fresh_state()?;
        n = st.contact(person).named.ok_or("You are not their recovery contact.")?;
    }
    if n.opened().is_none() {
        return Err("It is not open.".into());
    }
    let a = &st.signin.accounts[signin::find(&st.signin, person).ok_or("no such account")?];
    let storage = a.storage;
    let key = d.with_client(|c| Ok(c.device_key()))?;
    let device = Speak(key.as_ref());
    let shown_who = Who { account: me, salt: unhex(&h.salt)?, device: &device };
    let (own, seal) = (h.own()?, h.seal()?);
    let Some(worker) = users.take_contact_part(person, &own, &shown_who, app, n.m)? else { return Ok(None) };
    let msg = shown_bytes(&users.owner(), person, n.m, &Speaker::public(&device));
    let shown = Shown { naming: n.m, proof: shown_who.proof(&users.owner(), person, &msg), signature: hex::encode(Speaker::sign(&own, &msg)) };
    let boxes = d.with_client(|c| Ok(d.net.boxes_as_contact(c)))?;
    let gave: Vec<_> = std::thread::scope(|t| {
        let asked: Vec<_> = boxes.iter().map(|b| t.spawn(|| At { to: b.as_ref(), storage }.take(app, &shown))).collect();
        asked.into_iter().map(|j| j.join().unwrap_or_else(|_| Err("a box was not asked".into()))).collect()
    });
    let mut why = None;
    let gave: Vec<_> = gave.into_iter().filter_map(|g| g.map_err(|e| why = Some(e)).ok()).collect();
    let of = Of { fleet: users.owner(), account: *person, naming: n.m, app: app.into() };
    let may = |k: &Key| *k == a.root || a.ways.iter().any(|w| w.key == *k);
    let root = deal::open(&of, &Given { boxes: &gave, worker, seal: &seal }, &may).map_err(|e| match why {
        // a box reads the log every five minutes, and counts the wait itself
        Some(w) => format!("The boxes don't give it yet. Try again in some minutes. ({w})"),
        None => e,
    })?;
    let reader = RefReader::new(storage, boxes.iter().map(|b| (place_id(&b.key), files(b.clone() as Arc<dyn PieceStore>, &storage))).collect());
    let entries = deal::entries(&storage, &root, &mut |f| reader.read(f).map_err(|e| e.to_string()))?;
    let o = Arc::new(Opened { at: now(), entries, reader });
    s.memory(|k: &mut Known| k.opened.insert((*person, app), o.clone())).ok_or("locked")?;
    Ok(Some(o))
}

impl Opened {
    #[cfg(test)]
    pub fn older(&mut self, secs: u64) {
        self.at -= secs;
    }

    pub fn find(&self, thing: &str) -> Result<&Entry, String> {
        self.entries.iter().find(|e| e.name == thing).ok_or_else(|| "That is no longer there.".into())
    }

    /// Its picture of a screen's size, else the thing itself
    pub fn shown(self: &Arc<Self>, app: &str, e: &Entry, most: u64) -> Result<Option<Vec<u8>>, String> {
        if let Some(f) = Self::file(e, SCREEN) {
            return self.read(f, most).map(Some);
        }
        let Some(whole) = self.whole(app, e)? else { return Ok(None) };
        let mut out = vec![];
        std::io::Read::read_to_end(&mut std::io::Read::take(whole, most + 1), &mut out).map_err(|e| e.to_string())?;
        if out.len() as u64 > most { Err(TOO_LARGE.into()) } else { Ok(Some(out)) }
    }

    /// The file itself, as the person knows it; None: it is a record
    fn whole(self: &Arc<Self>, app: &str, e: &Entry) -> Result<Option<Box<dyn std::io::Read>>, String> {
        let Some(f) = Self::file(e, WHOLE) else { return Ok(None) };
        let size = shared::length(f).map_err(|e| e.to_string())?;
        commonty_app_device::hooks::contact_copy(app, Box::new(Reads { o: self.clone(), f: f.clone(), at: 0, size, part: Default::default() })).map(Some)
    }

    pub fn file<'a>(e: &'a Entry, role: &str) -> Option<&'a SharedFile> {
        e.files.iter().find(|f| f.0 == role).map(|f| &f.1)
    }

    pub fn read(&self, f: &SharedFile, most: u64) -> Result<Vec<u8>, String> {
        if shared::length(f).map_err(|e| e.to_string())? > most {
            return Err(TOO_LARGE.into());
        }
        self.reader.read(f).map_err(|e| e.to_string())
    }
}

const TOO_LARGE: &str = "It is too large to show. Save a copy.";

// a file read from the boxes as it goes
struct Reads {
    o: Arc<Opened>,
    f: SharedFile,
    at: u64,
    size: u64,
    part: std::io::Cursor<Vec<u8>>,
}
impl std::io::Read for Reads {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        const PART: u64 = 4 << 20;
        let n = std::io::Read::read(&mut self.part, buf)?;
        if n > 0 || buf.is_empty() || self.at == self.size {
            return Ok(n);
        }
        let len = PART.min(self.size - self.at);
        let bytes = self.o.reader.range(&self.f, self.at, len).map_err(|e| std::io::Error::other(e.to_string()))?;
        if bytes.len() as u64 != len {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        self.at += len;
        self.part = std::io::Cursor::new(bytes);
        std::io::Read::read(&mut self.part, buf)
    }
}

/// A copy of one thing among this account's own files, in a folder of the
/// person's name. What it is called there
pub(crate) fn save(s: &Sitting, folder: &str, o: &Arc<Opened>, app: &str, thing: &str) -> Result<String, String> {
    let e = o.find(thing)?;
    let facts = Facts::read(&e.facts);
    let d = s.device();
    let name = format!("{folder}/{}", facts.file_name());
    let place = d.with_client(|c| d.place(c, &name))?;
    let text: String;
    let mut bytes: Box<dyn std::io::Read> = match o.whole(app, e)? {
        Some(b) => b,
        // a record: what there is to read of it
        None => {
            text = facts.more.iter().map(|(k, v)| format!("{k}: {v}\n")).collect();
            Box::new(text.as_bytes())
        }
    };
    d.by(APP).take_new_file(&place, &mut *bytes)?;
    Ok(name)
}
