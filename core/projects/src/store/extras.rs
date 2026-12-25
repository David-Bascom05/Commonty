//! The extras' records in the store (docs/design/projects.md, Scheduling;
//! Time, costs and budgets; Workload; custom fields): how they are judged
//! and read
use super::*;

/// A time entry's id, made from its author: nobody else's create counts
/// for it (as issues' and comments' ids)
pub fn time_id(author: &str, nonce: &str) -> String {
    crate::rules::made_id("commonty projects time v1", &[author, nonce])
}

/// A cost entry's id, made from its author
pub fn cost_id(author: &str, nonce: &str) -> String {
    crate::rules::made_id("commonty projects cost v1", &[author, nonce])
}

/// A rate's id: one per person and starting day, so two writes of the
/// same rate are one register
pub fn rate_id(person: &str, from: crate::date::Date) -> String {
    crate::rules::made_id("commonty projects rate v1", &[person, &from.to_string()])
}

impl Team {
    /// Logging time for oneself takes Write and a role that may log time;
    /// for someone else, or changing another's entry, a role that may edit
    /// others' time too
    pub(crate) fn time_allowed(&self, c: &Change, role: &Role) -> bool {
        let others_ok = !role.forbids(Limit::EditOthersTime);
        if c.key.field == "created" {
            let nonce_ok = c.value.get("nonce").and_then(|n| n.as_str()).is_some_and(|n| time_id(&c.author, n) == c.key.id);
            let person = c.value.get("person").and_then(|p| p.as_str()).unwrap_or("");
            return nonce_ok && (person == c.author || others_ok);
        }
        let Some(r) = self.reg(&Key::new(Entity::Time, &c.key.id, "created")) else {
            return false;
        };
        let own = r.author == c.author && r.value.get("person").and_then(|p| p.as_str()) == Some(c.author.as_str());
        own || others_ok
    }

    /// Whether a value fits the team's custom field of that id, as it is
    /// now (judged and read again whenever a field's definition changes)
    pub(crate) fn custom_fits(&self, field: &str, v: &Value) -> bool {
        let Some(def) = self.val(Entity::Field, field, "def").and_then(|d| serde_json::from_value::<FieldDef>(d.clone()).ok()) else {
            return false;
        };
        self.val(Entity::Field, field, "deleted").and_then(|d| d.as_bool()) != Some(true) && crate::fields::valid(&def, v, &self.access.people())
    }

    /// Every time entry, newest day first
    pub fn time_entries(&self) -> Vec<TimeEntry> {
        let mut out: Vec<TimeEntry> = self
            .ids(Entity::Time)
            .into_iter()
            .filter(|id| self.val(Entity::Time, id, "deleted").and_then(|v| v.as_bool()) != Some(true))
            .filter_map(|id| {
                let r = self.reg(&Key::new(Entity::Time, &id, "created"))?;
                let v = &r.value;
                let get = |f: &str| self.val(Entity::Time, &id, f).cloned().or_else(|| v.get(f).cloned());
                let hours = get("hours").and_then(|h| h.as_f64()).filter(|h| h.is_finite() && *h > 0.0)?.min(24.0);
                Some(TimeEntry {
                    person: v.get("person")?.as_str()?.to_string(),
                    issue: v.get("issue")?.as_str()?.to_string(),
                    date: get("date").and_then(|d| d.as_str().and_then(crate::date::Date::parse))?,
                    hours: (hours * 100.0).round() / 100.0,
                    note: get("note").and_then(|n| n.as_str().map(String::from)).unwrap_or_default(),
                    by: r.author.clone(),
                    id,
                })
            })
            .collect();
        out.sort_by(|a, b| b.date.cmp(&a.date).then(a.id.cmp(&b.id)));
        out
    }

