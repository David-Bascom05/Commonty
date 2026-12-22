//! What commonty-git-core promises its dependents: names that are only names,
//! one tip per branch whatever order records come in, one encoding per
//! collaboration record and batch, LFS pointers read as git-lfs writes them,
//! and a visibility chain that only goes forward. Hostile bytes are refused, never panic.

use commonty_git_core::collab::{decode_records, encode_records, split_batch, write_header, Body, Header};
use commonty_git_core::tips::{conflicts, mark, next_seq, not_behind, winner, Tip};
use commonty_git_core::visibility::{next, Refused};
use commonty_git_core::wire::{In, Out};
use commonty_git_core::{glob, lfs, name, stack};

fn tip(n: u8, seq: u64, prev: Option<u8>) -> Tip {
    Tip { id: [n; 32], seq, prev: prev.map(|p| [p; 32]), settles: vec![], live: true }
}

#[test]
fn repository_names_are_one_per_case_and_never_paths() {
    assert!(name::repo_ok(b"MyApp"));
    assert!(name::same_repo("MyApp", "myapp"));
    assert_eq!(name::repo_key("MyApp"), "myapp");
    for bad in [&b""[..], b"..", b"a..b", b"../x", b"a/b", b".hidden", b"x.GIT", b"a b", b"-x"] {
        assert!(!name::repo_ok(bad), "{bad:?}");
    }
    assert!(!name::repo_ok(&[b'a'; name::MOST_REPO + 1]));
}

#[test]
fn refs_are_branches_or_tags_git_would_accept() {
    assert!(name::ref_ok(b"refs/heads/main"));
    assert!(name::ref_ok(b"refs/tags/v1.0"));
    assert!(name::branch_ok(b"feature/x"));
    assert!(name::is_branch(b"refs/heads/main"));
    assert!(!name::is_branch(b"refs/tags/v1"));
    for bad in [&b"refs/heads/"[..], b"refs/notes/x", b"refs/heads/a..b", b"refs/heads/x.lock", b"refs/heads/a b", b"refs/heads/$(x)`", b"refs/heads/.x", b"HEAD"] {
        assert!(!name::ref_ok(bad), "{bad:?}");
    }
}

#[test]
fn a_branch_has_one_tip_whatever_order_its_records_came_in() {
    let mut t = vec![tip(1, 1, None), tip(2, 2, Some(1)), tip(3, 2, Some(1))];
    let w = t[winner(&t).unwrap()].id;
    t.reverse();
    assert_eq!(t[winner(&t).unwrap()].id, w);
    // the same number twice: the higher id wins, the other is a conflict
    assert_eq!(w, [3; 32]);
    let c = conflicts(&t);
    assert_eq!(c.len(), 1);
    assert_eq!(t[c[0]].id, [2; 32]);
    assert_eq!(next_seq(&t), Some(3));
    assert_eq!(next_seq(&[]), Some(1));
}

#[test]
fn a_reader_never_accepts_a_tip_behind_one_it_saw() {
    let seen = mark(&tip(5, 4, None));
    assert!(not_behind(&seen, &seen));
    assert!(not_behind(&seen, &mark(&tip(1, 5, None))));
    assert!(!not_behind(&seen, &mark(&tip(9, 3, None))));
    assert!(!not_behind(&seen, &mark(&tip(4, 4, None))));
}

#[test]
fn varints_and_records_have_one_encoding() {
    let mut o = Out::default();
    o.var(300);
    o.bytes(b"hi");
    let mut i = In::new(&o.buf);
    assert_eq!(i.var(), Some(300));
    assert_eq!(i.bytes(10), Some(&b"hi"[..]));
    assert!(i.done());
    // a padded form of 1 is not 1
    assert_eq!(In::new(&[0x81, 0x00]).var(), None);

    let recs = vec![Body::Comment { thread: 7, text: b"looks good".to_vec() }];
    let bytes = encode_records(&recs);
    assert_eq!(decode_records(&bytes), Some(recs));
    assert_eq!(decode_records(&[]), None);
    assert_eq!(decode_records(&bytes[..bytes.len() - 1]), None);
}

