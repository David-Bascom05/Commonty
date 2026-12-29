//! A chat shared with a family or an organisation: a copy of it, an ordinary
//! file of that space, put there through the queue Files' own go by
//! (docs/design/ai.md, Sharing a chat). It is shown before it goes: who can
//! read it, and what is in it. Kept here once it is pressed, and sent by itself.
use crate::{change, files, still_there, AiDevice};
use commonty_ai::chat::{id_ok, meta_path, title_of, Meta};
use commonty_ai::provenance::hash;
use commonty_ai::share::{text, Copy, Holds};
use commonty_app_device::away;
use commonty_app_device::device::Device;
use serde_json::{json, Value};

struct Now {
    text: String,
    holds: Holds,
    name: String,
    /// "new", "update"; "changed": somebody else wrote in the copy; "gone":
    /// it is not there. As far as is known here: what it goes over is found
    /// out as it is sent
    state: &'static str,
    /// it has everything in this chat already
    same: bool,
    last: Option<Copy>,
}

fn look(d: &Device, chat: &str, leaf: Option<&str>, space: &str) -> Result<Now, String> {
    still_there(d, chat)?;
    let c = d.ai_chat(chat)?;
    let leaf = match leaf {
        Some(l) => c.records.get(l).ok_or("this message is not here any more")?.id.clone(),
        None => c.latest_leaf().ok_or("nothing is in this chat yet")?.id.clone(),
    };
    let meta = d.ai_load_meta(chat).for_write(Meta::default())?;
    let path = c.path(&leaf);
    // the chat's own title may be a first question that was edited since: only this branch's words go
    let title = if meta.named { meta.title.clone() } else { title_of(&path) };
    let (text, holds) = text(&title, &d.username()?, &path);
    if holds.messages == 0 {
        return Err("nothing is in this chat yet".into());
    }
    let last = meta.shared.into_iter().find(|s| s.space == space && s.thing.is_some());
    let (mut state, mut name) = ("new", None);
    if let Some((l, thing)) = last.as_ref().and_then(|l| Some((l, l.thing.as_deref()?))) {
        let item = d.space_item(space, thing)?;
        // it has the time it was saved with, under whichever name it got there
        let mine = item.files.iter().find(|f| f.2 == l.at).map(|f| f.0.clone());
        state = match item.files.iter().find(|f| f.0 == l.name) {
            _ if mine.is_some() || item.waits || item.refused.is_some() => "update",
            // the list here may be older than the copy
            Some(f) if f.2 < l.at => "update",
            Some(_) => "changed",
            None => "gone",
        };
        name = Some(mine.unwrap_or_else(|| l.name.clone()));
    }
    let same = state == "update" && last.as_ref().is_some_and(|l| l.sum == hash(text.as_bytes()));
    let name = name.unwrap_or_else(|| {
        // as far as is known here: one that is there as it is sent keeps its name too
        let had: std::collections::HashSet<String> = d.space_things(space).unwrap_or_default().into_iter().map(|t| t.name.to_lowercase()).collect();
        files::free(&format!("{title}.md"), |n| had.contains(&n.to_lowercase()))
    });
    Ok(Now { text, holds, name, state, same, last })
}

/// `shares`: the chat's copies that a space refused, and why. `shareSee`: who
/// can read the copy and what is in it, with `seen`, which `share` is given
/// back: it puts there what was shown, and nothing that came since; `again`
/// where that is another by now. `shareDrop`: a refused one is let go.
/// None before files can go into a shared space (`space_writes`)
pub fn handle(d: &Device, what: &str, action: &Value) -> Result<Value, String> {
    if !d.space_writes() {
        return Err("A chat cannot be shared with a space in this version".into());
    }
    let chat = action["chat"].as_str().filter(|c| id_ok(c)).ok_or("which chat")?;
    if what == "shares" {
        let all = d.ai_load_meta(chat).for_write(Meta::default())?.shared.into_iter().filter_map(|s| {
            let why = d.space_item(&s.space, s.thing.as_deref()?).ok()?.refused?;
            Some(json!({ "space": s.space, "why": why }))
        });
        return Ok(json!({ "refused": all.collect::<Vec<_>>() }));
    }
    let space = action["space"].as_str().filter(|s| s.len() == 64).ok_or("which space")?;
    if what == "shareDrop" {
        return let_go(d, chat, space);
    }
    let n = look(d, chat, action["leaf"].as_str(), space)?;
    let thing = n.last.as_ref().and_then(|l| l.thing.as_deref());
    let to = d.space_people("ai", space, thing).map_err(|e| if away::for_now(&e) { "Who can read it is not known on this device yet. Connect once to see it".into() } else { e })?;
    let seen = hash(serde_json::to_string(&json!([n.text, n.name, n.state, to])).unwrap_or_default().as_bytes());
    if what == "shareSee" {
        return Ok(json!({ "seen": seen, "name": n.name, "state": n.state, "same": n.same, "at": n.last.map(|l| l.at), "holds": n.holds,
            "readers": to.iter().map(|w| &w.0).collect::<Vec<_>>(), "change": to.iter().filter(|w| w.1).map(|w| &w.0).collect::<Vec<_>>() }));
    }
    if action["seen"].as_str() != Some(&seen) {
        return Ok(json!({ "again": true }));
    }
    let (thing, at) = match &n.last {
        Some(Copy { thing: Some(thing), sum, .. }) => {
            let over = hex::decode(sum).ok().and_then(|s| s.try_into().ok()).ok_or("the shared copy is not known")?;
            (thing.clone(), d.space_item_again("ai", space, thing, &n.name, over, n.text.as_bytes())?)
        }
        _ => d.space_item_new("ai", space, &n.name, n.text.as_bytes())?,
    };
    let copy = Copy { space: space.into(), thing: Some(thing), name: n.name.clone(), sum: hash(n.text.as_bytes()), size: n.text.len() as u64, at };
    shared(d, chat, |all| {
        all.retain(|s| s.space != copy.space);
        all.push(copy.clone());
    })?;
    Ok(json!({ "name": n.name, "meta": d.ai_meta(chat) }))
}

fn let_go(d: &Device, chat: &str, space: &str) -> Result<Value, String> {
    let meta = d.ai_load_meta(chat).for_write(Meta::default())?;
    if let Some(thing) = meta.shared.iter().find(|s| s.space == space).and_then(|s| s.thing.clone()) {
        // one that never got there is no copy; what is there stays the chat's
        let there = !d.space_item(space, &thing)?.files.is_empty();
        d.space_item_drop("ai", space, &thing)?;
        if !there {
            shared(d, chat, |all| all.retain(|s| s.space != space))?;
        }
    }
    Ok(json!({ "meta": d.ai_meta(chat) }))
}

fn shared(d: &Device, chat: &str, mut to: impl FnMut(&mut Vec<Copy>)) -> Result<(), String> {
    change(d, &meta_path(chat).ok_or("which chat")?, Meta::parse, |a, b| Meta::merge(&a, &b), serde_json::to_vec, |m| {
        to(&mut m.shared);
        m.at = crate::now().max(m.at);
    })
}
