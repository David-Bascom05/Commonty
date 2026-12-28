//! "Continue with ChatGPT" (docs/design/ai.md, ChatGPT): the sign-in in the
//! person's own browser, its tokens, and the answers. The refresh token is
//! sealed as a provider key is (keys.rs), under this device's own name in the
//! account: OpenAI gives a new one for each used, so no two devices share one.
//! The access token is only in the sitting's memory. Neither is in the page,
//! an error or a log.
use crate::{ai, copies, held, keys, names, purge, tell, this_device, Brief, Https, APP};
use commonty_ai::chat::new_id;
use commonty_ai::chatgpt::{self as api, reach, Came, Fail, No, SignIn, Tokens, Why, ID, NAME};
use commonty_ai::provider::{Http, Key};
use commonty_ai::runtime::backend::{Done, Event, Flow, Job};
use commonty_app_device::device::{now, Device};
use commonty_app_device::saves::{NotSaved, Stamp};
use commonty_app_device::sitting::{OfSitting, Sitting};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const FOLDER: &str = "ai/chatgpt/";
/// How long the browser's answer is waited for
const WAITED: Duration = Duration::from_secs(600);
const LEFT: &str = "OpenAI has not confirmed that your ChatGPT sign-ins ended. Disconnect Commonty in ChatGPT's settings";
const AGAIN: &str = "Sign in with ChatGPT again";