    pub fn field_defs(&self) -> Vec<FieldDef> {
        let mut out: Vec<FieldDef> = self
            .ids(Entity::Field)
            .into_iter()
            .filter(|id| self.val(Entity::Field, id, "deleted").and_then(|v| v.as_bool()) != Some(true))
            .filter_map(|id| {
                let mut f: FieldDef = serde_json::from_value(self.val(Entity::Field, &id, "def")?.clone()).ok()?;
                f.id = id;
                f.options.truncate(200);
                Some(f)
            })
            .collect();
        out.sort_by(|a, b| a.order.cmp(&b.order).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())).then(a.id.cmp(&b.id)));
        out
    }

    /// Each person's hours a week and days off (team settings)
    pub fn capacity(&self) -> BTreeMap<String, Capacity> {
        self.ids(Entity::Person)
            .into_iter()
            .filter_map(|p| {
                let c: Capacity = serde_json::from_value(self.val(Entity::Person, &p, "capacity")?.clone()).ok()?;
                (c.hours.is_finite() && c.hours >= 0.0).then(|| (p, Capacity { hours: c.hours.min(168.0), days_off: c.days_off }))
            })
            .collect()
    }

    pub fn extras(&self, project: &str) -> Extras {
        self.val(Entity::Project, project, "extras").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// An issue's stored schedule fields
    pub fn task(&self, id: &str) -> crate::schedule::Task {
        let date = |f: &str| self.val(Entity::Issue, id, f).and_then(|v| v.as_str()).and_then(crate::date::Date::parse);
        crate::schedule::Task {
            id: id.into(),
            mode: crate::schedule::Mode::parse(&self.text(Entity::Issue, id, "mode")),
            start: date("start"),
            finish: date("finish"),
            duration: self.val(Entity::Issue, id, "duration").and_then(|v| v.as_u64()).map(|d| d.min(crate::schedule::MAX_DURATION as u64) as u32),
            not_before: date("notBefore"),
        }
    }

    /// A cross-team warning dismissed for this predecessor finish date
    pub fn dismissed(&self, issue: &str, relation: &str) -> Option<crate::date::Date> {
        self.val(Entity::Issue, issue, &format!("dismiss:{relation}")).and_then(|v| v.as_str()).and_then(crate::date::Date::parse)
    }

    /// The follows relations inside this team
    pub fn follows(&self) -> Vec<crate::schedule::Follow> {
        self.relations()
            .into_iter()
            .filter(|r| r.kind == RelationKind::Follows && r.team.is_none())
            .map(|r| crate::schedule::Follow { id: r.id, from: r.from, to: r.to, lag: r.lag })
            .collect()
    }

    /// Every issue's dates, computed from what this device holds
    pub fn plan(&self) -> crate::schedule::Plan {
        let tasks: Vec<crate::schedule::Task> = self.issues().iter().map(|i| self.task(&i.id)).collect();
        let tree = self.tree();
        crate::schedule::plan(&tasks, &self.follows(), &tree, &self.settings().calendar)
    }

    pub fn rates(&self) -> Vec<Rate> {
        let mut out: Vec<Rate> = self
            .ids(Entity::Rate)
            .into_iter()
            .filter_map(|id| {
                let mut r: Rate = serde_json::from_value(self.val(Entity::Rate, &id, "rate")?.clone()).ok()?;
                (r.per_hour.is_finite() && r.per_hour >= 0.0 && rate_id(&r.person, r.from) == id).then(|| {
                    r.id = id;
                    r
                })
            })
            .collect();
        out.sort_by(|a, b| a.person.cmp(&b.person).then(a.from.cmp(&b.from)));
        out
    }

    pub fn costs(&self) -> Vec<Cost> {
        let mut out: Vec<Cost> = self
            .ids(Entity::Cost)
            .into_iter()
            .filter(|id| self.val(Entity::Cost, id, "deleted").and_then(|v| v.as_bool()) != Some(true))
            .filter_map(|id| {
                let r = self.reg(&Key::new(Entity::Cost, &id, "created"))?;
                let mut c: Cost = serde_json::from_value(r.value.clone()).ok()?;
                (c.amount.is_finite() && c.amount.abs() < 1e12).then(|| {
                    c.by = r.author.clone();
                    c.id = id;
                    c
                })
            })
            .collect();
        out.sort_by(|a, b| b.date.cmp(&a.date).then(a.id.cmp(&b.id)));
        out
    }

    /// Budgets by project id
    pub fn budgets(&self) -> BTreeMap<String, Budget> {
        self.ids(Entity::Budget)
            .into_iter()
            .filter_map(|p| {
                let b: Budget = serde_json::from_value(self.val(Entity::Budget, &p, "budget")?.clone()).ok()?;
                [b.hours, b.labour, b.other].iter().all(|x| x.is_finite() && *x >= 0.0).then_some((p, b))
            })
            .collect()
    }
}