#[test]
fn hostile_record_bytes_are_refused_without_panic() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    for len in 0..300 {
        let b: Vec<u8> = (0..len)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            })
            .collect();
        if let Some(r) = decode_records(&b) {
            assert_eq!(encode_records(&r), b);
        }
        let _ = split_batch(&b);
        let _ = lfs::pointer(&b);
    }
}

#[test]
fn a_batch_splits_back_into_its_header_records_and_signature() {
    let h = Header { compressed: false, author: Some([4; 32]), device: [1, 2, 3, 4], time: 1_700_000_000, stamp: Some((9, [7; 64])) };
    let mut o = Out::default();
    write_header(&h, &mut o);
    let records = encode_records(&[Body::Comment { thread: 1, text: b"x".to_vec() }]);
    o.raw(&records);
    o.raw(&[5; 64]);
    let (back, payload, sig) = split_batch(&o.buf).unwrap();
    assert_eq!(back, h);
    assert_eq!(payload, &records[..]);
    assert_eq!(sig, [5; 64]);
    // no records is no batch
    let mut empty = Out::default();
    write_header(&h, &mut empty);
    empty.raw(&[5; 64]);
    assert!(split_batch(&empty.buf).is_none());
}

#[test]
fn lfs_pointers_read_as_git_lfs_writes_them() {
    let oid = "4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393";
    let p = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize 12345\n");
    let (at, size) = lfs::pointer(p.as_bytes()).unwrap();
    assert_eq!(&p.as_bytes()[at..at + 64], oid.as_bytes());
    assert_eq!(size, 12345);
    assert!(lfs::oid_ok(oid.as_bytes()));
    assert!(!lfs::oid_ok(oid.to_uppercase().as_bytes()));
    assert!(lfs::pointer(p.replace("size", "sise").as_bytes()).is_none());
    assert!(lfs::pointer(b"hello world\n").is_none());
}

#[test]
fn globs_match_as_rulesets_do() {
    assert!(glob::matches(b"release/*", b"release/1.0"));
    assert!(!glob::matches(b"release/*", b"release/1/x"));
    assert!(glob::matches(b"release/**", b"release/1/x"));
    assert!(glob::matches(b"v?", b"v1"));
    assert!(!glob::matches(b"v?", b"v/"));
    // a file spelled another way is the same file to the rules
    assert_eq!(glob::fold(b"Secrets/KEY.txt"), glob::fold(b"secrets/key.txt"));
}

#[test]
fn the_visibility_chain_only_goes_forward() {
    let m = [1; 32];
    let first = next(None, 1, &m, true, &[0; 32]).unwrap();
    assert_eq!(first.index, 1);
    // a retry answers the head as it is
    assert_eq!(next(Some(&first), 1, &m, true, &[9; 32]), Ok(first));
    let second = next(Some(&first), 2, &[2; 32], false, &[8; 32]).unwrap();
    assert_eq!(second.index, 2);
    assert_eq!(next(Some(&second), 1, &m, true, &[0; 32]), Err(Refused::Behind));
    assert_eq!(next(Some(&second), 2, &m, true, &[0; 32]), Err(Refused::Behind));
}

#[test]
fn stacked_pull_requests_merge_bottom_first() {
    let pr = |n: u64, base: &str, head: &str| stack::Pr { number: n, base: base.into(), head: Some(head.into()), head_ok: true };
    let prs = vec![pr(1, "main", "a"), pr(2, "a", "b"), pr(3, "b", "c")];
    assert!(!stack::stacked(&prs, &prs[0]));
    assert_eq!(stack::below(&prs, &prs[2]), Some(2));
    assert_eq!(stack::to_rebase(&prs, 1), vec![2, 3]);
    assert_eq!(stack::retarget(&prs, 1), vec![(2, b"main".to_vec())]);
    // a branch that may not hold others up holds nobody up
    let mut fake = prs.clone();
    fake[0].head_ok = false;
    assert!(!stack::stacked(&fake, &fake[1]));
    assert!(!stack::head_ok(b"main", b"dev", b"main", true, false, true));
}
