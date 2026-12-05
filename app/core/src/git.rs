//! Git in the window (docs/design/git.md, API): what the window may ask of
//! the member's repositories through the one `git` command, and the checks
//! every name, ref, path and site address passes before it reaches a folder,
//! a git command or the network
use serde::Deserialize;
use std::collections::BTreeMap;

/// One thing the window asks; the answers are the shapes of git.md's API
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Git {
    /// the member's own repositories, private and public
    Repos,
    Repo { repo: String },
    Branches { repo: String },
    Tags { repo: String },
    Tree {
        repo: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
        #[serde(default)]
        path: Option<String>,
    },
    Blob {
        repo: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
        path: String,
    },
    Readme {
        repo: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
    },
    Commits {
        repo: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        limit: Option<u32>,
        #[serde(default)]
        after: Option<String>,
    },
    Commit { repo: String, id: String },
    /// the last commit to touch each entry of a folder
    Last {
        repo: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
        #[serde(default)]
        path: Option<String>,
    },
    /// every file, for "Go to file"
    Paths {
        repo: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
    },
    Search {
        q: String,
        #[serde(default)]
        page: Option<u32>,
    },
    SearchCode {
        q: String,
        #[serde(default)]
        page: Option<u32>,
        #[serde(default)]
        repo: Option<String>,
    },
    Describe {
        repo: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        topics: Option<Vec<String>>,
        #[serde(default)]
        default_branch: Option<String>,
    },
    Visibility { repo: String, public: bool },
    Create {
        repo: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        public: bool,
    },
    Rename { repo: String, to: String },
    Delete { repo: String },
    NewBranch { repo: String, name: String, from: String },
    DeleteBranch { repo: String, name: String },
    /// a GET of the site's API (`/api/v1/<path>`), for other members' public
    /// repositories: the window talks only to the app
    Public {
        path: String,
        #[serde(default)]
        query: BTreeMap<String, String>,
    },
}

/// Most a description may be, in bytes
pub const MOST_DESCRIPTION: usize = 350;

/// A repository: 1 to 100 of a-z, 0-9, '.', '_' and '-', starting with a
/// letter or digit, no "..", not ending in ".git" (git.md, Decided)
pub fn repo_ok(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 100
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-'))
        && !s.contains("..")
        && !s.ends_with(".git")
}

/// An owner: a username (lowercase letters, digits and single hyphens, 2 to 39)
pub fn owner_ok(s: &str) -> bool {
    let b = s.as_bytes();
    (2..=39).contains(&b.len())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
        && !s.contains("--")
}

/// A branch, a tag or a commit id, as git's own ref rules have it, and
/// never something git would read as an option or a range
pub fn ref_ok(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 255
        && b[0] != b'-'
        && b[0] != b'/'
        && !s.ends_with('/')
        && !s.ends_with('.')
        && !s.ends_with(".lock")
        && !s.contains("..")
        && !s.contains("//")
        && !s.contains("@{")
        && !s.contains("/.")
        && !s.starts_with('.')
        && s != "@"
        && b.iter().all(|&c| c > b' ' && c != 0x7f && !b"~^:?*[\\\"<>|`@".contains(&c))
}

/// A path in a repository: no leading or trailing '/', no empty, "." or
/// ".." part, no control characters
pub fn path_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 4096
        && !s.starts_with('/')
        && !s.ends_with('/')
        && s.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
        && !s.chars().any(|c| c.is_control())
}

/// A commit id: 4 to 64 hex digits
pub fn id_ok(s: &str) -> bool {
    (4..=64).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_hexdigit())
}

