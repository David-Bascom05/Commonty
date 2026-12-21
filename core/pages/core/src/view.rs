// A database view computed on the device: filters, sorts and grouping over
// the rows' values, on top of the manual order (docs/design/pages.md,
// Databases). Boards group by a property; tables and lists do not.

use crate::formula::{text_of, Value};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;

pub type RowId = String;
pub type Values = BTreeMap<String, Value>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Filter {
    Is { prop: String, value: Value },
    IsNot { prop: String, value: Value },
    Contains { prop: String, text: String },
    Above { prop: String, value: Value },
    Below { prop: String, value: Value },
    Empty { prop: String },
    NotEmpty { prop: String },
    All { of: Vec<Filter> },
    Any { of: Vec<Filter> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sort {
    pub prop: String,
    pub descending: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub filter: Option<Filter>,
    pub sorts: Vec<Sort>,
    pub group_by: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub key: Value,
    pub rows: Vec<RowId>,
}

fn is_empty(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Empty) => true,
        Some(Value::Text(t)) => t.is_empty(),
        Some(Value::List(l)) => l.is_empty(),
        _ => false,
    }
}

// Empty sorts last whichever way; values of different kinds by kind
pub fn order(a: Option<&Value>, b: Option<&Value>) -> Ordering {
    match (is_empty(a), is_empty(b)) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    let (a, b) = (a.unwrap(), b.unwrap());
    let rank = |v: &Value| match v {
        Value::Bool(_) => 0,
        Value::Num(_) => 1,
        Value::Date(_) => 2,
        Value::Text(_) => 3,
        Value::List(_) => 4,
        Value::Empty => 5,
    };
    match (a, b) {
        (Value::Num(x), Value::Num(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::Date(x), Value::Date(y)) => x.cmp(y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Text(x), Value::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()).then_with(|| x.cmp(y)),
        (Value::List(_), Value::List(_)) => text_of(a).cmp(&text_of(b)),
        _ => rank(a).cmp(&rank(b)),
    }
}

pub fn matches(f: &Filter, v: &Values) -> bool {
    match f {
        Filter::Is { prop, value } => v.get(prop).is_some_and(|x| x == value || list_has(x, value)),
        Filter::IsNot { prop, value } => !v.get(prop).is_some_and(|x| x == value || list_has(x, value)),
        Filter::Contains { prop, text } => {
            v.get(prop).is_some_and(|x| text_of(x).to_lowercase().contains(&text.to_lowercase()))
        }
        Filter::Above { prop, value } => !is_empty(v.get(prop)) && order(v.get(prop), Some(value)) == Ordering::Greater,
        Filter::Below { prop, value } => !is_empty(v.get(prop)) && order(v.get(prop), Some(value)) == Ordering::Less,
        Filter::Empty { prop } => is_empty(v.get(prop)),
        Filter::NotEmpty { prop } => !is_empty(v.get(prop)),
        Filter::All { of } => of.iter().all(|g| matches(g, v)),
        Filter::Any { of } => of.iter().any(|g| matches(g, v)),
    }
}

fn list_has(x: &Value, v: &Value) -> bool {
    matches!(x, Value::List(l) if l.contains(v))
}

// `manual` is the database's manual order; rows not in it come after, by ID
pub fn compute(rows: &BTreeMap<RowId, Values>, manual: &[RowId], view: &View) -> Vec<Group> {
    let mut pos: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, r) in manual.iter().enumerate() {
        pos.entry(r.as_str()).or_insert(i);
    }
    let mut ids: Vec<&RowId> = rows
        .iter()
        .filter(|(_, v)| view.filter.as_ref().map_or(true, |f| matches(f, v)))
        .map(|(id, _)| id)
        .collect();
    ids.sort_by(|a, b| {
        for s in &view.sorts {
            let o = order(rows[*a].get(&s.prop), rows[*b].get(&s.prop));
            let o = if s.descending && o != Ordering::Equal && !is_empty(rows[*a].get(&s.prop)) && !is_empty(rows[*b].get(&s.prop)) {
                o.reverse()
            } else {
                o
            };
            if o != Ordering::Equal {
                return o;
            }
        }
        let pa = pos.get(a.as_str()).copied().unwrap_or(usize::MAX);
        let pb = pos.get(b.as_str()).copied().unwrap_or(usize::MAX);
        pa.cmp(&pb).then_with(|| a.cmp(b))
    });
    let Some(g) = &view.group_by else {
        return vec![Group { key: Value::Empty, rows: ids.into_iter().cloned().collect() }];
    };
    let mut groups: Vec<Group> = vec![];
    for id in ids {
        let keys = match rows[id].get(g) {
            Some(Value::List(l)) if !l.is_empty() => l.clone(),
            Some(v) if !is_empty(Some(v)) => vec![v.clone()],
            _ => vec![Value::Empty],
        };
        for k in keys {
            match groups.iter_mut().find(|x| x.key == k) {
                Some(x) => x.rows.push(id.clone()),
                None => groups.push(Group { key: k, rows: vec![id.clone()] }),
            }
        }
    }
    groups.sort_by(|a, b| order(Some(&a.key), Some(&b.key)));
    groups
}
