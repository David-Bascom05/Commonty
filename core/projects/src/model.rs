//! What a team holds, as read from its registers (docs/design/projects.md,
//! Data model): settings, statuses, labels, roles, issues, relations,
//! projects, milestones, cycles, views, comments and recurring templates
use crate::date::{Calendar, Date};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The access ladder (accounts.md, Access)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rung {
    None,
    Read,
    Comment,
    Write,
    Manage,
    Owner,
}

/// The account's kind (accounts.md, Access)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Person,
    Guest,
}

/// Linear's kinds of status
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusKind {
    Triage,
    Backlog,
    Unstarted,
    Started,
    Completed,
    Cancelled,
}

impl StatusKind {
    pub fn closed(self) -> bool {
        matches!(self, StatusKind::Completed | StatusKind::Cancelled)
    }
    pub fn parse(s: &str) -> Option<StatusKind> {
        serde_json::from_value(serde_json::Value::String(s.to_ascii_lowercase())).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub id: String,
    pub name: String,
    pub kind: StatusKind,
    pub order: String,
    /// a board column's work-in-progress limit, shown when crossed
    #[serde(default)]
    pub wip: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub id: String,
    pub name: String,
    pub color: String,
}

/// Priority, Linear's: 0 none, 1 urgent, 2 high, 3 medium, 4 low
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
pub struct Priority(pub u8);

impl Priority {
    pub const NAMES: [&'static str; 5] = ["none", "urgent", "high", "medium", "low"];
    pub fn parse(s: &str) -> Option<Priority> {
        let s = s.to_ascii_lowercase();
        Priority::NAMES.iter().position(|n| *n == s).map(|i| Priority(i as u8))
    }
    pub fn name(self) -> &'static str {
        Priority::NAMES.get(self.0 as usize).copied().unwrap_or("none")
    }
    /// how urgent, for comparing: urgent 4 .. low 1, none 0
    pub fn weight(self) -> u8 {
        if self.0 == 0 || self.0 > 4 {
            0
        } else {
            5 - self.0
        }
    }
}

/// What a role may not do at its rung (docs/design/projects.md, People,
/// roles and guests): each a switch
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Limit {
    DeleteIssues,
    EditOthers,
    Complete,
    EditCycles,
    EditProjects,
    EditSchedule,
    LogTime,
    EditOthersTime,
    Triage,
    ManageViews,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub id: String,
    pub name: String,
    pub rung: Rung,
    #[serde(default)]
    pub limits: Vec<Limit>,
}

impl Role {
    pub fn forbids(&self, l: Limit) -> bool {
        self.limits.contains(&l)
    }
}

/// The roles every team starts with
pub fn default_roles() -> Vec<Role> {
    let r = |id: &str, name: &str, rung| Role { id: id.into(), name: name.into(), rung, limits: vec![] };
    vec![
        r("viewer", "Viewer", Rung::Read),
        r("commenter", "Commenter", Rung::Comment),
        r("member", "Member", Rung::Write),
        r("admin", "Admin", Rung::Manage),
    ]
}

/// A team's estimate scale
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Estimates {
    #[default]
    Off,
    Points,
    Tshirt,
    Hours,
}

impl Estimates {
    /// the values the scale offers
    pub fn values(self) -> &'static [u32] {
        match self {
            Estimates::Off => &[],
            Estimates::Points => &[1, 2, 3, 5, 8, 13, 21],
            // XS S M L XL as 1 2 3 5 8
            Estimates::Tshirt => &[1, 2, 3, 5, 8],
            Estimates::Hours => &[1, 2, 4, 8, 16, 24, 40],
        }
    }
    pub fn word(self, v: u32) -> String {
        match self {
            Estimates::Tshirt => match v {
                1 => "XS".into(),
                2 => "S".into(),
                3 => "M".into(),
                5 => "L".into(),
                8 => "XL".into(),
                _ => v.to_string(),
            },
            Estimates::Hours => format!("{v} h"),
            _ => v.to_string(),
        }
    }
}

/// A team's settings, as merged
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub name: String,
    pub prefix: String,
    pub estimates: Estimates,
    /// cycles on: their length in weeks and the day the first starts
    pub cycle_weeks: u32,
    pub cycle_start: Option<Date>,
    pub calendar: Calendar,
    /// guests (and others with Comment) may create issues into triage
    pub guest_issues: bool,
    /// a private team does not take the space's members (Linear's)
    pub private: bool,
    /// the branch name's form: `{prefix}-{number}-{title}`
    pub branch: String,
    /// done issues archived after this many months
    pub archive_months: u32,
    /// the workload view is on
    #[serde(default)]
    pub workload: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: String::new(),
            prefix: String::new(),
            estimates: Estimates::Off,
            cycle_weeks: 0,
            cycle_start: None,
            calendar: Calendar::default(),
            guest_issues: true,
            private: false,
            branch: "{prefix}-{number}-{title}".into(),
            archive_months: 3,
            workload: false,
        }
    }
}

