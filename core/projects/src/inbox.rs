//! The window's actions for links and notifications (docs/design/projects.md,
//! Integrations and Notifications): the inbox and its states, subscriptions,
//! each person's settings, due-date alarms, links on issues and projects,
//! the pickers that make them, and following Git. Everything personal is
//! written to the person's own file, never to a team's records (P12)
use crate::links::{self, From, Link, To};
use crate::model::*;
use crate::notify::{Note, NoteKind, NoteState, Reach, Say, Scope, KINDS};
use crate::store::{Entity, Key, NOW};
use crate::workspace::Workspace;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn on(v: &Value) -> bool {
    v.get("on").and_then(|x| x.as_bool()).unwrap_or(true)
}

// a note of the inbox in words, as the inbox itself says it (inbox.js)
fn say_of(n: &Value) -> Option<Say> {
    let kind: NoteKind = serde_json::from_value(n["kind"].clone()).ok()?;
    let (by, key, title, detail) = (s(n, "byName"), s(n, "key"), s(n, "title"), s(n, "detail"));
    let project = s(n, "projectName");
    let (said, text) = match s(n, "what").as_str() {
        "assigned" => (format!("{by} assigned you {key}"), title),
        "unassigned" => (format!("{by} took you off {key}"), title),
        "mentioned" => (format!("{by} mentioned you in {}", if key.is_empty() { &project } else { &key }), detail),
        "comment" => (format!("{by} commented on {key}"), detail),
        "status" if !detail.is_empty() => (format!("{by} set {key} to {detail}"), title),
        "subIssue" if !detail.is_empty() => (format!("{by} added a sub-issue to {key}"), detail),
        "blocker" if !detail.is_empty() => (format!("{by} closed what blocked {key}"), detail),
        "reminder" => (format!("Reminder: {key}"), title),
        "passed" if detail.is_empty() => (format!("{by} handed {key} back"), title),
        "passed" => (format!("{by} passed {key} on to {detail}"), title),
        "triage" => (format!("{by} filed {key} for triage"), title),
        "update" => (format!("{by} posted an update on {project}"), detail),
        "answered" => (format!("{by} answered an update on {project}"), detail),
        _ => (format!("{by} changed {key}"), title),
    };
    let from = json!({ "kind": "inbox" });
    let place = match (n["issue"].as_str(), n["project"].as_str()) {
        (Some(i), _) => json!({ "kind": "issue", "id": i, "from": from }),
        (None, Some(p)) => json!({ "kind": "project", "team": n["team"], "project": p, "from": from }),
        (None, None) => from,
    };
    // one line for an issue: the newest said of it
    let about = n["issue"].as_str().map_or_else(|| s(n, "id"), String::from);
    Some(Say { kind, about, title: said, text, place })
}

/// How long what is said of one issue is gathered after it was told of, in seconds
pub const TOGETHER: i64 = 300;

