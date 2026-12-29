//! What a person has done with mail as it comes in (docs/design/email.md,
//! Filters): mail from somebody into a folder, and the like. Kept in a synced
//! file of its own beside the list, and done once, where a message is taken
//! in and before it is in the list: every device makes the same entry of it,
//! and one that is in the list already is not looked at again.
use crate::asked::Asked;
use crate::folders::{self, Folders};
use crate::mail::message_file;
use crate::texts::Search;
use crate::{lists, records};
use commonty_app_core::commands::{MailRule, RuleKept, RuleLook};
use commonty_app_core::message;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_mail::index::{Entry, ARCHIVED, TRASHED};
use commonty_storage::merged::Mergeable;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub const RULES: &str = commonty_app_device::reads::MAIL_RULES;

const MOST: usize = 200;
const LONGEST: usize = 200;
/// messages a look at a rule shows
const SHOWN: usize = 5;

/// By id
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Rules {
    rules: BTreeMap<String, MailRule>,
}

impl Mergeable for Rules {
    fn decode(b: &[u8]) -> Option<Rules> {
        serde_json::from_slice(b).ok()
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    // what one side changed is taken; changed here and deleted there, it stays
    fn merge(base: Option<&Rules>, a: &Rules, b: &Rules) -> Rules {
        let mut rules = BTreeMap::new();
        for id in a.rules.keys().chain(b.rules.keys()) {
            let (x, y) = (a.rules.get(id), b.rules.get(id));
            let now = match base.map(|r| r.rules.get(id)) {
                Some(was) if x == was => y,
                Some(was) if y == was => x,
                _ => x.max(y),
            };
            if let Some(r) = now {
                rules.insert(id.clone(), r.clone());
            }
        }
        Rules { rules }
    }
}

#[derive(Default)]
struct Last(Option<Arc<Rules>>);

impl OfSitting for Last {
    const APP: &'static str = "mail";
}

fn read(d: &Device) -> Result<Arc<Rules>, String> {
    let r = records::record::<Rules>(d, RULES)?.unwrap_or_default();
    if let Some(s) = d.this_sitting() {
        s.memory(|l: &mut Last| l.0 = Some(r.clone()));
    }
    Ok(r)
}

// a rule with its words made ready
struct Ready {
    rule: MailRule,
    from: String,
    // the member whose whole address `from` is; "": any member
    member: Option<String>,
    to: String,
    asked: Asked,
}

// `domain`: where members have their addresses, which the list has them without
fn ready(rule: MailRule, domain: &str) -> Ready {
    let low = |s: &Option<String>| s.as_deref().unwrap_or_default().trim().to_lowercase();
    let quoted = |s: &str| s.replace('"', " ");
    let subject = low(&rule.subject);
    let mut typed = low(&rule.words);
    if !subject.is_empty() {
        typed = format!("{typed} subject:\"{}\"", quoted(&subject));
    }
    let from = low(&rule.from);
    let member = from.strip_suffix(&domain.to_lowercase()).and_then(|f| f.strip_suffix('@')).map(str::to_string);
    Ready { from, member, to: low(&rule.to), asked: Asked::of(&typed), rule }
}

// `name` in `text` as a whole: "bob" is not in "bobby", "@shop.org" is in
// "news@shop.org"
fn says(text: &str, name: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '+');
    let text = text.to_lowercase();
    text.match_indices(name).any(|(at, _)| {
        (name.starts_with('@') || !text[..at].chars().next_back().is_some_and(part)) && !text[at + name.len()..].chars().next().is_some_and(part)
    })
}

impl Ready {
    // the words only the message's text can say, a bit each; None: not this one
    fn left(&self, e: &Entry) -> Option<u32> {
        let short = |a: &str| a.to_lowercase();
        let mine = short(&e.to) == self.to || self.to.split_once('@').is_some_and(|(name, _)| !e.to.contains('@') && short(&e.to) == name);
        let theirs = (e.member || e.from_removed_device()) && self.member.as_ref().is_some_and(|m| m.is_empty() || *m == short(&e.from));
        let is = !e.sent
            && (self.from.is_empty() || theirs || says(&e.from, &self.from) || says(&e.from_address, &self.from))
            && (self.to.is_empty() || mine)
            && (!self.rule.file || e.attachments > 0);
        is.then(|| self.asked.left(e)).flatten()
    }

    fn act(&self, e: &mut Entry, there: &Folders) {
        let r = &self.rule;
        // a sender nobody vouches for can write any name: that is never a way
        // round the spam filter. And what the person marked stands
        if r.not_spam && e.spam == Some(true) && e.labels.iter().any(|l| l == "filtered") && !e.unverified && e.checks.dmarc == "pass" {
            e.spam = None;
            e.labels.retain(|l| l != "filtered");
        }
        let names = there.names();
        let folder = r.folder.as_deref().and_then(|f| there.now(f));
        if let Some(to) = folder {
            e.labels.retain(|l| l != ARCHIVED && !names.contains(l));
            e.labels.extend([ARCHIVED.to_string(), to]);
        } else if r.archive && !e.archived() {
            e.labels.push(ARCHIVED.into());
        }
        if let Some(l) = r.label.as_ref().filter(|l| !names.contains(*l) && !e.labels.contains(l)) {
            e.labels.push(l.clone());
        }
        e.read |= r.read;
        if r.trash && !e.trashed() {
            e.labels.push(TRASHED.into());
        }
    }
}

