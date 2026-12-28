// Stars (docs/design/git-public.md, Stars): a record a member signs, one
// register per account and repository, in batches of their own. The site
// serves a repository's stars together; this device checks each one against
// its writer's account, so no box can make one up. One left out is noticed by
// the member who gave it: their own batch is in their space.

use crate::app::Local;
use crate::collabapp::{self, Held};
use crate::record::{unhex32, Key};
use crate::storage::Storage;
use crate::talk;
use commonty_git_core::collab::{self, Body, Field, Reg, Set};
use commonty_storage::keys::Signers;
use serde_json::{json, Value};
use std::collections::BTreeMap;

// a member's changes to one repository's star a box takes, at most; the app
// gives none at the end, so taking one back always fits
pub const MOST_CHANGES: u64 = 100;
// answers read of one repository's stars, each at most PAGE of them and at
// most collabapp::MOST_ANSWER bytes
pub const PAGE: usize = 200;
const MOST_PAGES: usize = 20;
// the member's own list, among their private files: a file for each star, so
// two devices never write the same one, and one that says the list is hidden
const LIST: &str = "git/~stars/on/";
const HIDDEN: &str = "git/~stars/hidden";

pub fn is_star(r: &Body) -> bool {
    matches!(r, Body::Set(s) if s.field == Field::Star)
}