impl Workspace {
    pub(crate) fn handle_more(&mut self, what: &str, a: &Value, now: i64) -> Result<Value, String> {
        match what {
            "inbox" => {
                self.tick(now);
                if self.said.is_some() {
                    self.remind(now);
                }
                Ok(self.inbox(now, a.get("archived").and_then(|x| x.as_bool()).unwrap_or(false)))
            }
            "note" => self.note(a, now),
            "readAll" => {
                let ids: Vec<String> = self.personal.shown(now, false).iter().map(|(n, _)| n.id.clone()).collect();
                for id in ids {
                    self.personal.state.entry(id).or_default().read = true;
                }
                self.save_personal()?;
                Ok(self.inbox(now, false))
            }
            "subscribe" => {
                let id = s(a, "issue");
                self.find(&id)?;
                self.personal.set_sub(&id, on(a), now);
                self.save_personal()?;
                Ok(json!({ "subscribed": self.personal.subscribed(&id) }))
            }
            "subscribeProject" => {
                let id = s(a, "project");
                self.project_at(&id)?;
                self.personal.set_project_sub(&id, on(a), now);
                self.save_personal()?;
                Ok(json!({}))
            }
            "favourite" => self.favourite(a, now),
            // how a list is shown, kept for the next time it is opened
            "shape" => {
                let place = s(a, "place");
                if place.is_empty() || place.len() > 300 {
                    return Err("no such place".into());
                }
                let of = a.get("shape").cloned().unwrap_or(Value::Null);
                let word = |k: &str| Some(s(&of, k)).filter(|w| w.len() <= 200).ok_or("too long");
                let filter = s(&of, "filter");
                if filter.len() > 2000 {
                    return Err("too long".into());
                }
                let hide = of.get("hide").and_then(|h| h.as_array()).into_iter().flatten().filter_map(|h| h.as_str()).filter(|h| h.len() <= 40).take(20).map(String::from).collect();
                let shape = crate::model::View { layout: word("layout")?, group: word("group")?, swimlane: word("lanes")?, order: word("order")?, filter, hide, ..Default::default() };
                // the groups folded to their heads, by what the list is grouped by
                let mut shape = shape;
                let folded: serde_json::Map<String, Value> = of.get("folded").and_then(|f| f.as_object()).into_iter().flatten().filter(|(by, _)| by.len() <= 40).take(20).filter_map(|(by, keys)| {
                    let keys: Vec<&str> = keys.as_array()?.iter().filter_map(|k| k.as_str()).filter(|k| k.len() <= 200).take(200).collect();
                    (!keys.is_empty()).then(|| (by.clone(), json!(keys)))
                }).collect();
                shape.more.insert(crate::notify::FOLDED.into(), folded.into());
                let at = self.personal.set_shape(&place, shape, now);
                self.save_personal()?;
                Ok(json!({ "at": at }))
            }
            // words begun and not sent, kept until they are
            "draft" => {
                let (of, words) = (s(a, "of"), a.get("words").cloned().unwrap_or(Value::Null));
                if of.is_empty() || of.len() > 200 || !(words.is_null() || words.is_string() || words.is_object()) {
                    return Err("not a draft".into());
                }
                let at = self.personal.set_draft(&of, words, now)?;
                self.save_personal()?;
                Ok(json!({ "at": at }))
            }
            // told of an issue again at a time, or not any more
            "remind" => {
                let (id, at) = (s(a, "id"), a.get("at").and_then(|t| t.as_i64()));
                self.find(&id)?;
                if at.is_some_and(|t| t <= now || t > now + 5 * 366 * 86_400) {
                    return Err("Choose a time that is still to come".into());
                }
                self.personal.set_reminder(&id, at, now);
                self.save_personal()?;
                Ok(json!({ "at": at }))
            }
            "mute" => self.mute(a, now),
            "setReach" => {
                let kind: NoteKind = serde_json::from_value(a.get("kind").cloned().unwrap_or(Value::Null)).map_err(|_| "not a kind of notification")?;
                let reach: Reach = serde_json::from_value(a.get("reach").cloned().unwrap_or(Value::Null)).map_err(|_| "off, inbox or popup")?;
                self.personal.settings.reach.insert(kind, reach);
                self.personal.settings.changed(now);
                self.save_personal()?;
                Ok(self.notify_settings())
            }
            "notifySettings" => Ok(self.notify_settings()),
            "alarms" => Ok(self.alarms(now)),
            "issueLinks" => self.issue_links(&s(a, "id")),
            "projectLinks" => self.project_links(&s(a, "id")),
            "link" => self.link(a, now),
            "unlink" | "setCloses" => {
                let id = s(a, "id");
                let t = self.teams.iter().position(|e| links::links(&e.team).iter().any(|l| l.id == id)).ok_or("no such link")?;
                let w = if what == "unlink" {
                    (Key::new(Entity::Link, &id, "removed"), json!(true))
                } else {
                    (Key::new(Entity::Link, &id, "closes"), json!(a.get("closes").and_then(|c| c.as_bool()).unwrap_or(false)))
                };
                self.write(t, now, vec![w]);
                Ok(json!({}))
            }
            "gitRepos" => Ok(json!({ "repos": self.git.repos().into_iter().map(|r| json!({ "id": r.id, "name": r.name })).collect::<Vec<_>>() })),
            "gitPulls" => self.git_pulls(a),
            "gitIssues" => {
                let (t, i) = self.issue_ref(&s(a, "issue")).ok_or("no such issue")?;
                let mut out = vec![];
                for r in links::acting(&links::links(&self.teams[t].team), &i) {
                    let Some(repo) = self.git.repo(&r) else { continue };
                    for g in self.git.issues(&r) {
                        out.push(json!({ "repo": r, "repoName": repo.name, "number": g.number, "title": g.title, "open": g.open }));
                    }
                }
                Ok(json!({ "issues": out }))
            }
            "library" => Ok(json!({ "items": self.library.offer().into_iter().filter(|x| x.1.to_lowercase().contains(&s(a, "text").to_lowercase())).map(|(id, title, kind)| json!({ "id": id, "title": title, "kind": kind })).collect::<Vec<_>>() })),
            "pickIssues" => Ok(self.pick_issues(&s(a, "text"))),
            "linkedFromGit" => Ok(self.linked_from_git(a)),
            "linkFromGit" => self.link_from_git(a, now),
            "gitFollow" => {
                let t = self.at(&s(a, "team"))?;
                Ok(json!(links::follow_of(&self.teams[t].team)))
            }
            "setGitFollow" => {
                let t = self.at(&s(a, "team"))?;
                let field = match s(a, "step").as_str() {
                    "pushed" => "gitPushed",
                    "review" => "gitReview",
                    "merged" => "gitMerged",
                    _ => return Err("pushed, review or merged".into()),
                };
                self.write(t, now, vec![(Key::new(Entity::Team, "", field), json!(on(a)))]);
                Ok(json!(links::follow_of(&self.teams[t].team)))
            }
            "followGit" => {
                self.sync_git(now);
                Ok(json!({}))
            }
            "mergedHere" => self.merged_here(a, now),
            "previews" => Ok(json!({ "previews": std::mem::take(&mut self.outbox) })),
            other => self.handle_extra(other, a, now),
        }
    }