/// The rules made ready for what is taken in now
#[derive(Default)]
pub(crate) struct Now {
    rules: Vec<Ready>,
    folders: Arc<Folders>,
}

/// Behind the window: fetched if they are not here. Not readable now, the
/// last ones known are gone by
pub(crate) fn now(d: &Device) -> Now {
    let rules = read(d).unwrap_or_else(|e| {
        eprintln!("mail: the filters cannot be read: {e}");
        d.this_sitting().and_then(|s| s.memory(|l: &mut Last| l.0.clone())).flatten().unwrap_or_default()
    });
    if rules.rules.is_empty() {
        return Now::default();
    }
    let folders = folders::settled(d);
    Now { rules: rules.rules.values().cloned().map(|r| ready(r, &d.cfg.domain)).collect(), folders }
}

impl Now {
    /// What the rules have done with a message that has just come: each that
    /// takes it, and the first by id that names a folder names it
    pub(crate) fn act(&self, e: &mut Entry, raw: &[u8]) {
        if self.rules.is_empty() || e.sent {
            return;
        }
        let mut text = None;
        let before = e.clone();
        for r in &self.rules {
            let Some(left) = r.left(&before) else { continue };
            if left != 0 {
                let text = text.get_or_insert_with(|| message::text_of(raw).to_lowercase());
                if left & r.asked.bits(|w| text.contains(w)) != left {
                    continue;
                }
            }
            let placed = e.folder(&self.folders.names()).is_some();
            if placed && r.rule.folder.is_some() {
                let rest = Ready { rule: MailRule { folder: None, archive: false, ..r.rule.clone() }, from: String::new(), member: None, to: String::new(), asked: Asked::default() };
                rest.act(e, &self.folders);
            } else {
                r.act(e, &self.folders);
            }
        }
        e.labels.sort();
        e.labels.dedup();
    }
}

fn checked(d: &Device, mut rule: MailRule) -> Result<MailRule, String> {
    for f in [&mut rule.from, &mut rule.to, &mut rule.subject, &mut rule.words, &mut rule.label] {
        *f = f.take().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        if f.as_ref().is_some_and(|s| s.chars().count() > LONGEST || s.chars().any(char::is_control)) {
            return Err(format!("at most {LONGEST} characters each"));
        }
    }
    let r = ready(rule.clone(), &d.cfg.domain);
    if r.from.is_empty() && r.to.is_empty() && !rule.file && r.asked == Asked::default() {
        return Err("Which mail is it for?".into());
    }
    if let Some(l) = &rule.label {
        if l.len() > 40 {
            return Err("a label is 1 to 40 characters".into());
        }
        folders::labelled(d, l)?;
    }
    if let Some(f) = &rule.folder {
        rule.folder = Some(folders::settled(d).now(f).ok_or("no such folder")?);
    }
    Ok(rule)
}

fn does(r: &MailRule) -> bool {
    r.folder.is_some() || r.label.is_some() || r.archive || r.read || r.not_spam || r.trash
}

/// All of them, a folder by the name it has now
/// Whose mail goes to the Trash whatever it is (Block sender): an address, or
/// "@example.org"
pub(crate) fn blocked(d: &Device) -> Result<Vec<String>, String> {
    let any = |r: &MailRule| r.to.is_some() || r.subject.is_some() || r.words.is_some() || r.file;
    Ok(read(d)?.rules.values().filter(|r| r.trash && !any(r)).filter_map(|r| r.from.as_deref()).filter(|f| f.contains('@')).map(str::to_lowercase).collect())
}

pub(crate) fn all(d: &Device) -> Result<Vec<RuleKept>, String> {
    let there = folders::settled(d);
    let named = |r: &MailRule| MailRule { folder: r.folder.as_deref().and_then(|f| there.now(f)), ..r.clone() };
    Ok(read(d)?.rules.iter().map(|(id, r)| RuleKept { id: id.clone(), rule: named(r) }).collect())
}

pub(crate) fn save(d: &Device, id: Option<&str>, rule: MailRule) -> Result<String, String> {
    let rule = checked(d, rule)?;
    if !does(&rule) {
        return Err("What is done with it?".into());
    }
    let new = id.is_none();
    let id = match id {
        Some(id) => id.to_string(),
        None => hex::encode(commonty_mail::sealed::random_id().map_err(|e| format!("{e:?}"))?),
    };
    let mut full = false;
    records::update_seen(d, RULES, |now: Option<&Rules>, read| {
        let mut all = now.cloned().unwrap_or_default();
        // a rule has no time: of two texts of one, neither is known as the newer
        if !read && !new && !all.rules.contains_key(&id) {
            return Err(records::UNREAD.into());
        }
        all.rules.insert(id.clone(), rule);
        full = all.rules.len() > MOST;
        Ok((!full && Some(&all) != now).then_some(all))
    })?;
    if full { Err(format!("at most {MOST} filters")) } else { Ok(id) }
}

