//! Importers (docs/design/projects.md, Import): each reads another
//! tracker's export file on the device into one neutral shape, `Found`,
//! which the window shows with a mapping (their statuses, people, labels,
//! projects and fields to ours) before anything is written; the workspace
//! then writes the whole import in one batch. Every parser takes untrusted
//! input: bounded in bytes, issues, comments and text, and fuzzed (P16).
//! The API importers build their requests here (`api_requests`) so the
//! token's only destination is checked in the tests; the app sends them
//! with the HTTP client already in the tree and forgets the token after
use crate::csv;
use crate::date::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ISSUES: usize = 50_000;
// the issues in a page of an API importer's
const PAGE: usize = 100;
pub const MAX_COMMENTS: usize = 200;
pub const MAX_TITLE: usize = 500;
pub const MAX_TEXT: usize = 100_000;
pub const MAX_NAMES: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Csv,
    Linear,
    Github,
    Gitlab,
    Jira,
    Trello,
    Asana,
}

impl Format {
    pub fn parse(s: &str) -> Option<Format> {
        serde_json::from_value(Value::String(s.to_ascii_lowercase())).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Incoming {
    /// their key or number, kept as text and for sub-issues
    pub key: String,
    pub title: String,
    pub description: String,
    pub status: String,
    pub assignee: String,
    /// Linear's 0 none .. 4 low
    pub priority: Option<u8>,
    pub labels: Vec<String>,
    pub estimate: Option<u32>,
    pub due: Option<Date>,
    pub project: String,
    pub cycle: String,
    /// their key of the parent issue
    pub parent: String,
    pub comments: Vec<(String, String)>,
    pub custom: BTreeMap<String, String>,
    pub closed: bool,
}

/// What a file holds, for the mapping screen
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub format: Option<Format>,
    pub people: Vec<String>,
    pub statuses: Vec<String>,
    pub labels: Vec<String>,
    pub projects: Vec<String>,
    pub cycles: Vec<String>,
    pub fields: Vec<String>,
    /// a CSV's header, to map by hand
    pub columns: Vec<String>,
    pub issues: Vec<Incoming>,
    /// what was left out, and why
    pub skipped: Vec<String>,
    /// the service has more than an import holds
    pub more: bool,
}

/// Which of our fields a CSV column fills
pub const CSV_TARGETS: &[&str] = &["", "key", "title", "description", "status", "assignee", "priority", "labels", "estimate", "due", "project", "cycle", "parent", "comment"];

fn clip(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut end = n;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn txt(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn get<'a>(v: &'a Value, path: &[&str]) -> &'a Value {
    let mut at = v;
    for p in path {
        at = at.get(*p).unwrap_or(&Value::Null);
    }
    at
}

/// A list where an API gives `[..]` or `{ "nodes": [..] }`
fn list(v: &Value) -> &[Value] {
    match v {
        Value::Array(a) => a,
        Value::Object(_) => v.get("nodes").and_then(|n| n.as_array()).map_or(&[], |a| a),
        _ => &[],
    }
}

fn date(s: &str) -> Option<Date> {
    Date::parse(s.get(..10).unwrap_or(""))
}

fn priority_word(s: &str) -> Option<u8> {
    match s.trim().to_ascii_lowercase().as_str() {
        "urgent" | "highest" | "blocker" | "critical" | "p0" | "1" => Some(1),
        "high" | "major" | "p1" | "2" => Some(2),
        "medium" | "normal" | "p2" | "3" => Some(3),
        "low" | "lowest" | "minor" | "trivial" | "p3" | "p4" | "4" => Some(4),
        "no priority" | "none" | "0" | "" => Some(0),
        _ => None,
    }
}

impl Found {
    fn push(&mut self, mut i: Incoming) -> Result<(), String> {
        if self.issues.len() >= MAX_ISSUES {
            return Err(format!("an import is at most {MAX_ISSUES} issues"));
        }
        i.title = clip(i.title.trim(), MAX_TITLE);
        if i.title.is_empty() {
            self.skipped.push(format!("{}: no title", clip(&i.key, 40)));
            return Ok(());
        }
        i.description = clip(&i.description, MAX_TEXT);
        i.comments.truncate(MAX_COMMENTS);
        for c in &mut i.comments {
            c.0 = clip(&c.0, 200);
            c.1 = clip(&c.1, MAX_TEXT);
        }
        i.labels.truncate(50);
        for l in &mut i.labels {
            *l = clip(l.trim(), 100);
        }
        i.labels.retain(|l| !l.is_empty());
        i.custom = i.custom.into_iter().take(100).map(|(k, v)| (clip(&k, 100), clip(&v, 10_000))).collect();
        for (k, v) in [(&mut i.status, 100), (&mut i.assignee, 200), (&mut i.project, 100), (&mut i.cycle, 100), (&mut i.key, 100), (&mut i.parent, 100)] {
            *k = clip(k.trim(), v);
        }
        self.issues.push(i);
        Ok(())
    }