    /// Written to where the file is kept; Err (and nothing shown as saved)
    /// when it could not be, or when the file on hand could not be read and
    /// so must not be written over. A change that could not be written is
    /// tried again at the next notice
    pub(crate) fn save_personal(&mut self) -> Result<(), String> {
        if self.personal_unread {
            return Err("your notification file could not be read, so it is left as it is".into());
        }
        let b = self.personal.to_bytes();
        match self.personal_file.save(b) {
            Ok(()) => {
                self.personal_unsaved = false;
                Ok(())
            }
            Err(e) => {
                self.personal_unsaved = true;
                Err(e)
            }
        }
    }

    /// The person's file read back from where it is kept
    pub fn load_personal(&mut self) -> Result<(), String> {
        let read = self.personal_file.load().and_then(|b| match b {
            Some(b) => crate::notify::Personal::from_bytes(&b).map(Some),
            None => Ok(None),
        });
        match read {
            Ok(Some(p)) => {
                self.personal = p;
                self.personal_unread = false;
                Ok(())
            }
            Ok(None) => {
                self.personal_unread = false;
                Ok(())
            }
            Err(e) => {
                // never taken as empty and written over
                self.personal_unread = true;
                Err(e)
            }
        }
    }

    /// What another device put in the file, taken in beside what is held
    pub fn merge_personal(&mut self) -> Result<(), String> {
        let held = std::mem::take(&mut self.personal);
        let read = self.load_personal();
        self.personal.merge(&held);
        read
    }

    fn project_at(&self, id: &str) -> Result<usize, String> {
        self.teams.iter().position(|e| e.team.projects().iter().any(|p| p.id == id)).ok_or_else(|| "no such project".to_string())
    }

    /// `teams` were just shared with the person: the first look at one of them
    /// says what they were given in it
    pub fn given(&mut self, teams: impl IntoIterator<Item = String>) {
        for t in teams {
            self.seen.entry(t).or_default().given = true;
        }
    }

    /// What every team's merged changes tell the person since last looked
    pub fn notice(&mut self) {
        let mut changed = false;
        let mut away: Vec<HashSet<String>> = self.teams.iter().map(|e| e.team.moved().filter(|i| self.leads(i) != **i).map(String::from).collect()).collect();
        for (t, e) in self.teams.iter().enumerate() {
            let seen = self.seen.entry(e.team.id.clone()).or_default();
            seen.away = std::mem::take(&mut away[t]);
            let before = self.personal.inbox.len();
            let subs = self.personal.subs.len();
            crate::notify::scan(&e.team, &e.me, seen, &mut self.personal);
            changed |= self.personal.inbox.len() != before || self.personal.subs.len() != subs;
        }
        if changed || self.personal_unsaved {
            let _ = self.save_personal();
        }
    }

