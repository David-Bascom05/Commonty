//! What commonty-git-view promises the box and the app: pages read only what
//! a branch or tag serves, never a path outside the repository or rev syntax;
//! the JSON shapes the pages take; diffs as unified hunks; and a search index
//! that saves, loads and finds a repository whatever case its name is in.

use commonty_git_view::search::{lines_matching, parse_query, tokens, Card, Index, RepoIndex};
use commonty_git_view::{as_text, clean_path, language, unified, Error, Repo};
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Bo")
        .env("GIT_AUTHOR_EMAIL", "bo@example.org")
        .env("GIT_COMMITTER_NAME", "Bo")
        .env("GIT_COMMITTER_EMAIL", "bo@example.org")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn small_repo() -> (tempfile::TempDir, String) {
    let t = tempfile::TempDir::new().unwrap();
    let d = t.path();
    git(d, &["init", "-q", "-b", "main", "."]);
    std::fs::write(d.join("hello.py"), "def greet_user():\n    return 'hi'\n").unwrap();
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "Start"]);
    let id = git(d, &["rev-parse", "HEAD"]);
    (t, id)
}

#[test]
fn text_is_utf8_without_nul_and_languages_go_by_name() {
    assert_eq!(as_text(b"plain\n"), Some("plain\n"));
    assert_eq!(as_text(b"a\0b"), None);
    assert_eq!(as_text(&[0xff, 0xfe]), None);
    assert_eq!(language("src/main.rs"), Some("rust"));
    assert_eq!(language("Makefile"), Some("make"));
    assert_eq!(language("x.unknownext"), None);
}

#[test]
fn paths_never_leave_the_repository() {
    assert_eq!(clean_path("/src//lib.rs/").unwrap(), vec!["src", "lib.rs"]);
    assert_eq!(clean_path("").unwrap(), Vec::<String>::new());
    for bad in ["../etc/passwd", "a/./b", "a/../../b", "a\0b"] {
        assert!(matches!(clean_path(bad), Err(Error::Bad(_))), "{bad}");
    }
    assert!(clean_path(&"a/".repeat(3000)).is_err());
}

#[test]
fn pages_name_branches_tags_and_served_commits_only() {
    let (t, id) = small_repo();
    let r = Repo::open(t.path()).unwrap();
    let (name, c) = r.resolve(None, "main").unwrap();
    assert_eq!(name, "main");
    assert_eq!(c.to_string(), id);
    assert_eq!(r.resolve(Some(&id), "main").unwrap().1.to_string(), id);
    for bad in ["main~1", "main^", "HEAD@{1}", "-x", "a..b"] {
        assert!(matches!(r.resolve(Some(bad), "main"), Err(Error::Bad(_))), "{bad}");
    }
    assert!(matches!(r.resolve(Some("nope"), "main"), Err(Error::NotFound(_))));
    assert!(matches!(r.blob(None, "main", "../hello.py"), Err(Error::Bad(_))));
    assert!(Repo::open(&t.path().join("missing")).is_err());
}

#[test]
fn page_json_is_camel_case_with_ref_spelled_ref() {
    let (t, id) = small_repo();
    let r = Repo::open(t.path()).unwrap();
    let b = serde_json::to_value(r.blob(None, "main", "hello.py").unwrap()).unwrap();
    assert_eq!(b["ref"], "main");
    assert_eq!(b["commit"], id.as_str());
    assert_eq!(b["language"], "python");
    assert_eq!(b["binary"], false);
    let tree = serde_json::to_value(r.tree(None, "main", "").unwrap()).unwrap();
    assert_eq!(tree["ref"], "main");
    assert_eq!(tree["entries"][0]["kind"], "file");
    let list = serde_json::to_value(r.commits(None, "main", "", None, None).unwrap()).unwrap();
    assert_eq!(list["commits"][0]["author"]["time"], 1_700_000_000);
    assert!(list["commits"][0]["parents"].as_array().unwrap().is_empty());
}

#[test]
fn diffs_are_unified_hunks_with_counts() {
    let (h, add, del, cut) = unified("a\nb\nc\n", "a\nB\nc\nd\n");
    assert_eq!((add, del, cut), (2, 1, false));
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].header, "@@ -1,3 +1,4 @@");
    let kinds: Vec<_> = h[0].lines.iter().map(|l| l.kind).collect();
    assert_eq!(kinds, vec!["context", "del", "add", "context", "add"]);
    let (none, a, d, _) = unified("same\n", "same\n");
    assert!(none.is_empty() && a == 0 && d == 0);
}

#[test]
fn queries_split_words_phrases_and_filters() {
    let q = parse_query("parseRecord \"Exact Phrase\" owner:Ann repo:ann/Demo lang:Rust path:src");
    assert!(q.words.contains(&"parserecord".to_string()));
    assert!(q.words.contains(&"parse".to_string()));
    assert!(q.words.contains(&"record".to_string()));
    assert_eq!(q.phrases, vec!["exact phrase"]);
    assert_eq!(q.owner.as_deref(), Some("ann"));
    assert_eq!(q.repo.as_deref(), Some("demo"));
    assert_eq!(q.lang.as_deref(), Some("rust"));
    assert_eq!(q.path.as_deref(), Some("src"));
    assert!(tokens("snake_case_name").contains(&"snake".to_string()));
    let hits = lines_matching("one\nfind Me here\n", &parse_query("me"));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].number, 2);
    assert_eq!(hits[0].ranges, vec![[5, 7]]);
}

#[test]
fn an_index_saves_loads_and_forgets_whatever_the_name_case() {
    let (t, id) = small_repo();
    let r = Repo::open(t.path()).unwrap();
    let card = Card { owner: "bo".into(), name: "MyRepo".into(), default_branch: "main".into(), public: true, ..Default::default() };
    let commit = gix::ObjectId::from_hex(id.as_bytes()).unwrap();
    let ix = RepoIndex::build(&r, card.clone(), commit).unwrap();
    assert_eq!(ix.key(), ("bo".to_string(), "myrepo".to_string()));
    let dir = tempfile::TempDir::new().unwrap();
    Index::save(&ix, dir.path()).unwrap();
    let back = Index::load_one(dir.path(), "bo", "MYREPO").unwrap();
    assert_eq!(back.card.name, "MyRepo");
    assert_eq!(back.commit, id);
    let mut all = Index::load(dir.path());
    let path = t.path().to_path_buf();
    let open = move |_: &str, _: &str| Repo::open(&path).ok();
    assert_eq!(all.code("greet", 1, &open).total, 1);
    assert_eq!(all.repos("myrepo", 1, 0).total, 1);
    all.remove("bo", "myrepo");
    assert_eq!(all.repos("", 1, 0).total, 0);
    Index::forget("bo", "MyRepo", dir.path());
    assert!(Index::load_one(dir.path(), "bo", "myrepo").is_none());
}
