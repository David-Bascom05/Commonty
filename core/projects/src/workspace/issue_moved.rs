//! One issue moved to another team (docs/design/projects.md, An issue moved
//! to another team). It is written again there, from its id, so a second try
//! makes no second one; once that is stored the old one is marked with where
//! it went. A comment counts only from the account that wrote it, so others'
//! go along as copies that say whose they are
use super::*;
use crate::rules::{comment_id, issue_id};

// a mark followed at most so far: marks can go round in a ring
const MOST_STEPS: usize = 16;

// the nonce of a comment written again on the issue `on`
fn again(on: &str, comment: &str) -> String {
    format!("{on} {comment}")
}

impl Workspace {
    /// Where an issue is now: itself, or the one it became, while that is here
    pub(crate) fn leads(&self, id: &str) -> String {
        let mut at = id.to_string();
        for _ in 0..MOST_STEPS {
            let next = self.find(&at).ok().and_then(|t| self.teams[t].team.issue(&at)?.moved).filter(|(team, issue)| self.teams.iter().any(|e| &e.team.id == team && e.team.issue(issue).is_some()));
            match next {
                Some((_, issue)) if issue != id => at = issue,
                _ => break,
            }
        }
        at
    }

    /// Shown where it went, and so not where it was
    pub(crate) fn away(&self, i: &Issue) -> bool {
        i.moved.is_some() && self.leads(&i.id) != i.id
    }

    fn writes(&self, t: usize, i: Option<&Issue>) -> bool {
        let e = &self.teams[t];
        let (rung, role) = e.team.rung_of(&e.me, NOW);
        rung >= Rung::Write && !self.is_guest(t) && !role.forbids(Limit::Complete) && i.is_none_or(|i| i.creator == e.me || !role.forbids(Limit::EditOthers))
    }

    /// The issue `id` moved to `team`: what it is there
    pub(super) fn move_to_team(&mut self, a: &Value, now: i64) -> Result<Value, String> {
        let (id, to) = (s(a, "id"), self.at(&s(a, "team"))?);
        let from = self.find(&id)?;
        let i = self.teams[from].team.issue(&id).filter(|i| !i.deleted).ok_or("no such issue")?;
        if from == to {
            return Err("It is in this team already".into());
        }
        if self.away(&i) {
            let there = self.leads(&id);
            return if self.find(&there)? == to { self.moved_to(&there) } else { Err("It was moved to another team already".into()) };
        }
        if !self.writes(from, Some(&i)) || !self.writes(to, None) {
            return Err("Moving an issue takes the right to write in both teams".into());
        }
        let new = self.written_again(from, to, &i, now)?;
        // kept before the old one says that it went: cut off here, the old one
        // is whole, and moved again it is this one
        if let Err(e) = self.teams[to].team.keep() {
            self.write(to, now, vec![(Key::new(Entity::Issue, &new, "deleted"), json!(true))]);
            return Err(e);
        }
        let mut w = vec![(Key::new(Entity::Issue, &id, "moved"), json!({ "team": self.teams[to].team.id, "issue": new }))];
        // an app that does not know the mark shows it as cancelled
        let old = &self.teams[from].team;
        if !old.status_kind(&i.status).is_some_and(|k| k.closed()) {
            w.extend(old.statuses().into_iter().find(|x| x.kind == StatusKind::Cancelled).map(|x| (Key::new(Entity::Issue, &id, "status"), json!(x.id))));
        }
        self.write(from, now, w);
        if self.teams[from].team.issue(&id).is_none_or(|i| i.moved.is_none()) {
            return Err("Your role does not allow this".into());
        }
        self.follow_moved();
        self.moved_to(&new)
    }

    fn moved_to(&self, id: &str) -> Result<Value, String> {
        let t = self.find(id)?;
        let i = self.teams[t].team.issue(id).ok_or("no such issue")?;
        Ok(json!({ "id": id, "key": self.key(t, &i), "team": self.teams[t].team.id }))
    }

