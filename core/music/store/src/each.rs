//! Two devices' copies of one of the person's records, joined choice by
//! choice from the copy both were made from (`commonty_storage::choices`);
//! where that does not say, the type's own `merge` does (the later).
use crate::Joinable;
use commonty_storage::choices;

// changed as one: an address of one device's and another's password were
// never one server; so is how far an episode was heard
const TOGETHER: &[&[&str]] = &[&["base", "user", "password"], &["ms", "done"]];

/// `a` and `b` as one: made from `base`, if that is known
pub fn of<T: Joinable>(base: Option<&T>, a: &T, b: &T) -> T {
    let both = a.joined(b);
    let value = |t: &T| serde_json::to_value(t).unwrap_or_default();
    let made = choices::joined(base.map(value).as_ref(), &value(a), &value(b), &value(&both), TOGETHER);
    // more than such a record holds is not one
    serde_json::from_value::<T>(made).ok().filter(T::fits).unwrap_or(both)
}

/// `mine`, which a person here made of `here`, over what storage has: another
/// device may have changed that since
pub fn over<T: Joinable>(here: Option<&T>, mine: &T, there: Option<T>) -> T {
    match (here, there) {
        (_, None) => mine.clone(),
        (None, Some(there)) => mine.joined(&there),
        // what this device knows and storage does not yet is no other's change
        (Some(here), Some(there)) => of(Some(here), mine, &here.joined(&there)),
    }
}

#[cfg(test)]
mod tests {
    use crate::mine::{Folder, Folders, Mark, Marks, Playlist, Servers, Settings, Source, Sub, Subscriptions};
    use crate::{join_of, Joinable};

    // both ways round, and with a device that joins the result again
    fn join<T: Joinable + PartialEq + std::fmt::Debug>(base: &T, a: &T, b: &T) -> T {
        let bytes = |t: &T| serde_json::to_vec(t).unwrap();
        let of = |base: Option<&T>, a: &T, b: &T| -> T { serde_json::from_slice(&join_of::<T>(base.map(bytes).as_deref(), &bytes(a), &bytes(b)).unwrap()).unwrap() };
        let made = of(Some(base), a, b);
        assert_eq!(made, of(Some(base), b, a), "the other way round");
        assert_eq!(made, of(Some(a), a, &made), "joined again");
        assert_eq!(*a, of(Some(base), a, base));
        assert_eq!(*a, of(Some(base), a, a));
        // what both were made from not known: as before, the type's own word
        assert_eq!(of(None, a, b), a.joined(b));
        made
    }

    #[test]
    fn a_star_and_a_rating_are_both_kept() {
        let of = |marks: &[(&str, bool, Option<u8>, i64)]| Marks { items: marks.iter().map(|(k, star, rating, at)| (k.to_string(), Mark { star: *star, rating: *rating, at: *at })).collect() };
        let base = of(&[("t:1", false, None, 1), ("t:2", true, Some(3), 1)]);
        let a = of(&[("t:1", true, None, 5), ("t:2", false, Some(3), 5), ("t:3", true, None, 5)]);
        let b = of(&[("t:1", false, Some(4), 6), ("t:2", true, Some(2), 4), ("t:4", true, None, 6)]);
        assert_eq!(join(&base, &a, &b), of(&[("t:1", true, Some(4), 7), ("t:2", false, Some(2), 6), ("t:3", true, None, 5), ("t:4", true, None, 6)]));
        // the same choice made twice: the later
        let (a, b) = (of(&[("t:2", true, Some(5), 7)]), of(&[("t:2", true, Some(1), 8)]));
        assert_eq!(join(&of(&[("t:2", true, Some(3), 1)]), &a, &b).items["t:2"].rating, Some(1));
        // one taken off stays off beside another's star
        let (a, b) = (of(&[("t:2", true, None, 7)]), of(&[("t:2", false, Some(3), 8)]));
        assert_eq!(join(&of(&[("t:2", true, Some(3), 1)]), &a, &b), of(&[("t:2", false, None, 9)]));
    }

    #[test]
    fn a_playlists_name_picture_and_songs_are_choices_of_their_own() {
        let song = |n: u8| commonty_music_core::entry::TrackRef { space: "a".repeat(32), id: format!("{n:032x}") };
        let base = Playlist { id: "1".repeat(32), name: "Road".into(), picture: None, tracks: vec![song(1)], changed: 1, deleted: false };
        let a = Playlist { name: "Long road".into(), changed: 5, ..base.clone() };
        let b = Playlist { tracks: vec![song(1), song(2)], changed: 6, ..base.clone() };
        let c = Playlist { picture: Some("2".repeat(32)), changed: 4, ..base.clone() };
        assert_eq!(join(&base, &a, &b), Playlist { name: "Long road".into(), tracks: vec![song(1), song(2)], changed: 7, ..base.clone() });
        assert_eq!(join(&base, &b, &c), Playlist { picture: c.picture.clone(), tracks: b.tracks.clone(), changed: 7, ..base.clone() });
        // deleted here and changed there: the later word on the whole of it
        let gone = Playlist { deleted: true, changed: 5, ..base.clone() };
        assert_eq!(join(&base, &gone, &b), b);
        assert_eq!(join(&base, &gone, &c), gone);
    }

    #[test]
    fn settings_servers_subscriptions_and_folders_too() {
        let base = Settings { changed: 1, ..Settings::default() };
        let (a, b) = (Settings { lookups: true, changed: 5, ..base.clone() }, Settings { cache_cap: Some(9), changed: 6, ..base.clone() });
        assert_eq!(join(&base, &a, &b), Settings { lookups: true, cache_cap: Some(9), changed: 7, ..base });

        let at = |name: &str, address: &str, password: &str, at| Servers { items: [("s1".to_string(), Source { name: name.into(), base: address.into(), user: "u".into(), password: password.into(), added: 1, at, removed: false })].into() };
        let base = at("Home", "https://one.example", "old", 1);
        assert_eq!(join(&base, &at("Attic", "https://one.example", "old", 5), &at("Home", "https://one.example", "new", 6)), at("Attic", "https://one.example", "new", 7));
        // a password is only ever sent to the address it was typed for
        let (moved, retyped) = (at("Home", "https://two.example", "old", 5), at("Home", "https://one.example", "new", 6));
        assert_eq!(join(&base, &moved, &retyped), retyped);

        let show = |title: &str, at, removed| Subscriptions { feeds: [("https://feed.example/a".to_string(), Sub { title: title.into(), added: 1, at, removed, played: Default::default() })].into() };
        assert_eq!(join(&show("Show", 1, false), &show("The Show", 5, false), &show("Show", 6, true)), show("Show", 6, true));

        let of = |items: &[(&str, &str, i64)]| Folders { items: items.iter().map(|(id, name, at)| (id.repeat(32), Folder { name: name.to_string(), at: *at, removed: false })).collect(), places: Default::default() };
        assert_eq!(join(&of(&[("1", "Pop", 1)]), &of(&[("1", "Pop songs", 5)]), &of(&[("1", "Pop", 1), ("2", "Jazz", 6)])), of(&[("1", "Pop songs", 5), ("2", "Jazz", 6)]));
    }
}
