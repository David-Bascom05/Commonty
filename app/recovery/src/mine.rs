//! The person's side: their contact named and ended, an ask refused, and the
//! apps' spaces kept as they want them (commonty_accounts_contacts::keep),
//! after a sync and behind the window.
use crate::choices::{self, Invite, Said, Stop};
use crate::{apps, unhex, Key, Known, Letter, APP};
use commonty_accounts::contacts::Put;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_contacts::decide::{App, Answer, Files, Switches, Thing};
use commonty_accounts_contacts::keep::{Now, Own, Signs, Space, Standing, ToBox, Took, Worker, FOLDER};
use commonty_accounts_worker::recovery_contacts::{who, Change, Named, Phase};
use commonty_accounts_worker::service::State;
use commonty_accounts_worker::wire::Signed;
use commonty_app_device::device::now;
use commonty_app_device::signin::Speak;
use commonty_app_device::sitting::Sitting;
use commonty_storage::client::Client;
use commonty_storage::crypto::random_bytes;
use commonty_storage::shared::SharedFile;
use commonty_storage_net::contacts_ask::At;
use ed25519_dalek::SigningKey;

/// How old what this device has of the others' changes may be: on older
/// answers it could let in again what another device just hid
const FRESH: u64 = 300;
/// An invitation not answered is sent again after this long
const AGAIN: u64 = 24 * 60 * 60;

struct Online<'a> {
    users: &'a Users,
    account: Key,
    device: &'a Speak<'a>,
}
impl Worker for Online<'_> {
    fn part(&self, app: &str, naming: u64, number: u64, part: Option<&Key>) -> Result<Took, String> {
        Ok(match self.users.put_contact_part(&self.account, self.device, app, naming, number, part)? {
            Put::Took => Took::Yes,
            Put::Newer(n) => Took::Newer(n),
        })
    }
}
impl Signs for Online<'_> {
    fn public(&self) -> Key {
        Speaker::public(self.device)
    }
    fn sign(&self, message: &[u8]) -> [u8; 64] {
        Speaker::sign(self.device, message)
    }
}

// the person's storage, while the device lends it: nothing more once the
// sitting is over
struct Storage<'a> {
    c: &'a mut Client,
    s: &'a Sitting,
    // whether something new waits to be sent to the boxes
    wrote: bool,
}
impl Storage<'_> {
    fn there(&self) -> Result<(), String> {
        if self.s.now() { Ok(()) } else { Err("locked".into()) }
    }
    fn has(&self, name: &str) -> Result<bool, String> {
        match self.c.resolve(name) {
            Ok(_) => Ok(true),
            Err(commonty_storage::Error::NotFound(_)) => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }
}
impl Files for Storage<'_> {
    fn shared(&mut self, path: &str) -> Result<SharedFile, String> {
        self.there()?;
        self.c.shared_file(path).map_err(|e| e.to_string())
    }
}
impl Own for Storage<'_> {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.there()?;
        self.wrote = true;
        self.c.put(name, bytes).map(drop).map_err(|e| e.to_string())
    }
    fn get(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.there()?;
        if self.has(name)? { self.c.get(name).map(Some).map_err(|e| e.to_string()) } else { Ok(None) }
    }
    fn remove(&mut self, name: &str) -> Result<(), String> {
        self.there()?;
        if self.has(name)? {
            self.c.delete(name).map(drop).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

// an app whose switch is off: nothing is asked of it
struct Off<'a>(&'a str);
impl App for Off<'_> {
    fn name(&self) -> &str {
        self.0
    }
    fn answers(&self) -> bool {
        false
    }
    fn folders(&self) -> Vec<String> {
        vec![]
    }
    fn things(&self) -> Result<Vec<String>, String> {
        Ok(vec![])
    }
    fn says(&self, _: &str) -> Result<Answer, String> {
        Ok(Answer::Out)
    }
    fn thing(&self, _: &str) -> Result<Thing, String> {
        Err("nothing of it".into())
    }
}

/// What the keeping of a space needs of the log. None: there is no contact
/// who answered
pub(crate) fn standing(st: &State, fleet: Key, account: &Key) -> Option<(Standing, Named)> {
    let c = st.contact(account);
    let d = c.named?;
    let (_, seal) = d.accepted?;
    let a = &st.signin.accounts[commonty_accounts_core::signin::find(&st.signin, account)?];
    let ways = a.ways.iter().map(|w| w.key).chain([a.root]).collect();
    // nothing stopped it while it asks or is open
    let stopped = matches!(d.phase, Phase::Idle { .. }).then_some(c.revision);
    Some((Standing { fleet, account: *account, storage: a.storage, naming: d.m, seal, ways, stopped }, d))
}