/// What this device keeps of it, sealed with the account's files
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Kept {
    /// this device at OpenAI, the same for every sign-in
    host: String,
    /// the app's id there, given at the first sign-in
    client: Option<String>,
    /// the refresh token, sealed with a salt of its own; none: signed out
    key: Option<Key>,
    email: Option<String>,
    /// the person saw whose account it is and said yes: used only from then on
    accepted: bool,
    /// sign-ins that are over here, until OpenAI has confirmed that they are there
    ending: Vec<Ending>,
    /// salts of sign-ins that are over, until storage has let them go
    over: Vec<String>,
    /// devices removed from the account while they had a sign-in
    removed: Vec<Removed>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Ending {
    key: Key,
    client: String,
    /// OpenAI was asked and did not confirm it
    #[serde(default)]
    tried: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Removed {
    /// its record's name
    name: String,
    /// the person was told what is theirs to do
    seen: bool,
}

impl Kept {
    /// The sign-in is over here: nothing uses it from now on
    fn end(&mut self) {
        self.accepted = false;
        self.email = None;
        if let Some((key, client)) = self.key.take().zip(self.client.clone()) {
            self.ending.push(Ending { key, client, tried: false });
        }
    }
}

/// Of this sitting only
#[derive(Default)]
struct Now {
    access: Option<(Arc<Zeroizing<String>>, Instant)>,
    /// the sign-in waiting for the browser; set, it is given up
    waiting: Option<Arc<AtomicBool>>,
    /// why the last sign-in did not work
    said: Option<String>,
    /// the last answer that was not known here: its line, and what the person can copy. Kept nowhere else
    unknown: Option<(String, String)>,
}

impl OfSitting for Now {
    const APP: &'static str = APP;
}

fn read(d: &Device, name: &str) -> Result<(Kept, Option<Stamp>), String> {
    let (all, on) = copies(d, name)?;
    // only this device writes it: the newest is the one
    let kept = match all.first() {
        Some(b) => serde_json::from_slice(b).map_err(|_| "what is kept of ChatGPT cannot be read")?,
        None => Kept::default(),
    };
    Ok((kept, on))
}

fn own(d: &Device) -> Result<String, String> {
    Ok(format!("{FOLDER}{}", this_device(d)?))
}

/// Changed on the very version read; changed by another thread meanwhile, read and changed again
fn change(d: &Device, mut to: impl FnMut(&mut Kept)) -> Result<Kept, String> {
    let name = own(d)?;
    commonty_app_core::apps::declared(APP, &name)?;
    loop {
        let (mut k, on) = read(d, &name)?;
        to(&mut k);
        match d.saves(APP).save_now(&name, &serde_json::to_vec(&k).map_err(|e| e.to_string())?, on) {
            Ok(_) => return Ok(k),
            Err(NotSaved::Changed) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn sitting(d: &Device) -> Result<Sitting, String> {
    d.this_sitting().ok_or_else(|| "locked".into())
}

fn signed_in(d: &Device) -> bool {
    own(d).and_then(|n| read(d, &n)).is_ok_and(|(k, _)| k.key.is_some() && k.accepted)
}

/// The line for the person; what they can copy of it stays for this sitting
fn told(d: &Device, why: Why) -> String {
    if let (Some(details), Some(s)) = (why.details, d.this_sitting()) {
        s.memory(|n: &mut Now| n.unknown = Some((why.words.clone(), details)));
        tell(&json!({ "local": true }));
    }
    why.words
}

/// As the page may see it
pub fn state(d: &Device) -> Value {
    let kept = own(d).and_then(|n| read(d, &n)).map(|(k, _)| k).unwrap_or_default();
    let (waiting, said, unknown) = d.this_sitting().and_then(|s| s.memory(|n: &mut Now| (n.waiting.is_some(), n.said.clone(), n.unknown.clone()))).unwrap_or_default();
    let there = kept.key.is_some();
    json!({
        "signedIn": there && kept.accepted, "confirm": there && !kept.accepted, "email": kept.key.and(kept.email), "waiting": waiting, "said": said,
        "unknown": unknown.map(|(line, details)| json!({ "line": line, "details": details })),
        "unconfirmed": kept.ending.iter().any(|e| e.tried), "removed": kept.removed.iter().any(|r| !r.seen),
    })
}

/// The address for the person's browser, and the wait for what it brings back
pub fn sign_in(d: &Device) -> Result<String, String> {
    let s = sitting(d)?;
    let kept = change(d, |k| {
        if k.host.is_empty() {
            k.host = api::new_host().unwrap_or_default();
        }
    })?;
    if kept.host.is_empty() {
        return Err("no random numbers on this device".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    // pressed again: the one before is given up, and its port is free
    let before = s.memory(|n: &mut Now| {
        n.said = None;
        n.unknown = None;
        n.waiting.replace(stop.clone())
    });
    if let Some(before) = before.ok_or("locked")? {
        before.store(true, Ordering::SeqCst);
    }
    let began = (|| {
        let l = listener()?;
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        let one = SignIn::new(kept.client.clone(), port)?;
        let url = one.address(&reach(), &kept.host);
        let mine = stop.clone();
        if !d.behind(APP, move |s| wait(s, l, port, &one, &mine)) {
            return Err("locked".to_string());
        }
        Ok(url)
    })();
    if let Err(why) = &began {
        // it stays on the page
        done(&s, &stop, Some(why.clone()));
    }
    began
}

/// OpenAI's answer comes to this port or not at all
fn listener() -> Result<TcpListener, String> {
    // the sign-in given up just now lets go of it in a moment
    let until = Instant::now() + Duration::from_secs(2);
    loop {
        match TcpListener::bind(("127.0.0.1", api::PORT)) {
            Ok(l) => return Ok(l),
            Err(e) if e.kind() != std::io::ErrorKind::AddrInUse => return Err(e.to_string()),
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return Err(format!("Another program uses port {}, which the ChatGPT sign-in needs. Close it, then sign in", api::PORT)),
        }
    }
}

/// Whether this was still the sign-in under way; it no longer is
fn done(s: &Sitting, stop: &Arc<AtomicBool>, said: Option<String>) -> bool {
    s.memory(|n: &mut Now| {
        let mine = n.waiting.as_ref().is_some_and(|w| Arc::ptr_eq(w, stop));
        if mine {
            n.waiting = None;
            n.said = said;
        }
        mine
    })
    .unwrap_or(false)
}

pub fn cancel(d: &Device) -> Result<Value, String> {
    if let Some(Some(w)) = sitting(d)?.memory(|n: &mut Now| n.waiting.take()) {
        w.store(true, Ordering::SeqCst);
    }
    Ok(json!({ "ok": true }))
}

fn wait(s: &Sitting, l: TcpListener, port: u16, one: &SignIn, stop: &Arc<AtomicBool>) {
    let began = Instant::now();
    let on = || s.now() && !stop.load(Ordering::SeqCst);
    let came = loop {
        if !on() {
            return;
        }
        if began.elapsed() > WAITED {
            break Came::Refused("The sign-in was not finished in the browser".into());
        }
        match l.accept() {
            // the address could be read from the browser's start command: another user of
            // this computer does not finish it with an account of theirs
            Ok((_, peer)) if !by_this_user(peer, port) => {}
            Ok((c, _)) => match visit(c, port, one) {
                Came::Other => {}
                came => break came,
            },
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    // one answer, and nothing listens any more
    drop(l);
    let result = match came {
        Came::Code { code, client } => match one.finish(&Https, &reach(), &code, &client) {
            Ok(t) if s.now() => {
                let given_up = !on();
                let kept = keep(s, t, client);
                if given_up {
                    // what came is given back
                    if let Err(e) = kept.and_then(|()| sign_out(s.device()).map(drop)) {
                        eprintln!("AI: a sign-in given up is not ended yet: {e}");
                    }
                    return;
                }
                kept
            }
            // locked meanwhile: nothing can be kept to try again
            Ok(t) => {
                if let Some(r) = t.refresh {
                    api::revoke(&Brief, &reach(), &client, &r);
                }
                return;
            }
            Err(No::Refused(why) | No::Now(why)) => Err(told(s.device(), why)),
        },
        Came::Refused(why) => Err(told(s.device(), why)),
        Came::Other => return,
    };
    if done(s, stop, result.as_ref().err().cloned()) {
        tell(&match result {
            Ok(()) => json!({ "local": true, "chatgpt": true }),
            Err(why) => json!({ "local": true, "error": why }),
        });
    }
}

#[cfg(target_os = "linux")]
fn by_this_user(peer: SocketAddr, port: u16) -> bool {
    crate::endpoint::same_user(peer, port)
}

/// Not known here: the person sees whose account it is before it is used (`accept`)
#[cfg(not(target_os = "linux"))]
fn by_this_user(_: SocketAddr, _: u16) -> bool {
    true
}

/// One visit to the callback. It is answered with a page of a few words, and nothing of it is kept
fn visit(mut c: TcpStream, port: u16, one: &SignIn) -> Came {
    let until = Instant::now() + Duration::from_secs(2);
    let mut head = vec![];
    let mut some = [0; 4096];
    let _ = c.set_nonblocking(false);
    let _ = c.set_write_timeout(Some(Duration::from_secs(2)));
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || head.len() > 32 * 1024 || c.set_read_timeout(Some(left)).is_err() {
            return Came::Other;
        }
        match c.read(&mut some) {
            Ok(n) if n > 0 => head.extend_from_slice(&some[..n]),
            _ => return Came::Other,
        }
    }
    let head = String::from_utf8_lossy(&head);
    let mut lines = head.split("\r\n");
    let mut asked = lines.next().unwrap_or("").split(' ');
    let host = lines.take_while(|l| !l.is_empty()).filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("host")).map(|(_, v)| v.trim().to_string());
    let came = match (asked.next(), asked.next()) {
        (Some("GET"), Some(target)) if host.as_deref() == Some(&format!("127.0.0.1:{port}")) => one.came(target),
        _ => Came::Other,
    };
    let (status, words) = match &came {
        Came::Other => ("404 Not Found", "Not found"),
        Came::Refused(_) => ("200 OK", "Not signed in. Commonty says why."),
        Came::Code { .. } => ("200 OK", "Go back to Commonty."),
    };
    let page = format!("<!doctype html><meta charset=utf-8><title>Commonty</title><p>{words}</p>");
    let _ = write!(c, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}", page.len());
    came
}

fn remember(s: &Sitting, t: &Tokens) -> Option<Arc<Zeroizing<String>>> {
    let access = Arc::new(Zeroizing::new(t.access.clone()));
    // a minute early, so none ends on its way
    let until = Instant::now() + Duration::from_secs(t.lasts.saturating_sub(60));
    s.memory(|n: &mut Now| n.access = Some((access.clone(), until)))?;
    Some(access)
}

/// A token this device could not keep is not left behind at OpenAI: it is ended, and that is said
fn not_kept(why: &str, client: &str, refresh: &str) -> String {
    format!("This device could not keep the ChatGPT sign-in ({why}). {}", api::given_back(&Brief, &reach(), client, refresh))
}

fn keep(s: &Sitting, t: Tokens, client: String) -> Result<(), String> {
    let d = s.device();
    let secret = t.refresh.clone().ok_or("no way to stay signed in")?;
    let key = Key { id: new_id(), provider: ID.into(), name: NAME.into(), secret: secret.clone(), base: None, removed: None, added: now() };
    let saved = keys::seal(d, &key).and_then(|sealed| {
        change(d, |k| {
            k.end();
            k.client = Some(client.clone());
            k.key = Some(sealed.clone());
            k.email = t.email.clone();
        })
    });
    saved.map_err(|e| not_kept(&e, &client, &secret))?;
    remember(s, &t).ok_or("locked")?;
    d.behind(APP, |s| end_over(s.device()));
    Ok(())
}

/// The account that came is the person's: used from now on
pub fn accept(d: &Device) -> Result<Value, String> {
    change(d, |k| k.accepted = k.key.is_some())?;
    Ok(json!({ "ok": true }))
}

/// OpenAI ended it: nothing is left to end there
fn forget(d: &Device) -> Result<(), String> {
    if let Some(s) = d.this_sitting() {
        s.memory(|n: &mut Now| n.access = None);
    }
    change(d, |k| {
        k.over.extend(k.key.take().map(|k| k.id));
        k.email = None;
        k.accepted = false;
    })?;
    d.behind(APP, |s| clear(s.device()));
    Ok(())
}

/// Signed out on this device, at once and with no network; at OpenAI behind, tried until it is confirmed
pub fn sign_out(d: &Device) -> Result<Value, String> {
    if let Some(s) = d.this_sitting() {
        s.memory(|n: &mut Now| (n.access, n.unknown) = (None, None));
    }
    change(d, Kept::end)?;
    d.behind(APP, |s| end_over(s.device()));
    Ok(json!({ "ok": true }))
}

/// Told what is left to do in ChatGPT's settings
pub fn seen(d: &Device) -> Result<Value, String> {
    change(d, |k| k.removed.iter_mut().for_each(|r| r.seen = true))?;
    Ok(json!({ "ok": true }))
}

/// An access token that still lasts, and is not `spent`
fn access(d: &Device, spent: Option<&str>) -> Result<Arc<Zeroizing<String>>, String> {
    let s = sitting(d)?;
    if !signed_in(d) {
        return Err(AGAIN.into());
    }
    let there = || s.memory(|n: &mut Now| n.access.clone()).flatten().filter(|(t, until)| *until > Instant::now() && Some(t.as_str()) != spent).map(|(t, _)| t);
    if let Some(t) = there() {
        return Ok(t);
    }
    // one at a time: a refresh token is spent once
    let _one = held(&ai().refreshing);
    if let Some(t) = there() {
        return Ok(t);
    }
    let name = own(d)?;
    let (mut kept, on) = read(d, &name)?;
    let (Some(sealed), Some(client), true) = (kept.key.clone(), kept.client.clone(), kept.accepted) else { return Err(AGAIN.into()) };
    // ended from another device, as the account was closed
    if over(d, &sealed) {
        forget(d)?;
        tell(&json!({ "local": true }));
        return Err(AGAIN.into());
    }
    let key = keys::open(d, &sealed).ok_or(AGAIN)?;
    // made ready before the old one is spent: a lock meanwhile keeps the new one too
    let sealing = keys::sealing_of(d, &sealed)?;
    let t = match api::refresh(&Https, &reach(), &client, &key.secret) {
        Ok(t) => t,
        Err(No::Now(why)) => return Err(told(d, why)),
        Err(No::Refused(why)) => {
            forget(d)?;
            told(d, Why { words: AGAIN.into(), ..why });
            tell(&json!({ "local": true }));
            return Err(AGAIN.into());
        }
    };
    if let Some(fresh) = &t.refresh {
        let saved = keys::seal_with(&sealing, &Key { secret: fresh.clone(), ..sealed }).and_then(|new| {
            kept.key = Some(new.clone());
            replaced(d, &name, &kept, &new, on)
        });
        match saved {
            Ok(Place::InUse) => {}
            Ok(Place::Ending) => return Err(AGAIN.into()),
            Ok(Place::None) => {
                api::given_back(&Brief, &reach(), &client, fresh);
                return Err(AGAIN.into());
            }
            Err(e) => return Err(not_kept(&e, &client, fresh)),
        }
    }
    remember(&s, &t).ok_or_else(|| "locked".into())
}

/// Where a new token took the spent one's place
enum Place {
    InUse,
    /// signed out meanwhile: it is what is left to end
    Ending,
    None,
}

/// `kept`, with `new` in it, saved over the version `on`; changed meanwhile, only the token in it is
fn replaced(d: &Device, name: &str, kept: &Kept, new: &Key, on: Option<Stamp>) -> Result<Place, String> {
    match d.saves(APP).save_now(name, &serde_json::to_vec(kept).map_err(|e| e.to_string())?, on) {
        Ok(_) => return Ok(Place::InUse),
        Err(NotSaved::Changed) => {}
        Err(e) => return Err(e.to_string()),
    }
    let k = change(d, |k| {
        for had in k.key.iter_mut().chain(k.ending.iter_mut().map(|e| &mut e.key)).filter(|had| had.id == new.id) {
            *had = new.clone();
        }
    })?;
    Ok(if k.key.is_some_and(|k| k.id == new.id) {
        Place::InUse
    } else if k.ending.iter().any(|e| e.key.id == new.id) {
        Place::Ending
    } else {
        Place::None
    })
}

/// `f` with a token; one no longer taken is replaced, once
fn with_token<T>(d: &Device, mut f: impl FnMut(&str) -> Result<T, Fail>) -> Result<T, String> {
    let t = access(d, None)?;
    match f(&t) {
        Ok(v) => Ok(v),
        Err(Fail::Said(why)) => Err(told(d, why)),
        Err(Fail::Token(_)) => match f(&access(d, Some(&t))?) {
            Ok(v) => Ok(v),
            Err(Fail::Said(why) | Fail::Token(why)) => Err(told(d, why)),
        },
    }
}

/// A chat of ChatGPT's is not begun while signed out; nothing else answers in its place
pub fn ready(d: &Device) -> Result<(), String> {
    if signed_in(d) { Ok(()) } else { Err("Sign in with ChatGPT first".into()) }
}

pub fn models(d: &Device) -> Result<Value, String> {
    let all = with_token(d, |t| api::models(&Https, &reach(), t))?;
    Ok(json!({ "models": all.iter().map(|(m, _)| m).collect::<Vec<_>>(), "named": all.iter().cloned().collect::<std::collections::BTreeMap<_, _>>() }))
}

pub fn run(d: &Device, http: &dyn Http, model: &str, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Option<String>), String> {
    with_token(d, |t| api::run(http, &reach(), t, model, job, out))
}

/// The salts of sign-ins that are over, taken from storage with their history
pub fn clear(d: &Device) {
    let cleared = (|| {
        let over = read(d, &own(d)?)?.0.over;
        if over.is_empty() {
            return Ok(());
        }
        purge(d, &over.iter().map(|id| format!("{}{id}", keys::SALTS)).collect::<Vec<_>>())?;
        change(d, |k| k.over.retain(|id| !over.contains(id))).map(drop)
    })();
    if let Err(e) = cleared {
        let e: String = e;
        eprintln!("AI: a sign-in that is over is not cleared yet: {e}");
    }
}

/// Every sign-in that is over is ended at OpenAI too: this device's, and those of devices removed from the
/// account. One not confirmed is kept, and tried again after the next unlock or sync
pub fn end_over(d: &Device) {
    let _one = held(&ai().ending);
    // a refresh under way first: its token is then the one to end
    drop(held(&ai().refreshing));
    for (what, ended) in [("a sign-in that is over", end_own(d)), ("a removed device's sign-in", end_removed(d))] {
        if let Err(e) = ended {
            eprintln!("AI: {what} is not ended yet: {e}");
        }
    }
    clear(d);
}

/// Its salt is gone from the account, which is only done to one OpenAI has confirmed the end of
fn over(d: &Device, k: &Key) -> bool {
    matches!(d.saves(APP).read(&format!("{}{}", keys::SALTS, k.id)), Ok(None))
}

/// Whether OpenAI confirmed the end of `e`
fn ended(d: &Device, e: &Ending) -> bool {
    over(d, &e.key) || keys::open(d, &e.key).is_some_and(|k| api::revoke(&Brief, &reach(), &e.client, &k.secret))
}

fn end_own(d: &Device) -> Result<(), String> {
    let left = read(d, &own(d)?)?.0.ending;
    if left.is_empty() {
        return Ok(());
    }
    for e in left {
        let yes = ended(d, &e);
        // not changed for nothing: each change is one more version to sync
        if !yes && e.tried {
            continue;
        }
        change(d, |k| {
            if yes {
                k.ending.retain(|x| x.key.id != e.key.id);
                if !k.over.contains(&e.key.id) {
                    k.over.push(e.key.id.clone());
                }
            } else {
                k.ending.iter_mut().filter(|x| x.key.id == e.key.id).for_each(|x| x.tried = true);
            }
        })?;
    }
    tell(&json!({ "local": true }));
    Ok(())
}

/// The sign-ins in a device's record, those it could not end itself among them
fn sign_ins(kept: &Kept) -> Vec<Ending> {
    let now = kept.key.clone().zip(kept.client.clone()).map(|(key, client)| Ending { key, client, tried: false });
    kept.ending.iter().cloned().chain(now).collect()
}

/// A device removed from the account cannot sign itself out: another one of the account's ends its sign-in, and
/// only then takes it from storage. It may have a newer token than the one that came here: the person is told
fn end_removed(d: &Device) -> Result<(), String> {
    let there = names(d, FOLDER)?;
    let gone: Vec<String> = d.with_client(|c| Ok(c.devices().into_iter().filter(|x| x.2 && !x.3).map(|x| format!("{FOLDER}{:016x}", x.0)).collect()))?;
    for name in gone.into_iter().filter(|n| there.contains(n)) {
        let (kept, _) = read(d, &name)?;
        let all = sign_ins(&kept);
        if !all.is_empty() && !read(d, &own(d)?)?.0.removed.iter().any(|r| r.name == name) {
            change(d, |k| {
                if !k.removed.iter().any(|r| r.name == name) {
                    k.removed.push(Removed { name: name.clone(), seen: false });
                }
            })?;
            tell(&json!({ "local": true, "removed": true }));
        }
        // every one is asked for, also after one that is not confirmed
        if all.iter().filter(|e| !ended(d, e)).count() > 0 {
            eprintln!("AI: OpenAI did not confirm yet that a removed device's sign-in ended");
            continue;
        }
        let mut files: Vec<String> = kept.over.iter().chain(all.iter().map(|e| &e.key.id)).map(|id| format!("{}{id}", keys::SALTS)).collect();
        files.push(name);
        purge(d, &files)?;
    }
    Ok(())
}

/// The account is closed: the sign-ins of all its devices end. What the person has to do themself, if OpenAI
/// did not confirm one; it is tried again after the next unlock
pub fn end_all(d: &Device) -> Option<String> {
    let taken = (|| {
        if let Some(s) = d.this_sitting() {
            s.memory(|n: &mut Now| n.access = None);
        }
        let mine = own(d)?;
        let mut others = vec![];
        for name in names(d, FOLDER)?.into_iter().filter(|n| *n != mine) {
            others.extend(sign_ins(&read(d, &name)?.0).into_iter().filter(|e| !over(d, &e.key)));
        }
        if others.is_empty() && sign_ins(&read(d, &mine)?.0).is_empty() {
            return Ok(false);
        }
        change(d, |k| {
            k.end();
            for e in &others {
                if !k.ending.iter().any(|x| x.key.id == e.key.id) {
                    k.ending.push(e.clone());
                }
            }
        })?;
        end_over(d);
        Ok::<bool, String>(!read(d, &mine)?.0.ending.is_empty())
    })();
    match taken {
        Ok(false) => None,
        Ok(true) => Some(LEFT.into()),
        Err(e) => {
            eprintln!("AI: the ChatGPT sign-ins of a closed account: {e}");
            Some(LEFT.into())
        }
    }
}