/// Whether `path` (under `/api/v1/`) is one of the site's GETs the pages
/// use, each name in it a name; and `query` only their parameters
pub fn public_ok(path: &str, query: &BTreeMap<String, String>) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let shape = match parts.as_slice() {
        ["repos", o, r] => owner_ok(o) && repo_ok(r),
        ["repos", o, r, what] => {
            owner_ok(o) && repo_ok(r) && matches!(*what, "branches" | "tags" | "tree" | "blob" | "readme" | "commits" | "last" | "paths")
        }
        ["repos", o, r, "commit", id] => owner_ok(o) && repo_ok(r) && id_ok(id),
        ["users", o, "repos"] => owner_ok(o),
        ["search", "repos" | "code"] => true,
        _ => false,
    };
    shape
        && query.len() <= 8
        && query.iter().all(|(k, v)| {
            matches!(k.as_str(), "ref" | "path" | "limit" | "after" | "q" | "page" | "owner" | "repo") && v.len() <= 4096
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_parse_as_the_page_sends_them() {
        let t: Git = serde_json::from_str(r#"{"do":"tree","repo":"commonty","ref":null,"path":"src"}"#).unwrap();
        assert_eq!(t, Git::Tree { repo: "commonty".into(), at: None, path: Some("src".into()) });
        let c: Git = serde_json::from_str(r#"{"do":"commits","repo":"a","ref":"main","limit":30,"after":null}"#).unwrap();
        assert_eq!(c, Git::Commits { repo: "a".into(), at: Some("main".into()), path: None, limit: Some(30), after: None });
        let n: Git = serde_json::from_str(r#"{"do":"newBranch","repo":"a","name":"b","from":"main"}"#).unwrap();
        assert_eq!(n, Git::NewBranch { repo: "a".into(), name: "b".into(), from: "main".into() });
        let p: Git = serde_json::from_str(r#"{"do":"public","path":"search/repos","query":{"q":"x"}}"#).unwrap();
        assert!(matches!(p, Git::Public { .. }));
        assert!(serde_json::from_str::<Git>(r#"{"do":"shell","cmd":"rm"}"#).is_err());
    }

    #[test]
    fn names_refs_and_paths() {
        assert!(repo_ok("commonty") && repo_ok("a.b_c-d") && repo_ok("9"));
        for bad in ["", "Commonty", "-a", ".a", "a..b", "a.git", "a/b", "a b", &"a".repeat(101)] {
            assert!(!repo_ok(bad), "{bad}");
        }
        assert!(owner_ok("david") && owner_ok("ann-b") && !owner_ok("a") && !owner_ok("-a") && !owner_ok("a--b") && !owner_ok("A1"));
        assert!(ref_ok("main") && ref_ok("feature/x") && ref_ok("v1.0") && ref_ok("f4e1770"));
        for bad in ["", "-x", "--upload-pack=x", "a..b", "a b", "a:b", "a^", "a~1", "HEAD@{1}", "@", "x.lock", "/x", "x/", "a//b", ".x", "a/.b", "a\\b"] {
            assert!(!ref_ok(bad), "{bad}");
        }
        assert!(path_ok("src/main.rs") && path_ok("a b/c"));
        for bad in ["", "/a", "a/", "a//b", "../a", "a/./b", "a/..", "a\nb"] {
            assert!(!path_ok(bad), "{bad:?}");
        }
        assert!(id_ok("f4e1770") && !id_ok("xyz1") && !id_ok("abc"));
    }

    #[test]
    fn only_the_sites_own_gets() {
        let q = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>();
        assert!(public_ok("repos/ann/recipes", &q(&[])));
        assert!(public_ok("repos/ann/recipes/tree", &q(&[("ref", "main"), ("path", "a/b")])));
        assert!(public_ok("repos/ann/recipes/commit/f4e1770", &q(&[])));
        assert!(public_ok("users/ann/repos", &q(&[])));
        assert!(public_ok("search/code", &q(&[("q", "x"), ("page", "2")])));
        for bad in ["repos/ann", "repos/ann/recipes/raw", "repos/../x/y", "repos/ann/recipes/commit/zz", "users/ann", "admin", "repos/Ann/x", "search/users", "repos/ann/recipes/tree/x"] {
            assert!(!public_ok(bad, &q(&[])), "{bad}");
        }
        assert!(!public_ok("search/repos", &q(&[("token", "x")])));
    }
}
