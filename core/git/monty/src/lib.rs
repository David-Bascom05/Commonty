//! Git's manifest for Monty (docs/design/monty-w7.md, Git).
//!
//! Built in code, the same value every call. The screen's state and the
//! index are made from what the caller (the app, which holds the device's
//! copy of the repositories) hands in: this crate reads no repository and
//! opens no network, so it cannot share more than it is given, and what it is
//! given is cut to the schema and the caps by the core.

use commonty_monty_api::*;

pub mod data;
pub use data::{GitScreen, Repo, RepoOwner};

const SERVICE: &str = "git";

/// The requests Git's collaboration adds to agent.md (git.md, Collaboration),
/// with the lowest effect class each may claim. Merging happens on a device
/// and always asks. Until agent.md lists them the tests add them with
/// `RequestSet::with`.
pub fn requests() -> Vec<(&'static str, Effect)> {
    vec![
        ("git.pulls", Effect::Read),
        ("git.pullCreate", Effect::Change),
        ("git.pullReview", Effect::Change),
        ("git.pullMerge", Effect::Risky),
        ("git.issues", Effect::Read),
        ("git.issueCreate", Effect::Change),
        ("git.issueComment", Effect::Change),
        ("git.issueClose", Effect::Change),
    ]
}

/// agent.md's list plus Git's collaboration requests.
pub fn request_set() -> RequestSet {
    requests()
        .into_iter()
        .fold(RequestSet::agent(), |r, (n, e)| r.with(n, e))
}

fn place(id: &str, title: &str, description: &str, screen: &str, say: &[&str]) -> Place {
    Place {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        say: say.iter().map(|s| s.to_string()).collect(),
        route: ScreenRoute {
            screen: screen.into(),
        },
        params: vec![],
        needs: Some(SERVICE.into()),
    }
}

fn repo_place(id: &str, title: &str, description: &str, screen: &str, say: &[&str]) -> Place {
    let mut p = place(id, title, description, screen, say);
    p.params = vec![repo_param()];
    p
}

fn repo_param() -> Param {
    Param::new(
        "repo",
        ParamType::Item {
            kind: "repo".into(),
        },
    )
}

fn control(id: &str, place: &str, label: &str) -> Control {
    Control {
        id: id.into(),
        place: place.into(),
        label: label.into(),
    }
}

fn action(
    id: &str,
    title: &str,
    description: &str,
    params: Vec<Param>,
    effect: Effect,
    request: &str,
) -> Action {
    Action {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params,
        effect,
        request: request.into(),
        undo: None,
        needs: Some(SERVICE.into()),
    }
}

fn say(text: &str) -> Step {
    Step::Say { text: text.into() }
}

fn go(place: &str) -> Step {
    Step::Go {
        place: place.into(),
        params: Default::default(),
    }
}

fn point(control: &str, text: &str) -> Step {
    Step::Point {
        control: control.into(),
        text: text.into(),
    }
}

fn wait_click(control: &str) -> Step {
    Step::Wait {
        event: WaitEvent::Clicked {
            control: control.into(),
        },
        timeout_secs: 120,
    }
}

fn routine(id: &str, title: &str, description: &str, steps: Vec<Step>) -> Routine {
    Routine {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params: vec![],
        needs_service: Some(SERVICE.into()),
        needs_place: None,
        steps,
    }
}

fn field(name: &str, origin: Origin, share: Share) -> FieldSpec {
    FieldSpec {
        name: name.into(),
        origin,
        share,
    }
}

/// Bump when anything below changes: the decision model's cached prefix is
/// keyed on it, and the contract test holds a changed manifest to a new one
/// (its hash is pinned in tests/manifest.rs).
pub const VERSION: u32 = 1;

