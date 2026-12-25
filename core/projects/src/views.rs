//! Lists and boards (docs/design/projects.md, Screens): issues grouped,
//! ordered, with sub-issues folded under their parent; board columns with
//! swimlanes and work-in-progress limits, shown when crossed and never
//! enforced
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// What a list is grouped by; `Field` is a custom select field, by its id
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Group {
    #[default]
    None,
    Status,
    Assignee,
    Priority,
    Label,
    Project,
    Milestone,
    Cycle,
    Field(String),
}

impl Group {
    pub fn parse(s: &str) -> Group {
        if let Some(id) = s.strip_prefix("field:") {
            return Group::Field(id.into());
        }
        match s.to_ascii_lowercase().as_str() {
            "status" => Group::Status,
            "assignee" => Group::Assignee,
            "priority" => Group::Priority,
            "label" => Group::Label,
            "project" => Group::Project,
            "milestone" => Group::Milestone,
            "cycle" => Group::Cycle,
            _ => Group::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    #[default]
    Manual,
    Priority,
    Updated,
    Created,
    Due,
    Number,
    Title,
}

impl Order {
    pub fn parse(s: &str) -> Order {
        serde_json::from_value(serde_json::Value::String(s.to_ascii_lowercase())).unwrap_or_default()
    }
}

/// What grouping needs to name groups and put them in order
pub struct Names<'a> {
    pub statuses: &'a [Status],
    pub labels: &'a [Label],
    pub projects: &'a [Project],
    pub milestones: &'a [Milestone],
    pub cycles: &'a [Cycle],
    pub people: &'a [crate::store::Person],
    pub fields: &'a [FieldDef],
    pub cycle_of: &'a dyn Fn(&Issue) -> Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bucket {
    pub key: String,
    pub name: String,
    /// rows: an issue and how deep it sits under a parent in this group
    pub rows: Vec<(String, u32)>,
    pub count: usize,
    pub wip: Option<u32>,
    pub over: bool,
}

// the groups an issue falls in, as (sort rank, key, name)
fn keys_of(g: &Group, i: &Issue, n: &Names) -> Vec<(i64, String, String)> {
    match g {
        Group::None => vec![(0, String::new(), String::new())],
        Group::Status => {
            let at = n.statuses.iter().position(|s| s.id == i.status).map_or(i64::MAX, |p| p as i64);
            let name = n.statuses.get(at as usize).map(|s| s.name.clone()).unwrap_or_default();
            vec![(at, i.status.clone(), name)]
        }
        Group::Assignee => match &i.assignee {
            None => vec![(i64::MAX, String::new(), "No assignee".into())],
            Some(a) => {
                let name = n.people.iter().find(|p| &p.account == a).map(|p| p.name.clone()).unwrap_or_else(|| a.clone());
                vec![(0, a.clone(), name)]
            }
        },
        Group::Priority => {
            // urgent first, none last
            let rank = if i.priority.0 == 0 { 9 } else { i.priority.0 as i64 };
            vec![(rank, i.priority.0.to_string(), i.priority.name().to_string())]
        }
        Group::Label => {
            if i.labels.is_empty() {
                return vec![(i64::MAX, String::new(), "No label".into())];
            }
            i.labels
                .iter()
                .filter_map(|l| n.labels.iter().position(|x| &x.id == l).map(|p| (p as i64, l.clone(), n.labels[p].name.clone())))
                .collect()
        }
        Group::Project => match i.project.as_ref().and_then(|p| n.projects.iter().position(|x| &x.id == p)) {
            None => vec![(i64::MAX, String::new(), "No project".into())],
            Some(p) => vec![(p as i64, n.projects[p].id.clone(), n.projects[p].name.clone())],
        },
        Group::Milestone => match i.milestone.as_ref().and_then(|m| n.milestones.iter().position(|x| &x.id == m)) {
            None => vec![(i64::MAX, String::new(), "No milestone".into())],
            Some(p) => vec![(p as i64, n.milestones[p].id.clone(), n.milestones[p].name.clone())],
        },
        Group::Cycle => match (n.cycle_of)(i).and_then(|c| n.cycles.iter().position(|x| x.id == c)) {
            None => vec![(i64::MAX, String::new(), "No cycle".into())],
            Some(p) => vec![(p as i64, n.cycles[p].id.clone(), format!("Cycle {}", n.cycles[p].number))],
        },
        Group::Field(id) => {
            let options = n.fields.iter().find(|f| &f.id == id).map(|f| f.options.as_slice()).unwrap_or_default();
            match i.custom.get(id).and_then(|v| v.as_str()).and_then(|v| options.iter().position(|o| o.id == v)) {
                None => vec![(i64::MAX, String::new(), "None".into())],
                Some(p) => vec![(p as i64, options[p].id.clone(), options[p].name.clone())],
            }
        }
    }
}

pub fn sort(issues: &mut [&Issue], order: Order) {
    issues.sort_by(|a, b| {
        let by = match order {
            Order::Manual => a.order.cmp(&b.order),
            Order::Priority => b.priority.weight().cmp(&a.priority.weight()).then(a.order.cmp(&b.order)),
            Order::Updated => b.updated.cmp(&a.updated),
            Order::Created => b.created.cmp(&a.created),
            Order::Due => a.due.is_none().cmp(&b.due.is_none()).then(a.due.cmp(&b.due)),
            Order::Number => b.number.cmp(&a.number),
            Order::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
        };
        by.then(a.id.cmp(&b.id))
    });
}

/// Issues (already filtered) into groups; all of a status grouping's
/// statuses and a field's options are shown even when empty, for a board's
/// columns
pub fn group(issues: &[&Issue], g: &Group, order: Order, n: &Names, fold: bool) -> Vec<Bucket> {
    let mut sorted: Vec<&Issue> = issues.to_vec();
    sort(&mut sorted, order);
    let mut groups: BTreeMap<(i64, String), (String, Vec<&Issue>)> = BTreeMap::new();
    if *g == Group::Status {
        for (p, s) in n.statuses.iter().enumerate() {
            groups.insert((p as i64, s.id.clone()), (s.name.clone(), vec![]));
        }
    }
    if let Some(f) = n.fields.iter().find(|f| *g == Group::Field(f.id.clone())) {
        for (p, o) in f.options.iter().enumerate() {
            groups.insert((p as i64, o.id.clone()), (o.name.clone(), vec![]));
        }
    }
    for i in sorted {
        for (rank, key, name) in keys_of(g, i, n) {
            groups.entry((rank, key)).or_insert_with(|| (name, vec![])).1.push(i);
        }
    }
    groups
        .into_iter()
        .map(|((_, key), (name, list))| {
            let wip = if *g == Group::Status { n.statuses.iter().find(|s| s.id == key).and_then(|s| s.wip) } else { None };
            let count = list.len();
            Bucket { rows: if fold { folded(&list) } else { list.iter().map(|i| (i.id.clone(), 0)).collect() }, count, over: wip.is_some_and(|w| count as u32 > w), wip, name, key }
        })
        .collect()
}

/// Sub-issues right under their parent where both are in the list, in the
/// list's order; the rest in order
pub fn folded(list: &[&Issue]) -> Vec<(String, u32)> {
    let here: HashSet<&str> = list.iter().map(|i| i.id.as_str()).collect();
    let mut kids: HashMap<&str, Vec<&Issue>> = HashMap::new();
    let mut tops = Vec::new();
    for i in list {
        match i.parent.as_deref().filter(|p| here.contains(p)) {
            Some(p) => kids.entry(p).or_default().push(i),
            None => tops.push(*i),
        }
    }
    let mut out = Vec::with_capacity(list.len());
    let mut seen = HashSet::new();
    fn walk<'a>(i: &'a Issue, d: u32, kids: &HashMap<&str, Vec<&'a Issue>>, out: &mut Vec<(String, u32)>, seen: &mut HashSet<&'a str>) {
        if !seen.insert(i.id.as_str()) {
            return;
        }
        out.push((i.id.clone(), d));
        for k in kids.get(i.id.as_str()).into_iter().flatten() {
            walk(k, d + 1, kids, out, seen);
        }
    }
    for t in tops {
        walk(t, 0, &kids, &mut out, &mut seen);
    }
    // anything left (only in a loop, which the tree never holds)
    for i in list {
        if !seen.contains(i.id.as_str()) {
            out.push((i.id.clone(), 0));
        }
    }
    out
}

