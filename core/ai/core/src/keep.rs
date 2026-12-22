//! Reading what the member kept, across devices (docs/design/ai.md). A file
//! that cannot be read is never an empty one: writing over it would destroy
//! what is there. A path may also come as several copies, when two devices
//! changed it before syncing; they are merged, and if any copy cannot be
//! read the whole is unreadable, so nothing is written over the copy that
//! could not be seen.
use crate::provider::Key;

#[derive(Debug, PartialEq)]
pub enum Loaded<T> {
    Missing,
    Value(T),
    Unreadable,
}

/// The copies of one path, parsed and merged
pub fn load<T>(copies: &[Vec<u8>], parse: impl Fn(&[u8]) -> Option<T>, merge: impl Fn(T, T) -> T) -> Loaded<T> {
    let mut all = Vec::with_capacity(copies.len());
    for c in copies {
        match parse(c) {
            Some(v) => all.push(v),
            None => return Loaded::Unreadable,
        }
    }
    match all.into_iter().reduce(merge) {
        Some(v) => Loaded::Value(v),
        None => Loaded::Missing,
    }
}

impl<T> Loaded<T> {
    /// For showing: what is there, else the default (the member is told when it is unreadable)
    pub fn for_view(self, default: T) -> T {
        match self {
            Loaded::Value(v) => v,
            Loaded::Missing | Loaded::Unreadable => default,
        }
    }

    /// For changing and writing back: unreadable refuses, so nothing is written over it
    pub fn for_write(self, default: T) -> Result<T, String> {
        match self {
            Loaded::Value(v) => Ok(v),
            Loaded::Missing => Ok(default),
            Loaded::Unreadable => Err("What was saved cannot be read now, so nothing was changed. It is still there; try again after syncing.".into()),
        }
    }
}

/// The member's provider keys, merged: a removal (a tombstone with no
/// secret) on any device wins over the key, so a removed key stays removed
pub fn merge_provider_keys(a: Vec<Key>, b: Vec<Key>) -> Vec<Key> {
    let mut out = a;
    for k in b {
        match out.iter_mut().find(|x| x.id == k.id) {
            Some(x) => {
                if x.removed.is_none() && k.removed.is_some() {
                    *x = k;
                } else if let (Some(p), Some(q)) = (x.removed, k.removed) {
                    x.removed = Some(p.min(q));
                }
            }
            None => out.push(k),
        }
    }
    for k in out.iter_mut().filter(|k| k.removed.is_some()) {
        k.secret.clear();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str, secret: &str) -> Key {
        Key { id: id.into(), provider: "anthropic".into(), name: id.into(), secret: secret.into(), base: None, removed: None, added: 1 }
    }
    fn parse_keys(b: &[u8]) -> Option<Vec<Key>> {
        serde_json::from_slice(b).ok()
    }
    fn bytes(k: &[Key]) -> Vec<u8> {
        serde_json::to_vec(k).unwrap()
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_an_empty_one() {
        let l = load(&[b"\x00garbage".to_vec()], parse_keys, merge_provider_keys);
        assert_eq!(l, Loaded::Unreadable);
        assert!(l.for_write(vec![]).is_err(), "adding a key must not write over it");
    }

    #[test]
    fn no_copies_is_missing_and_a_new_member_starts_empty() {
        let l: Loaded<Vec<Key>> = load(&[], parse_keys, merge_provider_keys);
        assert_eq!(l, Loaded::Missing);
        assert_eq!(l.for_write(vec![]), Ok(vec![]));
    }

    #[test]
    fn showing_an_unreadable_file_shows_nothing_but_never_writes() {
        let l = load(&[b"x".to_vec()], parse_keys, merge_provider_keys);
        assert!(l.for_view(vec![]).is_empty());
    }

    #[test]
    fn one_unreadable_copy_makes_the_whole_unreadable() {
        let good = bytes(&[key("a", "s1")]);
        let l = load(&[good, b"x".to_vec()], parse_keys, merge_provider_keys);
        assert_eq!(l, Loaded::Unreadable);
    }

    #[test]
    fn two_devices_each_adding_a_key_keep_both() {
        let l = load(&[bytes(&[key("a", "s1")]), bytes(&[key("b", "s2")])], parse_keys, merge_provider_keys);
        let Loaded::Value(v) = l else { panic!() };
        let mut ids: Vec<_> = v.iter().map(|k| k.id.clone()).collect();
        ids.sort();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn a_key_removed_on_one_device_stays_removed_and_its_secret_is_gone() {
        let gone = Key { secret: String::new(), removed: Some(5), ..key("a", "") };
        let l = load(&[bytes(&[key("a", "s1"), key("b", "s2")]), bytes(&[gone])], parse_keys, merge_provider_keys);
        let Loaded::Value(v) = l else { panic!() };
        let a = v.iter().find(|k| k.id == "a").unwrap();
        assert!(a.removed.is_some() && a.secret.is_empty());
        assert_eq!(v.iter().find(|k| k.id == "b").unwrap().secret, "s2");
    }

    #[test]
    fn settings_changed_on_two_devices_keep_the_later_and_an_unreadable_one_stops_a_change() {
        use crate::route::Settings;
        let a = Settings { at: 5, ..Default::default() };
        let b = Settings { at: 9, ..Default::default() };
        let parse = |x: &[u8]| serde_json::from_slice::<Settings>(x).ok();
        let l = load(&[serde_json::to_vec(&a).unwrap(), serde_json::to_vec(&b).unwrap()], parse, |a, b| Settings::merge(&a, &b));
        assert_eq!(l, Loaded::Value(b));
        assert!(load(&[b"{".to_vec()], parse, |a, b| Settings::merge(&a, &b)).for_write(Settings::default()).is_err());
    }

    #[test]
    fn a_revoked_app_key_stays_revoked_across_two_devices() {
        use crate::openai::{merge_keys, AppKey};
        let parse = |x: &[u8]| serde_json::from_slice::<Vec<AppKey>>(x).ok();
        let live = serde_json::to_vec(&[AppKey { id: "k".into(), name: "n".into(), hash: "h".into(), limit: Default::default(), daily_cap: None, made: 1, revoked: None, last_used: None, last_program: None }]).unwrap();
        let dead = serde_json::to_vec(&[AppKey { id: "k".into(), name: "n".into(), hash: "h".into(), limit: Default::default(), daily_cap: None, made: 1, revoked: Some(3), last_used: None, last_program: None }]).unwrap();
        let Loaded::Value(v) = load(&[live, dead], parse, |a, b| merge_keys(&a, &b)) else { panic!() };
        assert_eq!(v[0].revoked, Some(3));
    }
}