pub fn manifest() -> Manifest {
    Manifest {
        app: SERVICE.into(),
        version: VERSION,
        places: vec![
            place(
                "git.repos",
                "Repositories",
                "The list of the member's repositories",
                "git/repos",
                &["repos", "repositories", "my code"],
            ),
            repo_place(
                "git.repo",
                "Repository",
                "One repository: its code, branches, issues and pull requests",
                "git/repo",
                &[],
            ),
            repo_place(
                "git.repo-code",
                "Code",
                "The files of a repository at a branch",
                "git/repo/code",
                &["files", "source"],
            ),
            repo_place(
                "git.repo-commits",
                "History",
                "The commits of a repository, newest first",
                "git/repo/commits",
                &["commits", "log"],
            ),
            repo_place(
                "git.repo-branches",
                "Branches",
                "The branches and tags of a repository",
                "git/repo/branches",
                &["tags"],
            ),
            repo_place(
                "git.repo-issues",
                "Issues",
                "A repository's own issues",
                "git/repo/issues",
                &["bugs"],
            ),
            repo_place(
                "git.repo-pulls",
                "Pull requests",
                "A repository's open and merged pull requests",
                "git/repo/pulls",
                &["prs", "merge requests"],
            ),
            {
                let mut p = place(
                    "git.pull",
                    "Pull request",
                    "One pull request: its changes, reviews and checks",
                    "git/pull",
                    &[],
                );
                p.params = vec![Param::new(
                    "pull",
                    ParamType::Item {
                        kind: "pull".into(),
                    },
                )];
                p
            },
            repo_place(
                "git.repo-checks",
                "Checks",
                "The CI runs of a repository and whether they passed",
                "git/repo/checks",
                &["builds", "ci"],
            ),
            repo_place(
                "git.repo-releases",
                "Releases",
                "A repository's releases and packages",
                "git/repo/releases",
                &["packages"],
            ),
            repo_place(
                "git.repo-settings",
                "Repository settings",
                "A repository's description, visibility, protection and deletion",
                "git/repo/settings",
                &[],
            ),
            place(
                "git.new-repo",
                "New repository",
                "Make a new, empty repository",
                "git/new",
                &["create a repo"],
            ),
            repo_place(
                "git.site",
                "The public page",
                "A public repository's page on git.commonty.org",
                "git/site",
                &["website"],
            ),
        ],
        controls: vec![
            control("git.new-repo-button", "git.repos", "New repository"),
            control("git.clone-button", "git.repo", "Clone"),
            control("git.branch-picker", "git.repo-code", "Branch"),
            control("git.new-issue-button", "git.repo-issues", "New issue"),
            control("git.new-pull-button", "git.repo-pulls", "New pull request"),
            control("git.checks-tab", "git.repo", "Checks"),
            control("git.visibility-toggle", "git.repo-settings", "Visibility"),
        ],
        actions: vec![
            action(
                "git.repos-list",
                "List repositories",
                "List the member's repositories",
                vec![],
                Effect::Read,
                "git.repos",
            ),
            action(
                "git.refs-list",
                "List branches and tags",
                "List the branches and tags of one repository",
                vec![repo_param()],
                Effect::Read,
                "git.list",
            ),
            action(
                "git.describe",
                "Describe a repository",
                "Set a repository's description",
                vec![
                    repo_param(),
                    Param::new("description", ParamType::Text { max: 300 }),
                ],
                Effect::Change,
                "git.describe",
            ),
            action(
                "git.private",
                "Make private",
                "Make a public repository private again",
                vec![repo_param()],
                Effect::Change,
                "git.private",
            ),
            action(
                "git.public",
                "Make public",
                "Make a repository public, so anyone can read it",
                vec![repo_param()],
                Effect::Risky,
                "git.public",
            ),
            action(
                "git.pulls-list",
                "List pull requests",
                "List the open pull requests of one repository",
                vec![repo_param()],
                Effect::Read,
                "git.pulls",
            ),
            action(
                "git.pull-create",
                "Open a pull request",
                "Open a pull request from one branch into another",
                vec![
                    repo_param(),
                    Param::new(
                        "from",
                        ParamType::Item {
                            kind: "branch".into(),
                        },
                    ),
                    Param::new(
                        "into",
                        ParamType::Item {
                            kind: "branch".into(),
                        },
                    ),
                    Param::new("title", ParamType::Text { max: 200 }),
                ],
                Effect::Change,
                "git.pullCreate",
            ),
            action(
                "git.pull-approve",
                "Approve a pull request",
                "Approve a pull request as a reviewer",
                vec![Param::new(
                    "pull",
                    ParamType::Item {
                        kind: "pull".into(),
                    },
                )],
                Effect::Change,
                "git.pullReview",
            ),
            action(
                "git.pull-merge",
                "Merge a pull request",
                "Merge a pull request into its branch",
                vec![
                    Param::new(
                        "pull",
                        ParamType::Item {
                            kind: "pull".into(),
                        },
                    ),
                    Param::new(
                        "how",
                        ParamType::Enum {
                            values: vec!["merge".into(), "squash".into(), "rebase".into()],
                        },
                    ),
                ],
                Effect::Risky,
                "git.pullMerge",
            ),
            action(
                "git.issues-list",
                "List issues",
                "List the open issues of one repository",
                vec![repo_param()],
                Effect::Read,
                "git.issues",
            ),
            action(
                "git.issue-create",
                "Open an issue",
                "Open an issue in a repository",
                vec![
                    repo_param(),
                    Param::new("title", ParamType::Text { max: 200 }),
                    Param::new("description", ParamType::Text { max: 2000 }),
                ],
                Effect::Change,
                "git.issueCreate",
            ),
            action(
                "git.issue-comment",
                "Comment on an issue",
                "Add a comment to an issue or pull request as the member",
                vec![
                    Param::new(
                        "on",
                        ParamType::Item {
                            kind: "issue".into(),
                        },
                    ),
                    Param::new("comment", ParamType::Text { max: 2000 }),
                ],
                Effect::Change,
                "git.issueComment",
            ),
            action(
                "git.issue-close",
                "Close an issue",
                "Close an issue",
                vec![Param::new(
                    "issue",
                    ParamType::Item {
                        kind: "issue".into(),
                    },
                )],
                Effect::Change,
                "git.issueClose",
            ),
            action(
                "git.delete",
                "Delete a repository",
                "Delete a repository for good",
                vec![repo_param()],
                Effect::Risky,
                "git.delete",
            ),
        ],
        routines: vec![
            routine(
                "git.add-repo-tour",
                "Add a repository",
                "Walk through making a new repository",
                vec![
                    go("git.repos"),
                    point("git.new-repo-button", "Start here."),
                    wait_click("git.new-repo-button"),
                    say("Give it a name, then choose public or private."),
                ],
            ),
            routine(
                "git.clone-tour",
                "Clone a repository",
                "Show where the clone line of a repository is",
                vec![
                    go("git.repo"),
                    point("git.clone-button", "Copy the clone line from here."),
                    say("Paste it after git clone in a terminal."),
                ],
            ),
            routine(
                "git.go-public-tour",
                "Make a repository public",
                "Explain what going public means and show the switch",
                vec![
                    go("git.repo-settings"),
                    say("Public means anyone can read the code, with no sign-in."),
                    point(
                        "git.visibility-toggle",
                        "The switch is here. It asks first.",
                    ),
                ],
            ),
            routine(
                "git.pull-request-tour",
                "Open a pull request",
                "Show how to ask for a branch to be merged",
                vec![
                    go("git.repo-pulls"),
                    point("git.new-pull-button", "Start here."),
                    say("Pick the branch to merge and the one it goes into."),
                ],
            ),
        ],
        index: IndexSpec {
            kinds: vec![
                "repo".into(),
                "branch".into(),
                "pull".into(),
                "issue".into(),
            ],
            // David, 2026-12-21: on by default for Git
            default_on: true,
        },
        state: StateSchema {
            shares: true,
            fields: vec![
                field("repo", Origin::App, Share::Decide),
                // the member may have cloned someone else's branch name
                field("branch", Origin::Foreign, Share::Decide),
                field("commit-message", Origin::Foreign, Share::Decide),
                field("description", Origin::Member, Share::Decide),
                field("visibility", Origin::App, Share::Handoff),
            ],
        },
    }
}

/// The app's side: the manifest, the state of the screen the app is showing
/// and the index of the repositories the device holds.
pub struct GitMonty {
    pub screen: Option<GitScreen>,
    pub repos: Vec<Repo>,
}

impl GitMonty {
    pub fn new(screen: Option<GitScreen>, repos: Vec<Repo>) -> GitMonty {
        GitMonty { screen, repos }
    }
}

impl MontyApp for GitMonty {
    fn manifest(&self) -> Manifest {
        manifest()
    }
    fn state(&self) -> Option<AppState> {
        self.screen.as_ref().map(|s| s.state())
    }
    fn index(&self) -> Option<&dyn IndexProvider> {
        Some(self)
    }
}

impl IndexProvider for GitMonty {
    fn items(&self, space: &str) -> Vec<IndexItem> {
        data::items(&self.repos, space)
    }
}