    /// The names the mapping screen lists, from the issues
    fn collect(mut self, format: Format) -> Result<Found, String> {
        let mut sets: [BTreeSet<String>; 6] = Default::default();
        for i in &self.issues {
            let add = |s: &mut BTreeSet<String>, v: &str| {
                if !v.is_empty() && s.len() < MAX_NAMES {
                    s.insert(v.to_string());
                }
            };
            add(&mut sets[0], &i.assignee);
            for (who, _) in &i.comments {
                add(&mut sets[0], who);
            }
            add(&mut sets[1], &i.status);
            for l in &i.labels {
                add(&mut sets[2], l);
            }
            add(&mut sets[3], &i.project);
            add(&mut sets[4], &i.cycle);
            for k in i.custom.keys() {
                add(&mut sets[5], k);
            }
        }
        let [p, s, l, pr, c, f] = sets;
        self.people = p.into_iter().collect();
        self.statuses = s.into_iter().collect();
        self.labels = l.into_iter().collect();
        self.projects = pr.into_iter().collect();
        self.cycles = c.into_iter().collect();
        self.fields = f.into_iter().collect();
        self.format = Some(format);
        Ok(self)
    }
}

/// A file read by its format. A CSV with no column map gives its header
/// and rows' count only, for the person to map
pub fn read(format: Format, bytes: &[u8], columns: Option<&BTreeMap<String, String>>) -> Result<Found, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("a file is at most {} MB", MAX_BYTES / 1024 / 1024));
    }
    match format {
        Format::Csv => read_csv(bytes, columns),
        Format::Jira => read_jira(bytes),
        Format::Linear if !bytes.trim_ascii_start().starts_with(b"{") && !bytes.trim_ascii_start().starts_with(b"[") => read_linear_csv(bytes),
        _ => {
            let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("not the JSON this importer reads: {e}"))?;
            match format {
                Format::Linear => read_linear(&v),
                Format::Github => read_github(&v),
                Format::Gitlab => read_gitlab(&v),
                Format::Trello => read_trello(&v),
                Format::Asana => read_asana(&v),
                _ => unreachable!("handled above"),
            }
        }
    }
}

/// Rows mapped by a header: each column to one of `CSV_TARGETS`, or a
/// custom field (`custom:<their name>`), or nothing
fn rows_by(rows: &[Vec<String>], header: &[String], map: &BTreeMap<String, String>, found: &mut Found) -> Result<(), String> {
    for r in rows {
        let mut i = Incoming::default();
        for (c, name) in header.iter().enumerate() {
            let Some(to) = map.get(name) else { continue };
            let v = r.get(c).map(|s| s.as_str()).unwrap_or("");
            match to.as_str() {
                "key" => i.key = v.into(),
                "title" => i.title = v.into(),
                "description" => i.description = v.into(),
                "status" => i.status = v.into(),
                "assignee" => i.assignee = v.into(),
                "priority" => i.priority = priority_word(v),
                "labels" => i.labels.extend(v.split([',', ';']).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())),
                "estimate" => i.estimate = v.trim().parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0).map(|x| x.round().min(10_000.0) as u32),
                "due" => i.due = date(v.trim()),
                "project" => i.project = v.into(),
                "cycle" => i.cycle = v.into(),
                "parent" => i.parent = v.into(),
                "comment" if !v.trim().is_empty() => i.comments.push((String::new(), v.into())),
                t => {
                    if let Some(f) = t.strip_prefix("custom:") {
                        if !v.is_empty() {
                            i.custom.insert(f.into(), v.into());
                        }
                    }
                }
            }
        }
        found.push(i)?;
    }
    Ok(())
}