    // what of it is not there yet written into the team `to`; its id there
    fn written_again(&mut self, from: usize, to: usize, i: &Issue, now: i64) -> Result<String, String> {
        let (old, there) = (&self.teams[from], &self.teams[to]);
        let (was, me) = (old.me.clone(), there.me.clone());
        // begun by somebody else, or by this account: that one. One that was
        // taken back is not brought back: another
        let begun = there.team.issues().into_iter().find(|x| x.creator != me && there.team.val(Entity::Issue, &x.id, "created").is_some_and(|v| v["from"]["issue"] == json!(i.id)));
        let mine = (0..).map(|n| if n == 0 { i.id.clone() } else { format!("{} {n}", i.id) }).find(|x| there.team.issue(&issue_id(&me, x)).is_none_or(|x| !x.deleted)).expect("one is free");
        let new = begun.map_or_else(|| issue_id(&me, &mine), |x| x.id);
        let people = there.team.access().people();
        let person = |p: &str| if p == was { me.clone() } else { p.to_string() };
        let linked: Vec<links::Link> = links::links(&old.team).into_iter().filter(|l| l.from == links::From::Issue(i.id.clone())).collect();
        // signed again by whoever moves it, so where others' words are of is
        // kept: a picture in them is given on only when it was shown there
        let others = i.creator != was
            || ["title", "description"].iter().any(|f| old.team.reg(&Key::new(Entity::Issue, &i.id, f)).is_some_and(|r| r.author != was))
            || linked.iter().any(|l| old.team.reg(&Key::new(Entity::Link, &l.id, "link")).is_some_and(|r| r.author != was));
        let words = if others { json!(old.team.id) } else { self.came(from, &i.id).map_or(Value::Null, |v| v["words"].clone()) };
        let mut w = vec![
            ("created".to_string(), json!({ "nonce": mine, "from": { "team": old.team.id, "issue": i.id, "key": self.key(from, i), "by": person(&i.creator), "name": self.name_of(&i.creator), "at": i.created, "words": words } })),
            ("title".into(), json!(i.title)),
            ("order".into(), json!(crate::order::between(there.team.last_order().as_deref(), None))),
            ("priority".into(), json!(i.priority.0)),
        ];
        // a team's statuses, labels and scale are its own: what is called the
        // same there, or for a status is of the same kind
        let (theirs, kind) = (there.team.statuses(), old.team.status_kind(&i.status));
        let name = old.team.statuses().into_iter().find(|x| x.id == i.status).map(|x| x.name.to_lowercase());
        let like = theirs.iter().find(|x| Some(x.kind) == kind && Some(x.name.to_lowercase()) == name).or_else(|| theirs.iter().find(|x| Some(x.kind) == kind)).or_else(|| theirs.iter().find(|x| x.kind == StatusKind::Unstarted));
        w.extend(like.map(|x| ("status".into(), json!(x.id))));
        let names: Vec<String> = old.team.labels().into_iter().filter(|l| i.labels.contains(&l.id)).map(|l| l.name.to_lowercase()).collect();
        w.extend(there.team.labels().into_iter().filter(|l| names.contains(&l.name.to_lowercase())).map(|l| (format!("label:{}", l.id), json!(true))));
        if !i.description.is_empty() {
            w.push(("description".into(), json!(i.description)));
        }
        w.extend(i.due.map(|d| ("due".into(), json!(d))));
        w.extend(i.estimate.filter(|e| there.team.settings().estimates.values().contains(e)).map(|e| ("estimate".into(), json!(e))));
        w.extend(i.assignee.as_ref().map(|a| person(a)).filter(|a| people.iter().any(|p| &p.account == a && p.kind != Kind::Guest)).map(|a| ("assignee".into(), json!(a))));

        let mut said = vec![];
        let here = there.team.carried();
        let ids: HashMap<String, String> = old.team.comments(&i.id).into_iter().map(|c| (c.id.clone(), here.get(&(new.clone(), c.id.clone())).cloned().unwrap_or_else(|| comment_id(&me, &again(&new, &c.id))))).collect();
        for c in old.team.comments(&i.id).into_iter().filter(|c| !c.deleted) {
            let mut v = json!({ "issue": new, "nonce": again(&new, &c.id), "from": c.id, "text": c.text });
            if let Some(to) = c.to.as_ref().and_then(|to| ids.get(to)) {
                v["to"] = json!(to);
            }
            // whose it is stands in the text too: an app that does not know
            // `copied` shows it under whoever moved it
            let whose = c.copied.clone().or_else(|| (c.by != was).then(|| Copied { by: c.by.clone(), name: self.name_of(&c.by), team: old.team.id.clone() }));
            if let Some(whose) = whose {
                v["text"] = json!(whose.text(&c.text));
                v["copied"] = json!(whose);
            }
            said.push((c.at, Key::new(Entity::Comment, &ids[&c.id], "created"), v));
            if c.resolved.is_some() {
                said.push((now, Key::new(Entity::Comment, &ids[&c.id], "resolved"), json!(true)));
            }
        }
        let mut tied = vec![];
        for l in linked {
            tied.extend(links::add(&links::From::Issue(new.clone()), &l.to, l.closes));
        }
        let mut w: Vec<(Key, Value)> = w.into_iter().map(|(f, v)| (Key::new(Entity::Issue, &new, &f), v)).chain(tied).collect();
        w.retain(|(k, _)| there.team.reg(k).is_none());
        said.retain(|(_, k, _)| there.team.reg(k).is_none());
        if self.teams[to].team.reg(&Key::new(Entity::Issue, &new, "number")).is_none() {
            w.extend(self.number_for(to, &new));
        }
        self.write(to, now, w);
        for (at, key, v) in said {
            self.write(to, at, vec![(key, v)]);
        }
        if self.teams[to].team.issue(&new).is_none_or(|x| x.deleted) {
            return Err("Your role does not allow this".into());
        }
        Ok(new)
    }

