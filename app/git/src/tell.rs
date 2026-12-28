//! What the bell newly has, said outside the app too (docs/design/git.md,
//! Notifications; docs/design/notifications.md)
use crate::prelude::*;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_git::app::Action;
use commonty_shared_notify::Note;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// Each kind's switch (`git:pulls`), as the settings page lists them (git.js)
const KINDS: [&str; 7] = ["mentions", "issues", "pulls", "releases", "pushes", "runs", "stars"];
/// What was said, or was there before anything was: by this device only
const TOLD: &str = "git/~told";
const MOST: usize = 200;
/// Others' repositories tell of nothing by themselves: looked at after a
/// sync, this far apart
const APART: Duration = Duration::from_secs(120);
/// What a wider choice brings into the bell is old news
const OLD: u64 = 24 * 3600;

#[derive(Default)]
struct Telling {
    on: bool,
    again: bool,
    // the choices made here so far, and those a whole look came after: what
    // one brings into the bell is not said
    chosen: u64,
    settled: u64,
    last: Option<Instant>,
}
impl OfSitting for Telling {
    const APP: &'static str = "git";
}

/// Looks for news behind the window. `now`: something of Git's changed;
/// otherwise only when the last look is a while ago
pub fn news(device: &Device, now: bool) {
    // nothing here shows any
    if device.notes.get().is_none() || !device.app_on("git") {
        return;
    }
    let Some(sitting) = device.this_sitting() else { return };
    let begin = sitting.memory(|t: &mut Telling| {
        if t.on {
            t.again |= now;
            return false;
        }
        t.on = now || t.last.is_none_or(|l| l.elapsed() > APART);
        t.on
    });
    if begin != Some(true) {
        return;
    }
    let begun = device.behind("git", |sitting| loop {
        look(sitting);
        let again = sitting.memory(|t: &mut Telling| {
            t.last = Some(Instant::now());
            t.on = std::mem::take(&mut t.again);
            t.on
        });
        if again != Some(true) {
            return;
        }
    });
    if !begun {
        sitting.memory(|t: &mut Telling| t.on = false);
    }
}

/// The person changes what they hear of, here: told before and after it, as a
/// look may be under way
pub fn choosing(device: &Device) {
    if let Some(s) = device.this_sitting() {
        s.memory(|t: &mut Telling| t.chosen += 1);
    }
}

fn look(sitting: &Sitting) {
    let device = sitting.device();
    let Some(chosen) = sitting.memory(|t: &mut Telling| t.chosen) else { return };
    let mut items = Vec::new();
    let mut spaces = vec![None];
    match spaces_of(device) {
        Ok(s) => spaces.extend(s.into_iter().map(Some)),
        Err(e) => eprintln!("git: the organisations' news: {e}"),
    }
    for space in &spaces {
        match device.git_in(space.as_deref(), Action::Notifications { most: Some(MOST) }) {
            Ok(v) => items.extend(v["items"].as_array().cloned().unwrap_or_default()),
            Err(e) => eprintln!("git: what is new was not read: {e}"),
        }
    }
    let saves = device.saves("git");
    let told: Option<BTreeSet<String>> = match saves.read_here(TOLD) {
        Ok(kept) => kept.and_then(|b| serde_json::from_slice(&b).ok()),
        // said when it can be read: not all of it twice
        Err(e) => return eprintln!("git: what was told here: {e}"),
    };
    let (notes, next) = fresh(&items, told.as_ref(), commonty_git::repo::now());
    if told.as_ref() != Some(&next) {
        let kept = serde_json::to_vec(&next).map_err(|e| e.to_string()).and_then(|b| saves.keep_here(TOLD, &b).map_err(|e| e.to_string()));
        if let Err(e) = kept {
            return eprintln!("git: news waits until what was told is kept: {e}");
        }
    }
    let quiet = sitting.memory(|t: &mut Telling| t.chosen != std::mem::replace(&mut t.settled, chosen));
    if !notes.is_empty() && quiet == Some(false) {
        device.say(notes);
    }
}

// the organisations' and families' spaces
fn spaces_of(device: &Device) -> Result<Vec<String>, String> {
    let key = device.with_client(|c| Ok(c.device_key()))?;
    let records = device.users()?.access_mine(&device.account_key()?, &commonty_app_device::signin::Speak(key.as_ref()), commonty_git::repo::now())?;
    Ok(records.into_iter().map(|r| r.record).map(hex::encode).collect())
}

fn time(i: &Value) -> u64 {
    i["time"].as_u64().unwrap_or(0)
}

// (its time first: told of long ago is let go by it)
fn key(i: &Value) -> String {
    let s = |k: &str| i[k].as_str().unwrap_or_default();
    format!("{:012} {}/{} {} {} {} {}", time(i), s("owner"), s("repo"), i["number"], s("what"), s("by"), s("title"))
}

