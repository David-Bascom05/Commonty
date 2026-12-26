//! Git in the window (docs/design/git.md, API): what the window may ask of
//! the member's repositories through the one `git` command, and the checks
//! every name, ref, path and site address passes at the window's edge, before
//! `commonty_git::app` (which checks again) is asked
use serde::Deserialize;
use std::collections::BTreeMap;

/// One thing the window asks; the answers are the shapes of git.md's API.
/// Anything else the window sends is refused here
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Git {
    /// the member's own repositories, private and public
    Repos,
    Repo { repo: String },
    /// storage synced and the copy brought up to date, behind the reads
    Refresh {
        #[serde(default)]
        repo: Option<String>,
    },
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
    Archive {
        repo: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
        format: String,
    },
    Bytes {
        repo: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
        path: String,
        #[serde(default)]
        from: u64,
        #[serde(default)]
        shapes: bool,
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
    /// the days with commits in every repository of the account
    Activity,
    About {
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
    /// CI runs, releases and caches (docs/design/ci.md)
    Runs { repo: String },
    /// the workflows that can be started by hand, and starting one
    Workflows {
        repo: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
    },
    RunWorkflow {
        repo: String,
        workflow: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
        #[serde(default)]
        inputs: std::collections::BTreeMap<String, String>,
    },
    RunDelete { repo: String, run: String },
    RunSave { repo: String, run: String, name: String },
    RunSummary { repo: String, run: String },
    RunLog { repo: String, run: String },
    /// the log so far of a workflow's job still running for a commit; `job`:
    /// that queued job, else the first there is
    RunLive {
        repo: String,
        commit: String,
        workflow: String,
        #[serde(default)]
        job: Option<String>,
    },
    RunPage { repo: String, commit: String, workflow: String },
    RunSteps { repo: String, run: String },
    RunStop { repo: String, commit: String, workflow: String },
    RunAgain { repo: String, commit: String, workflow: String, all: bool },
    /// the repository's CI secrets and what a failed job does to the others
    Secrets { repo: String },
    SecretSet {
        repo: String,
        name: String,
        value: String,
        #[serde(default)]
        branches: Vec<String>,
        #[serde(default)]
        workflows: Vec<String>,
        /// an environment's secret: its rules are the environment's
        #[serde(default)]
        environment: Option<String>,
    },
    SecretDelete {
        repo: String,
        name: String,
        #[serde(default)]
        environment: Option<String>,
    },
    // the repository's environments (git.md, Environments), and the queued
    // runs waiting for the owner to approve them
    Environments { repo: String },
    EnvironmentSet {
        repo: String,
        name: String,
        #[serde(default)]
        branches: Vec<String>,
        #[serde(default)]
        approve: bool,
    },
    EnvironmentDelete { repo: String, name: String },
    EnvironmentWaiting { repo: String },
    EnvironmentApprove { repo: String, run: String, environment: String },
    /// the repository's site, and a change to it, which commonty_git reads;
    /// or a deployment of it, opened in the member's browser (app/git's sites.rs)
    Site {
        repo: String,
        #[serde(default)]
        change: Option<serde_json::Value>,
        #[serde(default)]
        open: Option<String>,
    },
    OnFailure {
        repo: String,
        #[serde(default)]
        choice: Option<String>,
    },
    Releases { repo: String },
    ReleaseNew {
        repo: String,
        tag: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        notes: String,
        #[serde(default)]
        prerelease: bool,
    },
    ReleaseDelete { repo: String, tag: String },
    ReleaseSave { repo: String, tag: String, name: String },
    Packages { repo: String },
    /// the image library (docs/design/images.md)
    Images {
        repo: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
    },
    Library,
    LibraryPicker,
    LibraryAdd {
        repo: String,
        path: String,
        #[serde(rename = "ref")]
        at: String,
        #[serde(default)]
        follow: Option<String>,
        visibility: String,
    },
    LibraryUpdate {
        name: String,
        #[serde(rename = "ref", default)]
        at: Option<String>,
    },
    LibrarySave {
        definition: String,
        #[serde(default)]
        visibility: Option<String>,
        #[serde(default)]
        note: String,
    },
    LibraryChange { name: String, change: serde_json::Value },
    LibraryDefinition { id: String, version: u64 },
    PackageDelete { repo: String, kind: String, name: String, version: String },
    PackageSave { repo: String, kind: String, name: String, version: String, file: String },
    Caches { repo: String },
    CacheDelete {
        repo: String,
        #[serde(default)]
        key: Option<String>,
    },
    /// the actions the workflows use, pinned; updates looked for, taken one
    /// by one as the person picks them (docs/design/ci.md, Actions)
    Actions { repo: String },
    ActionUpdates { repo: String },
    ActionUpdate { repo: String, uses: String, to: String },
    ActionAdd { repo: String, uses: String },
    /// issues and pull requests (git.md, Collaboration); `owner` is whose
    /// repository, the member's own when left out
    Issues {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        state: Option<String>,
    },
    Issue {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        number: u64,
    },
    NewIssue {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        title: String,
        #[serde(default)]
        body: String,
    },
    NewPull {
        repo: String,
        title: String,
        #[serde(default)]
        body: String,
        base: String,
        head: String,
        #[serde(default)]
        draft: bool,
    },
    Comment {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        number: u64,
        text: String,
    },
    SetIssue {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        number: u64,
        field: String,
        #[serde(default)]
        key: String,
        value: String,
    },
    Review {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        number: u64,
        verdict: String,
        #[serde(default)]
        text: String,
    },
    Merge { repo: String, number: u64, method: String },
    /// a comment on a line of a pull request's change, or a reply in such a
    /// conversation (`reply`, its first comment's id; path and line unused)
    LineComment {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        number: u64,
        #[serde(default)]
        path: String,
        #[serde(default)]
        line: u32,
        #[serde(default)]
        start: Option<u32>,
        #[serde(default)]
        old: bool,
        text: String,
        #[serde(default)]
        reply: Option<String>,
    },
    /// a pull request's change as a diff, from the member's own copy
    PullDiff { repo: String, number: u64 },
    /// a pull request into the merge queue or out of it
    Queue { repo: String, number: u64, on: bool },
    /// one pass of the repository's merge queue
    QueuePass { repo: String },
    /// the queue's depth; left out, the queue off
    QueueSetting {
        repo: String,
        #[serde(default)]
        depth: Option<u8>,
        #[serde(default)]
        checks: Vec<String>,
    },
    /// the branch and tag rules
    Rulesets { repo: String },
    RulesetSave { repo: String, set: serde_json::Value },
    RulesetDelete { repo: String, name: String },
    /// what the member hears of (git.md, Notifications)
    Notifications {
        #[serde(default)]
        most: Option<usize>,
    },
    NotificationsRead { upto: u64 },
    Watch {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        #[serde(default)]
        level: Option<String>,
    },
    /// a repository's stars; `on` gives or takes back this member's
    Star {
        #[serde(default)]
        owner: Option<String>,
        repo: String,
        #[serde(default)]
        on: Option<bool>,
    },
    /// what this member starred, and the settings about stars
    Stars {
        #[serde(default)]
        show: Option<bool>,
        #[serde(default)]
        tell: Option<bool>,
    },
    /// a pull request from this fork into its original
    NewForkPull {
        repo: String,
        title: String,
        #[serde(default)]
        body: String,
        base: String,
        head: String,
        #[serde(default)]
        draft: bool,
    },
    /// another member's public repository forked (git.md, Forks)
    Fork {
        owner: String,
        repo: String,
        #[serde(default)]
        name: Option<String>,
    },
    Revise { repo: String, number: u64 },
    /// a GET of the site's API (`/api/v1/<path>`), for other members' public
    /// repositories: the window talks only to the app
    Public {
        path: String,
        #[serde(default)]
        query: BTreeMap<String, String>,
    },
    /// a file of anyone's public repository, by its SHA-256, saved where the
    /// person says (the app's own `git` command does it, not the library)
    PublicSave { owner: String, repo: String, oid: String, name: String },
}

/// Most a description may be, in bytes
pub const MOST_DESCRIPTION: usize = 350;
/// Most a title (one line) and a text may be, in bytes (git.md, Collaboration)
pub const MOST_TITLE: usize = 256;
pub const MOST_TEXT: usize = 65_536;

fn title_ok(t: &str) -> Result<(), String> {
    let t = t.trim();
    if t.is_empty() || t.len() > MOST_TITLE || t.chars().any(char::is_control) {
        Err("a title is one line of at most 256 bytes".into())
    } else {
        Ok(())
    }
}

fn text_ok(t: &str) -> Result<(), String> {
    if t.len() > MOST_TEXT || t.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        Err("a text is at most 65,536 bytes".into())
    } else {
        Ok(())
    }
}

/// A repository: 1 to 100 of A-Z, a-z, 0-9, '.', '_' and '-', starting
/// with a letter or digit, no "..", not ending in ".git" in any case
/// (git.md, Decided; core/accounts/order name.rs)
pub fn repo_ok(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 100
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        && !s.contains("..")
        && !s.to_ascii_lowercase().ends_with(".git")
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

fn image_name(n: &str) -> Result<(), String> {
    if !n.is_empty() && n.len() <= 40 && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        Ok(())
    } else {
        Err(format!("{n} is not an image's name"))
    }
}

fn image_visibility(v: Option<&String>) -> Result<(), String> {
    match v.map(String::as_str) {
        None | Some("me" | "organisation" | "public") => Ok(()),
        Some(o) => Err(format!("{o}: me, organisation or public")),
    }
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
            owner_ok(o) && repo_ok(r) && matches!(*what, "branches" | "tags" | "tree" | "blob" | "readme" | "commits" | "last" | "paths" | "runs" | "releases" | "packages" | "contributors")
        }
        ["repos", o, r, "commit", id] => owner_ok(o) && repo_ok(r) && id_ok(id),
        ["repos", o, r, "issues", n, "diff"] => owner_ok(o) && repo_ok(r) && n.len() <= 13 && n.parse::<u64>().is_ok_and(|n| n > 0),
        ["users", o, "repos" | "stars"] => owner_ok(o),
        ["search", "repos" | "code"] => true,
        _ => false,
    };
    shape
        && query.len() <= 8
        && query.iter().all(|(k, v)| {
            matches!(k.as_str(), "ref" | "path" | "limit" | "after" | "q" | "page" | "owner" | "repo" | "sort") && v.len() <= 4096
        })
}