// whether a batch is a star: one record, and nothing beside it. None when it
// holds a star and more, which no box takes
pub fn only(records: &[Body]) -> Option<bool> {
    match records {
        [r] if is_star(r) => Some(true),
        l if l.iter().any(is_star) => None,
        _ => Some(false),
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    (s.len() % 2 == 0 && s.is_ascii()).then(|| (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect()).flatten()
}

// a batch as served, and who may sign for its giver
type Batch = (Vec<u8>, Signers);

// one page of them. A box with its hands full says so: it is asked again, a
// few seconds at most
fn page_of(site: &str, path: &str) -> Result<Value, String> {
    let mut pause = std::time::Duration::from_millis(100);
    loop {
        match collabapp::site_ask(site, path)? {
            (200, Some(v)) => return Ok(v),
            (503, _) if pause.as_secs() < 2 => std::thread::sleep(pause),
            (status, _) => return Err(format!("http status: {status}")),
        }
        pause *= 2;
    }
}

// the star batches the site serves, each with its writer's account; whether
// that was all of them
fn served(site: &str, username: &str, repo: &str, owner: &Key) -> Result<(Vec<Batch>, bool), String> {
    let mut out = Vec::new();
    for page in 1..=MOST_PAGES {
        let v = page_of(site, &format!("repos/{username}/{repo}/stars?page={page}"))?;
        let mut accounts: BTreeMap<Key, Signers> = BTreeMap::new();
        for (k, a) in v["accounts"].as_object().into_iter().flatten() {
            let (Some(k), Some(raw)) = (unhex32(k), a.as_str().and_then(unhex)) else { continue };
            if let Some(a) = commonty_storage::account::Account::decode(&raw).ok().filter(|a| a.owner == k && a.valid()) {
                accounts.insert(k, a.signers());
            }
        }
        let batches = v["batches"].as_array().cloned().unwrap_or_default();
        for b in batches.iter().filter_map(|b| b.as_str().and_then(unhex)) {
            let Some((h, _, _)) = collab::split_batch(&b) else { continue };
            if let Some(s) = accounts.get(&h.author.unwrap_or(*owner)) {
                out.push((b, s.clone()));
            }
        }
        if v["more"] != true {
            return Ok((out, true));
        }
    }
    Ok((out, false))
}

// a repository's records with every star this device can check, and what the
// member's own space holds of theirs
struct Counted {
    held: Held,
    // the member's own star is among what the site serves
    seen: bool,
    whole: bool,
    // the names it had when this member starred it, but for today's
    before: Vec<String>,
}

// `writes`: the member's own star is about to change, for which their own space
// is enough; the others' may be missing then
fn counted(c: &mut dyn Storage, local: &Local, owner: &str, repo: &str, create: bool, writes: bool) -> Result<Option<Counted>, String> {
    let Some(mut h) = collabapp::held(c, local, owner, repo, create)? else { return Ok(None) };
    let me = c.me();
    let none = Signers { owner: [0; 32], root: None, devices: vec![] };
    let mut whole = true;
    let mut add = Vec::new();
    if let (Some(site), true) = (&local.site, h.public) {
        // one's own repository is read from one's own space, site or none
        match served(site, owner, repo, &h.owner) {
            Ok((s, all)) => {
                whole = all;
                for (b, signers) in s {
                    let of = |k: &Key| if *k == signers.owner { signers.clone() } else { none.clone() };
                    if let Ok(o) = talk::open(&b, &h.rid, &h.owner, &of) {
                        if only(&o.records) == Some(true) {
                            add.extend(talk::recs(&o, &h.rid, &b, None, None));
                        }
                    }
                }
            }
            Err(_) if h.mine || writes => whole = false,
            Err(e) => return Err(e),
        }
        // the log cannot be read now: nobody else's star can be told from a
        // made-up one
        whole &= local.names.as_ref().is_some_and(|n| n.key_of(owner).is_some());
    }
    // An account proves itself, so anyone can make one up: only the names log
    // says whose is a member's. Wherever the record came from
    let mut known: BTreeMap<Key, bool> = BTreeMap::from([(me, true), (h.owner, true)]);
    let mut members = |l: &mut Vec<collab::Rec>| {
        l.retain(|r| !is_star(&r.body) || *known.entry(r.author).or_insert_with(|| local.names.as_ref().is_some_and(|n| n.name_of(&r.author).is_some())));
    };
    members(&mut h.recs);
    members(&mut add);
    let star = |h: &Held| h.fold.stars.iter().find(|s| s.who == me).map(|s| s.listed);
    h.recs.append(&mut add);
    h.fold = collab::fold(&h.acc, &h.recs);
    let there = star(&h);
    let mut before = Vec::new();
    if !h.mine {
        // under every name it had: the id each batch is signed for says whose
        // it is, whatever its folder is called
        let stores = crate::area::Public::of(c, repo).stores;
        let signers = c.signers();
        let mine = |k: &Key| if *k == me { signers.clone() } else { none.clone() };
        for name in talk::theirs_named(&stores, &h.owner) {
            let mut a = crate::area::Public::at(stores.clone(), &talk::theirs(&h.owner, &name));
            // a star for this repository, and one for another that had or has
            // the name
            let (mut this, mut other) = (false, false);
            for (_, b) in talk::batches(&mut a) {
                match talk::open(&b, &h.rid, &me, &mine) {
                    Ok(o) if o.author == me && only(&o.records) == Some(true) => {
                        this = true;
                        h.recs.extend(talk::recs(&o, &h.rid, &b, None, None));
                    }
                    Ok(_) => {}
                    Err(_) => other |= talk::says(&b).is_some_and(|r| only(&r) == Some(true)),
                }
            }
            if this && !other && name != commonty_git_core::name::repo_key(repo) {
                before.push(name);
            }
        }
        h.fold = collab::fold(&h.acc, &h.recs);
    }
    let seen = !h.public || there == star(&h);
    Ok(Some(Counted { held: h, seen, whole, before }))
}

fn out(k: &Counted, me: &Key) -> Value {
    let may = collabapp::may_open(&k.held, me);
    json!({
        "stars": k.held.fold.stars.len(),
        "starred": k.held.fold.stars.iter().any(|s| s.who == *me),
        "public": k.held.public,
        // whether this member may give one
        "may": may,
        // the site serves this member's star as they left it: a while after a
        // change, and never by a box that hides it
        "seen": k.seen,
        "whole": k.whole,
    })
}

fn entry(owner: &str, repo: &str) -> String {
    format!("{LIST}{owner}/{}", commonty_git_core::name::repo_key(repo))
}

// The member's own list says a starred repository once, by today's name, and
// one no longer starred not at all
fn listed_as(c: &mut dyn Storage, k: &Counted, owner: &str, repo: &str, on: bool) -> Result<(), String> {
    let name = entry(owner, repo);
    let there: Vec<String> = c.list().iter().map(|l| l.path.clone()).filter(|p| p.starts_with(LIST)).collect();
    if on && !there.contains(&name) {
        c.put(&name, b"")?;
    }
    for old in k.before.iter().map(|b| entry(owner, b)).chain((!on).then_some(name)).filter(|n| there.contains(n)) {
        c.delete(&old)?;
    }
    Ok(())
}

pub fn hidden(c: &dyn Storage) -> bool {
    c.list().iter().any(|l| l.path == HIDDEN)
}

// the repository's stars; `on` gives or takes back this member's
pub fn star(c: &mut dyn Storage, local: &Local, owner: &str, repo: &str, on: Option<bool>) -> Result<Value, String> {
    let me = c.me();
    let Some(mut k) = counted(c, local, owner, repo, on == Some(true) && owner == local.username, on.is_some())? else {
        return match on {
            Some(true) => Err("this repository takes no stars until its owner opens it in the app once more".into()),
            _ => Ok(json!({ "stars": 0, "starred": false, "public": true, "seen": true, "whole": true })),
        };
    };
    if let Some(on) = on {
        // in an organisation's space, whose files are not this member's: the
        // app keeps their list (`listed`)
        if c.people().is_some() {
            set(c, &mut k, repo, &me, u8::from(on))?;
            c.sync()?;
            return Ok(out(&k, &me));
        }
        let shown = !hidden(c);
        set(c, &mut k, repo, &me, if !on { 0 } else if shown { 1 } else { 2 })?;
        listed_as(c, &k, owner, repo, on)?;
        c.sync()?;
    }
    Ok(out(&k, &me))
}

/// A repository put on the member's own list of stars, or taken off
pub fn listed(c: &mut dyn Storage, owner: &str, repo: &str, on: bool) -> Result<(), String> {
    let name = entry(owner, repo);
    if on {
        return c.put(&name, b"");
    }
    if c.list().iter().any(|l| l.path == name) { c.delete(&name) } else { Ok(()) }
}

fn set(c: &mut dyn Storage, k: &mut Counted, repo: &str, me: &Key, value: u8) -> Result<(), String> {
    let now = k.held.fold.stars.iter().find(|s| s.who == *me).map_or(0, |s| if s.listed { 1 } else { 2 });
    if now == value {
        return Ok(());
    }
    let reg = Reg { thread: 0, field: Field::Star as u8, key: vec![], scope: Some(*me) };
    let seq = collab::next_seq(&k.held.fold, &reg).unwrap_or(u64::MAX);
    if seq > MOST_CHANGES || (seq == MOST_CHANGES && value != 0) {
        return Err("your star here has changed too many times to change again".into());
    }
    let b = Body::Set(Set { thread: 0, field: Field::Star, key: vec![], seq, value: vec![value] });
    collabapp::write(c, &k.held, repo, std::slice::from_ref(&b))?;
    k.held.recs.push(collab::Rec { at: collab::Ref { batch: [0xff; 16], index: 0 }, author: *me, time: crate::repo::now(), stamp: None, body: b });
    k.held.fold = collab::fold(&k.held.acc, &k.held.recs);
    k.seen = !k.held.public;
    Ok(())
}

// what this member starred, by owner and repository, from their own files
pub fn mine(c: &dyn Storage) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = c
        .list()
        .iter()
        .filter(|l| !l.conflict)
        .filter_map(|l| l.path.strip_prefix(LIST)?.split_once('/').map(|(o, r)| (o.to_string(), r.to_string())))
        .collect();
    v.sort();
    v.dedup();
    v
}

// The list on the member's own page, shown or hidden: said here for the stars
// to come, at once and whatever the site does. The stars given already say it
// too, since that is what a box reads: each is read from the site first, so
// they follow behind (`go_on`)
pub fn list_shown(c: &mut dyn Storage, local: &Local, show: bool) -> Result<(), String> {
    keep_left(local, &mine(c))?;
    if show && hidden(c) {
        c.delete(HIDDEN)?;
    } else if !show && !hidden(c) {
        c.put(HIDDEN, b"")?;
    }
    c.sync()
}

const LEFT: &str = "stars-left.json";

/// The starred repositories that do not say yet whether the list shows, on
/// this device
pub fn left(local: &Local) -> Result<Vec<(String, String)>, String> {
    match commonty_storage::kept::read(&local.dir.join(LEFT)).map_err(|e| format!("{LEFT}: {e}"))? {
        Some(b) => serde_json::from_slice(&b).map_err(|e| format!("{LEFT}: {e}")),
        None => Ok(vec![]),
    }
}

fn keep_left(local: &Local, l: &[(String, String)]) -> Result<(), String> {
    std::fs::create_dir_all(&local.dir).map_err(|e| e.to_string())?;
    let b = serde_json::to_vec(l).map_err(|e| e.to_string())?;
    commonty_storage::boxes::atomic_write(&local.dir, LEFT, &b, None).map_err(|e| e.to_string())
}

/// The repositories the site shows on the member's own page. A hidden list is
/// hidden once this is empty: a starred one may have another name now than in
/// the member's list, or was private when it was gone through, and the site
/// names only so many at once
pub fn shown(local: &Local) -> Result<Vec<(String, String)>, String> {
    let site = local.site.as_ref().ok_or("this app knows no git site")?;
    let v = page_of(site, &format!("users/{}/stars", local.username))?;
    let named = |c: &Value| {
        let (o, r) = (c["owner"].as_str()?, c["name"].as_str()?);
        let ok = !o.is_empty() && o.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && commonty_git_core::name::repo_ok(r.as_bytes());
        ok.then(|| (o.to_string(), commonty_git_core::name::repo_key(r)))
    };
    Ok(v.as_array().ok_or("the site did not say which stars it shows")?.iter().filter_map(named).collect())
}

/// These are gone through too, beside those `left` already
pub fn also(local: &Local, more: &[(String, String)]) -> Result<(), String> {
    let mut l = left(local)?;
    let had = l.len();
    for m in more {
        if !l.contains(m) {
            l.push(m.clone());
        }
    }
    if l.len() == had { Ok(()) } else { keep_left(local, &l) }
}

/// One of `left` brought to what the member chose last. An error when the
/// site did not answer: it stays, for the next look
pub fn go_on(c: &mut dyn Storage, local: &Local, owner: &str, repo: &str) -> Result<(), String> {
    let me = c.owner();
    let value = if hidden(c) { 2 } else { 1 };
    match counted(c, local, owner, repo, false, false) {
        Ok(Some(mut k)) if k.held.fold.stars.iter().any(|s| s.who == me) => {
            set(c, &mut k, repo, &me, value)?;
            listed_as(c, &k, owner, repo, true)?;
        }
        Ok(_) => {}
        // gone from the site by this name. Under another, or once it is public
        // again, the site shows the star, and says so when asked (`shown`)
        Err(_) if local.site.as_ref().is_some_and(|s| collabapp::gone(s, owner, repo)) => {}
        Err(e) => return Err(e),
    }
    let mut l = left(local)?;
    l.retain(|x| x.0 != owner || x.1 != repo);
    keep_left(local, &l)?;
    c.sync()
}

// who starred one of the member's own repositories, for their notifications
pub fn given(c: &mut dyn Storage, local: &Local, repo: &str) -> Vec<collab::Star> {
    let me = c.owner();
    counted(c, local, &local.username.clone(), repo, false, false)
        .ok()
        .flatten()
        .map(|k| k.held.fold.stars.into_iter().filter(|s| s.who != me).collect())
        .unwrap_or_default()
}

