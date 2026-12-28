// Names across systems (files-drive.md): reversible on each system's rules,
// and no stored name yields a path outside the folder, with hostile names
use commonty_drive::names::{self, System, ALL};
use commonty_drive::tree::{build, File, Kind, Sources};
use commonty_storage_core::index::VersionId;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

fn hostile_part() -> impl Strategy<Value = Vec<u8>> {
    let piece = prop_oneof![
        Just(b"a".to_vec()),
        Just(b"A".to_vec()),
        Just(b"report".to_vec()),
        Just(b"Report".to_vec()),
        Just(b".txt".to_vec()),
        Just(b".".to_vec()),
        Just(b"..".to_vec()),
        Just(b" ".to_vec()),
        Just(b"\\".to_vec()),
        Just(b"\0".to_vec()),
        Just(b"\x01".to_vec()),
        Just(b"<>:\"|?*".to_vec()),
        Just(b"CON".to_vec()),
        Just(b"con".to_vec()),
        Just(b"Lpt1".to_vec()),
        Just(b"nul.".to_vec()),
        Just("é".as_bytes().to_vec()),
        Just("É".as_bytes().to_vec()),
        Just("\u{FF1C}".as_bytes().to_vec()),
        Just(b" (2)".to_vec()),
        Just(b"\xff".to_vec()),
        Just(b"\xc3".to_vec()),
        Just("x".repeat(120).into_bytes()),
        Just("日本".repeat(30).into_bytes()),
    ];
    prop::collection::vec(piece, 1..5).prop_map(|v| v.concat())
}

fn hostile_path() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(hostile_part(), 1..4).prop_map(|parts| parts.join(&b'/'))
}

fn file(path: Vec<u8>) -> File {
    File { path, version: Some(VersionId { device: 1, seq: 1 }), size: 1, time: 0, conflict: false }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    // a folder's stored parts, shown: every name valid on the system, none
    // two the system takes for one, and each back to its own stored part
    #[test]
    fn settle_is_reversible_on_every_system(parts in prop::collection::btree_set(hostile_part(), 1..12)) {
        let parts: Vec<Vec<u8>> = parts.into_iter().filter(|p| names::part_ok(p)).collect();
        for sys in ALL {
            let shown: Vec<String> = parts.iter().map(|p| names::shown(p, sys).0).collect();
            let settled = names::settle(&shown, &[], sys);
            let mut back: BTreeMap<String, &Vec<u8>> = BTreeMap::new();
            for (p, n) in parts.iter().zip(&settled) {
                prop_assert!(sys.allows(n), "{sys:?} refuses {n:?} from {p:?}");
                prop_assert!(back.insert(sys.key(n), p).is_none(), "{sys:?}: {n:?} twice");
            }
            prop_assert_eq!(back.len(), parts.len());
        }
    }

    // threat: a hostile name in a shared space (`..`, reserved names, case
    // clashes) is refused or mapped when the tree is built, and no node's
    // path ever climbs out of the folder or names nothing
    #[test]
    fn threat_hostile_name_in_shared_space_never_climbs_out(paths in prop::collection::vec(hostile_path(), 1..20)) {
        for sys in ALL {
            let space = commonty_drive::tree::Space {
                record: "ab".repeat(32), name: "..".into(), rung: commonty_accounts_core::access::Rung::Write,
                files_hidden: false, files: paths.iter().cloned().map(file).collect(), folders: vec![],
            };
            let src = Sources { files: paths.iter().cloned().map(file).collect(), spaces: vec![space], ..Default::default() };
            let t = build(&src, sys);
            let mut seen = BTreeSet::new();
            for n in t.nodes() {
                if n.parent.is_none() { continue; }
                prop_assert!(sys.allows(&n.name), "{sys:?} refuses {:?}", n.name);
                prop_assert!(seen.insert((n.parent.clone(), sys.key(&n.name))), "{:?} twice in one folder", n.name);
                let path = t.path(&n.id);
                prop_assert!(path.iter().all(|p| p != "." && p != ".." && !p.is_empty() && !p.contains('/')), "{path:?}");
                prop_assert_eq!(t.at(&path.iter().map(String::as_str).collect::<Vec<_>>()).map(|x| &x.id), Some(&n.id));
            }
            let bad = paths.iter().filter(|p| !names::path_ok(p)).count();
            prop_assert_eq!(t.refused, bad * 2, "own and the space's copy");
            for p in paths.iter().filter(|p| names::path_ok(p)) {
                prop_assert!(t.get(&commonty_drive::tree::Id::own(p, false)).is_some_and(|n| n.kind == Kind::File) || t.get(&commonty_drive::tree::Id::own(p, true)).is_some());
            }
        }
    }
}

#[test]
fn windows_names_map_back_through_the_folder() {
    let stored = ["a<b", "CON", "con.txt", "trail.", "Report.pdf", "report.pdf"];
    let src = Sources { files: stored.iter().map(|s| file(s.as_bytes().to_vec())).collect(), ..Default::default() };
    let t = build(&src, System::Windows);
    let files = commonty_drive::tree::Id::files();
    let shown: Vec<String> = t.list(&files).iter().map(|n| n.name.clone()).collect();
    for want in ["a\u{FF1C}b", "CON_", "con_.txt", "trail._", "Report.pdf", "report (2).pdf"] {
        assert!(shown.contains(&want.to_string()), "{want} in {shown:?}");
    }
    // each shown name finds its own stored file, whatever case the system asks in
    for s in stored {
        let n = t.get(&commonty_drive::tree::Id::own(s.as_bytes(), false)).unwrap();
        assert_eq!(t.child(&files, &n.name.to_uppercase()).map(|x| &x.id), Some(&n.id), "{s}");
    }
    let linux = build(&src, System::Linux);
    assert!(linux.list(&files).iter().any(|n| n.name == "a<b"));
}
