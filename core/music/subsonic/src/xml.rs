//! Subsonic's XML from the same value its JSON is: scalars become
//! attributes, objects and arrays child elements named by their key (an
//! array's items each an element of that name), text escaped.

use serde_json::Value;

fn esc(s: &str) -> String {
    s.chars().map(|c| match c {
        '&' => "&amp;".to_string(), '<' => "&lt;".into(), '>' => "&gt;".into(), '"' => "&quot;".into(), '\'' => "&apos;".into(),
        c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => String::new(),
        c => c.to_string(),
    }).collect()
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(esc(s)),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn element(name: &str, v: &Value, out: &mut String) {
    let Value::Object(o) = v else { return };
    out.push('<');
    out.push_str(name);
    for (k, x) in o {
        if let Some(s) = scalar(x) { out.push_str(&format!(" {k}=\"{s}\"")); }
    }
    let kids: Vec<_> = o.iter().filter(|(_, x)| matches!(x, Value::Object(_) | Value::Array(_))).collect();
    if kids.is_empty() { out.push_str("/>"); return; }
    out.push('>');
    for (k, x) in kids {
        match x {
            Value::Array(items) => for i in items { element(k, i, out); },
            other => element(k, other, out),
        }
    }
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

/// The envelope's contents as `<subsonic-response ...>`.
pub fn document(v: &Value) -> Vec<u8> {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    // the envelope's `xmlns` belongs to Subsonic's XML
    let mut v = v.clone();
    if let Value::Object(o) = &mut v { o.insert("xmlns".into(), Value::String("http://subsonic.org/restapi".into())); }
    element("subsonic-response", &v, &mut out);
    out.into_bytes()
}
