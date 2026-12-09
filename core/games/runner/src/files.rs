//! An egg's config-file rewrites (`config.files`): find a key, set its value,
//! in the egg's own formats. Values are filled from the environment and
//! written as data, never through a shell. Files are read and written only
//! through the server's confined folder (confined.rs).
use crate::confined::Folder;
use commonty_games_core::render;
use commonty_games_core::settings::Env;
use serde_json::Value;

/// Where an egg's file name lands under the server's folder, if it does.
pub fn inside(name: &str) -> Option<String> {
    let rel = name
        .trim_start_matches("/home/container/")
        .trim_start_matches("/mnt/server/")
        .trim_start_matches('/');
    commonty_games_core::catalogue::is_inside(rel).then(|| rel.to_string())
}

/// Rewrite every file the recipe names. A file that cannot be rewritten is
/// reported, not fatal: the game may still run with what it has.
pub fn rewrite_all(server: &Folder, files: &Value, env: &Env) -> Vec<String> {
    let mut problems = Vec::new();
    let Some(files) = files.as_object() else { return problems };
    for (name, spec) in files {
        let Some(path) = inside(name) else {
            problems.push(format!("{name}: not a file in the server's folder"));
            continue;
        };
        let parser = spec.get("parser").and_then(Value::as_str).unwrap_or("file");
        let Some(find) = spec.get("find").and_then(Value::as_object) else { continue };
        let find: Vec<(String, String)> = find
            .iter()
            .map(|(k, v)| {
                let v = match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                (k.clone(), render::value(&v, env))
            })
            .collect();
        if let Err(e) = rewrite(server, &path, parser, &find) {
            problems.push(format!("{name}: {e}"));
        }
    }
    problems
}

pub fn rewrite(server: &Folder, path: &str, parser: &str, find: &[(String, String)]) -> std::io::Result<()> {
    let text = String::from_utf8_lossy(&server.read(path)?).into_owned();
    let out = match parser {
        "properties" => properties(&text, find),
        "ini" => ini(&text, find),
        "json" => json(&text, find)?,
        "yaml" | "yml" => yaml(&text, find),
        "xml" => xml(&text, find),
        _ => plain(&text, find),
    };
    server.write(path, out.as_bytes())
}

fn lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    text.replace("\r\n", "\n").split('\n').map(str::to_string).collect()
}

fn join(mut l: Vec<String>) -> String {
    if l.last().is_some_and(|s| !s.is_empty()) {
        l.push(String::new());
    }
    l.join("\n")
}

fn key_of(line: &str, sep: char) -> Option<&str> {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with(';') || t.starts_with('!') {
        return None;
    }
    t.split_once(sep).map(|(k, _)| k.trim())
}

pub fn properties(text: &str, find: &[(String, String)]) -> String {
    let mut l = lines(text);
    for (k, v) in find {
        let mut done = false;
        for line in l.iter_mut() {
            if key_of(line, '=') == Some(k.as_str()) {
                *line = format!("{k}={v}");
                done = true;
            }
        }
        if !done {
            if l.last().is_some_and(String::is_empty) {
                l.pop();
            }
            l.push(format!("{k}={v}"));
        }
    }
    join(l)
}

// keys are `[Section].name`; a key without a section is the file's top
pub fn ini(text: &str, find: &[(String, String)]) -> String {
    let mut l = lines(text);
    for (key, v) in find {
        let (sect, name) = match key.strip_prefix('[').and_then(|r| r.split_once("].")) {
            Some((s, n)) => (Some(s), n),
            None => (None, key.as_str()),
        };
        let mut cur: Option<String> = None;
        let mut last_in: Option<usize> = None;
        let mut done = false;
        for (i, line) in l.iter_mut().enumerate() {
            let t = line.trim();
            if t.starts_with('[') && t.ends_with(']') {
                cur = Some(t[1..t.len() - 1].to_string());
                if cur.as_deref() == sect {
                    last_in = Some(i);
                }
                continue;
            }
            if cur.as_deref() == sect {
                if !t.is_empty() {
                    last_in = Some(i);
                }
                if key_of(line, '=') == Some(name) {
                    *line = format!("{name}={v}");
                    done = true;
                }
            }
        }
        if done {
            continue;
        }
        match (sect, last_in) {
            (_, Some(i)) => l.insert(i + 1, format!("{name}={v}")),
            (None, None) => l.insert(0, format!("{name}={v}")),
            (Some(s), None) => {
                if l.last().is_some_and(String::is_empty) {
                    l.pop();
                }
                l.push(format!("[{s}]"));
                l.push(format!("{name}={v}"));
            }
        }
    }
    join(l)
}

