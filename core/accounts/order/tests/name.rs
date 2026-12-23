use commonty_accounts_order::name::{is_branch, ref_ok, repo_key, repo_ok, same_repo, topic_ok};
use proptest::prelude::*;

#[test]
fn repository_names() {
    for ok in ["a", "commonty", "my-repo_2", "x.y", "0day", &"a".repeat(100), "A", "MyRepo", "ForgeCAD", "X.Y-Z_1"] {
        assert!(repo_ok(ok.as_bytes()), "{ok}");
    }
    for bad in [
        "", "-x", ".x", "_x", "a..b", "a/b", "repo.git", "repo.GIT", "Repo.Git", "a b", "é", "É",
        &"a".repeat(101), "..", ".",
    ] {
        assert!(!repo_ok(bad.as_bytes()), "{bad}");
    }
    // one repository whatever the case
    assert_eq!(repo_key("MyApp"), "myapp");
    assert!(same_repo("MyApp", "myapp") && same_repo("MYAPP", "myApp") && !same_repo("MyApp", "MyApp2"));
}

#[test]
fn ref_names() {
    for ok in [
        "refs/heads/main",
        "refs/heads/feature/x-1",
        "refs/tags/v1.0",
        "refs/heads/main-conflict-0a1b2c3d",
    ] {
        assert!(ref_ok(ok.as_bytes()), "{ok}");
    }
    for bad in [
        "main",
        "refs/heads/",
        "refs/remotes/origin/main",
        "refs/heads/a..b",
        "refs/heads/.hidden",
        "refs/heads/a.lock",
        "refs/heads/a/",
        "refs/heads/a//b",
        "refs/heads/a.",
        "refs/heads/a b",
        "refs/heads/a~1",
        "refs/heads/a^",
        "refs/heads/a:b",
        "refs/heads/a@{1}",
        "refs/heads/a\\b",
        "refs/heads/$(x)`",
        "HEAD",
    ] {
        assert!(!ref_ok(bad.as_bytes()), "{bad}");
    }
    assert!(!ref_ok(format!("refs/heads/{}", "a".repeat(250)).as_bytes()));
    assert!(is_branch(b"refs/heads/main") && !is_branch(b"refs/tags/v1"));
}

#[test]
fn topics() {
    assert!(topic_ok(b"rust") && topic_ok(b"home-server") && topic_ok(b"3d"));
    for bad in ["", "-x", "Rust", "a_b", "a.b", &"a".repeat(51)] {
        assert!(!topic_ok(bad.as_bytes()), "{bad}");
    }
}

proptest! {
    // a taken name never holds what a path, a URL or a shell would read
    #[test]
    fn a_names_key_is_a_name_and_one_for_every_case(s in "[A-Za-z0-9._-]{1,40}") {
        // the key of a name is a name, its own key, and the key of every
        // spelling of it in another case
        if repo_ok(s.as_bytes()) {
            let k = repo_key(&s);
            prop_assert!(repo_ok(k.as_bytes()));
            prop_assert_eq!(repo_key(&k), k.clone());
            prop_assert_eq!(repo_key(&s.to_ascii_uppercase()), k.clone());
            prop_assert!(repo_ok(s.to_ascii_uppercase().as_bytes()));
        }
    }

    #[test]
    fn names_hold_nothing_that_escapes(s in "[ -~]{0,40}") {
        if repo_ok(s.as_bytes()) {
            prop_assert!(!s.contains('/') && !s.contains("..") && !s.contains(' '));
            prop_assert!(!s.starts_with('.') && !s.starts_with('-'));
        }
        let r = format!("refs/heads/{s}");
        if ref_ok(r.as_bytes()) {
            for bad in [" ", "..", "~", "^", ":", "\\", "@", "`", "\"", "<", ">", "|", "//"] {
                prop_assert!(!r.contains(bad));
            }
        }
    }
}
