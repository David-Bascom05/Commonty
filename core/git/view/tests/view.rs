// A small repository made with git, read back as the pages see it.
use commonty_git_view::search::{Card, Index, RepoIndex};
use commonty_git_view::{Error, Repo};
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Ann")
        .env("GIT_AUTHOR_EMAIL", "ann@example.org")
        .env("GIT_COMMITTER_NAME", "Ann")
        .env("GIT_COMMITTER_EMAIL", "ann@example.org")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_DATE", "1700000000 +0000")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn write(dir: &Path, path: &str, text: &[u8]) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn made() -> (tempfile::TempDir, Vec<String>) {
    let t = tempfile::TempDir::new().unwrap();
    let d = t.path();
    git(d, &["init", "-q", "-b", "main", "."]);
    write(d, "README.md", b"# Demo\n\nA small repository.\n");
    write(d, "src/lib.rs", b"pub fn parse_record(x: u32) -> u32 {\n    x + 1\n}\n");
    write(d, "logo.bin", &[0, 1, 2, 3, 0, 255]);
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "First\n\nThe start."]);
    let a = git(d, &["rev-parse", "HEAD"]);
    let mut text = String::new();
    for i in 0..20 {
        text.push_str(&format!("line {i}\n"));
    }
    write(d, "src/lib.rs", b"pub fn parse_record(x: u32) -> u32 {\n    x + 2\n}\n");
    write(d, "notes.txt", text.as_bytes());
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "Second"]);
    let b = git(d, &["rev-parse", "HEAD"]);
    std::fs::create_dir_all(d.join("docs")).unwrap();
    git(d, &["mv", "notes.txt", "docs/notes.txt"]);
    git(d, &["commit", "-q", "-m", "Move the notes"]);
    let c = git(d, &["rev-parse", "HEAD"]);
    git(d, &["tag", "v1", &a]);
    git(d, &["branch", "feature/x", &b]);
    (t, vec![a, b, c])
}

#[test]
fn trees_files_history_and_diffs() {
    let (t, ids) = made();
    let r = Repo::open(t.path()).unwrap();
    let tree = r.tree(None, "main", "").unwrap();
    let names: Vec<_> = tree.entries.iter().map(|e| (e.name.as_str(), e.kind)).collect();
    assert_eq!(names, vec![("docs", "dir"), ("src", "dir"), ("README.md", "file"), ("logo.bin", "file")]);
    assert_eq!(tree.commit, ids[2]);
    let src = r.tree(Some("v1"), "main", "src").unwrap();
    assert_eq!(src.entries[0].path, "src/lib.rs");
    assert_eq!(src.entries[0].size, Some(49));

    let b = r.blob(Some("feature/x"), "main", "src/lib.rs").unwrap();
    assert_eq!(b.language, Some("rust"));
    assert!(b.text.unwrap().contains("x + 2"));
    let logo = r.blob(None, "main", "logo.bin").unwrap();
    assert!(logo.binary && logo.text.is_none());
    assert_eq!(r.raw(None, "main", "logo.bin").unwrap(), vec![0, 1, 2, 3, 0, 255]);
    assert!(r.readme(None, "main").unwrap().unwrap().text.unwrap().starts_with("# Demo"));

    // nothing outside the repository, no rev syntax
    assert!(matches!(r.blob(None, "main", "../x"), Err(Error::Bad(_))));
    assert!(matches!(r.tree(Some("main~1"), "main", ""), Err(Error::Bad(_))));
    assert!(matches!(r.tree(Some("nope"), "main", ""), Err(Error::NotFound(_))));
    assert!(matches!(r.blob(None, "main", "src"), Err(Error::NotFound(_))));

    let all = r.commits(None, "main", "", None, None).unwrap();
    let got: Vec<_> = all.commits.iter().map(|c| c.id.clone()).collect();
    assert_eq!(got, vec![ids[2].clone(), ids[1].clone(), ids[0].clone()]);
    assert_eq!(all.commits[2].summary, "First");
    assert_eq!(all.commits[0].author.time, 1_700_000_000);
    let page = r.commits(None, "main", "", Some(1), None).unwrap();
    assert_eq!(page.next.as_deref(), Some(ids[2].as_str()));
    let page2 = r.commits(None, "main", "", Some(1), page.next.as_deref()).unwrap();
    assert_eq!(page2.commits[0].id, ids[1]);
    let lib = r.commits(None, "main", "src/lib.rs", None, None).unwrap();
    assert_eq!(lib.commits.len(), 2);

    let d = r.commit_diff(&ids[1]).unwrap();
    assert_eq!(d.commit.message, "Second\n");
    let lib = d.files.iter().find(|f| f.path == "src/lib.rs").unwrap();
    assert_eq!((lib.status, lib.additions, lib.deletions), ("modified", 1, 1));
    assert_eq!(lib.hunks[0].header, "@@ -1,3 +1,3 @@");
    let kinds: Vec<_> = lib.hunks[0].lines.iter().map(|l| l.kind).collect();
    assert_eq!(kinds, vec!["context", "del", "add", "context"]);
    let notes = d.files.iter().find(|f| f.path == "notes.txt").unwrap();
    assert_eq!((notes.status, notes.additions), ("added", 20));
    let moved = r.commit_diff(&ids[2]).unwrap();
    assert_eq!(moved.files.len(), 1);
    assert_eq!(moved.files[0].status, "renamed");
    assert_eq!(moved.files[0].old_path.as_deref(), Some("notes.txt"));
    let first = r.commit_diff(&ids[0]).unwrap();
    assert!(first.files.iter().any(|f| f.path == "logo.bin" && f.binary));

    // the last commit to touch each entry, and every file
    let last = r.last(None, "main", "").unwrap();
    assert_eq!(last["docs"].id, ids[2]);
    assert_eq!(last["src"].id, ids[1]);
    assert_eq!(last["README.md"].id, ids[0]);
    assert_eq!(last["logo.bin"].id, ids[0]);
    assert_eq!(r.last(None, "main", "src").unwrap()["lib.rs"].id, ids[1]);
    assert_eq!(r.paths(None, "main").unwrap(), vec!["README.md", "docs/notes.txt", "logo.bin", "src/lib.rs"]);

    // a commit no branch or tag reaches is not shown by its id
    git(t.path(), &["commit", "-q", "--allow-empty", "-m", "Dropped"]);
    let dropped = git(t.path(), &["rev-parse", "HEAD"]);
    git(t.path(), &["reset", "-q", "--hard", "HEAD~1"]);
    assert!(matches!(r.commit_diff(&dropped), Err(Error::NotFound(_))));
    assert!(matches!(r.tree(Some(&dropped), "main", ""), Err(Error::NotFound(_))));
    assert!(r.commit_diff(&ids[0]).is_ok());

    let heads: Vec<_> = r.refs("refs/heads/").unwrap().into_iter().map(|(n, _)| n).collect();
    assert_eq!(heads, vec!["feature/x", "main"]);
    assert_eq!(r.refs("refs/tags/").unwrap()[0].0, "v1");
}