/// The statuses a new team starts with, Linear's
pub fn default_statuses() -> Vec<(&'static str, &'static str, StatusKind)> {
    vec![
        ("triage", "Triage", StatusKind::Triage),
        ("backlog", "Backlog", StatusKind::Backlog),
        ("todo", "Todo", StatusKind::Unstarted),
        ("doing", "In progress", StatusKind::Started),
        ("review", "In review", StatusKind::Started),
        ("done", "Done", StatusKind::Completed),
        ("cancelled", "Cancelled", StatusKind::Cancelled),
    ]
}

/// An issue's number: a team's counter value, or none yet (`ENG-?`)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub id: String,
    pub number: Option<u64>,
    /// another issue holds the same number: a counter that signed twice
    pub clash: bool,
    /// the numbers it had before this one: what was written down of it still
    /// finds it
    pub was: Vec<u64>,
    pub title: String,
    pub description: String,
    pub status: String,
    pub assignee: Option<String>,
    pub priority: Priority,
    pub labels: Vec<String>,
    pub estimate: Option<u32>,
    pub parent: Option<String>,
    pub project: Option<String>,
    pub milestone: Option<String>,
    pub cycle: Option<String>,
    pub due: Option<Date>,
    pub order: String,
    pub custom: BTreeMap<String, serde_json::Value>,
    pub creator: String,
    pub created: i64,
    /// when it reached a completed or cancelled kind
    pub closed: Option<i64>,
    /// created by someone without Write: shown at triage until accepted
    pub from_triage: bool,
    pub accepted: bool,
    pub snoozed: Option<Date>,
    pub archived: Option<String>,
    pub deleted: bool,
    /// the team it moved to and the issue it is there
    pub moved: Option<(String, String)>,
    pub decline_reason: Option<String>,
    pub template: Option<String>,
    /// last change to any of its fields (writer's clock)
    pub updated: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RelationKind {
    Blocks,
    Relates,
    Duplicates,
    Follows,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relation {
    pub id: String,
    pub kind: RelationKind,
    /// `from` blocks / relates to / duplicates / follows `to`
    pub from: String,
    pub to: String,
    /// working days after `to` finishes, for follows
    pub lag: i32,
    /// the team `to` is in, when it is another team's (scheduling never
    /// moves dates across teams; a device holding both warns)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProjectState {
    #[default]
    Planned,
    Started,
    Paused,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub lead: Option<String>,
    /// who works on it, in the order of their accounts
    pub members: Vec<String>,
    pub state: ProjectState,
    pub start: Option<Date>,
    pub target: Option<Date>,
    pub description: String,
    /// what it is in a line or two
    pub summary: String,
    /// web pages kept with it, the oldest first
    pub resources: Vec<Resource>,
    pub order: String,
    pub initiative: Option<String>,
}

/// A web page a project keeps: an http or https address, and what it is called
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resource {
    #[serde(default)]
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub title: String,
    /// a symbol's name; none: the one for a web page
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(default)]
    pub at: i64,
    /// what a newer app put here, kept as it is
    #[serde(flatten)]
    pub more: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    pub id: String,
    pub project: String,
    pub name: String,
    pub date: Option<Date>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Health {
    OnTrack,
    AtRisk,
    OffTrack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    pub id: String,
    pub project: String,
    pub health: Health,
    pub text: String,
    pub by: String,
    pub at: i64,
    pub edited: bool,
    pub reactions: Vec<(String, Vec<String>)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cycle {
    pub id: String,
    pub number: u32,
    pub start: Date,
    /// the last day in it
    pub end: Date,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    /// what it is about: an issue, or for an answer to one a project update
    pub issue: String,
    pub text: String,
    pub by: String,
    pub at: i64,
    pub edited: bool,
    pub deleted: bool,
    /// the comment it answers: always the one that began the thread
    pub to: Option<String>,
    /// each emoji and who gave it, by their accounts
    pub reactions: Vec<(String, Vec<String>)>,
    /// written by somebody else, and copied by `by` with its issue: on their
    /// word alone
    pub copied: Option<Copied>,
    /// its thread is settled: the account that said so
    pub resolved: Option<String>,
}

/// Who wrote a comment that was copied: their account and their name then
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    pub by: String,
    pub name: String,
    /// the team they wrote it in
    #[serde(default)]
    pub team: String,
}

impl Copied {
    fn head(&self) -> String {
        format!("Copied, written by {}:\n\n", self.name)
    }

    /// The text of the copy, which says whose it is in every app
    pub fn text(&self, words: &str) -> String {
        self.head() + words
    }

    /// What they wrote, of a copy's text: None when it does not say it is theirs
    pub fn words<'a>(&self, text: &'a str) -> Option<&'a str> {
        text.strip_prefix(&self.head())
    }
}