fn read_csv(bytes: &[u8], columns: Option<&BTreeMap<String, String>>) -> Result<Found, String> {
    let rows = csv::read(bytes)?;
    let Some((header, rest)) = rows.split_first() else {
        return Err("the file is empty".into());
    };
    let mut found = Found { columns: header.clone(), ..Found::default() };
    if let Some(map) = columns {
        rows_by(rest, header, map, &mut found)?;
    } else if rest.len() > MAX_ISSUES {
        return Err(format!("an import is at most {MAX_ISSUES} issues"));
    }
    found.collect(Format::Csv)
}

/// A guessed column map from a header's words, for the screen to start from
pub fn guess_columns(header: &[String]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for h in header {
        let w = h.trim().to_ascii_lowercase();
        let to = match w.as_str() {
            "id" | "key" | "issue key" | "number" | "identifier" => "key",
            "title" | "summary" | "name" | "subject" => "title",
            "description" | "body" | "notes" | "details" => "description",
            "status" | "state" | "column" | "list" => "status",
            "assignee" | "owner" | "assigned to" => "assignee",
            "priority" => "priority",
            "labels" | "label" | "tags" => "labels",
            "estimate" | "points" | "story points" => "estimate",
            "due" | "due date" | "due on" => "due",
            "project" | "epic" => "project",
            "cycle" | "sprint" | "iteration" => "cycle",
            "parent" | "parent issue" => "parent",
            "comment" | "comments" => "comment",
            _ => "",
        };
        if !to.is_empty() && !out.values().any(|v| v == to) {
            out.insert(h.clone(), to.to_string());
        }
    }
    out
}

fn read_linear_csv(bytes: &[u8]) -> Result<Found, String> {
    let rows = csv::read(bytes)?;
    let Some((header, rest)) = rows.split_first() else {
        return Err("the file is empty".into());
    };
    let mut map = guess_columns(header);
    for (h, to) in [("Cycle Name", "cycle"), ("Parent issue", "parent"), ("Due Date", "due"), ("Project", "project")] {
        if header.iter().any(|x| x == h) {
            map.retain(|_, v| v != to);
            map.insert(h.into(), to.into());
        }
    }
    let mut found = Found { columns: header.clone(), ..Found::default() };
    rows_by(rest, header, &map, &mut found)?;
    found.collect(Format::Linear)
}

fn read_linear(v: &Value) -> Result<Found, String> {
    let issues = if v.is_array() {
        v
    } else if v.get("issues").is_some() {
        &v["issues"]
    } else {
        get(v, &["data", "issues"])
    };
    let mut found = Found::default();
    for x in list(issues) {
        let i = Incoming {
            key: txt(&x["identifier"]),
            title: txt(&x["title"]),
            description: txt(&x["description"]),
            status: txt(get(x, &["state", "name"])),
            assignee: txt(get(x, &["assignee", "name"])),
            priority: x["priority"].as_u64().map(|p| p.min(4) as u8),
            labels: list(&x["labels"]).iter().map(|l| txt(&l["name"])).collect(),
            estimate: x["estimate"].as_f64().filter(|e| e.is_finite() && *e >= 0.0).map(|e| e.round().min(10_000.0) as u32),
            due: date(&txt(&x["dueDate"])),
            project: txt(get(x, &["project", "name"])),
            cycle: x.get("cycle").and_then(|c| c.get("number")).map(|n| format!("Cycle {}", txt(n))).unwrap_or_default(),
            parent: txt(get(x, &["parent", "identifier"])),
            comments: list(&x["comments"]).iter().map(|c| (txt(get(c, &["user", "name"])), txt(&c["body"]))).collect(),
            closed: false,
            custom: BTreeMap::new(),
        };
        found.push(i)?;
    }
    found.collect(Format::Linear)
}

fn read_github(v: &Value) -> Result<Found, String> {
    let mut found = Found::default();
    add_github(&mut found, v)?;
    found.collect(Format::Github)
}