/// One pass over the person's own side
pub(crate) fn turn(s: &Sitting, st: &State) -> Result<(), String> {
    let (d, me) = (s.device(), s.device().account_key()?);
    let users = d.users()?;
    send_stop(s, st, &me)?;
    let Some(named) = st.contact(&me).named else { return leave(s) };
    if named.accepted.is_none() {
        return invite(s, &named, &me);
    }
    let Some((standing, _)) = standing(st, users.owner(), &me) else { return Ok(()) };
    let on = choices::read(s)?.switches();
    for app in apps() {
        if !s.now() {
            return Err("locked".into());
        }
        let due = s.memory(|k: &mut Known| k.due(app).then_some(k.changes)).flatten();
        if let Some(changes) = due {
            let now = keep(s, app, &on, &standing)?;
            if s.memory(|k: &mut Known| k.found(app, now, changes)) == Some(false) {
                d.sync_soon();
            }
            d.tell_page(APP);
        }
    }
    Ok(())
}

// one app's space brought to what the person wants. None: this device can't
// say of this app, and leaves it to one that can
fn keep(s: &Sitting, app: &str, on: &Switches, standing: &Standing) -> Result<Option<Now>, String> {
    let d = s.device();
    let wanted = on.account && on.apps.contains(app);
    let asked: Box<dyn App + '_> = match commonty_app_device::hooks::contact_app(d, app) {
        Some(a) if wanted && a.answers() => a,
        _ if wanted => return Ok(None),
        a => {
            a.map_or(Ok(()), |a| a.nobody())?;
            Box::new(Off(app))
        }
    };
    // before the app looks at what it has: a sync that ends after it did
    // would make an old look seem new
    if d.view_age().is_none_or(|age| age > FRESH) {
        d.sync_soon();
        return Ok(Some(Now::Waiting("this device has not synced just now".into())));
    }
    // what it has to make comes first; the rest of it with the next sync
    if wanted && asked.prepare()? {
        s.memory(|k: &mut Known| k.changes += 1);
    }
    // it looks now, with no client held
    asked.things()?;
    let users = d.users()?;
    let (found, wrote) = d.by(APP).with_client_lent(|c| {
        let key = c.device_key();
        let me = Speak(key.as_ref());
        let online = Online { users: &users, account: standing.account, device: &me };
        let stores = d.net.contact_boxes(c);
        let at: Vec<At> = stores.iter().map(|b| At { to: b, storage: standing.storage }).collect();
        let boxes: Vec<&dyn ToBox> = at.iter().map(|a| a as &dyn ToBox).collect();
        let mut own = Storage { c, s, wrote: false };
        let now = Space { app: asked.as_ref(), on, standing, device: &online, worker: &online, boxes: &boxes }.keep(&mut own)?;
        let wrote = own.wrote;
        c.save().map_err(|e| e.to_string())?;
        Ok((now, wrote))
    })?;
    // its pages go out with the next sync, which goes on from there
    if wrote && !matches!(found, Now::Kept { .. }) {
        d.sync_soon();
    }
    Ok(Some(found))
}

// no contact: what was made for one goes
fn leave(s: &Sitting) -> Result<(), String> {
    let d = s.device();
    let old: Vec<String> = d.with_client(|c| Ok(c.list().into_iter().map(|l| l.name).filter(|n| n.starts_with(FOLDER)).collect()))?;
    for n in old {
        d.saves(APP).delete(&n)?;
    }
    for a in apps().filter_map(|a| commonty_app_device::hooks::contact_app(d, a)) {
        a.nobody()?;
    }
    s.memory(|k: &mut Known| k.forget());
    Ok(())
}

// the invitation sent, and again each day until it is answered
fn invite(s: &Sitting, named: &Named, me: &Key) -> Result<(), String> {
    let all = choices::read(s)?;
    let Some((to, i)) = all.named(&named.key) else { return Ok(()) };
    if s.memory(|k: &mut Known| k.invited.is_some_and(|t| now() < t.saturating_add(AGAIN))) != Some(false) {
        return Ok(());
    }
    let letter = Letter { contact_of: hex::encode(me), secret: i.secret.clone(), salt: i.salt.clone() };
    commonty_app_device::hooks::write_friend(s.device(), &to, &serde_json::to_string(&letter).map_err(|e| e.to_string())?)?;
    s.memory(|k: &mut Known| k.invited = Some(now()));
    Ok(())
}

/// `to` is the contact from a week on, unless a device says no to it
pub(crate) fn name(s: &Sitting, to: &Key, days: u16) -> Result<(), String> {
    let d = s.device();
    let (me, users) = (d.account_key()?, d.users()?);
    if *to == me {
        return Err("Choose somebody else.".into());
    }
    if !commonty_app_device::hooks::friends(d)?.contains(to) {
        return Err("Choose one of your friends.".into());
    }
    let st = d.fresh_state()?;
    if st.contact(&me).named.is_some() {
        return Err("You have a recovery contact already. End that one first.".into());
    }
    let (one, salt) = (SigningKey::from_bytes(&random_bytes::<32>().map_err(|e| e.to_string())?), random_bytes::<32>().map_err(|e| e.to_string())?);
    let key = Speaker::public(&one);
    // kept first: without it nobody could ever answer
    let new = Invite { to: hex::encode(to), salt: hex::encode(salt), secret: hex::encode(one.to_bytes()), at: now() };
    choices::change(s, |c| {
        c.invites.insert(hex::encode(key), new);
        c.account = Some(Said { on: true, at: now().max(c.account.map_or(0, |a| a.at + 1)) });
    })?;
    let change = Change::Name { key, who: who(&users.owner(), &me, to, &salt), days };
    step(s, change)
}

