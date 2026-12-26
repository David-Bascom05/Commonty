//! "Continue with ChatGPT" (docs/design/ai.md, ChatGPT): the sign-in in the
//! person's own browser, its tokens, and the answers. The refresh token is
//! sealed as a provider key is (keys.rs), under this device's own name in the
//! account: OpenAI gives a new one for each used, so no two devices share one.
//! The access token is only in the sitting's memory. Neither is in the page,
//! an error or a log.
use crate::{ai, copies, held, keys, names, purge, tell, this_device, Https, APP};
use commonty_ai::chat::new_id;
use commonty_ai::chatgpt::{self as api, reach, Came, Fail, No, SignIn, Tokens, ID, NAME};
use commonty_ai::provider::Key;
use commonty_ai::runtime::backend::{Done, Event, Flow, Job};
use commonty_app_device::device::{now, Device};
use commonty_app_device::saves::{NotSaved, Stamp};
use commonty_app_device::sitting::{OfSitting, Sitting};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const FOLDER: &str = "ai/chatgpt/";
/// How long the browser's answer is waited for
const WAITED: Duration = Duration::from_secs(600);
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
    /// salts of sign-ins that are over, until storage has let them go
    over: Vec<String>,
}

/// Of this sitting only
#[derive(Default)]
struct Now {
    access: Option<(Arc<Zeroizing<String>>, Instant)>,
    /// the sign-in waiting for the browser; set, it is given up
    waiting: Option<Arc<AtomicBool>>,
    /// why the last sign-in did not work, or what the sign-out left to do
    said: Option<String>,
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
    own(d).and_then(|n| read(d, &n)).is_ok_and(|(k, _)| k.key.is_some())
}

/// As the page may see it
pub fn state(d: &Device) -> Value {
    let kept = own(d).and_then(|n| read(d, &n)).map(|(k, _)| k).unwrap_or_default();
    let (waiting, said) = d.this_sitting().and_then(|s| s.memory(|n: &mut Now| (n.waiting.is_some(), n.said.clone()))).unwrap_or_default();
    json!({ "signedIn": kept.key.is_some(), "email": kept.key.and(kept.email), "waiting": waiting, "said": said })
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
            Ok(t) if on() => keep(s, t, client),
            // given up meanwhile: what came is given back
            Ok(t) => {
                if let Some(r) = t.refresh {
                    api::revoke(&Https, &reach(), &client, &r);
                }
                return;
            }
            Err(No::Refused) => Err("OpenAI refused the sign-in".into()),
            Err(No::Now(why)) => Err(why),
        },
        Came::Refused(why) => Err(why),
        Came::Other => return,
    };
    if done(s, stop, result.as_ref().err().cloned()) {
        tell(&match result {
            Ok(()) => json!({ "local": true, "chatgpt": true }),
            Err(why) => json!({ "local": true, "error": why }),
        });
    }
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

fn keep(s: &Sitting, t: Tokens, client: String) -> Result<(), String> {
    let d = s.device();
    let secret = t.refresh.clone().ok_or("no way to stay signed in")?;
    let sealed = keys::seal(d, &Key { id: new_id(), provider: ID.into(), name: NAME.into(), secret, base: None, removed: None, added: now() })?;
    change(d, |k| {
        k.over.extend(k.key.take().map(|k| k.id));
        k.client = Some(client.clone());
        k.key = Some(sealed.clone());
        k.email = t.email.clone();
    })?;
    remember(s, &t).ok_or("locked")?;
    d.behind(APP, |s| clear(s.device()));
    Ok(())
}

/// Signed out on this device, at once and with no network
fn forget(d: &Device) -> Result<(), String> {
    if let Some(s) = d.this_sitting() {
        s.memory(|n: &mut Now| n.access = None);
    }
    change(d, |k| {
        k.over.extend(k.key.take().map(|k| k.id));
        k.email = None;
    })?;
    d.behind(APP, |s| clear(s.device()));
    Ok(())
}

