//! Projects' manifest for Monty (docs/design/monty-w7.md, Projects).
//!
//! Built against projects.md as designed (pull requests 357, 368, 364): the
//! places are its screens, the actions are typed ways to make the requests
//! Projects adds to agent.md (`projects.create`, `projects.update`,
//! `projects.comment`, `projects.link`, `projects.triage`, `projects.search`;
//! see [`requests`]). Until those names are in agent.md the tests add them
//! with `RequestSet::with`, so a mismatch is found here and fixed here.
//!
//! This crate reads no Projects data: the app hands in plain values, so it
//! cannot share more than it is given, and the core cuts what it is given to
//! the schema and the caps.

use commonty_monty_api::*;

pub mod data;
pub use data::{Issue, ProjectsScreen, Team};

const SERVICE: &str = "projects";

/// The requests Projects asks agent.md to add, with the lowest effect class
/// each may claim. Merge them into agent.md's list in the Projects PR.
pub fn requests() -> Vec<(&'static str, Effect)> {
    vec![
        ("projects.search", Effect::Read),
        ("projects.create", Effect::Change),
        ("projects.update", Effect::Change),
        ("projects.comment", Effect::Change),
        ("projects.link", Effect::Change),
        ("projects.triage", Effect::Change),
    ]
}

/// agent.md's list plus Projects' requests: what the contract test uses until
/// agent.md has them.
pub fn request_set() -> RequestSet {
    requests()
        .into_iter()
        .fold(RequestSet::agent(), |r, (n, e)| r.with(n, e))
}

fn place(
    id: &str,
    title: &str,
    description: &str,
    screen: &str,
    say: &[&str],
    params: &[(&str, &str)],
) -> Place {
    Place {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        say: say.iter().map(|s| s.to_string()).collect(),
        route: ScreenRoute {
            screen: screen.into(),
        },
        params: params.iter().map(|(n, k)| item(n, k)).collect(),
        needs: Some(SERVICE.into()),
    }
}

fn item(name: &str, kind: &str) -> Param {
    Param::new(name, ParamType::Item { kind: kind.into() })
}

fn en(name: &str, values: &[&str]) -> Param {
    Param::new(
        name,
        ParamType::Enum {
            values: values.iter().map(|s| s.to_string()).collect(),
        },
    )
}

