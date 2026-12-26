//! Mods a game's server fetches itself (games.md, Mods): the ids a person
//! added are kept here and told to the game before each start, in the files
//! and variables the catalogue names. What else stands in those files stays,
//! the same mods too where the person named them there themselves; what was
//! written here is noted, and only that is ever taken out.
use crate::confined::Folder;
use crate::files::inside;
use crate::mods::{Installed, Part};
use commonty_games_core::catalogue::{ModIds, Tell};
use commonty_games_core::render;
use commonty_games_core::settings::Env;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const RECORD: &str = ".commonty/mod-ids.json";
const MOST: usize = 500;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Mod {
    pub id: String,
    pub title: String,
    pub on: bool,
    /// the names it goes by in the game, as its page says them
    #[serde(default)]
    names: Vec<String>,
    /// those of its names turned off
    #[serde(default)]
    off: Vec<String>,
    /// of one put in as a file: the version it says, and which type of pack
    #[serde(skip)]
    pub version: Value,
    #[serde(skip)]
    pub pack: String,
}

impl Mod {
    pub fn named(id: String) -> Mod {
        Mod { title: id.clone(), id, on: true, ..Mod::default() }
    }
}

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
struct Kept {
    mods: Vec<Mod>,
    /// what was written into each file, by its place in the catalogue
    #[serde(default)]
    wrote: BTreeMap<usize, Vec<String>>,
    /// those the install script fetched last
    #[serde(default)]
    fetched: Vec<String>,
}

fn err(why: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, why.into())
}

// a record that can't be read is an error, not an empty one: what it wrote
// could never be taken out again
fn kept(server: &Folder) -> std::io::Result<Kept> {
    if !server.exists(RECORD) {
        return Ok(Kept::default());
    }
    serde_json::from_slice(&server.read(RECORD)?).map_err(|_| err("this server's list of mods can't be read"))
}

fn keep(server: &Folder, k: &Kept) -> std::io::Result<()> {
    server.write(RECORD, &serde_json::to_vec(k)?)
}

/// A mod's name in Project Zomboid, as it may stand in the list
fn is_name(s: &str) -> bool {
    (1..=128).contains(&s.len()) && s.trim() == s && !s.chars().any(|c| c.is_control() || ";\\,=".contains(c))
}

pub fn add(server: &Folder, m: &ModIds, id: &str, title: &str, names: &[String]) -> std::io::Result<()> {
    if !m.site.is_id(id) {
        return Err(err("not the id of a mod for this game"));
    }
    let mut k = kept(server)?;
    if k.mods.iter().any(|x| x.id == id) {
        return Err(err("that mod is already in"));
    }
    if k.mods.len() >= MOST {
        return Err(err("this server has as many mods as it can"));
    }
    let title: String = title.chars().filter(|c| !c.is_control()).take(128).collect();
    let names = names.iter().filter(|n| is_name(n)).take(50).cloned().collect();
    k.mods.push(Mod { title: title.trim().into(), names, ..Mod::named(id.into()) });
    keep(server, &k)
}

pub fn list(server: &Folder, m: &ModIds) -> std::io::Result<Vec<Installed>> {
    Ok(kept(server)?
        .mods
        .into_iter()
        .map(|x| {
            let names = names_of(server, m, &x);
            // one name is the mod itself
            let parts = if names.len() < 2 { vec![] } else { names.into_iter().map(|n| Part { on: !x.off.contains(&n), name: n }).collect() };
            Installed { title: (!x.title.is_empty()).then_some(x.title), name: x.id, on: x.on, version: None, parts }
        })
        .collect())
}

/// `name` is a mod's id, or the id and one of its names: `123/Name`
pub fn switch(server: &Folder, m: &ModIds, name: &str, on: bool) -> std::io::Result<()> {
    let (id, part) = name.split_once('/').map_or((name, None), |(i, p)| (i, Some(p)));
    let mut k = kept(server)?;
    let x = k.mods.iter_mut().find(|x| x.id == id).ok_or_else(|| err("no mod by that name"))?;
    match part {
        None => x.on = on,
        Some(p) => {
            if !names_of(server, m, x).iter().any(|n| n == p) {
                return Err(err("no mod by that name"));
            }
            x.off.retain(|n| n != p);
            if !on {
                x.off.push(p.into());
            }
        }
    }
    keep(server, &k)
}