pub fn sign_out(d: &Device) -> Result<Value, String> {
    let (kept, _) = read(d, &own(d)?)?;
    // opened before its salt goes
    let was = kept.key.as_ref().and_then(|k| keys::open(d, k)).zip(kept.client);
    forget(d)?;
    d.behind(APP, move |s| {
        if was.is_some_and(|(k, client)| api::revoke(&Https, &reach(), &client, &k.secret)) {
            return;
        }
        s.memory(|n: &mut Now| n.said = Some("Signed out here. OpenAI did not confirm it: disconnect Commonty in ChatGPT's settings".into()));
        tell(&json!({ "local": true }));
    });
    Ok(json!({ "ok": true }))
}

/// An access token that still lasts, and is not `spent`
fn access(d: &Device, spent: Option<&str>) -> Result<Arc<Zeroizing<String>>, String> {
    let s = sitting(d)?;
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
    let (Some(sealed), Some(client)) = (kept.key.clone(), kept.client.clone()) else { return Err(AGAIN.into()) };
    let key = keys::open(d, &sealed).ok_or(AGAIN)?;
    // made ready before the old one is spent: a lock meanwhile keeps the new one too
    let sealing = keys::sealing_of(d, &sealed)?;
    let t = match api::refresh(&Https, &reach(), &client, &key.secret) {
        Ok(t) => t,
        Err(No::Now(why)) => return Err(why),
        Err(No::Refused) => {
            forget(d)?;
            tell(&json!({ "local": true }));
            return Err(AGAIN.into());
        }
    };
    if let Some(new) = &t.refresh {
        kept.key = Some(keys::seal_with(&sealing, &Key { secret: new.clone(), ..sealed })?);
        match d.saves(APP).save_now(&name, &serde_json::to_vec(&kept).map_err(|e| e.to_string())?, on) {
            Ok(_) => {}
            // signed out meanwhile: it stays so, and what came is given back
            Err(NotSaved::Changed) => {
                api::revoke(&Https, &reach(), &client, new);
                return Err(AGAIN.into());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    remember(&s, &t).ok_or_else(|| "locked".into())
}

/// `f` with a token; one no longer taken is replaced, once
fn with_token<T>(d: &Device, mut f: impl FnMut(&str) -> Result<T, Fail>) -> Result<T, String> {
    let t = access(d, None)?;
    match f(&t) {
        Ok(v) => Ok(v),
        Err(Fail::Said(why)) => Err(why),
        Err(Fail::Token) => match f(&access(d, Some(&t))?) {
            Ok(v) => Ok(v),
            Err(Fail::Said(why)) => Err(why),
            Err(Fail::Token) => Err("ChatGPT refused the sign-in".into()),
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

pub fn run(d: &Device, model: &str, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<(Done, Option<String>), String> {
    with_token(d, |t| api::run(&Https, &reach(), t, model, job, out))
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

/// A device removed from the account cannot sign itself out: another one of
/// the account's ends its sign-in and takes it from storage
pub fn clear_removed(d: &Device) {
    let removed = (|| {
        let there = names(d, FOLDER)?;
        let gone: Vec<String> = d.with_client(|c| Ok(c.devices().into_iter().filter(|x| x.2 && !x.3).map(|x| format!("{FOLDER}{:016x}", x.0)).collect()))?;
        for name in gone.into_iter().filter(|n| there.contains(n)) {
            let (kept, _) = read(d, &name)?;
            let mut all: Vec<String> = kept.over.iter().chain(kept.key.as_ref().map(|k| &k.id)).map(|id| format!("{}{id}", keys::SALTS)).collect();
            let was = kept.key.as_ref().and_then(|k| keys::open(d, k)).zip(kept.client);
            all.push(name);
            purge(d, &all)?;
            if let Some((k, client)) = was {
                if !api::revoke(&Https, &reach(), &client, &k.secret) {
                    eprintln!("AI: OpenAI did not confirm that a removed device's sign-in ended");
                }
            }
        }
        Ok(())
    })();
    if let Err(e) = removed {
        let e: String = e;
        eprintln!("AI: a removed device's sign-in is not cleared yet: {e}");
    }
}