impl Git {
    /// Every name, ref, path and site read in the action is one the pages
    /// make; Err says which is not
    pub fn check(&self) -> Result<(), String> {
        let repo = |r: &str| if repo_ok(r) { Ok(()) } else { Err(format!("{r} is not a repository name")) };
        let at = |a: &Option<String>| match a.as_deref() {
            None | Some("") => Ok(()),
            Some(r) if ref_ok(r) => Ok(()),
            Some(r) => Err(format!("{r} is not a branch, tag or commit")),
        };
        let path = |p: &Option<String>| match p.as_deref() {
            None | Some("") => Ok(()),
            Some(p) if path_ok(p) => Ok(()),
            Some(p) => Err(format!("{p} is not a path in a repository")),
        };
        match self {
            Git::Repos | Git::Activity | Git::Search { .. } => Ok(()),
            Git::Refresh { repo: Some(r) } => repo(r),
            Git::Refresh { repo: None } => Ok(()),
            Git::Repo { repo: r } | Git::Branches { repo: r } | Git::Tags { repo: r } | Git::Delete { repo: r } | Git::Visibility { repo: r, .. } => repo(r),
            Git::Tree { repo: r, at: a, path: p } | Git::Last { repo: r, at: a, path: p } => repo(r).and(at(a)).and(path(p)),
            Git::Blob { repo: r, at: a, path: p } | Git::Bytes { repo: r, at: a, path: p, .. } => repo(r).and(at(a)).and(path(&Some(p.clone()))).and(if p.is_empty() { Err("which file?".into()) } else { Ok(()) }),
            Git::Readme { repo: r, at: a } | Git::Paths { repo: r, at: a } | Git::About { repo: r, at: a } => repo(r).and(at(a)),
            Git::Commits { repo: r, at: a, path: p, after, .. } => repo(r).and(at(a)).and(path(p)).and(match after.as_deref() {
                Some(x) if !id_ok(x) => Err("not a commit id".into()),
                _ => Ok(()),
            }),
            Git::Commit { repo: r, id } => repo(r).and(if id_ok(id) || ref_ok(id) { Ok(()) } else { Err("not a commit".into()) }),
            Git::SearchCode { repo: r, .. } => r.as_deref().map_or(Ok(()), repo),
            Git::Describe { repo: r, default_branch, description, .. } => repo(r)
                .and(at(default_branch))
                .and(if description.as_ref().is_some_and(|d| d.len() > MOST_DESCRIPTION) { Err("the description is too long".into()) } else { Ok(()) }),
            Git::Create { repo: r, description, .. } => repo(r).and(if description.len() > MOST_DESCRIPTION { Err("the description is too long".into()) } else { Ok(()) }),
            Git::Rename { repo: r, to } => repo(r).and(repo(to)),
            Git::NewBranch { repo: r, name, from } => repo(r).and(at(&Some(name.clone()))).and(at(&Some(from.clone()))),
            Git::DeleteBranch { repo: r, name } => repo(r).and(at(&Some(name.clone()))),
            Git::Runs { repo: r } | Git::Releases { repo: r } | Git::Caches { repo: r } | Git::Actions { repo: r }
            | Git::ActionUpdates { repo: r } | Git::Packages { repo: r } => repo(r),
            Git::ActionUpdate { repo: r, uses, to } => repo(r).and(uses_ok(uses)).and(
                if to.len() == 40 && to.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) { Ok(()) } else { Err("not a commit".into()) },
            ),
            Git::ActionAdd { repo: r, uses } => repo(r).and(uses_ok(uses)),
            Git::Images { repo: r, at: a } => repo(r).and(at(a)),
            Git::Library | Git::LibraryPicker => Ok(()),
            Git::LibraryAdd { repo: r, path: p, at: a, follow, visibility } => repo(r)
                .and(path(&Some(p.clone())))
                .and(at(&Some(a.clone())))
                .and(at(follow))
                .and(image_visibility(Some(visibility))),
            Git::LibraryUpdate { name, at: a } => image_name(name).and(at(a)),
            Git::LibrarySave { definition, visibility, note } => image_visibility(visibility.as_ref()).and(
                if definition.len() > 256 << 10 || note.len() > 500 { Err("the definition or its note is too long".into()) } else { Ok(()) },
            ),
            Git::LibraryChange { name, change } => image_name(name).and(match change {
                serde_json::Value::Object(m) if m.keys().all(|k| matches!(k.as_str(), "visibility" | "follow" | "deleted")) => {
                    image_visibility(m.get("visibility").and_then(|v| v.as_str()).map(String::from).as_ref())
                        .and(at(&m.get("follow").and_then(|f| f.as_str()).map(String::from)))
                }
                _ => Err("change: visibility, follow or deleted".into()),
            }),
            Git::LibraryDefinition { id, .. } => match id.split_once('/') {
                Some((o, n)) if owner_ok(o) => image_name(n),
                _ => Err("not an image".into()),
            },
            Git::PackageDelete { repo: r, kind, name, version } => repo(r).and(package(kind, name, version)),
            Git::PackageSave { repo: r, kind, name, version, file } => repo(r).and(package(kind, name, version)).and(
                if !file.is_empty() && file.len() <= 255 && !file.contains(['/', '\\']) && file != "." && file != ".." && !file.chars().any(char::is_control) { Ok(()) } else { Err("not a package file's name".into()) },
            ),
            Git::Workflows { repo: r, at: a } => repo(r).and(at(a)),
            Git::RunWorkflow { repo: r, workflow, at: a, inputs } => repo(r).and(at(a)).and(
                if workflow.is_empty() || workflow.len() > 255 || workflow.chars().any(char::is_control) || inputs.len() > 25 || inputs.iter().any(|(k, v)| k.len() > 100 || v.len() > 65_535) {
                    Err("a workflow's name, and at most 25 inputs of at most 64 KiB".into())
                } else {
                    Ok(())
                },
            ),
            Git::RunDelete { repo: r, run } | Git::RunSummary { repo: r, run } | Git::RunLog { repo: r, run } | Git::RunSteps { repo: r, run } => repo(r).and(run_ok(run)),
            Git::RunLive { repo: r, commit, workflow, job } => repo(r).and(at(&Some(commit.clone()))).and(
                if job.as_ref().is_some_and(|j| j.len() != 64 || !j.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))) { Err("not a job".into()) } else { Ok(()) },
            ).and(
                if workflow.is_empty() || workflow.len() > 255 || workflow.chars().any(char::is_control) { Err("not a workflow".into()) } else { Ok(()) },
            ),
            Git::RunPage { repo: r, commit, workflow } | Git::RunStop { repo: r, commit, workflow } | Git::RunAgain { repo: r, commit, workflow, .. } => repo(r).and(
                if commit.len() == 40 && commit.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && path_ok(workflow) { Ok(()) } else { Err("a commit and a workflow's file".into()) },
            ),
            Git::Secrets { repo: r } => repo(r),
            Git::SecretDelete { repo: r, name, environment } => repo(r).and(secret_name(name)).and(environment.as_deref().map_or(Ok(()), environment_name)),
            Git::SecretSet { repo: r, name, value, branches, workflows, environment } => repo(r).and(secret_name(name)).and(environment.as_deref().map_or(Ok(()), environment_name)).and(
                if value.is_empty() || value.len() > 48 << 10 || branches.len() > 32 || workflows.len() > 32 || branches.iter().chain(workflows).any(|p| p.is_empty() || p.len() > 1024 || p.chars().any(char::is_control)) {
                    Err("a secret is a name, a value of at most 48 KiB, and at most 32 branches and workflows".into())
                } else {
                    Ok(())
                },
            ),
            Git::Site { repo: r, change, open } => repo(r).and(match (change, open) {
                (Some(_), Some(_)) => Err("a change or a deployment to open, not both".into()),
                (Some(c), _) if c.to_string().len() > 16 << 10 => Err("too long".into()),
                (_, Some(id)) if id.len() != 64 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) => Err("not a deployment".into()),
                _ => Ok(()),
            }),
            Git::Environments { repo: r } | Git::EnvironmentWaiting { repo: r } => repo(r),
            Git::EnvironmentDelete { repo: r, name } => repo(r).and(environment_name(name)),
            Git::EnvironmentSet { repo: r, name, branches, .. } => repo(r).and(environment_name(name)).and(
                if branches.len() > 32 || branches.iter().any(|p| p.is_empty() || p.len() > 1024 || p.chars().any(char::is_control)) {
                    Err("at most 32 branches".into())
                } else {
                    Ok(())
                },
            ),
            Git::EnvironmentApprove { repo: r, run, environment } => repo(r).and(run_ok(run)).and(environment_name(environment)),
            Git::OnFailure { repo: r, choice } => repo(r).and(match choice.as_deref() {
                None | Some("finish" | "stop" | "default") => Ok(()),
                _ => Err("finish, stop or default".into()),
            }),
            Git::RunSave { repo: r, run, name } => repo(r).and(run_ok(run)).and(if path_ok(name) { Ok(()) } else { Err("not an output name".into()) }),
            Git::ReleaseNew { repo: r, tag, name, notes, .. } => repo(r).and(at(&Some(tag.clone()))).and(
                if name.len() > 1024 || notes.len() > 125_000 { Err("the release's name or notes are too long".into()) } else { Ok(()) },
            ),
            Git::ReleaseDelete { repo: r, tag } => repo(r).and(at(&Some(tag.clone()))),
            Git::Archive { repo: r, at: a, format } => repo(r).and(at(a)).and(if matches!(format.as_str(), "zip" | "tar.gz") { Ok(()) } else { Err("zip or tar.gz".into()) }),
            Git::ReleaseSave { repo: r, tag, name } => repo(r).and(at(&Some(tag.clone()))).and(
                if !name.is_empty() && name.len() <= 255 && !name.contains(['/', '\\']) && !name.chars().any(char::is_control) { Ok(()) } else { Err("not a release file's name".into()) },
            ),
            Git::CacheDelete { repo: r, key } => repo(r).and(match key {
                Some(k) if k.is_empty() || k.len() > 512 || k.contains(',') || k.chars().any(char::is_control) => Err("not a cache key".into()),
                _ => Ok(()),
            }),
            Git::Public { path, query } => if public_ok(path, query) { Ok(()) } else { Err("not one of the site's reads".into()) },
            Git::PublicSave { owner, repo: r, oid, name } => if owner_ok(owner) && repo_ok(r) && oid.len() == 64 && id_ok(oid) && !name.is_empty() && name.len() <= 255 { Ok(()) } else { Err("not a public repository's file".into()) },
            Git::Issues { owner, repo: r, kind, state } => owner_opt(owner).and(repo(r)).and(match (kind.as_deref(), state.as_deref()) {
                (None | Some("issue" | "pull"), None | Some("open" | "closed")) => Ok(()),
                _ => Err("issues or pull requests, open or closed".into()),
            }),
            Git::Issue { owner, repo: r, number } => owner_opt(owner).and(repo(r)).and(number_ok(*number)),
            Git::NewIssue { owner, repo: r, title, body } => owner_opt(owner).and(repo(r)).and(title_ok(title)).and(text_ok(body)),
            Git::NewPull { repo: r, title, body, base, head, .. } => repo(r).and(title_ok(title)).and(text_ok(body)).and(at(&Some(base.clone()))).and(at(&Some(head.clone()))),
            Git::Comment { owner, repo: r, number, text } => owner_opt(owner).and(repo(r)).and(number_ok(*number)).and(text_ok(text)).and(if text.trim().is_empty() { Err("say something".into()) } else { Ok(()) }),
            Git::SetIssue { owner, repo: r, number, field, key, value } => owner_opt(owner)
                .and(repo(r))
                .and(if matches!(field.as_str(), "state" | "title" | "body" | "label" | "lock" | "draft" | "labelDef" | "edit" | "hide" | "delete" | "resolve") { Ok(()) } else { Err("not something this changes".into()) })
                .and(if key.len() <= 255 && !key.chars().any(char::is_control) { Ok(()) } else { Err("not a name".into()) })
                .and(if field == "title" { title_ok(value) } else { text_ok(value) })
                .and(if *number == 0 && field != "labelDef" { Err("which issue?".into()) } else { Ok(()) }),
            Git::Review { owner, repo: r, number, verdict, text } => owner_opt(owner).and(repo(r)).and(number_ok(*number)).and(text_ok(text)).and(
                if matches!(verdict.as_str(), "approve" | "changes" | "comment") { Ok(()) } else { Err("a review approves, asks for changes or comments".into()) },
            ),
            Git::Merge { repo: r, number, method } => repo(r).and(number_ok(*number)).and(if matches!(method.as_str(), "merge" | "squash" | "rebase") { Ok(()) } else { Err("merge, squash or rebase".into()) }),
            Git::LineComment { owner, repo: r, number, path, line, text, reply, .. } => owner_opt(owner)
                .and(repo(r))
                .and(number_ok(*number))
                .and(if reply.is_some() || (*line > 0 && !path.is_empty() && path.len() <= 4096 && !path.chars().any(char::is_control)) { Ok(()) } else { Err("a file and a line".into()) })
                .and(if !text.is_empty() && text.len() <= 65536 { Ok(()) } else { Err("a comment has up to 65536 bytes".into()) }),
            Git::PullDiff { repo: r, number } => repo(r).and(number_ok(*number)),
            Git::Revise { repo: r, number } => repo(r).and(number_ok(*number)),
            Git::Queue { repo: r, number, .. } => repo(r).and(number_ok(*number)),
            Git::QueuePass { repo: r } => repo(r),
            Git::QueueSetting { repo: r, depth, checks } => repo(r)
                .and(if depth.is_none_or(|d| (1..=16).contains(&d)) { Ok(()) } else { Err("the queue tests 1 to 16 at once".into()) })
                .and(if checks.len() <= 50 && checks.iter().all(|c| !c.is_empty() && c.len() <= 200 && !c.chars().any(char::is_control)) { Ok(()) } else { Err("not check names".into()) }),
            Git::Rulesets { repo: r } => repo(r),
            Git::RulesetSave { repo: r, set } => repo(r).and(if set.to_string().len() <= 64 * 1024 { Ok(()) } else { Err("too long".into()) }),
            Git::RulesetDelete { repo: r, name } => repo(r).and(if !name.is_empty() && name.len() <= 100 && !name.chars().any(char::is_control) { Ok(()) } else { Err("not a rule set's name".into()) }),
            Git::Notifications { most } => if most.is_none_or(|m| (1..=500).contains(&m)) { Ok(()) } else { Err("at most 500".into()) },
            Git::NotificationsRead { .. } => Ok(()),
            Git::Watch { owner, repo: r, level } => owner_opt(owner).and(repo(r)).and(match level.as_deref() {
                None | Some("all" | "participating" | "ignore") => Ok(()),
                _ => Err("watch all, participating or ignore".into()),
            }),
            Git::Star { owner, repo: r, .. } => owner_opt(owner).and(repo(r)),
            Git::Stars { .. } => Ok(()),
            Git::NewForkPull { repo: r, title, body, base, head, .. } => repo(r).and(title_ok(title)).and(text_ok(body)).and(at(&Some(base.clone()))).and(at(&Some(head.clone()))),
            Git::Fork { owner, repo: r, name } => (if owner_ok(owner) { Ok(()) } else { Err(format!("{owner} is not a username")) })
                .and(repo(r))
                .and(name.as_deref().map_or(Ok(()), repo)),
        }
    }
}

