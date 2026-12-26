//! The name and picture this person shows to friends, and theirs
//! (docs/design/people.md, Names and pictures; the rules are commonty-people's
//! `face`). Kept beside the list of people, each device a file of its own
//! again: pictures are large next to the list, which is written much more often.
use crate::kept::Out;
use crate::{changing, person, reading, Held};
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::Sitting;
use commonty_people::face::{parse, text, Face};
use commonty_people::item::{Item, Say};
use commonty_people::list::{Door, State, ASK_LIFE};
use commonty_people::servers::AGAIN;
use commonty_people::Key;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const FOLDER: &str = ".commonty/people-faces/";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Dated<T> {
    pub at: u64,
    pub what: T,
}

/// One device's file; and, merged, what the person's devices know together
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Faces {
    /// what this person set
    pub mine: Dated<Face>,
    /// the hash of what each friend was last told, by account in hex: empty
    /// when they were shown nothing
    pub told: BTreeMap<String, Dated<String>>,
    /// what friends show
    pub theirs: BTreeMap<String, Dated<Face>>,
}

fn later<T: Clone>(mine: &mut BTreeMap<String, Dated<T>>, other: &BTreeMap<String, Dated<T>>) {
    for (k, o) in other {
        if mine.get(k).is_none_or(|m| o.at > m.at) {
            mine.insert(k.clone(), o.clone());
        }
    }
}

impl Faces {
    fn take(&mut self, other: &Faces) {
        // of two set in one second, the same one on every device
        let order = |d: &Dated<Face>| (d.at, d.what.name.clone(), d.what.picture.clone());
        if order(&other.mine) > order(&self.mine) {
            self.mine = other.mine.clone();
        }
        later(&mut self.told, &other.told);
        later(&mut self.theirs, &other.theirs);
    }
}

fn read(device: &Device) -> Result<(String, Faces, Faces), String> {
    let (own, mut names) = device.with_client(|c| {
        let own = format!("{FOLDER}{}", hex::encode(c.device_key().public()));
        Ok((own, c.list().into_iter().map(|l| l.name).filter(|n| n.starts_with(FOLDER)).collect::<Vec<_>>()))
    })?;
    // saved while a sync has the storage: not in its list yet
    if !names.contains(&own) && device.file_exists(&own)? {
        names.push(own.clone());
    }
    let (mut mine, mut all) = (Faces::default(), Faces::default());
    for n in names {
        let f: Faces = serde_json::from_slice(&device.get_file(&n)?).map_err(|e| format!("the names and pictures of friends cannot be read: {e}"))?;
        all.take(&f);
        if n == own {
            mine = f;
        }
    }
    Ok((own, mine, all))
}

/// All devices' as one, read in the line of their changes
pub(crate) fn faces(sitting: &Sitting) -> Result<Faces, String> {
    let line = sitting.memory(|h: &mut Held| h.faces.clone()).ok_or("locked")?;
    let _one = line.lock().unwrap_or_else(|e| e.into_inner());
    Ok(read(sitting.device())?.2)
}

// `change` to this device's file, given what all of them say
fn change<T>(sitting: &Sitting, change: impl FnOnce(&mut Faces, &Faces) -> T) -> Result<T, String> {
    let line = sitting.memory(|h: &mut Held| h.faces.clone()).ok_or("locked")?;
    let _one = line.lock().unwrap_or_else(|e| e.into_inner());
    let device = sitting.device();
    let (own, had, all) = read(device)?;
    let mut mine = had.clone();
    let out = change(&mut mine, &all);
    if mine != had {
        // as in `changing`
        if !sitting.now() {
            return Err("locked".into());
        }
        device.by("people").save_file(&own, &serde_json::to_vec(&mine).map_err(|e| e.to_string())?)?;
    }
    Ok(out)
}

/// The person's own choice
pub(crate) fn set(sitting: &Sitting, how: impl FnOnce(&mut Face)) -> Result<(), String> {
    change(sitting, |mine, all| {
        let mut face = all.mine.what.clone();
        how(&mut face);
        if face != all.mine.what {
            mine.mine = Dated { at: now().max(all.mine.at + 1), what: face };
        }
    })
}

// Said again each week, so what is older than a box keeps an item is from
// somebody away, or who is no friend any more and said so while this was off
fn old(d: &Dated<Face>) -> bool {
    now() >= d.at.saturating_add(ASK_LIFE)
}