    /// What came into the inbox since the last look and is to be told outside
    /// the app too, each once. The first look tells nothing: what was there
    /// waits in the inbox. Of one issue one thing is told: comments and
    /// statuses that follow within `TOGETHER` wait and are told as one
    pub fn to_say(&mut self, now: i64) -> Vec<Say> {
        let ids = |w: &Workspace| w.personal.inbox.iter().map(|n| n.id.clone()).collect::<HashSet<String>>();
        if self.said.is_none() {
            self.said = Some(ids(self));
        }
        self.notice();
        self.remind(now);
        let held = ids(self);
        let before = self.said.replace(held).unwrap_or_default();
        self.told_at.retain(|_, at| now < *at + TOGETHER);
        if self.untold.is_empty() && self.personal.inbox.iter().all(|n| before.contains(&n.id)) {
            return vec![];
        }
        let inbox = self.inbox(now, false);
        let new = |n: &&Value| n["popup"] == true && n["read"] == false && (!before.contains(&s(n, "id")) || self.untold.contains(&s(n, "id")));
        // the oldest first: of one issue's the last said stands
        let mut of: Vec<(String, Vec<(String, Say)>)> = vec![];
        for n in inbox["notes"].as_array().into_iter().flatten().rev().filter(new) {
            let Some(say) = say_of(n) else { continue };
            match of.iter_mut().find(|o| o.0 == say.about) {
                Some(o) => o.1.push((s(n, "id"), say)),
                None => of.push((say.about.clone(), vec![(s(n, "id"), say)])),
            }
        }
        self.untold.clear();
        let mut out = vec![];
        for (about, all) in of {
            // what is for the person themselves never waits
            if self.told_at.contains_key(&about) && all.iter().all(|a| a.1.kind.joins()) {
                self.untold.extend(all.into_iter().map(|a| a.0));
                continue;
            }
            let more = all.len() - 1;
            let at = all.iter().rposition(|a| !a.1.kind.joins()).unwrap_or(more);
            let mut say = all.into_iter().nth(at).expect("one of them").1;
            if more > 0 {
                say.text = format!("{} · {more} more", say.text);
            }
            if say.place["kind"] == "issue" {
                self.told_at.insert(about, now);
            }
            out.push(say);
        }
        out
    }

    // a reminder whose time has come goes into the inbox, on each device as the
    // same note. Not before the first look for what is to be told: it is new
    fn remind(&mut self, now: i64) {
        let me = self.me.clone();
        let mut some = false;
        for (id, at) in self.personal.due_reminders(now) {
            let Some((t, i)) = self.issue_ref(&id).filter(|(_, i)| !i.deleted) else { continue };
            self.personal.add(Note {
                id: crate::notify::reminder_id(&id, at), kind: NoteKind::Due, what: "reminder".into(), team: self.teams[t].team.id.clone(), project: i.project,
                issue: Some(id), by: me.clone(), at, detail: String::new(), popup: true, more: Default::default(),
            });
            some = true;
        }
        if some {
            let _ = self.save_personal();
        }
    }

    /// The next time a reminder, or what waits of an issue told of, is to be told
    pub fn next_to_say(&self, now: i64) -> Option<i64> {
        let waits = self.personal.inbox.iter().filter(|n| self.untold.contains(&n.id)).filter_map(|n| Some(self.told_at.get(n.issue.as_ref()?)? + TOGETHER));
        self.personal.reminders().map(|r| r.1).chain(waits).filter(|t| *t > now).min()
    }

    /// The person's open issues due on `day`, to be told that day
    pub fn due_on(&self, day: crate::date::Date, now: i64) -> Vec<(String, Say)> {
        let alarms = self.alarms(now);
        let day = json!(day);
        let of = |a: &Value| {
            let id = s(a, "issue");
            let title = format!("{} is due today", s(a, "key"));
            (id.clone(), Say { kind: NoteKind::Due, about: id.clone(), title, text: s(a, "title"), place: json!({ "kind": "issue", "id": id }) })
        };
        alarms["alarms"].as_array().into_iter().flatten().filter(|a| a["due"] == day && a["popup"] == true).map(of).collect()
    }

    /// Git's records this device holds, followed: links for the issues
    /// linked repositories name and the statuses they move to (P8, P9).
    /// Only with Write, signed as this person's own
    pub fn sync_git(&mut self, now: i64) {
        let git = self.git.clone();
        for t in 0..self.teams.len() {
            if !Arc::ptr_eq(self.teams[t].team.git(), &git) {
                self.teams[t].team.set_git(git.clone());
            }
            let (rung, _) = self.teams[t].team.rung_of(&self.teams[t].me, NOW);
            if rung < Rung::Write || self.teams[t].team.access().kind(&self.teams[t].me) == Kind::Guest {
                continue;
            }
            // links first; the statuses of what they link on the second pass
            for _ in 0..2 {
                let w = links::git_writes(&self.teams[t].team, git.as_ref());
                if w.is_empty() {
                    break;
                }
                self.write(t, now, w);
            }
        }
    }

    fn issue_ref(&self, issue: &str) -> Option<(usize, Issue)> {
        let t = self.find(issue).ok()?;
        Some((t, self.teams[t].team.issue(issue)?))
    }

    // an issue's status as its list shows it: `later` for a started one past
    // the first of them
    fn standing(&self, t: usize, i: &Issue) -> Value {
        let all = self.teams[t].team.statuses();
        let first = all.iter().find(|x| x.kind == StatusKind::Started).map(|x| &x.id);
        all.iter().find(|x| x.id == i.status).map_or(Value::Null, |x| json!({ "name": x.name, "kind": x.kind, "later": x.kind == StatusKind::Started && first != Some(&x.id) }))
    }

