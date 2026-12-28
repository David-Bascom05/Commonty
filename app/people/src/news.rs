//! What Friends tells a person outside the window (docs/design/people.md):
//! somebody asks to be their friend, or a friend invited them to a game server.
//! The first look, at the unlock and before any box is asked, is what was there
//! already, which the window shows. Only what comes after it is told, once: what
//! came while the app was locked or closed too, for the inbox is read unlocked
//! only. Nothing of it is kept.
use crate::{name_of, now, person, reading, Held, APP_LIST};
use commonty_app_device::sitting::Sitting;
use commonty_people::list::State;
use commonty_shared_notify::Note;
use serde_json::json;
use std::collections::BTreeSet;

// what was there at the last look, by its note's id, and what was told of it
#[derive(Default)]
pub(crate) struct Seen(Option<BTreeSet<String>>, BTreeSet<String>);

impl Seen {
    /// What of `all` is new and can be told (its note is known), and the ids of
    /// what was told and is no more. One whose note is not known yet waits
    fn look(&mut self, all: Vec<(String, Option<Note>)>) -> (Vec<Note>, Vec<String>) {
        let here: BTreeSet<String> = all.iter().map(|(id, _)| id.clone()).collect();
        let (told, gone): (BTreeSet<_>, BTreeSet<_>) = std::mem::take(&mut self.1).into_iter().partition(|id| here.contains(id));
        self.1 = told;
        let Some(seen) = &mut self.0 else {
            self.0 = Some(here);
            return (vec![], gone.into_iter().collect());
        };
        seen.retain(|id| here.contains(id));
        let new: Vec<Note> = all.into_iter().filter(|(id, _)| !seen.contains(id)).filter_map(|(_, n)| n).collect();
        seen.extend(new.iter().map(|n| n.id.clone()));
        self.1.extend(new.iter().map(|n| n.id.clone()));
        (new, gone.into_iter().collect())
    }
}

/// The unlock's look, before any box is asked
pub(crate) fn before(sitting: &Sitting) {
    let device = sitting.device();
    if device.bound().is_some_and(|b| b.guest) {
        return;
    }
    if let Err(e) = tell(sitting) {
        eprintln!("people: what came while locked is not told apart: {e}");
    }
}

/// Tells what came since the last look, and takes away what was answered. A
/// device that never read the inbox knows nothing yet: what it reads first is
/// what was there, also where a round before it reached no box
pub(crate) fn tell(sitting: &Sitting) -> Result<(), String> {
    let device = sitting.device();
    let first = sitting.memory(|h: &mut Held| h.news.0.is_none()).ok_or("locked")?;
    if first && crate::post::looked(device) == 0 {
        return Ok(());
    }
    let me = device.account_key()?;
    let (t, all, st) = (now(), reading(sitting)?.all, device.users()?.display_state().0);
    let note = |kind, id: &String, title, text, place| Note { app: APP_LIST, kind, id: id.clone(), title, text, place };
    let mut here = vec![];
    for (k, r) in all.people.iter().filter(|(_, r)| r.state_at(t) == State::Wants) {
        let id = format!("ask {k} {}", r.at);
        // an account the log no longer has asks nothing
        let name = person(k).ok().and_then(|k| name_of(&st, &k));
        let n = name.map(|n| note("asks", &id, format!("{n} asks to be your friend"), "Accept or decline in Friends".into(), json!({})));
        here.push((id, n));
    }
    for (owner, server) in device.privnet.invited_to(&me) {
        let id = format!("server {} {server}", hex::encode(owner));
        // who joined by themselves need not be told that they may
        let asked = all.theirs.get(&hex::encode(owner)).is_some_and(|s| s.servers.iter().any(|s| s.name == server && all.joins.contains_key(&s.id)));
        // nobody but a friend is heard of here: whoever knows a username can put
        // it on their server's list, under a name they choose
        let tells = !asked && all.of(&owner).state_at(t) == State::Friend && device.privnet.has_server(&owner, &server) && device.app_on("games");
        let n = name_of(&st, &owner).filter(|_| tells).map(|n| {
            let place = json!({ "screen": "gameServer", "id": format!("{server}.{}", commonty_network::addr::label(&n)) });
            note("servers", &id, format!("{n} invited you to a game server"), server.clone(), place)
        });
        here.push((id, n));
    }
    let (new, gone) = sitting.memory(|h: &mut Held| h.news.look(here)).ok_or("locked")?;
    if !gone.is_empty() {
        device.unsay(APP_LIST, &gone);
    }
    if !new.is_empty() {
        device.say(new);
    }
    Ok(())
}