// another repository's action as a workflow names it: [github.com/]owner/repo@ref
fn uses_ok(u: &str) -> Result<(), String> {
    let ok = u.len() <= 300
        && u.split_once('@').is_some_and(|(name, r)| {
            name.split('/').count() >= 2
                && name.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')))
                && ref_ok(r)
        });
    if ok { Ok(()) } else { Err("not owner/repo@ref".into()) }
}

// a package version: its kind, and a name and version of plain characters
fn package(kind: &str, name: &str, version: &str) -> Result<(), String> {
    let plain = |s: &str, most: usize| !s.is_empty() && s.len() <= most && !s.chars().any(char::is_control);
    if ["npm", "pypi", "cargo", "oci"].contains(&kind) && plain(name, 214) && plain(version, 128) {
        Ok(())
    } else {
        Err("not a package version".into())
    }
}

fn owner_opt(o: &Option<String>) -> Result<(), String> {
    match o.as_deref() {
        Some(o) if !owner_ok(o) => Err(format!("{o} is not a username")),
        _ => Ok(()),
    }
}

fn number_ok(n: u64) -> Result<(), String> {
    if n == 0 || n > 1 << 40 {
        Err("not an issue's number".into())
    } else {
        Ok(())
    }
}

// a CI secret's name, as the command line takes it
fn environment_name(s: &str) -> Result<(), String> {
    if (1..=64).contains(&s.len()) && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
        Ok(())
    } else {
        Err("not an environment's name".into())
    }
}