    fn inbox(&self, now: i64, archived: bool) -> Value {
        let told = |(n, st): (&Note, NoteState)| {
            let team = self.teams.iter().find(|e| e.team.id == n.team).map(|e| &e.team);
            let issue = n.issue.as_ref().and_then(|i| self.issue_ref(i));
            let project = n.project.as_ref().and_then(|p| team.and_then(|t| t.projects().into_iter().find(|x| &x.id == p)));
            let detail = match n.what.as_str() {
                "status" => team.and_then(|t| t.statuses().into_iter().find(|x| x.id == n.detail)).map(|x| x.name).unwrap_or_default(),
                "passed" if !n.detail.is_empty() => self.name_of(&n.detail),
                "subIssue" | "blocker" => self.issue_ref(&n.detail).map(|(t, i)| format!("{} {}", self.key(t, &i), i.title)).unwrap_or_default(),
                _ => n.detail.clone(),
            };
            json!({
                "id": n.id, "kind": n.kind, "what": n.what, "team": n.team, "teamName": team.map(|t| t.settings().name),
                "issue": n.issue, "key": issue.as_ref().map(|(t, i)| self.key(*t, i)), "title": issue.as_ref().map(|(_, i)| i.title.clone()),
                "status": issue.as_ref().map(|(t, i)| self.standing(*t, i)),
                "project": n.project, "projectName": project.map(|p| p.name), "by": n.by, "byName": self.name_of(&n.by),
                "at": n.at, "detail": detail, "popup": n.popup, "read": st.read, "snoozed": st.snoozed, "archived": st.archived,
            })
        };
        let notes: Vec<Value> = self.personal.shown(now, archived).into_iter().map(told).collect();
        let later: Vec<Value> = if archived { vec![] } else { self.personal.snoozed(now).into_iter().map(told).collect() };
        json!({ "notes": notes, "later": later, "unread": self.personal.unread(now) })
    }

    fn note(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let ids: Vec<String> = match a.get("ids").and_then(|v| v.as_array()) {
            Some(l) => l.iter().filter_map(|x| x.as_str().map(String::from)).take(MAX_PICK).collect(),
            None => vec![s(a, "id")],
        };
        for id in &ids {
            if !self.personal.inbox.iter().any(|n| &n.id == id) {
                return Err("no such notification".into());
            }
        }
        for id in ids {
            let st = self.personal.state.entry(id).or_default();
            match s(a, "action").as_str() {
                "read" => st.read = true,
                "unread" => st.read = false,
                "archive" => {
                    st.archived = true;
                    st.read = true;
                }
                "unarchive" => st.archived = false,
                "snooze" => {
                    let until = a.get("until").and_then(|u| u.as_i64()).unwrap_or(now + 3 * 3600);
                    st.snoozed = Some(until.clamp(now, now + 365 * 86_400));
                }
                "unsnooze" => st.snoozed = None,
                _ => return Err("read, unread, archive, unarchive, snooze or unsnooze".into()),
            }
        }
        self.save_personal()?;
        Ok(self.inbox(now, a.get("archived").and_then(|x| x.as_bool()).unwrap_or(false)))
    }

    fn mute(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let scope: Scope = serde_json::from_value(a.get("scope").cloned().unwrap_or(Value::Null)).map_err(|_| "a team, project or issue")?;
        match &scope {
            Scope::Team(t) => self.at(t).map(|_| ())?,
            Scope::Project(p) => self.project_at(p).map(|_| ())?,
            Scope::Issue(i) => self.find(i).map(|_| ())?,
        }
        let kind: Option<NoteKind> = match a.get("kind").filter(|k| !k.is_null()) {
            Some(k) => Some(serde_json::from_value(k.clone()).map_err(|_| "not a kind of notification")?),
            None => None,
        };
        let st = &mut self.personal.settings;
        match (kind, on(a)) {
            (None, true) => {
                st.muted.insert(scope);
            }
            (None, false) => {
                st.muted.remove(&scope);
            }
            (Some(k), true) => {
                st.off.insert((scope, k));
            }
            (Some(k), false) => {
                st.off.remove(&(scope, k));
            }
        }
        st.changed(now);
        self.save_personal()?;
        Ok(self.notify_settings())
    }

