//! Mail that comes later (docs/design/email.md, Later): received mail put off
//! until a time. Kept in a synced file of its own beside the list, by message;
//! the messages do not change, so an older app shows them in the inbox. The
//! clock of whatever device looks ends it: nothing is written when it does.
//! And when a draft goes by itself, from the first device that is open then.
use crate::{lists, records};
use commonty_app_core::commands::MailSnooze;
use commonty_app_device::device::Device;
use commonty_mail::index::Entry;
use commonty_storage::merged::Mergeable;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const LATER: &str = commonty_app_device::reads::MAIL_LATER;

/// the last second of the year 9999
const LAST: u64 = 253_402_300_799;
/// how long one that came back stands where it did, and what was taken back is
/// known: past that it is an old message like any other
const KEPT: u64 = 400 * 86400;

/// The time a person chose, or that they took it back, and when they did
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Choice {
    at: u64,
    until: Option<u64>,
}

/// A draft that goes by itself from a time on, or no more: `of` is what it says
/// (drafts::content), and one that says anything else does not go. Named here
/// from the first version of this file on, so that none writes it without them
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Timed {
    at: u64,
    when: Option<u64>,
    of: String,
    /// aliases, and whom the person was told they reach
    #[serde(default)]
    confirm: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Later {
    /// received mail, by its id
    emails: BTreeMap<String, Choice>,
    /// drafts, by theirs
    sends: BTreeMap<String, Timed>,
}

// of two choices for one the later, whole (`at` is what they are ordered by first)
fn joined<C: Clone + Default + Ord>(base: &BTreeMap<String, C>, a: &BTreeMap<String, C>, b: &BTreeMap<String, C>) -> BTreeMap<String, C> {
    let none = C::default();
    let one = |id: &String| {
        let [was, x, y] = [base, a, b].map(|c| c.get(id).unwrap_or(&none));
        let now = if x == was { y } else if y == was { x } else { x.max(y) };
        (*now != none).then(|| (id.clone(), now.clone()))
    };
    a.keys().chain(b.keys()).filter_map(one).collect()
}

impl Mergeable for Later {
    fn decode(b: &[u8]) -> Option<Later> {
        serde_json::from_slice(b).ok()
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    fn merge(base: Option<&Later>, a: &Later, b: &Later) -> Later {
        let none = Later::default();
        let base = base.unwrap_or(&none);
        Later { emails: joined(&base.emails, &a.emails, &b.emails), sends: joined(&base.sends, &a.sends, &b.sends) }
    }
}

impl Later {
    /// Until when a message is put off, if it is now
    pub(crate) fn asleep(&self, e: &Entry, now: u64) -> Option<u64> {
        self.until(e).filter(|u| *u > now)
    }

    /// When one that was put off came back
    pub(crate) fn back(&self, e: &Entry, now: u64) -> Option<u64> {
        self.until(e).filter(|u| *u <= now)
    }

    // only what would be in the inbox: archived or thrown away meanwhile, it
    // is there
    fn until(&self, e: &Entry) -> Option<u64> {
        if self.emails.is_empty() || !waits(e) {
            return None;
        }
        self.emails.get(&e.id)?.until
    }

    /// When the next one comes back
    pub(crate) fn next(&self, list: &[&Entry], now: u64) -> Option<u64> {
        list.iter().filter_map(|e| self.asleep(e, now)).min()
    }
}

/// When a draft that says `of` goes by itself, and whom its aliases were said
/// to reach
pub(crate) fn sent_at(d: &Device, id: &str, of: &str) -> Option<(u64, BTreeMap<String, String>)> {
    let later = records::here::<Later>(d, LATER);
    let t = later.sends.get(id).filter(|t| t.of == of)?;
    Some((t.when?, t.confirm.clone()))
}

/// When a time was last given to a draft that says `of`, or taken back
pub(crate) fn chosen(d: &Device, id: &str, of: &str) -> Option<u64> {
    records::here::<Later>(d, LATER).sends.get(id).filter(|t| t.of == of).map(|t| t.at)
}

/// Every draft that goes by itself: which, when, and what it said
pub(crate) fn sends(d: &Device) -> Vec<(String, u64, String)> {
    let later = records::here::<Later>(d, LATER);
    later.sends.iter().filter_map(|(id, t)| Some((id.clone(), t.when?, t.of.clone()))).collect()
}

/// A draft that says `of` goes by itself from `when` on, or no more
pub(crate) fn send_at(d: &Device, id: &str, of: &str, when: Option<u64>, confirm: &BTreeMap<String, String>) -> Result<(), String> {
    if when.is_some_and(|w| w > LAST) {
        return Err("no such time".into());
    }
    let now = records::now();
    records::update_seen(d, LATER, |old: Option<&Later>, read| {
        let mut new = old.cloned().unwrap_or_default();
        // (not read, it may go by itself for all this device knows)
        if read && when.is_none() && new.sends.get(id).is_none_or(|t| t.when.is_none()) {
            return Ok(None);
        }
        new.sends.insert(id.into(), Timed { at: now, when, of: of.into(), confirm: confirm.clone() });
        new.sends.retain(|_, t| t.when.unwrap_or(0).max(t.at) + KEPT > now);
        Ok(Some(new))
    })
}

fn waits(e: &Entry) -> bool {
    !e.sent && !e.archived() && !e.trashed() && e.spam != Some(true)
}

/// Each put off until its time, or no more; one that is not in the inbox is
/// passed over. Answers how each was, which given here again takes it back
pub(crate) fn snooze(d: &Device, emails: &[MailSnooze]) -> Result<Vec<MailSnooze>, String> {
    if emails.iter().any(|s| s.until.is_some_and(|u| u > LAST)) {
        return Err("no such time".into());
    }
    let (index, _) = lists::here(d, &crate::mail::last_list(d, &d.account_key()?))?;
    let there: std::collections::HashSet<&str> = index.all().into_iter().filter(|e| waits(e)).map(|e| e.id.as_str()).collect();
    let now = records::now();
    let mut was: BTreeMap<Option<u64>, Vec<String>> = BTreeMap::new();
    records::update(d, LATER, |old: Option<&Later>| {
        let mut new = old.cloned().unwrap_or_default();
        was.clear();
        for s in emails {
            for id in s.ids.iter().filter(|id| there.contains(id.as_str())) {
                let before = new.emails.insert(id.clone(), Choice { at: now, until: s.until }).unwrap_or_default();
                was.entry(before.until).or_default().push(id.clone());
            }
        }
        new.emails.retain(|_, c| c.until.unwrap_or(c.at) + KEPT > now);
        Ok((!was.is_empty()).then_some(new))
    })?;
    if was.is_empty() {
        return Err("no such message in the inbox".into());
    }
    Ok(was.into_iter().map(|(until, ids)| MailSnooze { ids, until }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(all: &[(&str, u64, Option<u64>)]) -> Later {
        Later { emails: all.iter().map(|(id, at, until)| (id.to_string(), Choice { at: *at, until: *until })).collect(), ..Later::default() }
    }

    #[test]
    fn each_message_keeps_the_later_choice() {
        let both = |base: Option<&Later>, a: &Later, b: &Later| {
            let one = Later::merge(base, a, b);
            assert_eq!(one, Later::merge(base, b, a));
            one
        };
        let base = of(&[("a", 1, Some(50)), ("b", 1, Some(50))]);
        // apart, each its own; the same one, the later choice, also one that takes it back
        let x = of(&[("a", 5, Some(90)), ("b", 1, Some(50)), ("c", 5, Some(60))]);
        let y = of(&[("a", 6, None), ("b", 4, Some(70))]);
        assert_eq!(both(Some(&base), &x, &y), of(&[("a", 6, None), ("b", 4, Some(70)), ("c", 5, Some(60))]));
        assert_eq!(both(None, &x, &y), of(&[("a", 6, None), ("b", 4, Some(70)), ("c", 5, Some(60))]));
        // forgotten as old on one side: gone, unless chosen anew
        assert_eq!(both(Some(&base), &of(&[]), &base), of(&[]));
        assert_eq!(both(Some(&base), &of(&[]), &of(&[("a", 9, Some(99))])), of(&[("a", 9, Some(99))]));
        // drafts are kept, and joined the same way
        let send = |at, when| Later { sends: [("d".into(), Timed { at, when, of: "x".into(), ..Timed::default() })].into(), ..Later::default() };
        let (x, y) = (send(2, Some(80)), send(3, None));
        assert_eq!(both(Some(&send(1, Some(70))), &x, &y), y);
        assert_eq!(Later::decode(&x.encode()), Some(x));
    }
}