fn add_github(found: &mut Found, v: &Value) -> Result<(), String> {
    for x in list(v) {
        let mut desc = txt(&x["body"]);
        if x.get("pull_request").is_some_and(|p| !p.is_null()) {
            desc = format!("Pull request: {}\n\n{desc}", txt(get(x, &["pull_request", "html_url"])));
        }
        let assignee = txt(get(x, &["assignee", "login"]));
        let i = Incoming {
            key: format!("#{}", txt(&x["number"])),
            title: txt(&x["title"]),
            description: desc,
            status: txt(&x["state"]),
            closed: txt(&x["state"]) == "closed",
            assignee,
            labels: list(&x["labels"]).iter().map(|l| if l.is_string() { txt(l) } else { txt(&l["name"]) }).collect(),
            project: txt(get(x, &["milestone", "title"])),
            due: date(&txt(get(x, &["milestone", "due_on"]))),
            comments: list(&x["comments_list"]).iter().map(|c| (txt(get(c, &["user", "login"])), txt(&c["body"]))).collect(),
            ..Incoming::default()
        };
        found.push(i)?;
    }
    Ok(())
}

fn read_gitlab(v: &Value) -> Result<Found, String> {
    let mut found = Found::default();
    add_gitlab(&mut found, v)?;
    found.collect(Format::Gitlab)
}

fn add_gitlab(found: &mut Found, v: &Value) -> Result<(), String> {
    for x in list(v) {
        let i = Incoming {
            key: format!("#{}", txt(&x["iid"])),
            title: txt(&x["title"]),
            description: txt(&x["description"]),
            status: txt(&x["state"]),
            closed: txt(&x["state"]) == "closed",
            assignee: txt(get(x, &["assignee", "username"])),
            labels: list(&x["labels"]).iter().map(|l| if l.is_string() { txt(l) } else { txt(&l["name"]) }).collect(),
            project: txt(get(x, &["milestone", "title"])),
            due: date(&txt(&x["due_date"])),
            estimate: x["weight"].as_u64().map(|w| w.min(10_000) as u32),
            comments: list(&x["notes"]).iter().filter(|n| n["system"] != Value::Bool(true)).map(|c| (txt(get(c, &["author", "username"])), txt(&c["body"]))).collect(),
            ..Incoming::default()
        };
        found.push(i)?;
    }
    Ok(())
}

/// Jira's CSV: repeated `Labels`, `Sprint` and `Comment` columns, issue
/// types as labels, epics as projects, story points as estimates
fn read_jira(bytes: &[u8]) -> Result<Found, String> {
    let rows = csv::read(bytes)?;
    let Some((header, rest)) = rows.split_first() else {
        return Err("the file is empty".into());
    };
    let col = |names: &[&str]| -> Vec<usize> { header.iter().enumerate().filter(|(_, h)| names.iter().any(|n| h.trim().eq_ignore_ascii_case(n))).map(|(i, _)| i).collect() };
    let (key, summary, kind, status, prio, who, desc, labels, sprint, points, epic, parent, due, comment, epic_name) = (
        col(&["Issue key"]), col(&["Summary"]), col(&["Issue Type"]), col(&["Status"]), col(&["Priority"]), col(&["Assignee"]),
        col(&["Description"]), col(&["Labels"]), col(&["Sprint"]), col(&["Custom field (Story Points)", "Story Points", "Custom field (Story point estimate)"]),
        col(&["Custom field (Epic Link)", "Epic Link"]), col(&["Parent", "Parent id", "Parent summary"]), col(&["Due Date", "Due date"]), col(&["Comment"]),
        col(&["Custom field (Epic Name)", "Epic Name"]),
    );
    let one = |r: &Vec<String>, c: &[usize]| c.iter().filter_map(|&i| r.get(i)).find(|s| !s.trim().is_empty()).cloned().unwrap_or_default();
    let all = |r: &Vec<String>, c: &[usize]| c.iter().filter_map(|&i| r.get(i)).filter(|s| !s.trim().is_empty()).cloned().collect::<Vec<_>>();
    // epics become projects, named by their summary
    let mut epics: BTreeMap<String, String> = BTreeMap::new();
    for r in rest {
        if one(r, &kind).eq_ignore_ascii_case("epic") {
            let name = Some(one(r, &epic_name)).filter(|s| !s.is_empty()).unwrap_or_else(|| one(r, &summary));
            epics.insert(one(r, &key), name);
        }
    }
    let mut found = Found { columns: header.clone(), ..Found::default() };
    for r in rest {
        let t = one(r, &kind);
        if t.eq_ignore_ascii_case("epic") {
            continue;
        }
        let link = Some(one(r, &epic)).filter(|s| !s.is_empty()).unwrap_or_else(|| one(r, &parent));
        let (project, parent_key) = match epics.get(&link) {
            Some(name) => (name.clone(), String::new()),
            None => (String::new(), link),
        };
        let mut labels = all(r, &labels);
        if !t.is_empty() {
            labels.push(t);
        }
        let i = Incoming {
            key: one(r, &key),
            title: one(r, &summary),
            description: one(r, &desc),
            status: one(r, &status),
            assignee: one(r, &who),
            priority: priority_word(&one(r, &prio)),
            labels,
            estimate: one(r, &points).trim().parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0).map(|x| x.round().min(10_000.0) as u32),
            due: one(r, &due).split_whitespace().next().and_then(date),
            project,
            cycle: all(r, &sprint).pop().unwrap_or_default(),
            parent: parent_key,
            // "date;author;text"
            comments: all(r, &comment).into_iter().map(|c| {
                let mut p = c.splitn(3, ';');
                match (p.next(), p.next(), p.next()) {
                    (Some(_), Some(a), Some(t)) => (a.to_string(), t.to_string()),
                    _ => (String::new(), c.clone()),
                }
            }).collect(),
            ..Incoming::default()
        };
        found.push(i)?;
    }
    found.collect(Format::Jira)
}

