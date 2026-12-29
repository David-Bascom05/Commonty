// A computer set up again (a forgotten PIN, a cleared TPM; accounts.md, Losing
// things) is a new device to the account, and what it backs up is kept under a
// device's id. The app's own folder stays, so a note there says under which ids
// this computer was known: what the last of them chose goes along to the new
// one, and the backups made under all of them are this computer's.

use crate::settings::{DeviceInfo, Shared};
use std::io;
use std::path::Path;

pub const NOTE: &str = "backups-here";

/// The ids this computer has had, the oldest first and `me` last, noted in the
/// app's folder. A note that cannot be read now is an error and stays; one that
/// is damaged begins anew. An id is random and looked for in the account's own
/// settings, so one of another account that was here finds nothing
pub fn ids(dir: &Path, me: &str) -> io::Result<Vec<String>> {
    let path = dir.join(NOTE);
    let mut ids: Vec<String> = commonty_storage::kept::read(&path)?.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if ids.last().map(String::as_str) != Some(me) {
        ids.retain(|i| i != me);
        ids.push(me.into());
        commonty_storage::kept::write(&path, &serde_json::to_vec(&ids)?)?;
    }
    Ok(ids)
}

/// What was chosen under the earlier `ids` goes along to `me`; whether anything
/// changed. An id that is not there may still come with a sync, and is looked for
/// again. What was chosen under `me` already stands. The old line stays as it is:
/// a folder copied to another computer has the note too, and the first one still
/// backs up under its id
pub fn goes_along(s: &mut Shared, ids: &[String], me: &str) -> bool {
    let mut changed = false;
    for id in ids.iter().rev().filter(|i| *i != me) {
        let mut mine = s.devices.get(me).cloned().unwrap_or_default();
        if mine.was.contains(id) {
            continue;
        }
        let Some(old) = s.devices.get(id) else { continue };
        if !chosen(&mine) && chosen(old) {
            mine = DeviceInfo { name: mine.name, kind: mine.kind, system: mine.system, meta: mine.meta, was: mine.was, ..old.clone() };
        }
        mine.was.push(id.clone());
        mine.was.extend(old.was.clone());
        // never itself, or every other device would hide it
        mine.was.retain(|w| w != me);
        mine.was.sort();
        mine.was.dedup();
        s.devices.insert(me.into(), mine);
        changed = true;
    }
    changed
}

fn chosen(d: &DeviceInfo) -> bool {
    !d.folders.is_empty() || d.schedule.on
}

/// Whether `id` is one a computer had before it was set up again. Never `me`: this
/// computer is in use under it, whoever else has it in a note
pub fn before(s: &Shared, id: &str, me: &str) -> bool {
    id != me && s.devices.values().any(|d| d.was.iter().any(|w| w == id))
}

/// Every id the computer known as `id` has or had, its own first, as `me` sees it
pub fn all_of(s: &Shared, id: &str, me: &str) -> Vec<String> {
    let has = |d: &DeviceInfo| d.was.iter().any(|w| w == id);
    let mine = id == me || s.devices.get(me).is_some_and(has);
    let now = if mine { me } else { s.devices.iter().find(|(_, d)| has(d)).map_or(id, |(k, _)| k) };
    let was = s.devices.get(now).map(|d| d.was.clone()).unwrap_or_default();
    std::iter::once(now.to_string()).chain(was.into_iter().filter(|w| w != me)).collect()
}

