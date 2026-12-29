//! A chat shared with a family or an organisation: a copy of it, an ordinary
//! file of that space, put there as Files puts one (docs/design/ai.md, Sharing
//! a chat). It is shown before it goes: who can read it, and what is in it.
use crate::{change, files, now, still_there, AiDevice};
use commonty_ai::chat::{id_ok, meta_path, title_of, Meta};
use commonty_ai::provenance::hash;
use commonty_ai::share::{text, Copy, Holds};
use commonty_app_device::device::Device;
use commonty_accounts_worker::content::Namespace;
use serde_json::{json, Value};

const AGAIN: &str = "The chat, the space or who can read it has changed meanwhile. Look at it again";

const UNREAD: &str = "The shared copy can't be read just now, or is still being sent. Look at it again";

struct Now {
    text: String,
    holds: Holds,
    name: String,
    /// "new", "update"; "changed", "gone": somebody else had the copy, so a new one is made
    state: &'static str,
    last: Option<Copy>,
    /// where the copy is, of an "update"
    at: Option<Namespace>,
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
    // what waits here to be sent, and the space as it is now: its list here may be older
    let mut there: Vec<_> = d.space_things(space)?.into_iter().filter(|t| t.unsent).collect();
    there.extend(d.shared_things(space)?);
    let last = meta.shared.into_iter().find(|s| s.space == space);
    let (state, at) = match &last {
        None => ("new", None),
        Some(l) => match there.iter().find(|t| t.name == l.name && (l.thing.is_none() || t.namespace == l.thing)) {
            None => ("gone", None),
            // not known to be the one put there: never taken for it
            Some(t) => {
                let thing = t.namespace.as_ref().filter(|_| !t.unsent).ok_or(UNREAD)?;
                let at = d.shared_namespaces(space, commonty_accounts_core::access::Service::Files)?.into_iter().find(|n| n.thing == *thing).ok_or(UNREAD)?;
                let bytes = d.with_shared(at.clone(), false, |c| c.get(&l.name)).map_err(|e| {
                    eprintln!("a shared chat's copy: {e}");
                    UNREAD
                })?;
                // (what goes now is there already where only the answer to its save was lost)
                if hash(&bytes) == l.sum || bytes == text.as_bytes() { ("update", Some(at)) } else { ("changed", None) }
            }
        },
    };
    let name = match &last {
        Some(l) if state == "update" => l.name.clone(),
        _ => {
            let had: std::collections::HashSet<String> = there.iter().map(|t| t.name.to_lowercase()).collect();
            files::free(&format!("{title}.md"), |n| had.contains(&n.to_lowercase()))
        }
    };
    Ok(Now { text, holds, name, state, last, at })
}

/// A new copy, an item of its own: never over a file that somebody made under the same name since it was looked for.
/// Where one did, it gets another name. Says where it is, and its name
pub fn beside(d: &Device, space: &str, name: &str, text: &str) -> Result<(Namespace, String), String> {
    let at = d.create_shared_namespace(space, "files")?;
    d.with_shared(at.clone(), true, |c| {
        c.put(name, text.as_bytes(), now())?;
        c.commit().map(drop)
    })?;
    // it is there: what fails from here on does not make a second one
    let had: Vec<_> = d.shared_things(space).unwrap_or_default().into_iter().filter(|t| t.namespace.as_ref() != Some(&at.thing)).map(|t| t.name.to_lowercase()).collect();
    if !had.contains(&name.to_lowercase()) {
        return Ok((at, name.into()));
    }
    let free = files::free(name, |n| had.contains(&n.to_lowercase()));
    let moved = d.with_shared(at.clone(), true, |c| {
        c.rename(name, &free)?;
        c.commit().map(drop)
    });
    match moved {
        Ok(()) => Ok((at, free)),
        Err(e) => {
            eprintln!("a shared chat's copy keeps a name that another file has: {e}");
            Ok((at, name.into()))
        }
    }
}

/// The new words on the copy `last`, only while it is still what was put there: read and written in one step, so
/// that what somebody saves meanwhile is never written over
pub fn over(d: &Device, at: &Namespace, last: &Copy, text: &str) -> Result<(), String> {
    d.with_shared(at.clone(), true, |c| {
        let there = c.get(&last.name)?;
        if hash(&there) != last.sum && there != text.as_bytes() {
            return Err(AGAIN.into());
        }
        c.put(&last.name, text.as_bytes(), now())?;
        // refused if anything there moved since it was read
        c.commit().map(drop)
    })
    .map_err(|e| {
        if e == AGAIN {
            return e;
        }
        eprintln!("a shared chat's copy, not updated: {e}");
        UNREAD.into()
    })
}

/// `shareSee`: who could read the copy and what is in it, with `seen`, which
/// `share` is given back: it puts there what was shown, and nothing that came since.
/// Neither before files can go into a shared space (`space_writes`)
pub fn handle(d: &Device, what: &str, action: &Value) -> Result<Value, String> {
    if !d.space_writes() {
        return Err("A chat cannot be shared with a space in this version".into());
    }
    let chat = action["chat"].as_str().filter(|c| id_ok(c)).ok_or("which chat")?;
    let space = action["space"].as_str().filter(|s| s.len() == 64).ok_or("which space")?;
    let n = look(d, chat, action["leaf"].as_str(), space)?;
    let to = d.shared_readers(space, std::slice::from_ref(&n.name))?.into_iter().next().map(|(_, who)| who).unwrap_or_default();
    let seen = hash(serde_json::to_string(&json!([n.text, n.name, n.state, to])).unwrap_or_default().as_bytes());
    let same = n.last.as_ref().is_some_and(|l| n.state == "update" && l.sum == hash(n.text.as_bytes()));
    if what == "shareSee" {
        return Ok(json!({ "seen": seen, "name": n.name, "state": n.state, "same": same, "at": n.last.map(|l| l.at), "holds": n.holds,
            "readers": to.iter().map(|w| &w.0).collect::<Vec<_>>(), "change": to.iter().filter(|w| w.1).map(|w| &w.0).collect::<Vec<_>>() }));
    }
    if action["seen"].as_str() != Some(&seen) {
        return Err(AGAIN.into());
    }
    // a new copy goes under a name that is free there at this moment, never over another's file
    if n.state != "update" && d.shared_things(space)?.iter().any(|t| t.name.eq_ignore_ascii_case(&n.name)) {
        return Err(AGAIN.into());
    }
    let (at, name) = match (n.at, &n.last) {
        (Some(at), Some(last)) => {
            over(d, &at, last, &n.text)?;
            (at, n.name)
        }
        _ => beside(d, space, &n.name, &n.text)?,
    };
    let copy = Copy { space: space.into(), thing: Some(at.thing), name: name.clone(), sum: hash(n.text.as_bytes()), size: n.text.len() as u64, at: now() };
    change(d, &meta_path(chat).ok_or("which chat")?, Meta::parse, |a, b| Meta::merge(&a, &b), serde_json::to_vec, |m| {
        m.shared.retain(|s| s.space != copy.space);
        m.shared.push(copy.clone());
        m.at = now().max(m.at);
    })?;
    Ok(json!({ "name": name, "meta": d.ai_meta(chat) }))
}