pub(crate) fn remove(d: &Device, id: &str) -> Result<(), String> {
    records::update_seen(d, RULES, |now: Option<&Rules>, read| {
        let mut all = now.cloned().unwrap_or_default();
        match all.rules.remove(id) {
            None if !read => Err(records::UNREAD.into()),
            had => Ok(had.map(|_| all)),
        }
    })
}

// the mail here that a rule takes, newest first, and how many there may be
// more: only their texts can tell, which are not on this device
fn here(d: &Device, r: &Ready) -> Result<(Vec<Entry>, usize), String> {
    let (index, _) = lists::here(d, &crate::mail::last_list(d, &d.account_key()?))?;
    let mut search = Search::of(d, &r.asked);
    let all = index.all();
    d.with_client(|c| {
        let (mut found, mut unsure) = (Vec::new(), 0);
        for e in all.into_iter().filter(|e| !e.trashed() && (e.spam != Some(true) || r.rule.not_spam)) {
            let Some(left) = r.left(e).filter(|_| !lists::gone(c, e)) else { continue };
            let file = message_file(e);
            let is = match (left, search.says(&e.id, left)) {
                (0, _) => Some(true),
                (_, Some(says)) => Some(says),
                _ if c.is_here(&file) => c.get(&file).ok().map(|raw| {
                    let text = message::text_of(&raw).to_lowercase();
                    left & r.asked.bits(|w| text.contains(w)) == left
                }),
                _ => None,
            };
            match is {
                Some(true) => found.push(e.clone()),
                Some(false) => {}
                None => unsure += 1,
            }
        }
        Ok((found, unsure))
    })
}

/// Which mail that is here already a rule would take
pub(crate) fn look(d: &Device, rule: MailRule) -> Result<RuleLook, String> {
    let (found, unsure) = here(d, &ready(checked(d, rule)?, &d.cfg.domain))?;
    let entries = found.iter().take(SHOWN).map(crate::mail::view).collect();
    Ok(RuleLook { count: found.len(), unsure, entries })
}

// what a rule changes of a message
#[derive(Clone, PartialEq)]
struct Marks {
    labels: Vec<String>,
    read: bool,
    spam: Option<bool>,
}

impl Marks {
    fn of(e: &Entry) -> Marks {
        Marks { labels: e.labels.clone(), read: e.read, spam: e.spam }
    }
}

/// The last run over the mail here, for its Undo: each message it changed as
/// it was and as it is since. Until the next one, or the lock
#[derive(Default)]
struct Ran {
    number: u64,
    changed: HashMap<String, (Marks, Marks)>,
}

impl OfSitting for Ran {
    const APP: &'static str = "mail";
}

/// Done with the mail that is here already: how much there was, and the
/// number `undo` knows it by
pub(crate) fn run(d: &Device, rule: MailRule) -> Result<(usize, u64), String> {
    let r = ready(checked(d, rule)?, &d.cfg.domain);
    let ids: std::collections::HashSet<String> = here(d, &r)?.0.into_iter().map(|e| e.id).collect();
    crate::arrived::settled(d, &ids.iter().cloned().collect::<Vec<_>>());
    let there = folders::settled(d);
    let changed = lists::change(d, |index| {
        let mut changed = HashMap::new();
        for e in index.entries.iter_mut().filter(|e| ids.contains(&e.id)) {
            let was = Marks::of(e);
            r.act(e, &there);
            e.labels.sort();
            e.labels.dedup();
            let now = Marks::of(e);
            if was != now {
                changed.insert(e.id.clone(), (was, now));
            }
        }
        Ok(changed)
    })?;
    let number = d.this_sitting().and_then(|s| {
        s.memory(|last: &mut Ran| {
            *last = Ran { number: last.number + 1, changed };
            last.number
        })
    });
    Ok((ids.len(), number.ok_or("locked")?))
}

/// That run taken back. Of a message changed again since, only what is still
/// as the run left it goes back: what the person did afterwards stands
pub(crate) fn undo(d: &Device, run: u64) -> Result<usize, String> {
    let changed = d.this_sitting().and_then(|s| s.memory(|last: &mut Ran| (last.number == run).then(|| last.changed.clone()))).ok_or("locked")?;
    let changed = changed.ok_or("This cannot be undone any more")?;
    crate::arrived::settled(d, &changed.keys().cloned().collect::<Vec<_>>());
    lists::change(d, |index| {
        let mut back = 0;
        for e in index.entries.iter_mut() {
            let Some((was, now)) = changed.get(&e.id) else { continue };
            let before = Marks::of(e);
            if e.labels == now.labels {
                e.labels.clone_from(&was.labels);
            }
            if e.read == now.read {
                e.read = was.read;
            }
            if e.spam == now.spam {
                e.spam = was.spam;
            }
            back += usize::from(before != Marks::of(e));
        }
        Ok(back)
    })
}

#[cfg(test)]
mod tests;