/// Whether backups were on under this computer's name and are not now: nothing
/// said that it is the same one, and the person is told rather than left to find out
pub fn off(s: &Shared, me: &str) -> bool {
    let Some(mine) = s.devices.get(me).filter(|d| !chosen(d) && d.was.is_empty() && !d.name.is_empty()) else { return false };
    s.devices.iter().any(|(id, d)| id != me && !before(s, id, me) && d.schedule.on && !d.folders.is_empty() && d.name == mine.name && d.system == mine.system)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Schedule;

    fn desk() -> Shared {
        let mut s = Shared::default();
        let on = Schedule { on: true, ..Schedule::default() };
        s.devices.insert("a1".into(), DeviceInfo { name: "Desk PC".into(), system: "linux".into(), folders: vec!["/home/d/Docs".into()], schedule: on, last_scheduled: 700, running: true, ..DeviceInfo::default() });
        s.devices.insert("b7".into(), DeviceInfo { name: "Laptop".into(), system: "linux".into(), ..DeviceInfo::default() });
        s
    }
    fn named(s: &mut Shared, id: &str, name: &str) {
        s.devices.insert(id.into(), DeviceInfo { name: name.into(), system: "linux".into(), ..DeviceInfo::default() });
    }
    fn list(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|i| i.to_string()).collect()
    }

    #[test]
    fn the_note_keeps_every_id() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(ids(d.path(), "a1").unwrap(), ["a1"]);
        assert_eq!(ids(d.path(), "a2").unwrap(), ["a1", "a2"]);
        assert_eq!(ids(d.path(), "a2").unwrap(), ["a1", "a2"]);
        std::fs::write(d.path().join(NOTE), b"\x00\x01").unwrap();
        assert_eq!(ids(d.path(), "c1").unwrap(), ["c1"]);
        // not readable now: an error, and it stays
        std::fs::remove_file(d.path().join(NOTE)).unwrap();
        std::fs::create_dir(d.path().join(NOTE)).unwrap();
        assert!(ids(d.path(), "c1").is_err());
        assert!(d.path().join(NOTE).is_dir());
    }

    #[test]
    fn folders_schedule_and_the_last_run_go_along() {
        let mut s = desk();
        named(&mut s, "a2", "Desk PC");
        assert!(goes_along(&mut s, &list(&["a1", "a2"]), "a2"));
        let now = &s.devices["a2"];
        assert_eq!((now.folders.as_slice(), now.schedule.on, now.last_scheduled, now.running), (&["/home/d/Docs".to_string()][..], true, 700, true));
        assert_eq!(s.devices["a1"], desk().devices["a1"]);
        assert_eq!(all_of(&s, "a1", "a2"), ["a2", "a1"]);
        assert_eq!(all_of(&s, "a1", "b7"), ["a2", "a1"]);
        assert_eq!(all_of(&s, "b7", "a2"), ["b7"]);
        assert!(before(&s, "a1", "b7") && !before(&s, "a2", "b7"));
        assert!(!goes_along(&mut s, &list(&["a1", "a2"]), "a2"), "once");
        // what the person then takes away does not come back
        s.devices.get_mut("a2").unwrap().folders.clear();
        s.devices.get_mut("a2").unwrap().schedule.on = false;
        assert!(!goes_along(&mut s, &list(&["a1", "a2"]), "a2") && !off(&s, "a2"));
        // and a third time, from the second
        s.devices.get_mut("a2").unwrap().folders.push("/home/d/New".into());
        named(&mut s, "a3", "Desk PC");
        assert!(goes_along(&mut s, &list(&["a1", "a2", "a3"]), "a3"));
        assert_eq!(s.devices["a3"].folders, ["/home/d/New"]);
        assert_eq!(all_of(&s, "a2", "a3"), ["a3", "a1", "a2"]);
    }

    // the app's folder came along on a cloned disk or a copied home folder
    #[test]
    fn a_first_computer_still_in_use_goes_on_as_it_was() {
        let mut s = desk();
        named(&mut s, "a2", "Desk PC");
        assert!(goes_along(&mut s, &list(&["a1", "a2"]), "a2"));
        assert!(s.devices["a1"].schedule.on && s.devices["a2"].schedule.on);
        assert_eq!(s.devices["a2"].folders, s.devices["a1"].folders);
        assert!(!before(&s, "a1", "a1") && !before(&s, "a2", "a1"));
        assert_eq!(all_of(&s, "a1", "a1"), ["a1"]);
        assert_eq!(all_of(&s, "a2", "a1"), ["a2"], "its own are not the other's to it");
        assert!(!off(&s, "a1") && !off(&s, "a2"));
        assert!(!goes_along(&mut s, &list(&["a1"]), "a1") && !goes_along(&mut s, &list(&["a1", "a2"]), "a2"));
        // a third of that name, never set up for backups, is told of no old line
        named(&mut s, "a4", "Desk PC");
        s.devices.get_mut("a2").unwrap().schedule.on = false;
        assert!(!off(&s, "a4"));
    }

    #[test]
    fn a_computer_is_never_among_its_own_earlier_ids() {
        let mut s = desk();
        named(&mut s, "a2", "Desk PC");
        s.devices.get_mut("a1").unwrap().was = list(&["a0", "a2"]);
        assert!(goes_along(&mut s, &list(&["a1", "a2"]), "a2"));
        assert_eq!(s.devices["a2"].was, ["a0", "a1"]);
        assert!(!goes_along(&mut s, &list(&["a1", "a2"]), "a2"));
    }

    #[test]
    fn what_is_not_here_yet_is_looked_for_again_and_a_new_choice_stands() {
        let mut s = Shared::default();
        named(&mut s, "a2", "Desk PC");
        assert!(!goes_along(&mut s, &list(&["a1", "a2"]), "a2"));
        s.devices.get_mut("a2").unwrap().folders.push("/home/d/New".into());
        s.devices.insert("a1".into(), desk().devices["a1"].clone());
        assert!(goes_along(&mut s, &list(&["a1", "a2"]), "a2"));
        assert_eq!(s.devices["a2"].folders, ["/home/d/New"]);
        assert_eq!(all_of(&s, "a2", "a2"), ["a2", "a1"], "the backups are this computer's all the same");
    }

    #[test]
    fn a_computer_that_backed_up_and_does_not_now_is_told() {
        let mut s = desk();
        named(&mut s, "a2", "Desk PC");
        assert!(off(&s, "a2"));
        assert!(!off(&s, "b7") && !off(&s, "a1") && !off(&s, "zz"));
        s.devices.get_mut("a2").unwrap().folders.push("/home/d/Docs".into());
        assert!(!off(&s, "a2"));
    }
}