    /// What this person has on issues that moved goes after them: what they
    /// follow, have starred and began to write, and a comment they wrote where
    /// it was after it went
    pub fn follow_moved(&mut self) {
        let mut went = vec![];
        for (t, e) in self.teams.iter().enumerate() {
            // one move at a time: what came by the one goes on by the next
            went.extend(e.team.moved().filter_map(|i| Some((t, i.to_string(), e.team.issue(i)?.moved?.1))));
        }
        let before = self.personal.clone();
        for (t, was, new) in &went {
            let Ok(to) = self.find(new) else { continue };
            if let Some(sub) = self.personal.subs.get(was).filter(|_| !self.personal.subs.contains_key(new)).cloned() {
                self.personal.subs.insert(new.clone(), sub);
            }
            let star = |id: &str| format!("{}{id}", Self::FAVOURITE);
            if let Some(f) = self.personal.projects.get(&star(was)).filter(|f| f.on).cloned() {
                self.personal.set_project_sub(&star(new), true, f.at);
                self.personal.set_project_sub(&star(was), false, f.at);
            }
            let words = |p: &crate::notify::Personal, id: &str| p.drafts().find(|d| d.0 == format!("say {id}")).map(|d| (d.1, d.2.clone())).filter(|d| !d.1.is_null());
            if let (Some((at, w)), None) = (words(&self.personal, was), words(&self.personal, new)) {
                if self.personal.set_draft(&format!("say {new}"), w, at).is_ok() {
                    let _ = self.personal.set_draft(&format!("say {was}"), Value::Null, at);
                }
            }
            let at = |p: &crate::notify::Personal, id: &str| p.reminders().find(|r| r.0 == id).map(|r| r.1);
            if let (Some(when), None) = (at(&self.personal, was), at(&self.personal, new)) {
                self.personal.set_reminder(new, Some(when), 0);
                self.personal.set_reminder(was, None, 0);
            }
            self.late_comments(*t, was, to, new);
        }
        if self.personal != before {
            let _ = self.save_personal();
        }
    }

    /// What an issue was in the team it came from, on the word of who moved it
    pub(crate) fn came(&self, t: usize, id: &str) -> Option<&Value> {
        self.teams[t].team.val(Entity::Issue, id, "created")?.get("from")
    }

    fn late_comments(&mut self, t: usize, was: &str, to: usize, new: &str) {
        let (old, there) = (&self.teams[t], &self.teams[to]);
        if there.team.rung_of(&there.me, NOW).0 < Rung::Comment {
            return;
        }
        let here = there.team.carried();
        let late: Vec<Comment> = old.team.comments(was).into_iter().filter(|c| c.by == old.me && !c.deleted && c.copied.is_none() && !here.contains_key(&(new.to_string(), c.id.clone()))).collect();
        let me = there.me.clone();
        for c in late {
            let nonce = again(new, &c.id);
            let key = Key::new(Entity::Comment, &comment_id(&me, &nonce), "created");
            self.write(to, c.at, vec![(key, json!({ "issue": new, "nonce": nonce, "from": c.id, "text": c.text }))]);
        }
    }
}