fn secret_name(s: &str) -> Result<(), String> {
    if (1..=100).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        Ok(())
    } else {
        Err("a secret's name is letters, digits and _".into())
    }
}

// a CI run's id: 1 to 64 of a-z, 0-9 and '-'
fn run_ok(s: &str) -> Result<(), String> {
    if (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        Ok(())
    } else {
        Err("not a run id".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_settings_are_bounded_as_the_command_lines_are() {
        let ok = |json: &str| serde_json::from_str::<Git>(json).unwrap().check().is_ok();
        assert!(ok(r#"{"do":"secretSet","repo":"a","name":"A_1","value":"v","branches":["main"],"workflows":[]}"#));
        assert!(!ok(r#"{"do":"secretSet","repo":"a","name":"A B","value":"v"}"#));
        assert!(!ok(r#"{"do":"secretSet","repo":"a","name":"A","value":""}"#));
        assert!(!ok(r#"{"do":"secretSet","repo":"a","name":"A","value":"v","branches":["a\nb"]}"#));
        assert!(!ok(&format!(r#"{{"do":"secretSet","repo":"a","name":"A","value":"{}"}}"#, "v".repeat((48 << 10) + 1))));
        assert!(ok(r#"{"do":"secretDelete","repo":"a","name":"A"}"#));
        assert!(ok(r#"{"do":"site","repo":"a","change":{"to":"remove"}}"#));
        assert!(!ok(&format!(r#"{{"do":"site","repo":"a","change":"{}"}}"#, "x".repeat(17 << 10))));
        let id = "0a".repeat(32);
        assert!(ok(&format!(r#"{{"do":"site","repo":"a","open":"{id}"}}"#)));
        assert!(!ok(&format!(r#"{{"do":"site","repo":"a","open":"{id}","change":{{"to":"remove"}}}}"#)));
        assert!(!ok(r#"{"do":"site","repo":"a","open":"../x"}"#));
        assert!(ok(r#"{"do":"environmentSet","repo":"a","name":"release","approve":true}"#));
        assert!(!ok(r#"{"do":"environmentSet","repo":"a","name":"../x"}"#));
        assert!(!ok(r#"{"do":"secretSet","repo":"a","name":"A","value":"v","environment":"a/b"}"#));
        assert!(ok(r#"{"do":"onFailure","repo":"a"}"#));
        assert!(!ok(r#"{"do":"onFailure","repo":"a","choice":"maybe"}"#));
        assert!(ok(r#"{"do":"runSummary","repo":"a","run":"1f"}"#));
        assert!(!ok(r#"{"do":"runSummary","repo":"a","run":"../x"}"#));
        assert!(ok(r#"{"do":"runLog","repo":"a","run":"1f"}"#));
        assert!(!ok(r#"{"do":"runLog","repo":"a","run":"../x"}"#));
        assert!(ok(r#"{"do":"runLive","repo":"a","commit":"1f","workflow":"site.yml"}"#));
        assert!(!ok(r#"{"do":"runLive","repo":"../a","commit":"1f","workflow":"site.yml"}"#));
        assert!(!ok(r#"{"do":"runLive","repo":"a","commit":"1f","workflow":""}"#));
        assert!(ok(&format!(r#"{{"do":"runLive","repo":"a","commit":"1f","workflow":"ci.yml","job":"{}"}}"#, "ab".repeat(32))));
        assert!(!ok(r#"{"do":"runLive","repo":"a","commit":"1f","workflow":"ci.yml","job":"../x"}"#));
        assert!(!ok(r#"{"do":"runSteps","repo":"a","run":"../x"}"#));
        let at = |what: &str, commit: &str, workflow: &str| ok(&format!(r#"{{"do":"{what}","repo":"a","commit":"{commit}","workflow":"{workflow}","all":true}}"#));
        let commit = "1f".repeat(20);
        assert!(at("runAgain", &commit, ".github/workflows/ci.yml"));
        for (commit, workflow) in [("main", "ci.yml"), ("--all", "ci.yml"), (&*commit, ""), (&*commit, "../ci.yml")] {
            assert!(!at("runAgain", commit, workflow), "{commit} {workflow}");
        }
    }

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
        let file = |owner: &str, oid: &str| Git::PublicSave { owner: owner.into(), repo: "a".into(), oid: oid.into(), name: "a.pdf".into() }.check().is_ok();
        assert!(file("ann", &"0f".repeat(32)));
        assert!(!file("ann", "0f0f") && !file("../ann", &"0f".repeat(32)) && !file("ann", &"zz".repeat(32)));
        assert!(serde_json::from_str::<Git>(r#"{"do":"shell","cmd":"rm"}"#).is_err());
        let r: Git = serde_json::from_str(r#"{"do":"releaseSave","repo":"a","tag":"v1","name":"a.tar.gz"}"#).unwrap();
        assert!(r.check().is_ok());
        let bad: Git = serde_json::from_str(r#"{"do":"releaseSave","repo":"a","tag":"v1","name":"../x"}"#).unwrap();
        assert!(bad.check().is_err());
        let a: Git = serde_json::from_str(r#"{"do":"archive","repo":"a","ref":null,"format":"tar.gz"}"#).unwrap();
        assert!(a.check().is_ok());
        let bad: Git = serde_json::from_str(r#"{"do":"archive","repo":"a","format":"tar --exec=x"}"#).unwrap();
        assert!(bad.check().is_err());
        let d: Git = serde_json::from_str(r#"{"do":"cacheDelete","repo":"a"}"#).unwrap();
        assert!(d.check().is_ok());
    }

    #[test]
    fn names_refs_and_paths() {
        assert!(repo_ok("commonty") && repo_ok("a.b_c-d") && repo_ok("9"));
        assert!(repo_ok("Commonty") && repo_ok("MyApp"));
        for bad in ["", "-a", ".a", "a..b", "a.git", "a.GIT", "a/b", "a b", "é", &"a".repeat(101)] {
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
    fn the_windows_edge_refuses_what_the_pages_never_send() {
        let check = |j: &str| serde_json::from_str::<Git>(j).unwrap().check();
        assert!(check(r#"{"do":"tree","repo":"garden","ref":"main","path":"src"}"#).is_ok());
        assert!(check(r#"{"do":"tree","repo":"../x"}"#).is_err());
        assert!(check(r#"{"do":"blob","repo":"garden","path":"../../etc/passwd"}"#).is_err());
        assert!(check(r#"{"do":"commits","repo":"garden","ref":"--output=/tmp/x"}"#).is_err());
        assert!(check(r#"{"do":"newBranch","repo":"garden","name":"-f","from":"main"}"#).is_err());
        assert!(check(r#"{"do":"rename","repo":"garden","to":"Garden"}"#).is_ok());
        assert!(check(r#"{"do":"rename","repo":"garden","to":"Gar den"}"#).is_err());
        assert!(check(r#"{"do":"public","path":"repos/ann/x/raw","query":{}}"#).is_err());
        assert!(check(r#"{"do":"create","repo":"garden","description":"Where and when to plant."}"#).is_ok());
    }

    #[test]
    fn issues_and_pull_requests_at_the_edge() {
        let check = |j: &str| serde_json::from_str::<Git>(j).unwrap().check();
        assert!(check(r#"{"do":"issues","repo":"garden","kind":"pull","state":"open"}"#).is_ok());
        assert!(check(r#"{"do":"issues","owner":"ann","repo":"garden"}"#).is_ok());
        assert!(check(r#"{"do":"issues","owner":"../x","repo":"garden"}"#).is_err());
        assert!(check(r#"{"do":"newIssue","repo":"garden","title":"Crash on start","body":"It crashes."}"#).is_ok());
        assert!(check(r#"{"do":"newIssue","repo":"garden","title":"two\nlines"}"#).is_err());
        assert!(check(r#"{"do":"newIssue","repo":"garden","title":""}"#).is_err());
        assert!(check(r#"{"do":"newPull","repo":"garden","title":"Fix","base":"main","head":"--upload-pack"}"#).is_err());
        assert!(check(r#"{"do":"comment","repo":"garden","number":0,"text":"x"}"#).is_err());
        assert!(check(r#"{"do":"comment","repo":"garden","number":3,"text":"  "}"#).is_err());
        assert!(check(r#"{"do":"setIssue","repo":"garden","number":3,"field":"state","value":"done"}"#).is_ok());
        assert!(check(r#"{"do":"setIssue","repo":"garden","number":3,"field":"owner","value":"x"}"#).is_err());
        assert!(check(r#"{"do":"review","repo":"garden","number":3,"verdict":"approve"}"#).is_ok());
        assert!(check(r#"{"do":"review","repo":"garden","number":3,"verdict":"lgtm"}"#).is_err());
        assert!(check(r#"{"do":"merge","repo":"garden","number":3,"method":"squash"}"#).is_ok());
        assert!(check(r#"{"do":"merge","repo":"garden","number":3,"method":"octopus"}"#).is_err());
    }

    #[test]
    fn only_the_sites_own_gets() {
        let q = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>();
        assert!(public_ok("repos/ann/recipes", &q(&[])));
        assert!(public_ok("repos/ann/recipes/tree", &q(&[("ref", "main"), ("path", "a/b")])));
        assert!(public_ok("repos/ann/recipes/commit/f4e1770", &q(&[])));
        assert!(public_ok("repos/ann/recipes/contributors", &q(&[])));
        assert!(public_ok("repos/ann/recipes/issues/3/diff", &q(&[])));
        assert!(public_ok("users/ann/repos", &q(&[])));
        assert!(public_ok("search/code", &q(&[("q", "x"), ("page", "2")])));
        for bad in ["repos/ann", "repos/ann/recipes/raw", "repos/../x/y", "repos/ann/recipes/commit/zz", "users/ann", "admin", "repos/Ann/x", "search/users", "repos/ann/recipes/tree/x", "repos/ann/recipes/issues/0/diff", "repos/ann/recipes/issues/x/diff", "repos/ann/recipes/issues/3"] {
            assert!(!public_ok(bad, &q(&[])), "{bad}");
        }
        assert!(!public_ok("search/repos", &q(&[("token", "x")])));
    }
}