pub fn json(text: &str, find: &[(String, String)]) -> std::io::Result<String> {
    let mut data: Value = if text.trim().is_empty() {
        Value::Object(Default::default())
    } else {
        serde_json::from_str(text).map_err(std::io::Error::other)?
    };
    for (key, v) in find {
        let parts: Vec<&str> = key.split('.').collect();
        let mut cur = &mut data;
        for p in &parts[..parts.len() - 1] {
            if !cur.is_object() {
                *cur = Value::Object(Default::default());
            }
            cur = cur.as_object_mut().unwrap().entry(p.to_string()).or_insert(Value::Object(Default::default()));
        }
        if !cur.is_object() {
            *cur = Value::Object(Default::default());
        }
        let obj = cur.as_object_mut().unwrap();
        let last = parts[parts.len() - 1];
        // keep the type the file had: a number stays a number, a switch a switch
        let new = match obj.get(last) {
            Some(Value::Bool(_)) => Value::Bool(matches!(v.as_str(), "1" | "true" | "yes" | "True")),
            Some(Value::Number(_)) => v.parse::<i64>().map(Value::from).or_else(|_| v.parse::<f64>().map(Value::from)).unwrap_or(Value::String(v.clone())),
            _ => Value::String(v.clone()),
        };
        obj.insert(last.to_string(), new);
    }
    let mut out = serde_json::to_string_pretty(&data).map_err(std::io::Error::other)?;
    out.push('\n');
    Ok(out)
}

// eggs set flat or dotted scalar keys: the leaf is found by its indent under its parents
pub fn yaml(text: &str, find: &[(String, String)]) -> String {
    let mut l = lines(text);
    for (key, v) in find {
        let parts: Vec<&str> = key.split('.').collect();
        let mut depth = 0;
        let mut indent: Option<usize> = None;
        let mut done = false;
        for line in l.iter_mut() {
            let ind = line.len() - line.trim_start().len();
            let t = line.trim_start();
            if t.starts_with('#') || t.is_empty() {
                continue;
            }
            if indent.is_some_and(|i| ind <= i) && depth > 0 {
                // left the parent we were in
                break;
            }
            if let Some((k, _)) = t.split_once(':') {
                if k.trim() == parts[depth] {
                    if depth == parts.len() - 1 {
                        *line = format!("{}{}: {}", " ".repeat(ind), parts[depth], quote_yaml(v));
                        done = true;
                        break;
                    }
                    depth += 1;
                    indent = Some(ind);
                }
            }
        }
        if !done && parts.len() == 1 {
            if l.last().is_some_and(String::is_empty) {
                l.pop();
            }
            l.push(format!("{}: {}", parts[0], quote_yaml(v)));
        }
    }
    join(l)
}

fn quote_yaml(v: &str) -> String {
    let plain = !v.is_empty()
        && v.chars().all(|c| c.is_ascii_alphanumeric() || " ._-/".contains(c))
        && !v.starts_with(' ')
        && !v.ends_with(' ');
    if plain {
        v.to_string()
    } else {
        serde_json::to_string(v).unwrap_or_default()
    }
}

