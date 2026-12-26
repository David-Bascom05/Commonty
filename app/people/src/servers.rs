//! Game servers shown to friends, on this device (docs/design/games.md,
//! Friends' servers; the rules are commonty-people's `servers`): the person's
//! choice for each of theirs, what friends show, and those who join put on the
//! server's invite list, which is what the network goes by. Turning a server
//! off, or no longer being friends, takes them off that list again.
use crate::kept::{Kept, Out, Told};
use crate::{changing, name_of, person, reading, Held};
use commonty_accounts_worker::service::State as Names;
use commonty_app_device::device::now;
use commonty_app_device::sitting::Sitting;
use commonty_people::item::{Item, Say};
use commonty_people::list::{Door, State, ASK_LIFE};
use commonty_people::servers::{parse, text, Joining, Step, AGAIN};
use commonty_people::Key;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// A server on a box with no invite list here has none, or a list that is on
/// its way to this device: a first one is made only after this long
const LIST_COMES: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });

/// This sitting's: since when a server is seen without a list
pub(crate) type Bare = BTreeMap<String, Instant>;

fn friend(all: &Kept, who: &str) -> bool {
    all.people.get(who).is_some_and(|r| r.state == State::Friend)
}

// not from before an end of the friendship, nor said too long ago
fn stands(all: &Kept, who: &str, told: &Told) -> bool {
    all.people.get(who).is_some_and(|r| r.state == State::Friend && told.at > r.floor) && now() < told.at.saturating_add(ASK_LIFE)
}

/// For the window: whether Friends works, the names of the person's own
/// servers that are shown, and what friends show that this person is not on
pub(crate) fn shown(sitting: &Sitting, me: &Key, st: &Names) -> Result<Value, String> {
    let device = sitting.device();
    let (t, all) = (now(), reading(sitting)?.all);
    let (mut theirs, mut joined) = (Vec::new(), 0);
    for (who, told) in &all.theirs {
        let Some((key, owner)) = person(who).ok().filter(|_| stands(&all, who, told)).and_then(|k| Some((k, name_of(st, &k)?))) else { continue };
        for s in &told.servers {
            // a list outlives the server's place on a network this one is off
            let on = device.privnet.has_server(&key, &s.name)
                && device.privnet.server_list(&key, &s.name).is_some_and(|l| l.invited.contains(me) || l.managers.contains(me));
            if on {
                joined += 1;
            } else {
                let asked = all.joins.get(&s.id).is_some_and(|at| t < at.saturating_add(ASK_LIFE));
                theirs.push(json!({ "id": s.id, "name": s.name, "game": s.game, "owner": owner, "asked": asked }));
            }
        }
    }
    let mine: Vec<&String> = all.servers.choices.iter().filter(|(_, c)| c.on).map(|(n, _)| n).collect();
    let friends = all.people.values().filter(|r| r.state == State::Friend).count();
    Ok(json!({ "live": all.settings.is_some() || crate::post::live(device), "friends": friends, "mine": mine, "theirs": theirs, "joined": joined }))
}

/// How many servers a friend shows now
pub(crate) fn shown_by(all: &Kept, who: &str) -> usize {
    all.theirs.get(who).filter(|t| stands(all, who, t)).map_or(0, |t| t.servers.len())
}

pub(crate) fn show(sitting: &Sitting, me: &Key, name: &str, game: &str, on: bool) -> Result<(), String> {
    changing(sitting, |r| {
        let c = r.all.servers.choose(name, game, on, now())?;
        r.mine.servers.choices.insert(name.into(), c.clone());
        r.all.servers.choices.insert(name.into(), c);
        Ok(())
    })?;
    settle(sitting, me);
    Ok(())
}

pub(crate) fn deleted(sitting: &Sitting, me: &Key, name: &str) -> Result<(), String> {
    match reading(sitting)?.all.servers.choices.get(name).filter(|c| c.on) {
        Some(c) => show(sitting, me, name, &c.shown.game.clone(), false),
        None => Ok(()),
    }
}

pub(crate) fn kept_from(sitting: &Sitting, name: &str, who: &str) -> Result<(), String> {
    let who = hex::encode(person(who)?);
    if reading(sitting)?.all.servers.keep_off(name, now()).is_none() {
        return Ok(());
    }
    changing(sitting, |r| {
        if let Some(j) = r.all.servers.keep_off(name, now()) {
            note(r, name, &who, j);
        }
        Ok(())
    })
}

pub(crate) fn join(sitting: &Sitting, me: &Key, id: &str) -> Result<(), String> {
    const GONE: &str = "That server is no longer shown to you.";
    changing(sitting, |r| {
        let t = now();
        let of = r.all.theirs.iter().find(|(who, told)| friend(&r.all, who) && told.servers.iter().any(|s| s.id == id));
        let (them, key) = of.and_then(|(who, told)| Some((person(who).ok()?, told.servers.iter().find(|s| s.id == id)?.id()?))).ok_or(GONE)?;
        let record = r.all.of(&them);
        let send = record.tell(r.pair(*me, them), Say::Join(key), t.max(record.floor + 1)).ok_or(GONE)?;
        r.mine.joins.insert(id.into(), t);
        r.mine.out.push(Out { send, link: None, stamp: None, text: None, sealed: None, unknown_since: None });
        Ok(())
    })
}

fn note(r: &mut crate::kept::Read, name: &str, who: &str, j: Joining) {
    r.all.servers.joining.entry(name.into()).or_default().insert(who.into(), j.clone());
    r.mine.servers.joining.entry(name.into()).or_default().insert(who.into(), j);
}

