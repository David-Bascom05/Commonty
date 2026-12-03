use commonty_storage_core::index::{
    canonical, conflict_name, forget, heads, history, insert, listing, merge, sort_versions, Index,
    Version, VersionId,
};
use proptest::prelude::*;

fn version(
    device: u64,
    seq: u64,
    path: &str,
    parent: Option<(u64, u64)>,
    time: u64,
    deleted: bool,
) -> Version {
    Version {
        id: VersionId { device, seq },
        path: path.as_bytes().to_vec(),
        parent: parent.map(|(device, seq)| VersionId { device, seq }),
        content: [seq as u8; 32],
        size: seq,
        time,
        deleted,
    }
}

// a random history: devices save, edit, delete and rename on top of what they
// have seen, so parents always name earlier versions
fn histories() -> impl Strategy<Value = Vec<Version>> {
    prop::collection::vec(
        (
            0u64..3,
            0usize..4,
            any::<prop::sample::Index>(),
            0u8..10,
            0u64..1000,
        ),
        0..40,
    )
    .prop_map(|ops| {
        let paths = ["a.txt", "b/c.pdf", "d", "b/e"];
        let mut out: Vec<Version> = vec![];
        let mut seq = [0u64; 3];
        for (device, path, parent, kind, time) in ops {
            seq[device as usize] += 1;
            let parent_v = if out.is_empty() || kind < 3 {
                None
            } else {
                Some(out[parent.index(out.len())].clone())
            };
            let path = match (&parent_v, kind) {
                (Some(p), 3..=7) => String::from_utf8(p.path.clone()).unwrap(),
                _ => paths[path].to_string(),
            };
            out.push(version(
                device,
                seq[device as usize],
                &path,
                parent_v.map(|p| (p.id.device, p.id.seq)),
                time,
                kind == 7,
            ));
        }
        out
    })
}

fn build(vs: &[Version]) -> Index {
    let mut idx = Index::default();
    for v in vs {
        idx = insert(&idx, v);
    }
    idx
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    // property 7: devices that saw the same changes agree, in any order
    #[test]
    fn merge_converges(h in histories(), split in any::<prop::sample::Index>(), cut in any::<prop::sample::Index>()) {
        let all = build(&h);
        prop_assert!(canonical(&all));
        let mut shuffled = h.clone();
        shuffled.reverse();
        prop_assert_eq!(&build(&shuffled), &all);
        let at = if h.is_empty() { 0 } else { split.index(h.len()) };
        let at2 = if h.is_empty() { 0 } else { cut.index(h.len()) };
        let a = build(&h[..at]);
        let b = build(&h[at..]);
        let c = build(&h[at2..]);
        prop_assert_eq!(&merge(&a, &b), &merge(&b, &a));
        prop_assert_eq!(&merge(&a, &b), &all);
        prop_assert_eq!(merge(&merge(&a, &b), &c), merge(&a, &merge(&b, &c)));
        prop_assert_eq!(&merge(&a, &a), &a);
        prop_assert_eq!(sort_versions(&h), all.versions.clone());
        prop_assert_eq!(listing(&merge(&a, &b)), listing(&merge(&b, &a)));
    }

    // property 8: every save from every device stays, under its name, as a
    // conflict beside it, or in history once something replaced it
    #[test]
    fn keeping_both_never_loses_a_version(h in histories()) {
        let idx = build(&h);
        let hs = heads(&idx);
        let rows = listing(&idx);
        for (i, v) in idx.versions.iter().enumerate() {
            prop_assert!(history(&idx, &v.path).contains(&(i as u64)));
            if hs[i] && !v.deleted {
                prop_assert!(rows.iter().any(|r| r.at == i as u64));
            }
        }
        // one name per path, any others are conflicts
        for (n, r) in rows.iter().enumerate() {
            let path = &idx.versions[r.at as usize].path;
            let first = rows.iter().position(|q| &idx.versions[q.at as usize].path == path).unwrap();
            prop_assert_eq!(r.conflict, first != n);
        }
    }

    #[test]
    fn forgetting_survives_merges(h in histories(), pick in any::<prop::sample::Index>()) {
        prop_assume!(!h.is_empty());
        let all = build(&h);
        let gone = h[pick.index(h.len())].id;
        let thinned = forget(&all, &[gone]);
        let rejoined = merge(&thinned, &all);
        prop_assert!(rejoined.forgotten.contains(&gone));
        for r in listing(&rejoined) {
            prop_assert!(rejoined.versions[r.at as usize].id != gone);
        }
    }
}

#[test]
fn concurrent_edits_keep_both() {
    let base = version(1, 1, "notes.txt", None, 10, false);
    let laptop = version(1, 2, "notes.txt", Some((1, 1)), 20, false);
    let phone = version(2, 1, "notes.txt", Some((1, 1)), 30, false);
    let a = build(&[base.clone(), laptop]);
    let b = build(&[base, phone]);
    let both = merge(&a, &b);
    let rows = listing(&both);
    assert_eq!(rows.len(), 2);
    // the later save keeps the name
    assert_eq!(
        both.versions[rows[0].at as usize].id,
        VersionId { device: 2, seq: 1 }
    );
    assert!(rows[1].conflict);
    assert_eq!(
        conflict_name(b"notes.txt", b"laptop"),
        b"notes (conflict from laptop).txt".to_vec()
    );
}

#[test]
fn delete_against_edit_keeps_the_edit() {
    let base = version(1, 1, "a", None, 10, false);
    let gone = version(1, 2, "a", Some((1, 1)), 20, true);
    let edit = version(2, 1, "a", Some((1, 1)), 15, false);
    let rows = listing(&build(&[base, gone, edit]));
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].conflict);
}

#[test]
fn conflict_names() {
    assert_eq!(
        conflict_name(b"dir/report.pdf", b"phone"),
        b"dir/report (conflict from phone).pdf".to_vec()
    );
    assert_eq!(
        conflict_name(b"Makefile", b"x"),
        b"Makefile (conflict from x)".to_vec()
    );
    assert_eq!(
        conflict_name(b"a.b/.bashrc", b"x"),
        b"a.b/.bashrc (conflict from x)".to_vec()
    );
    assert_eq!(
        conflict_name(b"a.tar.gz", b"x"),
        b"a.tar (conflict from x).gz".to_vec()
    );
}
