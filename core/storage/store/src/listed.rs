//! `list_under` and `resolve` against `list`, and what they look at
use super::*;
use crate::pieces::LOOKED_AT;

fn dice(mut x: u64) -> impl FnMut(u64) -> u64 {
    move |n| {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 33) % n
    }
}

fn client(dir: &Path) -> Client {
    Client::init(&dir.join("c"), "laptop").unwrap().0
}

// Libraries of names made to collide: conflict copies of files that share a
// beginning, files already named as a conflict copy is, a path that is not
// text, versions on their way, replaced, deleted and let go
#[test]
fn a_folder_and_a_name_are_read_as_the_whole_list_has_them() {
    let names: [&[u8]; 19] = [
        b"a", b"a.txt", b"a.tx", b"a b.txt", b"a b", b"ab", b"a/b.txt", b"a/b", b"a/b c.d.txt", b"a.d/b", b"a b/c.txt",
        b"a (conflict from laptop).txt", b"a (conflict from laptop)", b"a (conflict from 7 3).txt", b"a/b (conflict from phone).txt",
        b"a (conflict from phone) (conflict from laptop).txt", b"a (conflict fr.txt", b"a/\xff b.txt", b"a/\xff.txt",
    ];
    let mut conflicts = 0;
    for seed in 0..300 {
        let mut next = dice(seed);
        let dir = tempfile::tempdir().unwrap();
        let mut c = client(dir.path());
        let mine = c.cat.device;
        c.cat.devices.insert(7, "phone".into());
        // two devices of one name, and one with none
        c.cat.devices.insert(8, "phone".into());
        let like = c.put("a", b"x").and_then(|_| c.resolve("a").cloned()).unwrap();
        let mut made: Vec<VersionId> = vec![like.id];
        for seq in 1..=next(40) {
            let id = VersionId { device: [mine, 7, 8, 9][next(4) as usize], seq: 1000 + seq };
            let parent = (next(3) > 0).then(|| made[next(made.len() as u64) as usize]);
            // what only another device has is on its way
            let content = if next(5) == 0 { [9; 32] } else { like.content };
            let path = names[next(names.len() as u64) as usize].to_vec();
            c.cat.apply(Entry::Version(Version { id, path, parent, content, size: 1, time: next(6), deleted: next(8) == 0 }));
            made.push(id);
        }
        let gone: Vec<VersionId> = made.iter().copied().filter(|_| next(12) == 0).collect();
        c.cat.index.forget(&gone);
        c.find_coming();
        let all = c.list();
        let shown = |l: &Listed| (l.name.clone(), l.path.clone(), l.version, l.conflict);
        conflicts += all.iter().filter(|l| l.conflict).count();
        let mut asked: Vec<String> = names.iter().map(|n| String::from_utf8_lossy(n).into_owned()).collect();
        asked.extend(all.iter().map(|l| l.name.clone()));
        for name in &asked {
            let as_listed = all.iter().find(|l| l.name == *name).map(|l| l.version);
            assert_eq!(c.resolve(name).ok().filter(|v| !v.deleted).map(|v| v.id), as_listed, "seed {seed}, {name}");
            for (end, _) in name.char_indices().chain([(name.len(), ' ')]) {
                let under: Vec<_> = c.list_under(&name[..end]).iter().map(shown).collect();
                let whole: Vec<_> = all.iter().filter(|l| l.name.starts_with(&name[..end])).map(shown).collect();
                assert_eq!(under, whole, "seed {seed}, under {:?}", &name[..end]);
            }
        }
    }
    assert!(conflicts > 500, "{conflicts} conflict copies: the names never met");
}

// an empty folder is an entry of its own, its path with a slash after it: it
// is no file, in no listing, nor is a second one made elsewhere at once
#[test]
fn an_empty_folder_is_in_no_listing() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = client(dir.path());
    let like = c.put("trips/a.txt", b"x").and_then(|_| c.resolve("trips/a.txt").cloned()).unwrap();
    for (device, path) in [(7, "empty/"), (8, "empty/"), (7, "trips/"), (7, "trips/empty/")] {
        let id = VersionId { device, seq: 1000 + path.len() as u64 };
        c.cat.apply(Entry::Version(Version { id, path: path.into(), parent: None, size: 0, ..like.clone() }));
    }
    c.find_coming();
    assert_eq!(c.cat.index.listing(&BTreeSet::new()).len(), 5, "the entries are there");
    let names = |l: Vec<Listed>| l.into_iter().map(|l| l.name).collect::<Vec<_>>();
    assert_eq!(names(c.list()), ["trips/a.txt"]);
    for (prefix, there) in [("", 1), ("trips", 1), ("trips/", 1), ("trips/e", 0), ("empty", 0), ("empty/", 0), ("empty/ (conflict", 0)] {
        assert_eq!(c.list_under(prefix).len(), there, "under {prefix:?}");
    }
}

// counted in versions looked at, however long the library is
#[test]
fn a_large_library_costs_a_folder_or_a_missing_name_nothing() {
    let looked = [200u32, 20_000].map(|files| {
        let dir = tempfile::tempdir().unwrap();
        let mut c = client(dir.path());
        let like = c.put("settings/a", b"x").and_then(|_| c.resolve("settings/a").cloned()).unwrap();
        for i in 0..files {
            let id = c.cat.next_id();
            c.cat.apply(Entry::Version(Version { id, path: format!("photos/o/{i:06}").into_bytes(), parent: None, ..like.clone() }));
        }
        let mut cost = |f: &mut dyn FnMut(&mut Client)| {
            LOOKED_AT.set(0);
            f(&mut c);
            LOOKED_AT.get()
        };
        [
            cost(&mut |c| assert_eq!(c.list_under("settings/").len(), 1)),
            cost(&mut |c| assert_eq!(c.list_under("photos/o/000007").len(), 1)),
            cost(&mut |c| assert!(matches!(c.get("photos/gone/7"), Err(Error::NotFound(_))))),
            cost(&mut |c| assert!(matches!(c.get("settings/b (conflict from phone)"), Err(Error::NotFound(_))))),
        ]
    });
    assert_eq!(looked[0], [1, 1, 0, 0]);
    assert_eq!(looked[1], looked[0]);
}