/// What a friend shows, from after the last end of a friendship with them
pub(crate) fn of<'a>(faces: &'a Faces, who: &str, floor: u64) -> Option<&'a Face> {
    faces.theirs.get(who).filter(|d| d.at > floor && !old(d)).map(|d| &d.what)
}

/// What a friend said they show. Whether the window shows it
pub(crate) fn take(sitting: &Sitting, me: &Key, item: &Item, beside: &[u8]) -> Result<bool, String> {
    let r = reading(sitting)?;
    if r.all.settings.is_none() || !r.all.of(&item.from).heeds(r.pair(*me, item.from), item, Door::Pass, now()) {
        return Ok(false);
    }
    let Some(face) = parse(beside) else { return Ok(false) };
    let who = hex::encode(item.from);
    change(sitting, |mine, all| {
        let had = all.theirs.get(&who);
        if had.is_some_and(|h| h.at >= item.at) {
            return false;
        }
        let new = had.map(|h| &h.what) != Some(&face);
        mine.theirs.insert(who, Dated { at: item.at, what: face });
        new
    })
}

/// What goes beside `Say::Face`, as it is now: None when something newer took
/// its place
pub(crate) fn beside(sitting: &Sitting, hash: &[u8; 32]) -> Result<Option<Vec<u8>>, String> {
    let t = text(&faces(sitting)?.mine.what)?;
    Ok((blake3::hash(&t).as_bytes() == hash).then_some(t))
}

/// Each friend told what they are shown, when that changed or they were last
/// told a week ago; and nothing kept of who is no friend any more. A friend is
/// told that nothing is shown too, once a month, and at once when this was
/// `away`: a yes or an end may have come and gone unread, here or there, and to
/// somebody who is no friend no box takes it (`Record::refused`)
pub(crate) fn tell(sitting: &Sitting, me: &Key, away: bool) -> Result<(), String> {
    let (all, faces, t) = (reading(sitting)?.all, faces(sitting)?, now());
    if all.settings.is_none() {
        return Ok(());
    }
    let friend = |who: &str| all.people.get(who).is_some_and(|r| r.state == State::Friend);
    let hash = *blake3::hash(&text(&faces.mine.what)?).as_bytes();
    let shown = if faces.mine.what.is_empty() { String::new() } else { hex::encode(hash) };
    let mut due: Vec<(String, Dated<String>)> = Vec::new();
    for (who, r) in &all.people {
        // no pass from them yet: told when there is
        if r.state == State::Friend && r.theirs.is_none() {
            continue;
        }
        let told = faces.told.get(who);
        let want = if friend(who) { shown.as_str() } else { "" };
        let soon = away || !want.is_empty();
        let last = told.map_or(if soon { 0 } else { r.at }, |o| o.at);
        let again = friend(who) && t >= last.saturating_add(if soon { AGAIN } else { ASK_LIFE });
        if want != told.map_or("", |o| o.what.as_str()) || again {
            due.push((who.clone(), Dated { at: t.max(told.map_or(0, |o| o.at) + 1), what: want.into() }));
        }
    }
    if !due.is_empty() {
        changing(sitting, |r| {
            due.retain_mut(|(who, d)| {
                let Ok(them) = person(who) else { return false };
                let record = r.all.of(&them);
                if record.state != State::Friend {
                    return d.what.is_empty();
                }
                d.at = d.at.max(record.floor + 1);
                // no pass to them yet: told when there is
                let Some(send) = record.tell(r.pair(*me, them), Say::Face(hash), d.at) else { return false };
                // what was not sent yet is old now; what no box knew the key of
                // stays, for its time to run out
                r.mine.out.retain(|o| o.unknown_since.is_some() || o.send.item.to != them || !matches!(o.send.item.say, Say::Face(_)));
                r.mine.out.push(Out { send, link: None, stamp: None, text: None, sealed: None, unknown_since: None });
                true
            });
            Ok(())
        })?;
    }
    // after what is to be sent is kept: told twice is no harm, never told is
    if !due.is_empty() || faces.theirs.iter().any(|(w, d)| !friend(w) || old(d)) {
        change(sitting, |mine, _| {
            mine.told.extend(due);
            mine.theirs.retain(|w, d| friend(w) && !old(d));
        })?;
    }
    Ok(())
}
