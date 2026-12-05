use commonty_git_core::name::{is_branch, ref_ok, repo_ok, topic_ok};
use proptest::prelude::*;

#[test]
fn repository_names() {
    for ok in ["a", "commonty", "my-repo_2", "x.y", "0day", &"a".repeat(100)] {
        assert!(repo_ok(ok.as_bytes()), "{ok}");
    }
    for bad in [
        "", "-x", ".x", "_x", "A", "MyRepo", "a..b", "a/b", "repo.git", "a b", "é",
        &"a".repeat(101), "..", ".",
    ] {
        assert!(!repo_ok(bad.as_bytes()), "{bad}");
    }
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