fn escape_xml(v: &str) -> String {
    v.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

// <leaf>value</leaf>, the first after its parents in the key, or a
// `<property name="leaf" value="..."/>` as 7 Days to Die writes them
pub fn xml(text: &str, find: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for (key, v) in find {
        let leaf = key.rsplit('.').next().unwrap_or(key);
        let v = escape_xml(v);
        let open = format!("<{leaf}>");
        let close = format!("</{leaf}>");
        if let Some(a) = out.find(&open) {
            if let Some(b) = out[a..].find(&close) {
                out.replace_range(a + open.len()..a + b, &v);
                continue;
            }
        }
        let prop = format!("name=\"{leaf}\"");
        if let Some(a) = out.find(&prop) {
            let rest = &out[a..];
            if let Some(vs) = rest.find("value=\"") {
                let start = a + vs + 7;
                if let Some(end) = out[start..].find('"') {
                    out.replace_range(start..start + end, &v);
                }
            }
        }
    }
    out
}

// a line that starts with the key is replaced by the value whole
pub fn plain(text: &str, find: &[(String, String)]) -> String {
    let mut l = lines(text);
    for (k, v) in find {
        let mut done = false;
        for line in l.iter_mut() {
            if line.starts_with(k.as_str()) {
                *line = v.clone();
                done = true;
            }
        }
        if !done {
            if l.last().is_some_and(String::is_empty) {
                l.pop();
            }
            l.push(v.clone());
        }
    }
    join(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn properties_set_and_add() {
        let t = "#c\nmotd=old\nmax-players=8\n";
        assert_eq!(properties(t, &f(&[("motd", "new = x"), ("rcon.port", "25575")])), "#c\nmotd=new = x\nmax-players=8\nrcon.port=25575\n");
        assert_eq!(properties("", &f(&[("a", "1")])), "a=1\n");
    }

    #[test]
    fn ini_sections() {
        let t = "[A]\nx=1\n\n[B]\ny=2\n";
        assert_eq!(ini(t, &f(&[("[A].x", "9"), ("[A].z", "3"), ("[C].w", "4")])), "[A]\nx=9\nz=3\n\n[B]\ny=2\n[C]\nw=4\n");
        assert_eq!(ini("", &f(&[("[/Script/Game.X].mNum", "3")])), "[/Script/Game.X]\nmNum=3\n");
    }

    #[test]
    fn json_keeps_types() {
        let t = r#"{"name":"a","visibility":{"public":true},"max_players":8}"#;
        let out: Value = serde_json::from_str(&json(t, &f(&[("name", "b\"c"), ("visibility.public", "0"), ("max_players", "20"), ("new.deep", "x")])).unwrap()).unwrap();
        assert_eq!(out["name"], "b\"c");
        assert_eq!(out["visibility"]["public"], false);
        assert_eq!(out["max_players"], 20);
        assert_eq!(out["new"]["deep"], "x");
    }

    #[test]
    fn yaml_dotted() {
        let t = "server:\n  port: 1\n  name: a\nother:\n  port: 2\n";
        assert_eq!(yaml(t, &f(&[("server.port", "7"), ("other.port", "8"), ("top", "a: b")])), "server:\n  port: 7\n  name: a\nother:\n  port: 8\ntop: \"a: b\"\n");
    }

    #[test]
    fn xml_values_escaped() {
        let t = "<c><ServerName>a</ServerName><property name=\"ServerPort\" value=\"1\"/></c>";
        assert_eq!(
            xml(t, &f(&[("ServerName", "<b>&"), ("ServerPort", "26900")])),
            "<c><ServerName>&lt;b&gt;&amp;</ServerName><property name=\"ServerPort\" value=\"26900\"/></c>"
        );
    }

    #[test]
    fn files_stay_in_the_folder_and_links_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path().join("server");
        std::fs::create_dir_all(&server).unwrap();
        assert!(inside("../etc/passwd").is_none());
        assert_eq!(inside("/home/container/a/b.ini").unwrap(), "a/b.ini");
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "keep").unwrap();
        std::os::unix::fs::symlink(&outside, server.join("link.properties")).unwrap();
        std::os::unix::fs::symlink(dir.path(), server.join("cfg")).unwrap();
        let files = serde_json::json!({
            "link.properties": {"parser": "properties", "find": {"a": "1"}},
            "cfg/planted.ini": {"parser": "ini", "find": {"[A].b": "1"}},
            "/mnt/server/s.properties": {"parser": "properties", "find": {"port": "{{server.build.default.port}}"}},
            "../escape.txt": {"parser": "file", "find": {"a": "b"}},
        });
        let env: Env = [("SERVER_PORT".to_string(), "25565".to_string())].into();
        let folder = Folder::open(&server).unwrap();
        let problems = rewrite_all(&folder, &files, &env);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep");
        assert!(!dir.path().join("planted.ini").exists());
        assert_eq!(std::fs::read_to_string(server.join("s.properties")).unwrap(), "port=25565\n");
        assert!(!dir.path().join("escape.txt").exists());
    }
}