pub fn remove(server: &Folder, id: &str) -> std::io::Result<()> {
    let mut k = kept(server)?;
    k.mods.retain(|x| x.id != id);
    keep(server, &k)
}

pub fn order(server: &Folder, m: &ModIds, ids: &[String]) -> std::io::Result<()> {
    if !m.ordered {
        return Err(err("this game's mods have no order"));
    }
    let mut k = kept(server)?;
    // one put in meanwhile keeps its place behind the rest
    k.mods.sort_by_key(|x| ids.iter().position(|i| *i == x.id).unwrap_or(usize::MAX));
    keep(server, &k)
}

/// The variables that name the mods: the person's own value first
pub fn variables(server: &Folder, m: &ModIds, env: &mut Env) {
    let ours = kept(server).unwrap_or_default().mods;
    for t in &m.tell {
        let Tell::Var { var, sep } = t else { continue };
        let own = env.get(var).cloned().unwrap_or_default();
        let mut all: Vec<&str> = own.split(sep.as_str()).map(str::trim).filter(|s| !s.is_empty()).collect();
        for x in ours.iter().filter(|x| x.on) {
            if !all.contains(&x.id.as_str()) {
                all.push(&x.id);
            }
        }
        let all = all.join(sep);
        env.insert(var.clone(), all);
    }
}

/// Whether the install script must run again for its mods. What it fetched
/// before is taken out first: it doesn't put a newer one over an older
pub fn refetch(server: &Folder, m: &ModIds) -> std::io::Result<bool> {
    let Some(at) = &m.fetched else { return Ok(false) };
    let k = kept(server)?;
    let now = on(&k);
    if now == k.fetched {
        return Ok(false);
    }
    for id in now.iter().chain(&k.fetched) {
        server.remove(&at.replace("{id}", id))?;
    }
    Ok(true)
}

pub fn fetched(server: &Folder, m: &ModIds) -> std::io::Result<()> {
    if m.fetched.is_none() {
        return Ok(());
    }
    let mut k = kept(server)?;
    k.fetched = on(&k);
    keep(server, &k)
}

fn on(k: &Kept) -> Vec<String> {
    k.mods.iter().filter(|x| x.on).map(|x| x.id.clone()).collect()
}

/// The mods into the game's files, before it starts. A file that could not be
/// changed is as it was, and is said.
pub fn tell(server: &Folder, m: &ModIds, env: &Env) -> Vec<String> {
    let mut k = match kept(server) {
        Ok(k) => k,
        Err(e) => return vec![e.to_string()],
    };
    let mut said = vec![];
    for (n, t) in m.tell.iter().enumerate() {
        let Some(file) = t.file() else { continue };
        let before = k.wrote.get(&n).cloned().unwrap_or_default();
        if before.is_empty() && !k.mods.iter().any(|x| x.on) {
            continue;
        }
        let Some(path) = inside(&render::value(file, env)) else {
            said.push(format!("{file}: not a file in the server's folder"));
            continue;
        };
        if let Err(e) = write(server, &path, t, m, &mut k, n, before) {
            said.push(format!("{path}: {e}"));
        }
    }
    said
}

/// A file that names mods, or what it starts as
pub(crate) fn text_of(server: &Folder, path: &str, t: &Tell) -> std::io::Result<String> {
    match t {
        _ if server.exists(path) => String::from_utf8(server.read(path)?).map_err(|_| err("can't be read as text, so it was left as it is")),
        Tell::Lines { make: Some(x), .. } | Tell::Key { make: Some(x), .. } | Tell::Json { make: Some(x), .. } => Ok(x.clone()),
        _ => Err(err("the game has not made it yet, so its mods come at the start after this one")),
    }
}