/// Trello's board JSON: lists become statuses, cards issues, checklist
/// items sub-issues, members and labels mapped
fn read_trello(v: &Value) -> Result<Found, String> {
    let name_of = |arr: &Value, id: &str, field: &str| list(arr).iter().find(|x| txt(&x["id"]) == id).map(|x| txt(&x[field])).unwrap_or_default();
    let mut found = Found::default();
    for c in list(&v["cards"]) {
        let id = txt(&c["id"]);
        let comments = list(&v["actions"])
            .iter()
            .filter(|a| txt(&a["type"]) == "commentCard" && txt(get(a, &["data", "card", "id"])) == id)
            .map(|a| (txt(get(a, &["memberCreator", "fullName"])), txt(get(a, &["data", "text"]))))
            .collect();
        let labels = list(&c["idLabels"]).iter().map(|l| {
            let n = name_of(&v["labels"], &txt(l), "name");
            if n.is_empty() { name_of(&v["labels"], &txt(l), "color") } else { n }
        }).collect();
        let first = list(&c["idMembers"]).first().map(|m| name_of(&v["members"], &txt(m), "fullName")).unwrap_or_default();
        found.push(Incoming {
            key: id.clone(),
            title: txt(&c["name"]),
            description: txt(&c["desc"]),
            status: name_of(&v["lists"], &txt(&c["idList"]), "name"),
            assignee: first,
            labels,
            due: date(&txt(&c["due"])),
            closed: c["closed"] == Value::Bool(true),
            comments,
            ..Incoming::default()
        })?;
        for cl in list(&v["checklists"]).iter().filter(|cl| txt(&cl["idCard"]) == id) {
            for (n, item) in list(&cl["checkItems"]).iter().enumerate() {
                let done = txt(&item["state"]) == "complete";
                found.push(Incoming { key: format!("{id}/{}/{n}", txt(&cl["id"])), title: txt(&item["name"]), parent: id.clone(), closed: done, status: if done { "Done".into() } else { String::new() }, ..Incoming::default() })?;
            }
        }
    }
    found.collect(Format::Trello)
}