/// The person opens it at once
pub(crate) fn open(s: &Sitting) -> Result<(), String> {
    step(s, Change::Open)
}

fn step(s: &Sitting, change: Change) -> Result<(), String> {
    let d = s.device();
    let (me, users, key) = (d.account_key()?, d.users()?, d.with_client(|c| Ok(c.device_key()))?);
    crate::raced(|| {
        let st = d.fresh_state()?;
        users.send_contact(users.sign_contact(&st, &me, &Speak(key.as_ref()), change)?)
    })?;
    d.fresh_state().map(drop)
}

/// "No" to an ask, what is open closed, or no contact any more: to each box
/// and into the log, whichever answers. One of them is enough for it to hold,
/// and the log gets it as soon as it answers
pub(crate) fn stop(s: &Sitting, end: bool) -> Result<(), String> {
    let d = s.device();
    let (me, users, key) = (d.account_key()?, d.users()?, d.with_client(|c| Ok(c.device_key()))?);
    let (st, heard) = match d.fresh_state() {
        Ok(st) => (st, true),
        Err(_) => (users.display_state().0, false),
    };
    let named = st.contact(&me).named.ok_or("You have no recovery contact.")?;
    let change = match named.phase {
        _ if end => Change::End,
        Phase::Asked { .. } => Change::No,
        Phase::Opened { .. } => Change::Close,
        Phase::Idle { .. } => return Err("Nobody is asking.".into()),
    };
    let one = users.sign_contact(&st, &me, &Speak(key.as_ref()), change)?;
    let bytes = serde_json::to_vec(&one).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes.clone()).map_err(|e| e.to_string())?;
    let seq = st.contact(&me).revision + 1;
    // kept before it is sent: this device goes on with it after a restart
    choices::change(s, |c| c.stop = Some(Stop { seq, end, step: text }))?;
    let storage = st.signin.accounts[commonty_accounts_core::signin::find(&st.signin, &me).ok_or("no such account")?].storage;
    let (stores, all) = d.with_client(|c| Ok((d.net.contact_boxes(c), c.cat.boxes.len())))?;
    let took = std::thread::scope(|t| {
        let at: Vec<_> = stores.iter().map(|b| t.spawn(|| At { to: b, storage }.told(&bytes))).collect();
        at.into_iter().map(|j| j.join()).filter(|r| matches!(r, Ok(Ok(())))).count()
    });
    let said = users.send_contact(one);
    s.memory(|k: &mut Known| k.all_due());
    d.sync_soon();
    match said {
        Ok(()) => d.fresh_state().map(drop),
        // those left are no majority, so what they have opens nothing
        Err(_) if all > 0 && took >= commonty_accounts_contacts::split::enough_took(all as u16) as usize => Ok(()),
        Err(e) if heard => Err(e),
        Err(_) => Err(format!("{took} of your {all} boxes have it. The rest when they answer.")),
    }
}

// a stop the log doesn't have yet
fn send_stop(s: &Sitting, st: &State, me: &Key) -> Result<(), String> {
    let all = choices::read(s)?;
    let Some(stop) = &all.stop else { return Ok(()) };
    let c = st.contact(me);
    if stop.seq > c.revision {
        let step: Signed = serde_json::from_str(&stop.step).map_err(|e| e.to_string())?;
        s.device().users()?.send_contact(step)?;
        return s.device().fresh_state().map(drop);
    }
    // its number went to another step: what it was to stop goes on, and it is
    // signed again. What came after it is the person's to answer anew
    let goes_on = c.named.is_some_and(|d| match d.phase {
        _ if stop.end => d.m < stop.seq,
        Phase::Asked { ask, .. } => ask < stop.seq,
        Phase::Opened { k, .. } => k < stop.seq,
        Phase::Idle { .. } => false,
    });
    if goes_on { self::stop(s, stop.end) } else { Ok(()) }
}

/// Which of the account's devices have an app that knows of this
pub(crate) fn old_apps(s: &Sitting, ways: &[Key]) -> Result<bool, String> {
    let known = choices::read(s)?;
    let devices: Vec<Key> = s.device().with_client(|c| Ok(c.account().devices().iter().map(|m| m.sign).collect()))?;
    Ok(devices.iter().any(|k| ways.contains(k) && !known.devices.contains_key(&hex::encode(k))))
}

/// Who the contact is, if this account's devices know
pub(crate) fn contact(s: &Sitting, named: &Named) -> Result<Option<Key>, String> {
    Ok(choices::read(s)?.named(&named.key).map(|(k, _)| k))
}

pub(crate) fn person(s: &str) -> Result<Key, String> {
    unhex(s).map_err(|_| "Which person?".into())
}