/// These mods into a file's text, and those written into it `before` out of
/// it: the text, and the ids that are ours in it now
pub(crate) fn into(text: &str, t: &Tell, before: &[String], mods: &[Mod]) -> Told {
    let ids: Vec<String> = mods.iter().map(|x| x.id.clone()).collect();
    match t {
        Tell::Lines { line, under, empty, mark, .. } => in_lines(text, line, mark.as_deref().unwrap_or("{id}"), under.as_deref(), empty.as_ref(), before, mods),
        Tell::Key { key, sep, .. } => Ok(in_key(text, key, sep, before, &ids, &|a, b| a == b)),
        Tell::Set { line, under, key, .. } => Ok((if mods.is_empty() { text.into() } else { set(text, line, under, key.as_deref()) }, vec![])),
        Tell::Json { at, named, entry, .. } => in_json(text, at, named.as_ref(), entry.as_ref(), before, mods),
        Tell::Items { .. } => in_items(text, before, mods),
        Tell::Var { .. } | Tell::Names { .. } => Err(err("not one of this game's files")),
    }
}

fn set(text: &str, line: &str, under: &str, key: Option<&str>) -> String {
    let end = if text.contains("\r\n") { "\r" } else { "" };
    let mut all: Vec<String> = text.split('\n').map(String::from).collect();
    if all.iter().any(|l| l.trim() == line) {
        return text.into();
    }
    if let Some(old) = key.and_then(|k| all.iter_mut().find(|l| l.trim_start().starts_with(k))) {
        *old = format!("{line}{end}");
        return all.join("\n");
    }
    let at = section(&mut all, under, end).unwrap_or(all.len());
    all.insert(at, format!("{line}{end}"));
    all.join("\n")
}

// the place under the line `under`; a `[section]` not there is added at the end
fn section(all: &mut Vec<String>, under: &str, end: &str) -> Option<usize> {
    if let Some(i) = all.iter().position(|l| !is_note(l) && bare(l) == bare(under)) {
        return Some(i + 1);
    }
    if !under.starts_with('[') {
        return None;
    }
    if all.last().is_some_and(String::is_empty) {
        all.pop();
    }
    all.push(format!("{under}{end}"));
    all.push(String::new());
    Some(all.len() - 1)
}