fn text(name: &str, max: u32) -> Param {
    Param::new(name, ParamType::Text { max })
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

fn say(text: &str) -> Step {
    Step::Say { text: text.into() }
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

/// Bump with any change to the manifest; a test pins its hash.
pub const VERSION: u32 = 2;

pub const STATUSES: &[&str] = &[
    "triage",
    "backlog",
    "todo",
    "in-progress",
    "in-review",
    "done",
    "cancelled",
];
pub const PRIORITIES: &[&str] = &["urgent", "high", "medium", "low", "none"];

pub fn manifest() -> Manifest {
    Manifest {
        app: SERVICE.into(),
        version: VERSION,
        places: vec![
            place(
                "projects.inbox",
                "Inbox",
                "What needs the member's attention: mentions, assignments, updates",
                "projects/inbox",
                &["notifications"],
                &[],
            ),
            place(
                "projects.my-issues",
                "My issues",
                "The issues assigned to the member",
                "projects/my-issues",
                &["my tasks", "assigned to me"],
                &[],
            ),
            place(
                "projects.team",
                "Team",
                "One team's issues, projects and views",
                "projects/team",
                &[],
                &[("team", "team")],
            ),
            place(
                "projects.triage",
                "Triage",
                "Issues waiting to be accepted, declined or snoozed",
                "projects/triage",
                &[],
                &[("team", "team")],
            ),
            place(
                "projects.issues",
                "Issues",
                "A team's issues as a list",
                "projects/issues",
                &["list view"],
                &[("team", "team")],
            ),
            place(
                "projects.board",
                "Board",
                "A team's issues as columns by status",
                "projects/board",
                &["kanban"],
                &[("team", "team")],
            ),
            place(
                "projects.calendar",
                "Calendar",
                "A team's issues by due date",
                "projects/calendar",
                &[],
                &[("team", "team")],
            ),
            place(
                "projects.active-cycle",
                "Active cycle",
                "The team's current cycle and its issues",
                "projects/cycle",
                &["sprint"],
                &[("team", "team")],
            ),
            place(
                "projects.projects",
                "Projects",
                "A team's projects with progress, lead and target",
                "projects/projects",
                &[],
                &[("team", "team")],
            ),
            place(
                "projects.project",
                "Project",
                "One project: its issues, milestones, updates and pages",
                "projects/project",
                &[],
                &[("project", "project")],
            ),
            place(
                "projects.issue",
                "Issue",
                "One issue with its thread and properties",
                "projects/issue",
                &[],
                &[("issue", "issue")],
            ),
            place(
                "projects.roadmap",
                "Roadmap",
                "The space's projects on a time line",
                "projects/roadmap",
                &["timeline"],
                &[],
            ),
            place(
                "projects.shared-with-me",
                "Shared with me",
                "The projects a guest was added to",
                "projects/shared",
                &[],
                &[],
            ),
            place(
                "projects.gantt",
                "Gantt",
                "A project's issues on a time line with dependencies",
                "projects/gantt",
                &[],
                &[("project", "project")],
            ),
            place(
                "projects.workload",
                "Workload",
                "Who has how much to do, by week",
                "projects/workload",
                &[],
                &[("team", "team")],
            ),
            place(
                "projects.time",
                "Time",
                "Time tracked on issues",
                "projects/time",
                &["timesheet"],
                &[],
            ),
            place(
                "projects.reports",
                "Reports",
                "Reports over issues, time and money",
                "projects/reports",
                &[],
                &[],
            ),
            place(
                "projects.team-settings",
                "Team settings",
                "A team's statuses, labels, cycles and Git rules",
                "projects/team-settings",
                &[],
                &[("team", "team")],
            ),
            place(
                "projects.members",
                "Team members",
                "Who is on a team and their roles. Go there to change them",
                "projects/members",
                &["people"],
                &[("team", "team")],
            ),
            place(
                "projects.import",
                "Import",
                "Bring issues in from another tracker",
                "projects/import",
                &[],
                &[],
            ),
            place(
                "projects.integrations",
                "Integrations",
                "Links to Git repositories and Pages",
                "projects/integrations",
                &[],
                &[],
            ),
            place(
                "projects.notifications",
                "Notification settings",
                "What Projects tells the member and where",
                "projects/notifications",
                &[],
                &[],
            ),
        ],
        controls: vec![
            control("projects.new-issue", "projects.my-issues", "New issue"),
            control("projects.assign", "projects.issue", "Assignee"),
            control("projects.status", "projects.issue", "Status"),
            control("projects.priority", "projects.issue", "Priority"),
            control("projects.labels", "projects.issue", "Labels"),
            control("projects.estimate", "projects.issue", "Estimate"),
            control("projects.due", "projects.issue", "Due date"),
            control("projects.view-switcher", "projects.issues", "View"),
            control("projects.filter", "projects.issues", "Filter"),
            control(
                "projects.link-pull-request",
                "projects.issue",
                "Link pull request",
            ),
            control("projects.link-page", "projects.issue", "Link page"),
            control("projects.triage-accept-button", "projects.triage", "Accept"),
            control(
                "projects.triage-decline-button",
                "projects.triage",
                "Decline",
            ),
            control("projects.import-button", "projects.import", "Import"),
            control(
                "projects.add-repository",
                "projects.integrations",
                "Link a repository",
            ),
        ],
        actions: vec![
            action(
                "projects.search",
                "Search issues",
                "Find issues the member can open",
                vec![text("query", 100)],
                Effect::Read,
                "projects.search",
            ),
            action(
                "projects.issue-create",
                "New issue",
                "Make a new issue in a team",
                vec![
                    item("team", "team"),
                    text("title", 200),
                    text("description", 2000),
                ],
                Effect::Change,
                "projects.create",
            ),
            action(
                "projects.issue-status",
                "Set status",
                "Move an issue to another status, or cancel it",
                vec![item("issue", "issue"), en("status", STATUSES)],
                Effect::Change,
                "projects.update",
            ),
            action(
                "projects.issue-priority",
                "Set priority",
                "Set an issue's priority",
                vec![item("issue", "issue"), en("priority", PRIORITIES)],
                Effect::Change,
                "projects.update",
            ),
            action(
                "projects.issue-assign",
                "Assign",
                "Assign an issue to a member of its team",
                vec![item("issue", "issue"), item("assignee", "member")],
                Effect::Change,
                "projects.update",
            ),
            action(
                "projects.issue-assign-me",
                "Assign to me",
                "Assign an issue to the member",
                vec![item("issue", "issue")],
                Effect::Change,
                "projects.update",
            ),
            action(
                "projects.issue-due",
                "Set due date",
                "Set an issue's due date",
                vec![item("issue", "issue"), Param::new("due", ParamType::Date)],
                Effect::Change,
                "projects.update",
            ),
            action(
                "projects.issue-comment",
                "Comment",
                "Add a comment to an issue as the member",
                vec![item("issue", "issue"), text("comment", 2000)],
                Effect::Change,
                "projects.comment",
            ),
            action(
                "projects.issue-link",
                "Link",
                "Link an issue to a pull request, branch or page the member can read",
                vec![item("issue", "issue"), item("target", "link")],
                Effect::Change,
                "projects.link",
            ),
            action(
                "projects.triage-accept",
                "Accept from triage",
                "Accept a triaged issue into a status",
                vec![item("issue", "issue"), en("status", &["backlog", "todo"])],
                Effect::Change,
                "projects.triage",
            ),
            action(
                "projects.triage-decline",
                "Decline from triage",
                "Decline a triaged issue, with a reason",
                vec![item("issue", "issue"), text("reason", 300)],
                Effect::Change,
                "projects.triage",
            ),
        ],
        routines: vec![
            routine(
                "projects.new-issue-tour",
                "Make an issue",
                "Show how to make a new issue",
                vec![
                    go("projects.my-issues"),
                    point("projects.new-issue", "Start here, or press C."),
                    wait_click("projects.new-issue"),
                    say("Give it a title, then set its status and who it is for."),
                ],
            ),
            routine(
                "projects.board-tour",
                "Use the board",
                "Show the board and how to switch views",
                vec![
                    go("projects.board"),
                    point(
                        "projects.view-switcher",
                        "Switch between list, board and calendar here.",
                    ),
                    say("Drag a card to another column to change its status."),
                ],
            ),
            routine(
                "projects.triage-tour",
                "Triage issues",
                "Show how to accept or decline new issues",
                vec![
                    go("projects.triage"),
                    point(
                        "projects.triage-accept-button",
                        "Accept moves it into a status.",
                    ),
                    point(
                        "projects.triage-decline-button",
                        "Decline cancels it, with a reason.",
                    ),
                ],
            ),
            routine(
                "projects.link-git-tour",
                "Link a Git repository",
                "Show how to link a repository to a team so its pull requests update issues",
                vec![
                    go("projects.integrations"),
                    point("projects.add-repository", "Link the repository here."),
                    say("A pull request that says it fixes an issue closes it when merged."),
                ],
            ),
            routine(
                "projects.import-tour",
                "Import issues",
                "Show where to bring issues in from another tracker",
                vec![
                    go("projects.import"),
                    point(
                        "projects.import-button",
                        "Choose the tracker and the file here.",
                    ),
                    say("Nothing is imported until you confirm."),
                ],
            ),
        ],
        index: IndexSpec {
            kinds: vec![
                "issue".into(),
                "project".into(),
                "team".into(),
                "member".into(),
                "view".into(),
            ],
            // David, 2026-12-21: published to Monty by default
            default_on: true,
        },
        state: StateSchema {
            shares: true,
            fields: vec![
                field("team", Origin::Member, Share::Decide),
                field("view", Origin::App, Share::Decide),
                field("filter", Origin::Member, Share::Decide),
                field("issue-title", Origin::Foreign, Share::Decide),
                field("issue-description", Origin::Foreign, Share::Handoff),
                field("status", Origin::App, Share::Decide),
                field("assignee", Origin::Foreign, Share::Decide),
            ],
        },
    }
}

pub struct ProjectsMonty {
    pub screen: Option<ProjectsScreen>,
    pub teams: Vec<Team>,
    pub issues: Vec<Issue>,
}

impl MontyApp for ProjectsMonty {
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

impl IndexProvider for ProjectsMonty {
    fn items(&self, space: &str) -> Vec<IndexItem> {
        data::items(&self.teams, &self.issues, space)
    }
}