/// Asana's JSON export: sections become statuses, tags labels, subtasks
/// sub-issues
fn read_asana(v: &Value) -> Result<Found, String> {
    let mut found = Found::default();
    let tasks = if v.is_array() { v } else { &v["data"] };
    for t in list(tasks) {
        let m = list(&t["memberships"]).first().cloned().unwrap_or(Value::Null);
        let custom = list(&t["custom_fields"]).iter().filter_map(|f| {
            let val = txt(&f["display_value"]);
            (!val.is_empty()).then(|| (txt(&f["name"]), val))
        }).collect();
        let done = t["completed"] == Value::Bool(true);
        found.push(Incoming {
            key: txt(&t["gid"]),
            title: txt(&t["name"]),
            description: txt(&t["notes"]),
            status: txt(get(&m, &["section", "name"])),
            project: txt(get(&m, &["project", "name"])),
            assignee: txt(get(t, &["assignee", "name"])),
            labels: list(&t["tags"]).iter().map(|x| txt(&x["name"])).collect(),
            due: date(&txt(&t["due_on"])),
            parent: txt(get(t, &["parent", "gid"])),
            closed: done,
            custom,
            ..Incoming::default()
        })?;
    }
    found.collect(Format::Asana)
}

/// One request an API importer sends: the app sends it as it is, with the
/// token only in the header named here, and only to `host`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    pub host: String,
    pub url: String,
    pub header: (String, String),
}

/// The pages an API importer asks for: GitHub's or GitLab's REST issues of
/// one repository or project, `page` from 1. Anything else is refused
pub fn api_request(format: Format, repo: &str, token: &str, page: u32) -> Result<Request, String> {
    let ok = !repo.is_empty() && repo.len() < 200 && repo.split('/').count() >= 2 && repo.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b)) && !repo.contains("..");
    if !ok {
        return Err("name the repository as owner/name".into());
    }
    if token.is_empty() || token.len() > 500 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("paste the token the service gave".into());
    }
    let page = page.max(1);
    match format {
        Format::Github => Ok(Request {
            host: "api.github.com".into(),
            url: format!("https://api.github.com/repos/{repo}/issues?state=all&per_page=100&page={page}"),
            header: ("Authorization".into(), format!("Bearer {token}")),
        }),
        Format::Gitlab => Ok(Request {
            host: "gitlab.com".into(),
            url: format!("https://gitlab.com/api/v4/projects/{}/issues?per_page=100&page={page}", repo.replace('/', "%2F")),
            header: ("PRIVATE-TOKEN".into(), token.to_string()),
        }),
        _ => Err("this importer reads its export file".into()),
    }
}

/// Every page an API importer has, as one import: each read as it comes, so
/// that only one page at a time is held to a file's size. What is past the
/// most an import holds is told (`more`)
pub fn read_pages(format: Format, mut page: impl FnMut(u32) -> Result<Vec<Value>, String>) -> Result<Found, String> {
    let mut found = Found::default();
    let mut had = BTreeSet::new();
    for n in 1.. {
        let mut list = page(n)?;
        let last = list.len() < PAGE;
        // an issue made meanwhile moves the others on: one may come twice
        list.retain(|x| had.insert(txt(&x[if format == Format::Gitlab { "iid" } else { "number" }])));
        let room = MAX_ISSUES - found.issues.len();
        found.more = list.len() > room;
        list.truncate(room);
        let list = Value::Array(list);
        match format {
            Format::Github => add_github(&mut found, &list)?,
            Format::Gitlab => add_gitlab(&mut found, &list)?,
            _ => return Err("this importer reads its export file".into()),
        }
        if last || found.more {
            break;
        }
    }
    found.collect(format)
}

