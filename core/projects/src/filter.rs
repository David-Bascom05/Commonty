//! The filter language (docs/design/projects.md, Search): Linear's and a
//! little of JQL, typed in the filter bar and the command menu:
//! `assignee:me status:started label:bug priority:>=high due:<2w
//! project:"House move" -label:blocked`. Terms are all required; a leading
//! `-` negates one; `a,b` is either; bare words search the text. Our own
//! parser, bounded in input and terms (P17)
use crate::date::Date;
use crate::model::*;

pub const MAX_INPUT: usize = 2000;
pub const MAX_TERMS: usize = 64;
pub const MAX_VALUES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Field {
    Assignee,
    Creator,
    Status,
    Label,
    Priority,
    Due,
    Created,
    Updated,
    Project,
    Milestone,
    Cycle,
    Estimate,
    Has,
    Is,
    Number,
}

impl Field {
    fn parse(k: &str) -> Option<Field> {
        Some(match k.to_ascii_lowercase().as_str() {
            "assignee" | "a" | "assigned" => Field::Assignee,
            "creator" | "author" | "by" => Field::Creator,
            "status" | "s" | "state" => Field::Status,
            "label" | "l" | "labels" => Field::Label,
            "priority" | "p" => Field::Priority,
            "due" => Field::Due,
            "created" => Field::Created,
            "updated" => Field::Updated,
            "project" => Field::Project,
            "milestone" => Field::Milestone,
            "cycle" => Field::Cycle,
            "estimate" | "e" | "points" => Field::Estimate,
            "has" => Field::Has,
            "is" => Field::Is,
            "number" | "id" | "n" => Field::Number,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    Text(String),
    Field { field: Field, op: Op, values: Vec<String> },
    /// `"Field name":value`: a custom field by its name; text, as typed,
    /// where the team has no field of that name
    Custom { name: String, op: Op, values: Vec<String>, raw: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    pub terms: Vec<(bool, Term)>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }
    pub fn words(&self) -> Vec<String> {
        self.terms.iter().filter_map(|(neg, t)| match t {
            Term::Text(w) if !neg => Some(w.clone()),
            _ => None,
        }).collect()
    }
}

// a comma inside quotes, until the values are taken apart
const COMMA: char = '\u{1f}';

// one token: a run of non-space, where "..." may hold spaces
fn tokens(s: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut had = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        // inside quotes: \" is a quote, and a comma is the name's own
        if quoted && c == '\\' && chars.peek() == Some(&'"') {
            chars.next();
            cur.push('"');
            continue;
        }
        if quoted && c == ',' {
            cur.push(COMMA);
            continue;
        }
        if c == '"' {
            quoted = !quoted;
            had = true;
            continue;
        }
        if c.is_whitespace() && !quoted {
            if had || !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                had = false;
            }
            continue;
        }
        cur.push(c);
    }
    if quoted {
        return Err("a quote is not closed".into());
    }
    if had || !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

fn whole(s: &str) -> String {
    s.replace(COMMA, ",")
}

pub fn parse(input: &str) -> Result<Filter, String> {
    if input.len() > MAX_INPUT {
        return Err(format!("a filter is at most {MAX_INPUT} characters"));
    }
    let mut f = Filter::default();
    for tok in tokens(input)? {
        if f.terms.len() >= MAX_TERMS {
            return Err(format!("a filter has at most {MAX_TERMS} terms"));
        }
        let (neg, body) = match tok.strip_prefix('-') {
            Some(rest) if !rest.is_empty() => (true, rest.to_string()),
            _ => (false, tok.clone()),
        };
        let Some((k, v)) = body.split_once(':') else {
            if !body.is_empty() {
                f.terms.push((neg, Term::Text(whole(&body).to_lowercase())));
            }
            continue;
        };
        let field = Field::parse(k);
        let (op, v) = if let Some(r) = v.strip_prefix(">=") {
            (Op::Ge, r)
        } else if let Some(r) = v.strip_prefix("<=") {
            (Op::Le, r)
        } else if let Some(r) = v.strip_prefix('>') {
            (Op::Gt, r)
        } else if let Some(r) = v.strip_prefix('<') {
            (Op::Lt, r)
        } else {
            (Op::Eq, v.strip_prefix('=').unwrap_or(v))
        };
        let values: Vec<String> = v.split(',').map(|x| whole(x.trim())).filter(|x| !x.is_empty()).collect();
        let Some(field) = field else {
            // an unknown key may be a custom field's name; else it is text
            if values.is_empty() || values.len() > MAX_VALUES {
                f.terms.push((neg, Term::Text(whole(&body).to_lowercase())));
            } else {
                f.terms.push((neg, Term::Custom { name: whole(k).to_lowercase(), op, values, raw: whole(&body).to_lowercase() }));
            }
            continue;
        };
        if values.is_empty() {
            return Err(format!("{k}: needs a value"));
        }
        if values.len() > MAX_VALUES {
            return Err(format!("{k}: at most {MAX_VALUES} values"));
        }
        if op != Op::Eq && !matches!(field, Field::Priority | Field::Due | Field::Created | Field::Updated | Field::Estimate | Field::Number) {
            return Err(format!("{k}: compares only as equal"));
        }
        f.terms.push((neg, Term::Field { field, op, values }));
    }
    Ok(f)
}

/// What matching needs besides the issue
pub struct Ctx<'a> {
    pub me: &'a str,
    pub today: Date,
    pub prefix: &'a str,
    pub statuses: &'a [Status],
    pub labels: &'a [Label],
    pub projects: &'a [Project],
    pub milestones: &'a [Milestone],
    pub cycles: &'a [Cycle],
    pub people: &'a [crate::store::Person],
    /// issues blocked by an open issue
    pub blocked: &'a dyn Fn(&str) -> bool,
    /// the issue's searchable text, lower case (title, description, comments)
    pub text: &'a dyn Fn(&Issue) -> String,
    /// the cycle it shows in (rollover)
    pub cycle_of: &'a dyn Fn(&Issue) -> Option<String>,
    /// the team's custom fields
    pub fields: &'a [FieldDef],
}

fn cmp<T: PartialOrd>(op: Op, a: T, b: T) -> bool {
    match op {
        Op::Eq => a == b,
        Op::Lt => a < b,
        Op::Le => a <= b,
        Op::Gt => a > b,
        Op::Ge => a >= b,
    }
}

/// A day typed in a filter: `2026-12-20`, `today`, `tomorrow`, `yesterday`,
/// or from today: `2w`, `3d`, `1m`, `-1w`
pub fn day(v: &str, today: Date) -> Option<Date> {
    match v {
        "today" => return Some(today),
        "tomorrow" => return Some(today.add_days(1)),
        "yesterday" => return Some(today.add_days(-1)),
        _ => {}
    }
    if let Some(d) = Date::parse(v) {
        return Some(d);
    }
    let (num, unit) = v.split_at(v.len().checked_sub(1)?);
    let n: i32 = num.parse().ok().filter(|n: &i32| n.abs() <= 1000)?;
    match unit {
        "d" => Some(today.add_days(n)),
        "w" => Some(today.add_days(7 * n)),
        "m" => Some(today.add_months(n)),
        "y" => Some(today.add_months(12 * n)),
        _ => None,
    }
}

fn person_is(v: &str, account: Option<&str>, ctx: &Ctx) -> bool {
    let v = v.to_lowercase();
    match (v.as_str(), account) {
        ("none" | "nobody", a) => a.is_none(),
        ("me", Some(a)) => a == ctx.me,
        (_, Some(a)) => a.to_lowercase() == v || ctx.people.iter().any(|p| p.account == a && p.name.to_lowercase() == v),
        _ => false,
    }
}

fn date_term(op: Op, values: &[String], d: Option<Date>, ctx: &Ctx) -> bool {
    values.iter().any(|v| match v.to_lowercase().as_str() {
        "none" => d.is_none(),
        "any" => d.is_some(),
        "overdue" => d.is_some_and(|d| d < ctx.today),
        x => match (day(x, ctx.today), d) {
            (Some(want), Some(d)) => cmp(op, d, want),
            _ => false,
        },
    })
}

pub fn matches(f: &Filter, i: &Issue, ctx: &Ctx) -> bool {
    let mut text: Option<String> = None;
    f.terms.iter().all(|(neg, t)| {
        let hit = match t {
            Term::Text(w) => {
                let num = crate::numbers::label(ctx.prefix, i.number).to_lowercase();
                num == *w || i.was.iter().any(|n| crate::numbers::label(ctx.prefix, Some(*n)).to_lowercase() == *w) || text.get_or_insert_with(|| (ctx.text)(i)).contains(w.as_str())
            }
            Term::Field { field, op, values } => field_hit(field, *op, values, i, ctx),
            Term::Custom { name, op, values, raw } => match ctx.fields.iter().find(|f| f.name.to_lowercase() == *name) {
                Some(def) => custom_hit(def, *op, values, i, ctx),
                None => text.get_or_insert_with(|| (ctx.text)(i)).contains(raw.as_str()),
            },
        };
        hit != *neg
    })
}

fn custom_hit(def: &FieldDef, op: Op, values: &[String], i: &Issue, ctx: &Ctx) -> bool {
    let v = i.custom.get(&def.id);
    let opt_name = |id: &str| def.options.iter().find(|o| o.id == id).map(|o| o.name.to_lowercase());
    values.iter().any(|want| {
        let w = want.to_lowercase();
        match (w.as_str(), v) {
            ("none", v) => v.is_none_or(|v| v.is_null() || v == &serde_json::json!("") || v == &serde_json::json!([]) || v == &serde_json::json!(false)),
            ("any", v) => v.is_some_and(|v| !v.is_null()),
            (_, None) => false,
            (_, Some(v)) => match def.kind {
                FieldKind::Text | FieldKind::Url => v.as_str().is_some_and(|s| s.to_lowercase().contains(&w)),
                FieldKind::Number => match (v.as_f64(), w.parse::<f64>()) {
                    (Some(x), Ok(y)) => cmp(op, x, y),
                    _ => false,
                },
                FieldKind::Select => v.as_str().and_then(opt_name).is_some_and(|n| n == w),
                FieldKind::MultiSelect => v.as_array().is_some_and(|a| a.iter().filter_map(|x| x.as_str()).filter_map(opt_name).any(|n| n == w)),
                FieldKind::Date => date_term(op, std::slice::from_ref(want), v.as_str().and_then(Date::parse), ctx),
                FieldKind::Person => person_is(&w, v.as_str(), ctx),
                FieldKind::Checkbox => v.as_bool().unwrap_or(false) == matches!(w.as_str(), "yes" | "true" | "checked" | "on"),
            },
        }
    })
}

fn field_hit(field: &Field, op: Op, values: &[String], i: &Issue, ctx: &Ctx) -> bool {
    let any = |f: &dyn Fn(&str) -> bool| values.iter().any(|v| f(v));
    let kind = ctx.statuses.iter().find(|s| s.id == i.status).map(|s| s.kind);
    match field {
        Field::Assignee => any(&|v| person_is(v, i.assignee.as_deref(), ctx)),
        Field::Creator => any(&|v| person_is(v, Some(&i.creator), ctx)),
        Field::Status => any(&|v| {
            let v = v.to_lowercase();
            match v.as_str() {
                "open" => kind.is_some_and(|k| !k.closed()),
                "closed" if kind.is_some_and(|k| k.closed()) => true,
                // the team's own Done, where it has one
                "done" if kind.is_some_and(|k| k.closed()) && ctx.statuses.iter().all(|s| s.name.to_lowercase() != "done") => true,
                _ => {
                    StatusKind::parse(&v).is_some_and(|k| Some(k) == kind)
                        || ctx.statuses.iter().any(|s| s.id == i.status && s.name.to_lowercase() == v)
                }
            }
        }),
        Field::Label => any(&|v| {
            if v.eq_ignore_ascii_case("none") {
                return i.labels.is_empty();
            }
            ctx.labels.iter().any(|l| l.name.eq_ignore_ascii_case(v) && i.labels.contains(&l.id))
        }),
        Field::Priority => any(&|v| Priority::parse(v).is_some_and(|p| {
            if op == Op::Eq {
                p == i.priority
            } else {
                // urgent is the highest; none is below every other
                cmp(op, i.priority.weight(), p.weight())
            }
        })),
        Field::Due => date_term(op, values, i.due, ctx),
        Field::Created => date_term(op, values, Some(Date::from_unix(i.created)), ctx),
        Field::Updated => date_term(op, values, Some(Date::from_unix(i.updated)), ctx),
        Field::Project => any(&|v| {
            if v.eq_ignore_ascii_case("none") {
                return i.project.is_none();
            }
            ctx.projects.iter().any(|p| p.name.eq_ignore_ascii_case(v) && i.project.as_deref() == Some(&p.id))
        }),
        Field::Milestone => any(&|v| {
            if v.eq_ignore_ascii_case("none") {
                return i.milestone.is_none();
            }
            ctx.milestones.iter().any(|m| m.name.eq_ignore_ascii_case(v) && i.milestone.as_deref() == Some(&m.id))
        }),
        Field::Cycle => {
            let shown = (ctx.cycle_of)(i);
            let at = ctx.cycles.iter().position(|c| c.start <= ctx.today && ctx.today <= c.end);
            any(&|v| match v.to_lowercase().as_str() {
                "none" => shown.is_none(),
                "current" | "active" => at.is_some_and(|k| shown.as_deref() == Some(&ctx.cycles[k].id)),
                "next" | "upcoming" => at.and_then(|k| ctx.cycles.get(k + 1)).is_some_and(|c| shown.as_deref() == Some(&c.id)),
                "previous" | "last" => at.and_then(|k| k.checked_sub(1)).and_then(|k| ctx.cycles.get(k)).is_some_and(|c| shown.as_deref() == Some(&c.id)),
                n => n.parse::<u32>().ok().is_some_and(|n| ctx.cycles.iter().any(|c| c.number == n && shown.as_deref() == Some(&c.id))),
            })
        }
        Field::Estimate => any(&|v| {
            if v.eq_ignore_ascii_case("none") {
                return i.estimate.is_none();
            }
            match (v.parse::<u32>(), i.estimate) {
                (Ok(n), Some(e)) => cmp(op, e, n),
                _ => false,
            }
        }),
        Field::Has => any(&|v| match v.to_lowercase().as_str() {
            "due" => i.due.is_some(),
            "project" => i.project.is_some(),
            "cycle" => i.cycle.is_some(),
            "estimate" => i.estimate.is_some(),
            "parent" => i.parent.is_some(),
            "labels" | "label" => !i.labels.is_empty(),
            "assignee" => i.assignee.is_some(),
            "number" => i.number.is_some(),
            _ => false,
        }),
        Field::Is => any(&|v| match v.to_lowercase().as_str() {
            "open" => kind.is_some_and(|k| !k.closed()),
            "closed" => kind.is_some_and(|k| k.closed()),
            "triage" => kind == Some(StatusKind::Triage),
            "blocked" => (ctx.blocked)(&i.id),
            "archived" => i.archived.is_some(),
            "snoozed" => i.snoozed.is_some_and(|d| d > ctx.today),
            "sub" | "subissue" => i.parent.is_some(),
            "clash" => i.clash,
            _ => false,
        }),
        Field::Number => any(&|v| {
            let raw = v.rsplit('-').next().unwrap_or(v);
            match (raw.parse::<u64>(), i.number) {
                (Ok(n), Some(x)) => cmp(op, x, n),
                _ => raw == "?" && i.number.is_none(),
            }
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_design_example() {
        let f = parse(r#"assignee:me status:started label:bug priority:>=high due:<2w project:"House move" -label:blocked"#).unwrap();
        assert_eq!(f.terms.len(), 7);
        assert_eq!(f.terms[3], (false, Term::Field { field: Field::Priority, op: Op::Ge, values: vec!["high".into()] }));
        assert_eq!(f.terms[5], (false, Term::Field { field: Field::Project, op: Op::Eq, values: vec!["House move".into()] }));
        assert!(f.terms[6].0);
        assert!(parse("label:>bug").is_err());
        assert!(parse("\"open").is_err());
        assert!(parse("status:").is_err());
        // names as people write them: a comma and quotes inside
        let named = parse(r#"project:"Paint, then \"dry\"",Garden"#).unwrap();
        assert_eq!(named.terms, [(false, Term::Field { field: Field::Project, op: Op::Eq, values: vec![r#"Paint, then "dry""#.into(), "Garden".into()] })]);
        assert_eq!(parse(r#""doors, hinges""#).unwrap().words(), ["doors, hinges"]);
        assert_eq!(parse("fix the gate").unwrap().words(), vec!["fix", "the", "gate"]);
        assert_eq!(day("2w", Date::parse("2026-12-20").unwrap()), Date::parse("2027-01-03"));
    }
}
