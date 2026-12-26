//! Custom fields' values (docs/design/projects.md, Data model): Pages'
//! property types. A value counts only when it fits its field: checked when
//! a device writes it (`value`), when the store judges a change (`valid`),
//! and again when an issue is read, so a value another device wrote that
//! does not fit (a link that is not http or https, a word in a number
//! field) never reaches the window. Screens that draw a link check it again
use crate::date::Date;
use crate::model::{FieldDef, FieldKind};
use crate::store::Person;
use serde_json::{json, Value};

pub const MAX_TEXT: usize = 10_000;
pub const MAX_URL: usize = 2_000;
pub const MAX_PICKS: usize = 100;

pub(crate) fn link_ok(t: &str) -> bool {
    (t.starts_with("https://") || t.starts_with("http://")) && t.len() <= MAX_URL && !t.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Whether a stored value fits its field (null clears, and always fits)
pub fn valid(def: &FieldDef, v: &Value, people: &[Person]) -> bool {
    let option = |x: &Value| x.as_str().is_some_and(|id| def.options.iter().any(|o| o.id == id));
    match (def.kind, v) {
        (_, Value::Null) => true,
        (FieldKind::Text, Value::String(s)) => s.chars().count() <= MAX_TEXT,
        (FieldKind::Url, Value::String(s)) => link_ok(s),
        (FieldKind::Number, Value::Number(n)) => n.as_f64().is_some_and(f64::is_finite),
        (FieldKind::Select, x) => option(x),
        (FieldKind::MultiSelect, Value::Array(a)) => a.len() <= MAX_PICKS && a.iter().all(option),
        (FieldKind::Date, Value::String(s)) => Date::parse(s).is_some(),
        (FieldKind::Person, Value::String(s)) => people.iter().any(|p| &p.account == s),
        (FieldKind::Checkbox, Value::Bool(_)) => true,
        _ => false,
    }
}

/// A value typed or imported, made to fit its field, or why it does not
pub fn value(def: &FieldDef, raw: &Value, people: &[Person]) -> Result<Value, String> {
    if raw.is_null() || raw == &json!("") {
        return Ok(Value::Null);
    }
    let text = |v: &Value| v.as_str().map(|s| s.trim().to_string()).or_else(|| v.as_f64().map(|n| n.to_string())).unwrap_or_default();
    let option = |v: &Value| -> Result<String, String> {
        let t = text(v);
        def.options.iter().find(|o| o.id == t || o.name.eq_ignore_ascii_case(&t)).map(|o| o.id.clone()).ok_or_else(|| format!("{t} is not an option of {}", def.name))
    };
    let out = match def.kind {
        FieldKind::Text => json!(text(raw).chars().take(MAX_TEXT).collect::<String>()),
        FieldKind::Url => {
            let t = text(raw);
            if !link_ok(&t) {
                return Err("a link starts with https://".into());
            }
            json!(t)
        }
        FieldKind::Number => json!(raw.as_f64().or_else(|| text(raw).replace(',', "").parse().ok()).filter(|x: &f64| x.is_finite()).ok_or("not a number")?),
        FieldKind::Select => json!(option(raw)?),
        FieldKind::MultiSelect => {
            let items: Vec<Value> = match raw {
                Value::Array(a) => a.clone(),
                v => text(v).split(',').map(|s| json!(s.trim())).filter(|s| s != &json!("")).collect(),
            };
            let mut out: Vec<String> = items.iter().take(MAX_PICKS).map(option).collect::<Result<_, _>>()?;
            out.sort();
            out.dedup();
            json!(out)
        }
        FieldKind::Date => json!(Date::parse(text(raw).get(..10).unwrap_or("")).ok_or("not a date")?),
        FieldKind::Person => {
            let t = text(raw);
            json!(people.iter().find(|p| p.account == t || p.name.eq_ignore_ascii_case(&t)).map(|p| p.account.clone()).ok_or("not someone in this team")?)
        }
        FieldKind::Checkbox => json!(raw.as_bool().unwrap_or_else(|| matches!(text(raw).to_lowercase().as_str(), "yes" | "true" | "x" | "1" | "checked"))),
    };
    debug_assert!(valid(def, &out, people));
    Ok(out)
}

/// A value as words, for CSV and the page
pub fn text(def: &FieldDef, v: &Value, name: &dyn Fn(&str) -> String) -> String {
    let opt = |id: &str| def.options.iter().find(|o| o.id == id).map(|o| o.name.clone()).unwrap_or_default();
    match def.kind {
        FieldKind::Select => v.as_str().map(opt).unwrap_or_default(),
        FieldKind::MultiSelect => v.as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(opt).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
        FieldKind::Person => v.as_str().map(name).unwrap_or_default(),
        FieldKind::Checkbox => if v.as_bool() == Some(true) { "yes".into() } else { "no".into() },
        FieldKind::Number => v.as_f64().map(|n| n.to_string()).unwrap_or_default(),
        _ => v.as_str().unwrap_or("").to_string(),
    }
}