fn write(server: &Folder, path: &str, t: &Tell, m: &ModIds, k: &mut Kept, n: usize, before: Vec<String>) -> std::io::Result<()> {
    let text = text_of(server, path, t)?;
    let mods: Vec<Mod> = k.mods.iter().filter(|x| x.on).cloned().collect();
    let (out, wrote) = match t {
        Tell::Var { .. } => return Ok(()),
        Tell::Names { key, sep, log, .. } => {
            let deep = version(server, log).ok_or_else(|| err("which version of the game runs is not known yet, so its mods come at the start after this one"))? >= 42;
            let mut names: Vec<String> = vec![];
            for x in &mods {
                for name in names_of(server, m, x).into_iter().filter(|n| !x.off.contains(n)) {
                    let name = if deep { format!("\\{name}") } else { name };
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
            in_key(&text, key, sep, &before, &names, &|a, b| a.trim_start_matches('\\') == b.trim_start_matches('\\'))
        }
        _ => into(&text, t, &before, &mods)?,
    };
    // noted before it is written: a stop in between never leaves one behind
    // that is taken for the person's own
    let mut both = before;
    both.extend(wrote.iter().filter(|x| !both.contains(x)).cloned().collect::<Vec<_>>());
    k.wrote.insert(n, both);
    keep(server, k)?;
    server.write(path, out.as_bytes())?;
    k.wrote.insert(n, wrote);
    keep(server, k)
}

// `id` in `line` as a whole, not as a piece of a longer one
fn names(line: &str, id: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_ascii_alphanumeric());
    line.match_indices(id).any(|(i, _)| edge(line[..i].chars().next_back()) && edge(line[i + id.len()..].chars().next()))
}

fn is_note(line: &str) -> bool {
    ["--", "//", "#", ";"].iter().any(|c| line.trim_start().starts_with(c))
}

fn bare(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

pub(crate) type Told = std::io::Result<(String, Vec<String>)>;

fn in_lines(text: &str, line: &str, mark: &str, under: Option<&str>, empty: Option<&(String, String)>, before: &[String], mods: &[Mod]) -> Told {
    let end = if text.contains("\r\n") { "\r" } else { "" };
    let mark = |id: &str| mark.replace("{id}", id);
    let mut all: Vec<String> = text.split('\n').map(String::from).collect();
    all.retain(|l| is_note(l) || !before.iter().any(|id| names(l, &mark(id))));
    let new: Vec<&Mod> = mods.iter().filter(|x| !all.iter().any(|l| !is_note(l) && names(l, &mark(&x.id)))).collect();
    let lines = |pad: &str| new.iter().map(|x| format!("{pad}{}{end}", line.replace("{version}", x.version.as_str().unwrap_or_default()).replace("{id}", &x.id))).collect::<Vec<_>>();
    let wrote = new.iter().map(|x| x.id.clone()).collect();
    let Some(under) = under else {
        // the last line may have no end
        let last = all.pop().unwrap_or_default();
        if !last.is_empty() {
            all.push(format!("{last}{end}"));
        }
        all.extend(lines(""));
        all.push(String::new());
        return Ok((all.join("\n"), wrote));
    };
    if new.is_empty() {
        return Ok((all.join("\n"), wrote));
    }
    if let Some((one, close)) = empty {
        if let Some(i) = all.iter().position(|l| !is_note(l) && bare(l) == bare(one)) {
            all.splice(i..=i, [format!("{under}{end}"), format!("{close}{end}")]);
        }
    }
    let at = section(&mut all, under, end).ok_or_else(|| err(format!("has no line {under}, so it was left as it is")))?;
    all.splice(at..at, lines(if under.starts_with('[') { "" } else { "  " }));
    Ok((all.join("\n"), wrote))
}

fn in_key(text: &str, key: &str, sep: &str, before: &[String], now: &[String], same: &dyn Fn(&str, &str) -> bool) -> (String, Vec<String>) {
    let end = if text.contains("\r\n") { "\r" } else { "" };
    let mut all: Vec<String> = text.split('\n').map(String::from).collect();
    let at = all.iter().position(|l| l.starts_with(key));
    let old = at.map(|i| all[i][key.len()..].to_string()).unwrap_or_default();
    let own: Vec<&str> = old.split(sep).map(str::trim).filter(|x| !x.is_empty() && !before.iter().any(|b| b == x)).collect();
    let new: Vec<String> = now.iter().filter(|x| !own.iter().any(|o| same(o, x))).cloned().collect();
    let value = own.into_iter().chain(new.iter().map(String::as_str)).collect::<Vec<_>>().join(sep);
    let line = format!("{key}{value}{end}");
    match at {
        Some(i) => all[i] = line,
        None if value.is_empty() => {}
        None => {
            let i = all.len() - usize::from(all.last().is_some_and(String::is_empty));
            all.insert(i, line);
        }
    }
    (all.join("\n"), new)
}

fn in_json(text: &str, at: &str, named: Option<&(String, String)>, entry: Option<&Value>, before: &[String], mods: &[Mod]) -> Told {
    let odd = || err("is not as the game writes it, so it was left as it is");
    let mut whole: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| odd())?;
    let mut v = &mut whole;
    for key in at.split('.').filter(|k| !k.is_empty()) {
        v = v.as_object_mut().ok_or_else(odd)?.entry(key).or_insert(Value::Null);
    }
    if v.is_null() {
        *v = json!([]);
    }
    let all = v.as_array_mut().ok_or_else(odd)?;
    // where an entry has the id
    let key = named.map(|n| n.0.as_str()).or_else(|| entry?.as_object()?.iter().find(|(_, v)| v.as_str().is_some_and(|v| v == "{id}" || v == "{number}")).map(|(k, _)| k.as_str()));
    let id_of = |x: &Value| {
        let x = key.map_or(x, |k| &x[k]);
        x.as_str().map(String::from).or_else(|| x.as_u64().map(|n| n.to_string())).unwrap_or_default()
    };
    all.retain(|x| !before.contains(&id_of(x)));
    let new: Vec<&Mod> = mods.iter().filter(|m| !all.iter().any(|x| id_of(x).eq_ignore_ascii_case(&m.id))).collect();
    for m in &new {
        if let Some(entry) = entry {
            all.push(filled(entry, m).ok_or_else(odd)?);
            continue;
        }
        all.push(match named {
            Some((id, name)) => json!({ id: m.id, name: if m.title.is_empty() { &m.id } else { &m.title } }),
            None => json!(m.id.parse::<u64>().map_err(|_| odd())?),
        });
    }
    let wrote = new.iter().map(|m| m.id.clone()).collect();
    Ok((serde_json::to_string_pretty(&whole)?, wrote))
}

fn filled(entry: &Value, m: &Mod) -> Option<Value> {
    Some(match entry {
        Value::String(s) => match s.as_str() {
            "{id}" => json!(m.id),
            "{number}" => json!(m.id.parse::<u64>().ok()?),
            "{version}" => m.version.clone(),
            other => json!(other),
        },
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| Some((k.clone(), filled(v, m)?))).collect::<Option<_>>()?),
        other => other.clone(),
    })
}