    fn scope_name(&self, sc: &Scope) -> String {
        match sc {
            Scope::Team(t) => self.teams.iter().find(|e| &e.team.id == t).map(|e| e.team.settings().name).unwrap_or_else(|| "A team".into()),
            Scope::Project(p) => self.teams.iter().flat_map(|e| e.team.projects()).find(|x| &x.id == p).map(|x| x.name).unwrap_or_else(|| "A project".into()),
            Scope::Issue(i) => self.issue_ref(i).map(|(t, x)| format!("{} {}", self.key(t, &x), x.title)).unwrap_or_else(|| "An issue".into()),
        }
    }

    fn notify_settings(&self) -> Value {
        let st = &self.personal.settings;
        json!({
            "kinds": KINDS.iter().map(|k| json!({ "kind": k, "reach": st.reach_of(*k) })).collect::<Vec<_>>(),
            "muted": st.muted.iter().map(|sc| json!({ "scope": sc, "name": self.scope_name(sc) })).collect::<Vec<_>>(),
            "off": st.off.iter().map(|(sc, k)| json!({ "scope": sc, "kind": k, "name": self.scope_name(sc) })).collect::<Vec<_>>(),
            "teams": self.teams.iter().map(|e| json!({ "id": e.team.id, "name": e.team.settings().name,
                "projects": e.team.projects().into_iter().map(|p| json!({ "id": p.id, "name": p.name,
                    "subscribed": self.personal.projects.get(&p.id).map(|s| s.on).unwrap_or(p.lead.as_deref() == Some(e.me.as_str())) })).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        })
    }

    /// Due dates as local alarms: the person's open issues (assigned or
    /// subscribed) due within a week or overdue, each to ring on its day;
    /// nothing is sent
    pub fn alarms(&self, now: i64) -> Value {
        let today = crate::date::Date::from_unix(now);
        let mut out: Vec<(crate::date::Date, Value)> = Vec::new();
        for (t, e) in self.teams.iter().enumerate() {
            for i in e.team.issues() {
                let Some(due) = i.due else { continue };
                let mine = i.assignee.as_deref() == Some(e.me.as_str()) || self.personal.subscribed(&i.id);
                if !mine || i.archived.is_some() || e.team.status_kind(&i.status).is_some_and(|k| k.closed()) || due > today.add_days(7) {
                    continue;
                }
                if self.personal.settings.decide(NoteKind::Due, &e.team.id, i.project.as_deref(), Some(&i.id)) == Reach::Off {
                    continue;
                }
                out.push((due, json!({ "issue": i.id, "key": self.key(t, &i), "title": i.title, "due": due, "overdue": due < today, "status": self.standing(t, &i), "teamName": e.team.settings().name,
                                       "projectName": i.project.as_ref().and_then(|p| e.team.projects().into_iter().find(|x| &x.id == p)).map(|p| p.name),
                                       "popup": self.personal.settings.reach_of(NoteKind::Due) == Reach::Popup })));
            }
        }
        out.sort_by_key(|x| x.0);
        json!({ "alarms": out.into_iter().map(|x| x.1).collect::<Vec<_>>() })
    }

    // ---- links ----

    fn links_json(&self, ls: &[Link]) -> Vec<Value> {
        let mut out: Vec<Value> = ls.iter().map(|l| {
            let mut v = links::shown(l, self.git.as_ref(), self.library.as_ref());
            v["byName"] = json!(self.name_of(&l.by));
            v
        }).collect();
        out.sort_by(|a, b| a["kind"].as_str().cmp(&b["kind"].as_str()).then(a["at"].as_i64().cmp(&b["at"].as_i64())));
        out
    }

    fn issue_links(&self, id: &str) -> Result<Value, String> {
        let (t, i) = self.issue_ref(id).ok_or("no such issue")?;
        let team = &self.teams[t].team;
        let ls = links::links(team);
        let mine: Vec<Link> = ls.iter().filter(|l| l.from == From::Issue(id.into())).cloned().collect();
        let acting: Vec<Value> = links::acting(&ls, &i).into_iter().map(|r| json!({ "id": r, "name": self.git.repo(&r).map(|x| x.name) })).collect();
        let st = &self.personal.settings;
        Ok(json!({
            "links": self.links_json(&mine), "repos": acting, "subscribed": self.personal.subscribed(id),
            "muted": st.muted.contains(&Scope::Issue(id.into())),
            "rung": team.rung_of(&self.teams[t].me, NOW).0,
        }))
    }

    fn project_links(&self, id: &str) -> Result<Value, String> {
        let t = self.project_at(id)?;
        let team = &self.teams[t].team;
        let ls = links::links(team);
        let mine: Vec<Link> = ls.iter().filter(|l| l.from == From::Project(id.into())).cloned().collect();
        // the linked repositories' pull requests, for those who read them
        let mut pulls: Vec<Value> = Vec::new();
        for l in &mine {
            if let To::Repo { repo } = &l.to {
                if let Some(r) = self.git.repo(repo) {
                    for p in self.git.pulls(repo).into_iter().filter(|p| !matches!(p.state, links::PullState::Closed)).take(50) {
                        pulls.push(json!({ "repo": r.name, "number": p.number, "title": p.title, "state": p.state, "branch": p.branch, "checks": p.checks }));
                    }
                }
            }
        }
        let project = team.projects().into_iter().find(|p| p.id == id);
        // the web pages it keeps, before what is linked here
        let mut shown: Vec<Value> = project.iter().flat_map(|p| &p.resources).map(|r| json!({ "id": r.id, "kind": "web", "url": r.url, "title": r.title, "icon": r.icon, "open": true })).collect();
        if let Value::Array(l) = json!(self.links_json(&mine)) {
            shown.extend(l);
        }
        let lead = project.and_then(|p| p.lead);
        Ok(json!({
            "links": shown, "pulls": pulls,
            "subscribed": self.personal.projects.get(id).map(|s| s.on).unwrap_or(lead.as_deref() == Some(self.teams[t].me.as_str())),
            "muted": self.personal.settings.muted.contains(&Scope::Project(id.into())),
            "rung": team.rung_of(&self.teams[t].me, NOW).0,
        }))
    }

    /// A link added by hand. Linking needs Read on the other side, which
    /// only this device can tell, so it is checked here; the rung on the
    /// team is judged on every device (store.rs)
    fn link(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let from: From = serde_json::from_value(a.get("from").cloned().unwrap_or(Value::Null)).map_err(|_| "link from a team, project or issue")?;
        let to_v = a.get("to").cloned().unwrap_or(Value::Null);
        // a branch comes by name and is kept as its keyed hash
        let to: To = if to_v.get("kind").and_then(|k| k.as_str()) == Some("branch") {
            let repo = s(&to_v, "repo");
            let name = s(&to_v, "name");
            if !self.git.branches(&repo).contains(&name) {
                return Err("no such branch".into());
            }
            To::Branch { branch: links::branch_key(&repo, &name), repo }
        } else {
            serde_json::from_value(to_v).map_err(|_| "not something to link")?
        };
        if !links::fits(&from, &to) {
            return Err("that cannot be linked there".into());
        }
        if let Some(repo) = to.repo() {
            if !self.git.readable(repo) {
                return Err("you cannot read that repository".into());
            }
        }
        match &to {
            To::Page { page } if self.library.page_title(page).is_none() => return Err("you cannot open that page".into()),
            To::File { file, photo } if self.library.file_name(file, *photo).is_none() => return Err("you cannot open that file".into()),
            _ => {}
        }
        let t = match &from {
            From::Team => self.at(&s(a, "team"))?,
            From::Project(p) => self.project_at(p)?,
            From::Issue(i) => self.find(i)?,
        };
        let need = links::needs(&from, &to);
        if self.teams[t].team.rung_of(&self.teams[t].me, NOW).0 < need {
            return Err(if need == Rung::Manage { "linking a repository takes Manage on the team".into() } else { "linking takes Write on the team".into() });
        }
        let closes = a.get("closes").and_then(|c| c.as_bool()).unwrap_or(false);
        self.write(t, now, links::add(&from, &to, closes));
        self.sync_git(now);
        Ok(json!({ "id": links::link_id(&from, &to) }))
    }

    /// "Link pull request" offers the pull requests of the repositories
    /// that act on the issue (or a project's)
    fn git_pulls(&self, a: &Value) -> Result<Value, String> {
        let repos: Vec<String> = if let Some(issue) = a.get("issue").and_then(|i| i.as_str()) {
            let (t, i) = self.issue_ref(issue).ok_or("no such issue")?;
            links::acting(&links::links(&self.teams[t].team), &i).into_iter().collect()
        } else {
            vec![s(a, "repo")]
        };
        let mut out = vec![];
        for r in repos {
            let Some(repo) = self.git.repo(&r) else { continue };
            for p in self.git.pulls(&r) {
                out.push(json!({ "repo": r, "repoName": repo.name, "number": p.number, "title": p.title, "state": p.state, "branch": p.branch }));
            }
        }
        Ok(json!({ "pulls": out }))
    }

    fn pick_issues(&mut self, text: &str) -> Value {
        let rows = if text.trim().is_empty() {
            let mut v = vec![];
            for (t, e) in self.teams.iter().enumerate() {
                let mut is: Vec<Issue> = e.team.issues().into_iter().filter(|i| i.archived.is_none() && !e.team.status_kind(&i.status).is_some_and(|k| k.closed())).collect();
                is.sort_by_key(|i| std::cmp::Reverse(i.updated));
                for i in is.into_iter().take(100) {
                    v.push(json!({ "id": i.id, "key": self.key(t, &i), "title": i.title, "team": e.team.id }));
                }
            }
            v
        } else {
            self.search(text, 0)["rows"].as_array().cloned().unwrap_or_default().into_iter().map(|r| json!({ "id": r["id"], "key": r["key"], "title": r["title"], "team": r["team"] })).collect()
        };
        json!({ "issues": rows })
    }

    // a pull request's or a Git issue's end of a link, as Git's page names it
    fn git_end(&self, a: &Value) -> Result<To, String> {
        let name = s(a, "repo");
        let repo = self.git.repos().into_iter().find(|r| r.name == name || r.id == name).ok_or("you cannot read that repository")?.id;
        let number = |k: &str| a.get(k).and_then(|p| p.as_u64());
        match (number("pull"), number("gitIssue")) {
            (Some(pull), None) => Ok(To::Pull { repo, pull }),
            (None, Some(number)) => Ok(To::GitIssue { repo, number }),
            _ => Err("which pull request or issue".into()),
        }
    }

    /// The issues linked to a pull request or a Git issue, for its page in Git
    fn linked_from_git(&self, a: &Value) -> Value {
        let mut out = vec![];
        if let Ok(to) = self.git_end(a) {
            for (t, e) in self.teams.iter().enumerate() {
                let write = e.team.rung_of(&e.me, NOW).0 >= Rung::Write;
                for l in links::links(&e.team).into_iter().filter(|l| l.to == to) {
                    let From::Issue(id) = &l.from else { continue };
                    let Some(i) = e.team.issue(id) else { continue };
                    out.push(json!({ "link": l.id, "id": i.id, "key": self.key(t, &i), "title": i.title, "closes": l.closes, "write": write,
                        "done": e.team.status_kind(&i.status).is_some_and(|k| k.closed()) }));
                }
            }
        }
        json!({ "issues": out })
    }

    /// "Link issue" from a pull request's or an issue's page in Git, named
    /// there by `owner/name`
    fn link_from_git(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let to = self.git_end(a)?;
        let repo = to.repo().unwrap_or_default().to_string();
        let issue = s(a, "issue");
        let r = self.link(&json!({ "from": { "on": "issue", "id": issue }, "to": to, "closes": a.get("closes") }), now)?;
        let (t, i) = self.issue_ref(&issue).ok_or("no such issue")?;
        let acting = links::acting(&links::links(&self.teams[t].team), &i).contains(&repo);
        Ok(json!({ "id": r["id"], "key": self.key(t, &i), "acting": acting }))
    }

    /// A pull request merged on this device: the issues it closes are
    /// closed at once, signed as the merger's own, when they have Write
    fn merged_here(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let name = s(a, "repo");
        let repo = self.git.repos().into_iter().find(|r| r.name == name || r.id == name).ok_or("you cannot read that repository")?;
        let pull = a.get("pull").and_then(|p| p.as_u64()).ok_or("which pull request")?;
        let git = self.git.clone();
        let mut closed = 0;
        for t in 0..self.teams.len() {
            if !Arc::ptr_eq(self.teams[t].team.git(), &git) {
                self.teams[t].team.set_git(git.clone());
            }
            if self.teams[t].team.rung_of(&self.teams[t].me, NOW).0 < Rung::Write {
                continue;
            }
            for _ in 0..2 {
                let w = links::merged_now(&self.teams[t].team, git.as_ref(), &repo.id, pull);
                if w.is_empty() {
                    break;
                }
                closed += w.iter().filter(|(k, _)| k.entity == Entity::Issue).count();
                self.write(t, now, w);
            }
        }
        Ok(json!({ "closed": closed }))
    }

    /// The rows a Pages database whose source is a team shows (P11): only
    /// from teams this device opens, each read only without Write
    pub fn database_rows(&self, team: &str) -> Vec<Value> {
        let Ok(t) = self.at(team) else { return vec![] };
        let e = &self.teams[t].team;
        let write = e.rung_of(&self.teams[t].me, NOW).0 >= Rung::Write;
        e.issues().into_iter().filter(|i| i.archived.is_none()).map(|i| json!({ "id": i.id, "key": self.key(t, &i), "title": i.title, "status": i.status, "readOnly": !write })).collect()
    }
}

const MAX_PICK: usize = 5000;
