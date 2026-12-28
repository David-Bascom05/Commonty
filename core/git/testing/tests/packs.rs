// Deleting a release reads which large files the commits still name, from
// packs that together are larger than what it may hold in memory. Alone in
// this file: what is measured is the whole process
#![cfg(target_os = "linux")]
use commonty_git::{releases, repo};
use commonty_storage::client::Client;
use std::path::Path;
use std::process::Command;

const PUSHES: usize = 3;
const EACH: usize = 60 << 20; // of two files in each push
// more than any piece a box is asked for, less than one of the packs
const MOST: usize = 90 << 20;

fn git(src: &Path, args: &[&str]) -> String {
    let o = Command::new("git").arg("-C").arg(src).args(["-c", "user.name=Ann", "-c", "user.email=ann@example.org", "-c", "filter.lfs.required=false"]).args(args).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap().trim().to_string()
}

// a line of /proc/self/status, in bytes
fn status(what: &str) -> usize {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let l = s.lines().find(|l| l.starts_with(what)).unwrap();
    l.split_whitespace().nth(1).unwrap().parse::<usize>().unwrap() << 10
}

#[test]
fn deleting_from_a_large_repository_takes_little_memory() {
    for public in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let (mut c, _) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
        c.add_box(&tmp.path().join("box1"), "r0", "h0", "box1").unwrap();
        c.sync().unwrap();
        let src = tmp.path().join("src");
        std::fs::create_dir(&src).unwrap();
        git(&src, &["init", "-q", "-b", "main"]);
        // a large file only the first push names
        let large = b"kept".to_vec();
        let oid = commonty_git::area::sha256_hex(&large);
        std::fs::write(tmp.path().join("large"), &large).unwrap();
        std::fs::write(src.join("a.bin"), format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize 4\n")).unwrap();
        repo::area(&mut c, "garden", false).lfs_put(&oid, &tmp.path().join("large")).unwrap();
        for n in 0..PUSHES {
            for file in [2 * n, 2 * n + 1] {
                let mut bytes = vec![0u8; EACH];
                blake3::Hasher::new().update(&file.to_le_bytes()).finalize_xof().fill(&mut bytes);
                std::fs::write(src.join(file.to_string()), bytes).unwrap();
            }
            git(&src, &["add", "."]);
            git(&src, &["commit", "-q", "-m", "more"]);
            let update = repo::Update { src: Some(git(&src, &["rev-parse", "HEAD"])), dst: "refs/heads/main".into(), force: false };
            let (owner, signers, f) = (c.owner(), c.signers(), repo::Fresh::sync(&mut c, 0));
            let listed = repo::Loaded::load(repo::area(&mut c, "garden", false).as_mut(), &owner, "garden", &signers).listing().into_iter().collect();
            let from = commonty_git::gitcli::Git::at(&src.join(".git"));
            for r in repo::push(&mut c, &from, "garden", "ann", &[update], &listed, &f, &tmp.path().join("kept"), &|_, _| true).0 {
                r.1.unwrap();
            }
        }
        if public {
            let f = repo::Fresh::sync(&mut c, 0);
            repo::move_to(&mut c, "garden", true, &f).unwrap();
        }
        // a release of the same file
        let asset = releases::upload(&mut c, "garden", "a.bin", &tmp.path().join("large")).unwrap();
        let r = releases::Release {
            owner: c.owner(), repo: "garden".into(), tag: "v1".into(), commit: git(&src, &["rev-parse", "HEAD"]), name: "v1".into(), notes: String::new(),
            draft: false, prerelease: false, assets: vec![asset], created: 1, seq: 1, deleted: false,
        };
        let key = c.device_key();
        commonty_git::signed::put(repo::area(&mut c, "garden", public).as_mut(), &r, key.as_ref()).unwrap();
        c.sync().unwrap();
        assert!(repo::area(&mut c, "garden", public).packs().len() >= PUSHES);
        drop(c);

        let mut c = Client::open(&tmp.path().join("laptop")).unwrap();
        let f = repo::Fresh::sync(&mut c, 0);
        // the most it held is counted from here
        std::fs::write("/proc/self/clear_refs", "5").unwrap();
        let start = status("VmRSS");
        releases::delete(&mut c, "garden", "v1", &f).unwrap();
        let took = status("VmHWM").saturating_sub(start);
        eprintln!("public {public}: {} MB", took >> 20);
        assert!(took < MOST, "public {public}: {} MB", took >> 20);
        let back = tmp.path().join("back");
        repo::area(&mut c, "garden", public).lfs_get(&oid, 4, &back).unwrap();
        assert_eq!(std::fs::read(back).unwrap(), large, "a commit names it still");
    }
}