/// Where an import's issues go: their names mapped to ours
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Mapping {
    /// their status to our status id ("" for the team's first unstarted)
    pub statuses: BTreeMap<String, String>,
    /// their person to an account ("" keeps the name as text)
    pub people: BTreeMap<String, String>,
    /// their label to a label id, or "new" to make it
    pub labels: BTreeMap<String, String>,
    /// their project to a project id, or "new" to make it
    pub projects: BTreeMap<String, String>,
    /// their cycle to a cycle id ("" for none)
    pub cycles: BTreeMap<String, String>,
    /// their field to a custom field id ("" keeps it in the description)
    pub fields: BTreeMap<String, String>,
    /// a CSV's columns
    pub columns: BTreeMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // `n` issues of a repository, a page of them at a time, as GitHub's API
    // gives them: with much an import does not read
    fn pages(n: usize, more: Value) -> impl FnMut(u32) -> Result<Vec<Value>, String> {
        move |page| {
            let from = (page as usize - 1) * 100;
            Ok((from..n.min(from + 100)).map(|i| { let mut x = json!({ "number": n - i, "title": format!("Issue {}", n - i), "state": "open", "body": "It drips", "labels": [{ "name": "Bug", "url": "u" }], "comments": 2 }); for (k, v) in more.as_object().unwrap() { x[k] = v.clone(); } x }).collect())
        }
    }

    #[test]
    fn pages_are_read_one_after_the_other() {
        let f = read_pages(Format::Github, pages(7_250, json!({}))).unwrap();
        assert_eq!(f.issues.len(), 7_250);
        assert_eq!((f.issues[7_249].title.as_str(), f.issues[7_249].labels[0].as_str()), ("Issue 1", "Bug"));
        assert!(!f.more);
        assert_eq!(read_pages(Format::Github, pages(200, json!({}))).unwrap().issues.len(), 200, "a last page that is full");
    }

    #[test]
    fn each_page_is_read_as_it_comes() {
        let f = read_pages(Format::Github, pages(900, json!({ "reactions": "r".repeat(50_000) }))).unwrap();
        assert_eq!(f.issues.len(), 900);
    }

    #[test]
    fn an_import_says_when_there_is_more() {
        let f = read_pages(Format::Github, pages(MAX_ISSUES, json!({}))).unwrap();
        assert_eq!((f.issues.len(), f.more), (MAX_ISSUES, false));
        let f = read_pages(Format::Github, pages(MAX_ISSUES + 1, json!({}))).unwrap();
        assert_eq!((f.issues.len(), f.more), (MAX_ISSUES, true));
    }

    #[test]
    fn an_issue_that_comes_on_two_pages_is_one() {
        let mut had = pages(250, json!({}));
        let f = read_pages(Format::Github, |n| { let mut l = had(n)?; if n == 2 { l[0] = json!({ "number": 151, "title": "Issue 151", "state": "open" }); } Ok(l) }).unwrap();
        assert_eq!(f.issues.iter().filter(|i| i.key == "#151").count(), 1);
        assert_eq!(f.issues.len(), 249);
    }

    #[test]
    fn each_format_reads_its_file() {
        let linear = br#"{"issues":[{"identifier":"ENG-1","title":"Fix the gate","state":{"name":"In Progress"},"assignee":{"name":"Ann"},"priority":2,"labels":{"nodes":[{"name":"Bug"}]},"estimate":3,"dueDate":"2026-02-01","project":{"name":"Gate"},"cycle":{"number":4},"comments":{"nodes":[{"body":"on it","user":{"name":"Bob"}}]}},{"identifier":"ENG-2","title":"Sub","parent":{"identifier":"ENG-1"}}]}"#;
        let f = read(Format::Linear, linear, None).unwrap();
        assert_eq!(f.issues.len(), 2);
        assert_eq!(f.issues[0].labels, vec!["Bug"]);
        assert_eq!(f.issues[0].cycle, "Cycle 4");
        assert_eq!(f.issues[1].parent, "ENG-1");
        assert_eq!(f.people, vec!["Ann", "Bob"]);
        let lcsv = "ID,Title,Description,Status,Priority,Assignee,Labels,Cycle Name,Due Date,Parent issue,Project\r\nENG-3,Pack,,Todo,High,Ann,\"Bug, Feature\",Cycle 2,2026-03-01,ENG-1,Move\r\n";
        let f = read(Format::Linear, lcsv.as_bytes(), None).unwrap();
        assert_eq!((f.issues[0].priority, f.issues[0].labels.len(), f.issues[0].parent.as_str()), (Some(2), 2, "ENG-1"));
        let gh = br#"[{"number":7,"title":"Crash","body":"x","state":"closed","labels":[{"name":"bug"}],"assignee":{"login":"ann"},"milestone":{"title":"v1"}},{"number":8,"title":"PR","pull_request":{"html_url":"https://x/pr/8"},"state":"open","labels":[]}]"#;
        let f = read(Format::Github, gh, None).unwrap();
        assert!(f.issues[0].closed && f.issues[0].project == "v1");
        assert!(f.issues[1].description.starts_with("Pull request: https://x/pr/8"));
        let gl = br#"[{"iid":3,"title":"Slow","state":"opened","labels":["perf"],"assignee":{"username":"bo"},"due_date":"2026-04-02","weight":5}]"#;
        let f = read(Format::Gitlab, gl, None).unwrap();
        assert_eq!((f.issues[0].estimate, f.issues[0].due.map(|d| d.to_string())), (Some(5), Some("2026-04-02".into())));
        let jira = "Summary,Issue key,Issue Type,Status,Priority,Labels,Labels,Sprint,Custom field (Story Points),Custom field (Epic Link),Comment\r\nMove,HM-1,Epic,To Do,,,,,,,\r\nBook van,HM-2,Story,Done,Highest,home,urgent,Sprint 1,3,HM-1,\"01/Jan/26;ann;Booked\"\r\n";
        let f = read(Format::Jira, jira.as_bytes(), None).unwrap();
        assert_eq!(f.issues.len(), 1);
        let i = &f.issues[0];
        assert_eq!((i.project.as_str(), i.priority, i.estimate, i.cycle.as_str()), ("Move", Some(1), Some(3), "Sprint 1"));
        assert_eq!(i.labels, vec!["home", "urgent", "Story"]);
        assert_eq!(i.comments, vec![("ann".to_string(), "Booked".to_string())]);
        let trello = br#"{"lists":[{"id":"l1","name":"Doing"}],"labels":[{"id":"b","name":"","color":"red"}],"members":[{"id":"m","fullName":"Ann Li"}],"cards":[{"id":"c1","name":"Paint","idList":"l1","idLabels":["b"],"idMembers":["m"]}],"checklists":[{"id":"k","idCard":"c1","checkItems":[{"name":"Buy paint","state":"complete"}]}],"actions":[{"type":"commentCard","data":{"card":{"id":"c1"},"text":"blue?"},"memberCreator":{"fullName":"Sam"}}]}"#;
        let f = read(Format::Trello, trello, None).unwrap();
        assert_eq!((f.issues[0].status.as_str(), f.issues[0].labels[0].as_str(), f.issues[0].assignee.as_str()), ("Doing", "red", "Ann Li"));
        assert_eq!((f.issues[1].parent.as_str(), f.issues[1].closed), ("c1", true));
        assert_eq!(f.issues[0].comments[0].1, "blue?");
        let asana = br#"{"data":[{"gid":"1","name":"Plan","completed":false,"memberships":[{"section":{"name":"Next"},"project":{"name":"Club"}}],"tags":[{"name":"x"}],"custom_fields":[{"name":"Cost","display_value":"12"}]}]}"#;
        let f = read(Format::Asana, asana, None).unwrap();
        assert_eq!((f.issues[0].status.as_str(), f.issues[0].custom["Cost"].as_str()), ("Next", "12"));
        assert_eq!(f.fields, vec!["Cost"]);
        // a CSV first shows its columns, then reads with a map
        let csv = b"Name,State,Tags\nA,Open,\"x;y\"\n,Open,\n";
        let f = read(Format::Csv, csv, None).unwrap();
        assert_eq!(f.columns, vec!["Name", "State", "Tags"]);
        assert!(f.issues.is_empty());
        let map = guess_columns(&f.columns);
        let f = read(Format::Csv, csv, Some(&map)).unwrap();
        assert_eq!((f.issues.len(), f.issues[0].labels.len(), f.skipped.len()), (1, 2, 1));
    }

    #[test]
    fn tokens_go_only_to_their_service() {
        let r = api_request(Format::Github, "octo/repo", "ghp_secret", 2).unwrap();
        assert_eq!(r.host, "api.github.com");
        assert!(r.url.starts_with("https://api.github.com/") && !r.url.contains("ghp_secret"));
        assert_eq!(r.header.1, "Bearer ghp_secret");
        let r = api_request(Format::Gitlab, "group/sub/proj", "glpat", 1).unwrap();
        assert!(r.url.starts_with("https://gitlab.com/api/v4/projects/group%2Fsub%2Fproj/"));
        assert!(api_request(Format::Github, "evil.com/../x", "t", 1).is_err());
        assert!(api_request(Format::Github, "a/b?x=@evil.com", "t", 1).is_err());
        assert!(api_request(Format::Github, "a/b", "t\nX-Evil: 1", 1).is_err());
        assert!(api_request(Format::Trello, "a/b", "t", 1).is_err());
    }
}