#[test]
fn code_search_finds_words_and_phrases() {
    let (t, ids) = made();
    let r = Repo::open(t.path()).unwrap();
    let card = Card {
        owner: "ann".into(),
        name: "demo".into(),
        default_branch: "main".into(),
        ..Default::default()
    };
    let commit = gix::ObjectId::from_hex(ids[2].as_bytes()).unwrap();
    let ix = RepoIndex::build(&r, card, commit).unwrap();
    assert_eq!(ix.card.language.as_deref(), Some("rust"));
    assert_eq!(ix.card.commits, 3);
    let dir = tempfile::TempDir::new().unwrap();
    Index::save(&ix, dir.path()).unwrap();
    let all = Index::load(dir.path());
    let path = t.path().to_path_buf();
    let open = move |_: &str, _: &str| Repo::open(&path).ok();
    let h = all.code("record", 1, &open);
    assert_eq!(h.total, 1);
    assert_eq!(h.hits[0].path, "src/lib.rs");
    assert_eq!(h.hits[0].lines[0].number, 1);
    assert_eq!(h.hits[0].lines[0].ranges, vec![[13, 19]]);
    assert_eq!(h.facets.languages["rust"], 1);
    assert_eq!(h.facets.owners["ann"], 1);
    // no words: every repository
    assert_eq!(all.repos("", 1, 0).total, 1);
    // a file's name counts more than its text
    let h = all.code("notes", 1, &open);
    assert_eq!(h.hits[0].path, "docs/notes.txt");
    assert_eq!(all.code("\"line 19\"", 1, &open).total, 1);
    assert_eq!(all.code("\"line 99\"", 1, &open).total, 0);
    assert_eq!(all.code("parse lang:python", 1, &open).total, 0);
    assert_eq!(all.code("parse path:src", 1, &open).total, 1);
    assert_eq!(all.code("owner:bob parse", 1, &open).total, 0);
}

// what a viewer reads beside a file: plain files of one commit, whatever the
// branch says since, and never the way a link points
#[cfg(unix)]
#[test]
fn files_of_one_commit_and_no_links() {
    let (t, _) = made();
    let d = t.path();
    std::os::unix::fs::symlink("../README.md", d.join("docs/link.md")).unwrap();
    std::os::unix::fs::symlink("docs", d.join("way")).unwrap();
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "Links"]);
    let r = Repo::open(d).unwrap();
    let files = r.beside(None, "main").unwrap();
    write(d, "README.md", b"later");
    git(d, &["commit", "-q", "-am", "Later"]);
    let get = |p: &str| files.get(p, 1000).unwrap();
    assert_eq!(files.commit, git(d, &["rev-parse", "HEAD^"]));
    assert_eq!(get("README.md").as_deref(), Some(&b"# Demo\n\nA small repository.\n"[..]));
    assert!(get("docs/notes.txt").is_some());
    for none in ["docs/link.md", "way/notes.txt", "way", "docs", "", "none.md", "README.md/x"] {
        assert!(get(none).is_none(), "{none}");
    }
    // a folder's plain files by name, and none of a link to it
    assert_eq!(get("docs/").as_deref(), Some(&b"notes.txt"[..]));
    for none in ["way/", "README.md/", "none/"] {
        assert!(get(none).is_none(), "{none}");
    }
    assert!(files.get("../", 1000).is_err());
    assert!(files.get("../README.md", 1000).is_err());
    assert!(files.get("README.md", 5).unwrap().is_none());
}