/// What a friend said about servers. Whether the window shows it
pub(crate) fn take(sitting: &Sitting, me: &Key, item: &Item, beside: &[u8]) -> Result<bool, String> {
    let (t, who) = (now(), hex::encode(item.from));
    changing(sitting, |r| {
        if !r.all.of(&item.from).heeds(r.pair(*me, item.from), item, Door::Pass, t) {
            return Ok(false);
        }
        match item.say {
            Say::Servers(_) => {
                let Some(servers) = parse(beside) else { return Ok(false) };
                if r.all.theirs.get(&who).is_some_and(|had| had.at >= item.at) {
                    return Ok(false);
                }
                r.mine.theirs.insert(who, Told { at: item.at, servers });
                Ok(true)
            }
            Say::Join(id) => {
                if let Some((name, j)) = r.all.servers.wants(&item.from, &id, t) {
                    note(r, &name, &who, j);
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    })
}

/// The invite lists as the choices and the friends are now. What cannot be done
/// yet (a list still on its way here) is done in a later round
pub(crate) fn settle(sitting: &Sitting, me: &Key) {
    let names: Vec<String> = match reading(sitting) {
        Ok(r) => r.all.servers.joining.into_keys().collect(),
        Err(e) => return eprintln!("people: {e}"),
    };
    for name in names {
        if let Err(e) = one(sitting, me, &name) {
            eprintln!("people: a server's invite list waits: {e}");
        }
    }
}

fn one(sitting: &Sitting, me: &Key, name: &str) -> Result<(), String> {
    let device = sitting.device();
    let _one = device.privnet.one_list();
    let all = reading(sitting)?.all;
    let todo = all.servers.todo(name, &|who| friend(&all, who));
    if todo.add.is_empty() && todo.take.is_empty() {
        return Ok(());
    }
    let list = match device.privnet.server_list(me, name) {
        Some(l) => l,
        // nobody is on a list there is not; one that comes later is seen then
        None if todo.add.is_empty() && !device.privnet.has_server(me, name) => Default::default(),
        None if !device.privnet.has_server(me, name) => return Err("the server is on no box now".into()),
        None => {
            let (first, since) = sitting.memory(|h: &mut Held| (!h.bare.contains_key(name), *h.bare.entry(name.into()).or_insert_with(Instant::now))).ok_or("locked")?;
            if since.elapsed() < LIST_COMES {
                if first {
                    // whoever joins is let in when that is over, not at the next sync
                    device.behind(crate::APP, |s| {
                        std::thread::sleep(LIST_COMES);
                        crate::post::run(s);
                    });
                }
                return Err("its list may be on its way here".into());
            }
            Default::default()
        }
    };
    let keys = |v: &[String]| v.iter().filter_map(|w| person(w).ok()).collect::<Vec<Key>>();
    let (add, take) = (keys(&todo.add), keys(&todo.take));
    // a manager is one by the owner's own hand, and stays
    let mut invited: Vec<Key> = list.invited.iter().filter(|k| !take.contains(k)).copied().collect();
    invited.extend(add.iter().filter(|k| !list.invited.contains(k) && !list.managers.contains(k)));
    if invited != list.invited {
        let signer = device.with_client(|c| Ok(c.device_key()))?;
        device.privnet.sign_invites(me, name, &invited, &list.managers, signer.as_ref())?;
    }
    // noted once it is so: stopped between the two, it is done again
    changing(sitting, |r| {
        for (whom, step) in [(&todo.add, Step::In), (&todo.take, Step::Out)] {
            for who in whom {
                let had = r.all.servers.joining.get(name).and_then(|a| a.get(who)).cloned();
                if let Some(had) = had.filter(|j| j.step < Step::Out) {
                    note(r, name, who, Joining { step, at: now().max(had.at), ..had });
                }
            }
        }
        Ok(())
    })
}

/// Each friend told what they are shown, when that changed or they were last
/// told a week ago
pub(crate) fn tell(sitting: &Sitting, me: &Key) -> Result<(), String> {
    let all = reading(sitting)?.all;
    if all.servers.choices.is_empty() {
        return Ok(());
    }
    let due = |r: &crate::kept::Read, who: &str, t: u64| {
        let them = person(who).ok()?;
        let told = r.all.told.get(who);
        let want = if friend(&r.all, who) { r.all.servers.told(&them) } else { vec![] };
        let new = want != told.map(|t| t.servers.clone()).unwrap_or_default();
        let again = !want.is_empty() && told.is_some_and(|o| t >= o.at.saturating_add(AGAIN));
        (new || again).then_some((them, want, told.map_or(0, |o| o.at)))
    };
    let t = now();
    let r = crate::kept::Read { mine: Kept::default(), all };
    let who: Vec<String> = r.all.people.keys().filter(|w| due(&r, w, t).is_some()).cloned().collect();
    if who.is_empty() {
        return Ok(());
    }
    changing(sitting, |r| {
        for w in &who {
            let Some((them, servers, before)) = due(r, w, t) else { continue };
            let record = r.all.of(&them);
            let at = t.max(before + 1).max(record.floor + 1);
            if record.state == State::Friend {
                let beside = text(&servers)?;
                // no pass to them yet: told when there is
                let Some(send) = record.tell(r.pair(*me, them), Say::Servers(*blake3::hash(&beside).as_bytes()), at) else { continue };
                // what was not sent yet is old now (as in faces.rs)
                r.mine.out.retain(|o| o.unknown_since.is_some() || o.send.item.to != them || !matches!(o.send.item.say, Say::Servers(_)));
                let text = Some(String::from_utf8(beside).map_err(|e| e.to_string())?);
                r.mine.out.push(Out { send, link: None, stamp: None, text, sealed: None, unknown_since: None });
            }
            r.mine.told.insert(w.clone(), Told { at, servers });
        }
        Ok(())
    })
}
