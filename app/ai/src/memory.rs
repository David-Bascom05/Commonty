//! What the person asked to have remembered (core/ai/core/src/memory.rs):
//! the page's calls, and the lines that go with a question. Off until the
//! person turns it on; nothing is ever added by itself.
use crate::{change, gone, load_path, names, now, purge_mark, things, AiDevice};
use commonty_ai::chat::{id_ok, new_id};
use commonty_ai::keep::Loaded;
use commonty_ai::memory::{fits, path, Line, FOLDER, MOST_LINE, MOST_LINES};
use commonty_ai::route::{Limit, Settings};
use commonty_app_device::device::Device;
use serde_json::{json, Value};

/// Its switch, among AI's settings for the apps: an older app that drops it turns it off
pub const NAME: &str = "memory";

/// The lines, the newest first; one that cannot be read has none
fn lines(d: &Device) -> Result<Vec<(String, Option<Line>)>, String> {
    let gone = gone(d)?;
    let mut all: Vec<(String, Option<Line>)> = names(d, FOLDER)?
        .into_iter()
        .filter_map(|n| n.strip_prefix(FOLDER).filter(|id| id_ok(id) && !gone.contains(*id)).map(String::from))
        .filter_map(|id| match load_path(d, &path(&id)?, Line::parse, Line::merge) {
            Loaded::Value(l) => Some((id, Some(l))),
            Loaded::Unreadable => Some((id, None)),
            Loaded::Missing => None,
        })
        .collect();
    all.sort_by_key(|(id, l)| (std::cmp::Reverse(l.as_ref().map_or(0, |l| l.made)), id.clone()));
    Ok(all)
}

/// For the page: every line, whether it was shown beside a question, and whether a model here has room for it
pub(crate) fn view(d: &Device) -> Result<Value, String> {
    let all = lines(d)?;
    let here = fits(&all.iter().filter_map(|l| l.1.clone()).collect::<Vec<_>>());
    let mut n = 0;
    Ok(all.iter().map(|(id, l)| {
        n += usize::from(l.is_some());
        json!({ "id": id, "text": l.as_ref().map(|l| &l.text), "shown": l.as_ref().is_some_and(|l| l.shown), "here": l.is_some() && n <= here })
    }).collect())
}

fn write(d: &Device, id: &str, to: impl Fn(&mut Line)) -> Result<(), String> {
    change(d, &path(id).ok_or("which line")?, Line::parse, Line::merge, serde_json::to_vec, |l| {
        to(l);
        l.at = now().max(l.at + 1);
    })
}

/// What the page says of the lines as a question is sent
#[derive(PartialEq)]
pub(crate) enum Seen {
    /// those that would go with it, each with the words the page has: shown beside it, or seen before
    Beside(Vec<(String, String)>),
    /// an answer gone on with: those that were shown
    Before,
    /// none go in this chat
    LeftOut,
}

/// The lines that go with a question to `pin`: where the person allowed it, and only those they have seen.
pub(crate) fn of(d: &Device, settings: &Settings, pin: &Limit, seen: &Seen) -> Result<Vec<(String, Line)>, String> {
    let to = settings.service(NAME);
    if *seen == Seen::LeftOut || !to.on || (pin.provider.is_some() && !to.providers) {
        return Ok(vec![]);
    }
    let mut all: Vec<(String, Line)> = lines(d)?.into_iter().filter_map(|(id, l)| Some((id, l?))).collect();
    if pin.provider.is_none() {
        all.truncate(fits(&all.iter().map(|l| l.1.clone()).collect::<Vec<_>>()));
    }
    all.retain(|(id, l)| match seen {
        // in its very words: they may have been changed on another device since
        Seen::Beside(told) => told.iter().any(|(i, text)| i == id && *text == l.text),
        _ => l.shown,
    });
    Ok(all)
}

/// Of those that go with a question kept now, the ones that never did were shown beside it. (One the page
/// names that does not go stays as it is)
pub(crate) fn were_shown(d: &Device, go: &[(String, Line)]) -> Result<(), String> {
    for (id, was) in go.iter().filter(|l| !l.1.shown) {
        write(d, id, |l| l.shown |= l.text == was.text)?;
    }
    Ok(())
}

pub(crate) fn texts(go: &[(String, Line)]) -> Vec<String> {
    go.iter().map(|l| l.1.text.clone()).collect()
}

/// `what`: one of the page's `memory…` calls; each gives the lines as they are then
pub(crate) fn handle(d: &Device, what: &str, action: &Value) -> Result<Value, String> {
    let id = || action["id"].as_str().filter(|i| id_ok(i)).ok_or("which line");
    let text = || {
        let t = action["text"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            return Err("Write what to remember".to_string());
        }
        if t.chars().count() > MOST_LINE { Err(format!("A line has at most {MOST_LINE} characters")) } else { Ok(t) }
    };
    match what {
        "memoryAdd" => {
            let text = text()?;
            let all = lines(d)?;
            if all.len() >= MOST_LINES {
                return Err(format!("At most {MOST_LINES} lines are remembered. Delete one first"));
            }
            if !all.iter().any(|(_, l)| l.as_ref().is_some_and(|l| l.text == text)) {
                write(d, &new_id(), |l| *l = Line { text: text.clone(), made: now(), ..Default::default() })?;
            }
        }
        "memoryEdit" => {
            let (id, text) = (id()?, text()?);
            if !lines(d)?.iter().any(|l| l.0 == id) {
                return Err("this line is not here any more".into());
            }
            write(d, id, |l| {
                l.shown &= l.text == text;
                l.text = text.clone();
            })?;
        }
        "memoryDelete" => purge_mark(d, id()?)?,
        "memoryClear" => {
            for (id, _) in lines(d)? {
                purge_mark(d, &id)?;
            }
        }
        "memoryTo" => {
            let mut s = d.ai_load_settings().for_write(Settings::default())?;
            s.services.insert(NAME.into(), things::routes(&action["to"])?);
            s.at = now();
            d.ai_write(crate::SETTINGS, &serde_json::to_vec(&s).map_err(|e| e.to_string())?)?;
            return Ok(json!({ "settings": s, "memory": view(d)? }));
        }
        _ => return Err("not an AI action".into()),
    }
    Ok(json!({ "memory": view(d)? }))
}