/// A board: columns by `columns`, each split into swimlanes by `lanes`
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Board {
    pub columns: Vec<Bucket>,
    pub lanes: Vec<(String, String, Vec<Vec<String>>)>,
}

pub fn board(issues: &[&Issue], columns: &Group, lanes: &Group, order: Order, n: &Names) -> Board {
    let cols = group(issues, columns, order, n, false);
    if *lanes == Group::None {
        return Board { lanes: vec![(String::new(), String::new(), cols.iter().map(|c| c.rows.iter().map(|r| r.0.clone()).collect()).collect())], columns: cols };
    }
    let by_id: HashMap<&str, &Issue> = issues.iter().map(|i| (i.id.as_str(), *i)).collect();
    let lane_groups = group(issues, lanes, order, n, false);
    let out = lane_groups
        .iter()
        .map(|l| {
            let in_lane: HashSet<&str> = l.rows.iter().map(|r| r.0.as_str()).collect();
            let cells = cols.iter().map(|c| c.rows.iter().filter(|r| in_lane.contains(r.0.as_str()) && by_id.contains_key(r.0.as_str())).map(|r| r.0.clone()).collect()).collect();
            (l.key.clone(), l.name.clone(), cells)
        })
        .collect();
    Board { columns: cols, lanes: out }
}