// the game writes the file anew at each save, so its own spelling of an item
// is read too
fn in_items(text: &str, before: &[String], mods: &[Mod]) -> Told {
    let odd = || err("is not as the game writes it, so it was left as it is");
    const END: &str = "</ModItem>";
    let of = |item: &str| Some(item.split_once("<PublishedFileId>")?.1.split_once('<')?.0.trim().to_string());
    let mut out = String::new();
    let mut held = vec![];
    let mut rest = text;
    while let Some(i) = rest.find("<ModItem") {
        let len = rest[i..].find(END).ok_or_else(odd)? + END.len();
        let id = of(&rest[i..i + len]).unwrap_or_default();
        out.push_str(&rest[..i]);
        rest = &rest[i + len..];
        if before.contains(&id) {
            // with the line it stood on
            out.truncate(out.trim_end_matches([' ', '\t']).len());
            rest = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n')).unwrap_or(rest);
        } else {
            out.push_str(&text[text.len() - rest.len() - len..text.len() - rest.len()]);
            held.push(id);
        }
    }
    out.push_str(rest);
    let new: Vec<&Mod> = mods.iter().filter(|m| !held.contains(&m.id)).collect();
    let items: String = new
        .iter()
        .map(|m| format!("    <ModItem>\n      <Name>{0}.sbm</Name>\n      <PublishedFileId>{0}</PublishedFileId>\n      <PublishedServiceName>Steam</PublishedServiceName>\n    </ModItem>\n", m.id))
        .collect();
    if !items.is_empty() {
        let spelled = ["<Mods />", "<Mods/>"].into_iter().find(|s| out.contains(s));
        if let Some(s) = spelled {
            out = out.replacen(s, &format!("<Mods>\n{items}  </Mods>"), 1);
        } else {
            let i = out.find("</Mods>").ok_or_else(odd)?;
            let start = out[..i].trim_end_matches([' ', '\t']).len();
            let line = if out[..start].ends_with('\n') { "" } else { "\n" };
            out.insert_str(start, &format!("{line}{items}"));
        }
    }
    Ok((out, new.iter().map(|m| m.id.clone()).collect()))
}

// the names of an item: from what it brought once the game has fetched it,
// before that as its page says them
fn names_of(server: &Folder, m: &ModIds, x: &Mod) -> Vec<String> {
    let Some(at) = m.tell.iter().find_map(|t| if let Tell::Names { at, .. } = t { Some(at.replace("{id}", &x.id)) } else { None }) else { return vec![] };
    let mut found: Vec<String> = vec![];
    for (p, _) in server.files_under(&at).unwrap_or_default() {
        if !p.ends_with("/mod.info") {
            continue;
        }
        let Ok(b) = server.read(&p) else { continue };
        let text = String::from_utf8_lossy(&b).into_owned();
        let name = text.lines().find_map(|l| l.trim().trim_start_matches('\u{feff}').strip_prefix("id=").map(|n| n.trim().trim_start_matches('\\').to_string()));
        if let Some(n) = name.filter(|n| is_name(n) && !found.contains(n)) {
            found.push(n);
        }
    }
    if found.is_empty() { x.names.clone() } else { found }
}

// the game's own log: `version=42.13.1 …`, `versionNumber=41.78 …`; Java's
// own version stands there too, and is lower
fn version(server: &Folder, log: &str) -> Option<u64> {
    let text = String::from_utf8_lossy(&server.read(log).ok()?).into_owned();
    text.lines().find_map(|l| {
        let (_, v) = l.split_once("version=").or_else(|| l.split_once("versionNumber="))?;
        v.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok().filter(|n| *n >= 40)
    })
}

#[cfg(test)]
mod tests;