/// What of the bell's `items` is said, one for each thing it is about, and
/// what counts as said from then on. The first look says nothing
fn fresh(items: &[Value], told: Option<&BTreeSet<String>>, now: u64) -> (Vec<Note>, BTreeSet<String>) {
    let mut next: BTreeSet<String> = items.iter().map(key).collect();
    let Some(told) = told else { return (Vec::new(), next) };
    // a space that did not answer this time is not news the next time
    next.extend(told.iter().cloned());
    next = next.split_off(&format!("{:012}", now.saturating_sub(2 * OLD)));
    let mut new: Vec<&Value> = items
        .iter()
        .filter(|i| i["unread"] == true && !told.contains(&key(i)) && time(i) + OLD > now)
        .collect();
    new.sort_by_key(|i| std::cmp::Reverse(time(i)));
    let mut about = BTreeSet::new();
    let notes = new.into_iter().map(note).filter(|n| about.insert(n.id.clone())).collect();
    (notes, next)
}

fn note(i: &Value) -> Note {
    let s = |k: &str| i[k].as_str().unwrap_or_default();
    let (repo, number, what) = (format!("{}/{}", s("owner"), s("repo")), i["number"].as_u64().unwrap_or(0), s("what"));
    let pull = i["pull"] == true;
    let kind = match what {
        "ci failed" => KINDS[5],
        "starred" => KINDS[6],
        "released" => KINDS[3],
        "pushed" => KINDS[4],
        _ if s("why") == "mention" => KINDS[0],
        _ if pull => KINDS[2],
        _ => KINDS[1],
    };
    // the page's own addresses (git.js, noticeOf)
    let path = match what {
        _ if number > 0 => format!("/{repo}/{}/{number}", if pull { "pull" } else { "issues" }),
        "starred" => format!("/{repo}"),
        "released" => format!("/{repo}/releases"),
        "pushed" => format!("/{repo}/commits?ref={}", encoded(s("title"))),
        _ => format!("/{repo}/actions"),
    };
    let title = match what {
        "ci failed" => format!("{} failed", s("title")),
        "starred" => format!("{} starred {repo}", s("by")),
        "released" => format!("{} released {}", s("by"), s("title")),
        "pushed" => format!("{} pushed to {}", s("by"), s("title")),
        "opened" => format!("{} opened {} #{number}", s("by"), if pull { "a pull request," } else { "an issue," }),
        "approved" | "merged" | "closed" | "reviewed" => format!("{} {what} #{number}", s("by")),
        _ => format!("{} {what} on #{number}", s("by")),
    };
    let text = match (number, s("text")) {
        (0, "") => repo.clone(),
        (0, t) => format!("{repo}: {t}"),
        (_, "") => format!("{repo} #{number}: {}", s("title")),
        (_, t) => format!("{repo} #{number} {}: {t}", s("title")),
    };
    Note { app: "git", kind, id: format!("{repo} {number} {}", if number > 0 { "" } else { what }), title, text, place: json!({ "to": path }) }
}

fn encoded(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(number: u64, what: &str, time: u64) -> Value {
        json!({ "owner": "ann", "repo": "garden", "number": number, "pull": number == 2, "title": if number > 0 { "Beans" } else { "wip/beans" },
            "what": what, "by": "ravi", "time": time, "text": if what == "commented" { "How many?" } else { "" }, "why": "yours", "unread": true })
    }

    #[test]
    fn each_is_said_once_and_the_first_look_says_nothing() {
        let now = 1_000_000;
        let one = [item(1, "opened", now - 50)];
        let (said, told) = fresh(&one, None, now);
        assert!(said.is_empty());
        assert!(fresh(&one, Some(&told), now).0.is_empty());

        // two of one thread are one note, the newest
        let more = [item(1, "commented", now - 5), item(1, "commented", now - 9), item(2, "merged", now - 7), item(0, "pushed", now - 8), one[0].clone()];
        let (said, next) = fresh(&more, Some(&told), now);
        let shown: Vec<_> = said.iter().map(|n| (n.kind, n.title.as_str(), n.text.as_str(), n.place["to"].as_str().unwrap())).collect();
        assert_eq!(shown, [
            ("issues", "ravi commented on #1", "ann/garden #1 Beans: How many?", "/ann/garden/issues/1"),
            ("pulls", "ravi merged #2", "ann/garden #2: Beans", "/ann/garden/pull/2"),
            ("pushes", "ravi pushed to wip/beans", "ann/garden", "/ann/garden/commits?ref=wip%2Fbeans"),
        ]);
        // nothing answered for a while, then all is there again
        let (_, next) = fresh(&[], Some(&next), now);
        assert!(fresh(&more, Some(&next), now).0.is_empty());
    }

    #[test]
    fn what_was_read_or_is_old_is_not_said_and_long_ago_is_let_go() {
        let now = 10_000_000;
        let read = json!({ "unread": false, "time": now, "what": "opened", "number": 3 });
        let (said, told) = fresh(&[read, item(1, "opened", now - OLD - 1)], Some(&BTreeSet::new()), now);
        assert!(said.is_empty());
        assert_eq!(told.len(), 2);
        assert!(fresh(&[], Some(&told), now + 3 * OLD).1.is_empty());
    }
}