#[test]
fn languages_are_of_the_code_and_contributors_of_the_history() {
    let (t, _) = made();
    let about = Repo::open(t.path()).unwrap().about(None, "main").unwrap();
    // the README and the notes are prose, the .bin no language
    let languages: Vec<_> = about.languages.iter().map(|l| (l.name.as_str(), l.bytes)).collect();
    assert_eq!(languages, vec![("rust", 49)]);
    let who: Vec<_> = about.contributors.iter().map(|c| (c.name.as_str(), c.commits)).collect();
    assert_eq!(who, vec![("Ann", 3)]);
}

#[test]
fn a_count_is_carried_on_from_the_commits_since_and_says_when_it_stops_short() {
    let (t, ids) = made();
    let d = t.path();
    let repo = Repo::open(d).unwrap();
    let at = |id: &str| repo.resolve(Some(id), "main").unwrap().1;
    let first = repo.count(at(&ids[1]), None, 100).unwrap();
    assert_eq!((first.about().commits, first.about().cut), (2, false));
    // carried on: the same as counted from the start
    let on = repo.count(at(&ids[2]), Some(first), 100).unwrap();
    assert_eq!(on, repo.count(at(&ids[2]), None, 100).unwrap());
    // a history rewritten under it is counted anew
    git(d, &["checkout", "-q", "-b", "other", &ids[0]]);
    write(d, "other.rs", b"fn other() {}\n");
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "Another way"]);
    let other = git(d, &["rev-parse", "HEAD"]);
    let repo = Repo::open(d).unwrap();
    let anew = repo.count(repo.resolve(Some(&other), "main").unwrap().1, Some(on), 100).unwrap();
    assert_eq!(anew.about().commits, 2);
    // only the newest are counted past the most, and it says so
    let short = repo.count(repo.resolve(Some(&ids[2]), "main").unwrap().1, None, 2).unwrap().about();
    assert_eq!((short.commits, short.cut), (2, true));
}

#[test]
fn a_merge_counts_for_no_one_and_a_person_is_one_address() {
    let (t, ids) = made();
    let d = t.path();
    git(d, &["checkout", "-q", "-b", "side", &ids[1]]);
    write(d, "side.rs", b"fn side() {}\n");
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "--author=Bea <BEA@example.com>", "-m", "Side"]);
    git(d, &["checkout", "-q", "main"]);
    git(d, &["merge", "-q", "--no-ff", "-m", "Merge side", "side"]);
    let repo = Repo::open(d).unwrap();
    let tip = repo.resolve(None, "main").unwrap().1;
    let who: Vec<_> = repo.contributors(tip).unwrap().into_iter().map(|c| (c.name, c.commits)).collect();
    assert_eq!(who, vec![("Ann".to_string(), 3), ("Bea".to_string(), 1)]);
    let said = serde_json::to_string(&repo.about(None, "main").unwrap()).unwrap();
    assert!(!said.contains("example.com"), "{said}");
}

// git on the computer signs with one address, a merge in the app with another
#[test]
fn a_person_with_two_addresses_is_counted_once() {
    let (t, _) = made();
    let d = t.path();
    for (n, who) in ["ann <ann@elsewhere.example>", "Bea <bea@example.com>"].iter().enumerate() {
        write(d, "more.rs", format!("fn more{n}() {{}}\n").as_bytes());
        git(d, &["add", "-A"]);
        git(d, &["commit", "-q", &format!("--author={who}"), "-m", "More"]);
    }
    let who: Vec<_> = Repo::open(d).unwrap().about(None, "main").unwrap().contributors.into_iter().map(|c| (c.name.to_lowercase(), c.commits)).collect();
    assert_eq!(who, vec![("ann".to_string(), 4), ("bea".to_string(), 1)]);
}

// While a copy is being made a folder's list can be missing: the paths of the
// others are given, and that some are not
#[test]
fn paths_known_so_far_say_when_more_are_coming() {
    let (t, _) = made();
    let whole = |r: &Repo| r.paths_here(None, "main").unwrap();
    let all: Vec<String> = ["README.md", "docs/notes.txt", "logo.bin", "src/lib.rs"].map(String::from).to_vec();
    assert_eq!(whole(&Repo::open(t.path()).unwrap()), (all.clone(), false));
    let docs = git(t.path(), &["rev-parse", "HEAD:docs"]);
    std::fs::remove_file(t.path().join(".git/objects").join(&docs[..2]).join(&docs[2..])).unwrap();
    let here: Vec<String> = all.into_iter().filter(|p| !p.starts_with("docs/")).collect();
    assert_eq!(whole(&Repo::open(t.path()).unwrap()), (here, true));
}