/// A view shared with the team: a filter, a grouping, an order and a layout
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub id: String,
    pub name: String,
    pub filter: String,
    pub group: String,
    pub swimlane: String,
    pub order: String,
    pub layout: String,
    /// what its rows leave out: "priority", "labels", "due", "assignee"
    #[serde(default)]
    pub hide: Vec<String>,
    /// what a newer app put here, kept as it is
    #[serde(flatten)]
    pub more: serde_json::Map<String, serde_json::Value>,
}

/// A goal and the projects that lead to it: a project of any team names it.
/// Kept beside the views, in a field of its own
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Initiative {
    pub id: String,
    pub name: String,
    pub description: String,
    pub target: Option<Date>,
}

/// What a new issue can start from, saved by name for the team. Kept beside
/// the views, in a field of its own
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct IssueTemplate {
    pub id: String,
    pub name: String,
    pub title: String,
    pub description: String,
    pub status: Option<String>,
    pub priority: u8,
    pub assignee: Option<String>,
    pub project: Option<String>,
    pub milestone: Option<String>,
    pub estimate: Option<u32>,
    pub labels: Vec<String>,
}

/// What a new project can start from: one as it stood when it was saved, by
/// name for the team. Its days are counted from its first. Kept beside the
/// views, in a field of its own
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectTemplate {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub summary: String,
    pub description: String,
    pub members: Vec<String>,
    /// how many days after its start it is to be done
    pub target: Option<i32>,
    pub milestones: Vec<PlannedMilestone>,
    pub issues: Vec<PlannedIssue>,
    /// what a newer app put here, kept as it is
    #[serde(flatten)]
    pub more: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PlannedMilestone {
    pub name: String,
    pub day: Option<i32>,
}

/// An issue of a template. Its milestone and the issue it is under are said by
/// their place in the template's lists
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PlannedIssue {
    pub title: String,
    pub description: String,
    pub priority: u8,
    pub estimate: Option<u32>,
    pub labels: Vec<String>,
    pub assignee: Option<String>,
    pub due: Option<i32>,
    pub milestone: Option<usize>,
    pub under: Option<usize>,
}

/// How often a recurring issue comes (docs/design/projects.md, Rules on a
/// timer)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "every")]
pub enum Repeat {
    /// every `weeks` weeks on a weekday (Monday 0), from `from`
    Weeks { weeks: u32, weekday: u32 },
    /// the nth (1-4, or 5 for the last) weekday of each month
    MonthWeekday { nth: u32, weekday: u32 },
    /// a day of each month (the last where shorter)
    MonthDay { day: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub title: String,
    pub repeat: Repeat,
    pub from: Date,
    pub status: Option<String>,
    pub assignee: Option<String>,
    pub labels: Vec<String>,
    pub stopped: bool,
    /// who made it, and the nonce its id is made from with their account
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub nonce: String,
}

/// Hours logged against an issue for a day (Time, costs and budgets):
/// visible to everyone who reads the team
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeEntry {
    pub id: String,
    pub person: String,
    pub issue: String,
    pub date: Date,
    pub hours: f64,
    pub note: String,
    /// who wrote it (someone may log time for another person)
    pub by: String,
}

/// A custom field's kind: Pages' property types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldKind {
    Text,
    Number,
    Select,
    MultiSelect,
    Date,
    Person,
    Checkbox,
    Url,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldOption {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
}

/// A team's custom field
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldDef {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub kind: FieldKind,
    #[serde(default)]
    pub options: Vec<FieldOption>,
    #[serde(default)]
    pub order: String,
}

/// A person's working week in a team (team settings): hours a week and
/// their days off
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Capacity {
    pub hours: f64,
    #[serde(default)]
    pub days_off: std::collections::BTreeSet<Date>,
}

/// Which extras a project has on (docs/design/projects.md, Decided)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Extras {
    pub gantt: bool,
    pub time: bool,
    pub costs: bool,
}

/// An hourly rate from a day on (the money boundary)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rate {
    #[serde(default)]
    pub id: String,
    pub person: String,
    pub from: Date,
    pub per_hour: f64,
}

/// A cost that is not hours: materials, travel, a fixed price
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cost {
    #[serde(default)]
    pub id: String,
    pub project: String,
    #[serde(default)]
    pub issue: Option<String>,
    pub date: Date,
    pub amount: f64,
    pub what: String,
    #[serde(default)]
    pub by: String,
}

/// A project's budget: planned labour (hours and money) and other costs
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    pub hours: f64,
    pub labour: f64,
    pub other: f64,
}
