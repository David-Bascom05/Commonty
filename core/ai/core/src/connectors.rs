//! The connector library (docs/design/ai.md, The connector library): a
//! catalogue of connectors the member adds, each stating what it can reach
//! and where its data may go. An entry is data, so a new connector is a new
//! entry and not new page code. Only entries that work are listed: nothing
//! is shown that does not exist yet.
use crate::route::{Route, SERVICES};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// one of the member's own Commonty services
    Commonty,
    /// another program or service, reached through its own adapter
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Works,
    /// designed, not built: never listed
    Planned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub status: Status,
    /// what it can read or do, in words the member can judge
    pub reaches: Vec<String>,
    /// the widest routes its data may go to; the member's choice only narrows it
    pub widest: Vec<Route>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Duplicate,
    BadId,
    NoReach,
}

#[derive(Debug, Clone, Default)]
pub struct Library {
    entries: Vec<Entry>,
}

fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Library {
    /// The member's Commonty services, which work today
    pub fn builtin() -> Library {
        let mut l = Library::default();
        for s in SERVICES {
            let mut name = (*s).to_string();
            name[..1].make_ascii_uppercase();
            l.entries.push(Entry {
                id: (*s).into(),
                name,
                kind: Kind::Commonty,
                status: Status::Works,
                reaches: vec![format!("the member's {s}")],
                widest: Route::ALL.to_vec(),
            });
        }
        l
    }

    /// Add an entry to the catalogue. It must say what it reaches.
    pub fn add(&mut self, e: Entry) -> Result<(), Refused> {
        if !id_ok(&e.id) {
            return Err(Refused::BadId);
        }
        if e.reaches.is_empty() {
            return Err(Refused::NoReach);
        }
        if self.entries.iter().any(|x| x.id == e.id) {
            return Err(Refused::Duplicate);
        }
        self.entries.push(e);
        Ok(())
    }

    /// What the Connectors page shows: only what works
    pub fn listed(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.status == Status::Works)
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.listed().find(|e| e.id == id)
    }

    /// Routes a member's choice may reach for a connector: never wider than
    /// the entry's own limit, and nothing for an unlisted one
    pub fn allowed(&self, id: &str, chosen: &[Route]) -> Vec<Route> {
        match self.get(id) {
            Some(e) => chosen.iter().copied().filter(|r| e.widest.contains(r)).collect(),
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ext(id: &str) -> Entry {
        Entry { id: id.into(), name: id.into(), kind: Kind::External, status: Status::Works, reaches: vec!["its calendar".into()], widest: vec![Route::Device, Route::Own] }
    }

    #[test]
    fn the_builtin_library_lists_the_commonty_services_and_never_passwords() {
        let l = Library::builtin();
        let ids: Vec<_> = l.listed().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, SERVICES.to_vec());
        assert!(l.get("passwords").is_none());
        assert_eq!(l.get("mail").unwrap().name, "Mail");
    }

    #[test]
    fn a_connector_that_does_not_work_yet_is_never_listed() {
        let mut l = Library::builtin();
        let mut mcp = ext("mcp-demo");
        mcp.status = Status::Planned;
        l.add(mcp).unwrap();
        assert!(l.listed().all(|e| e.id != "mcp-demo"));
        assert!(l.get("mcp-demo").is_none());
        assert!(l.allowed("mcp-demo", &Route::ALL).is_empty());
    }

    #[test]
    fn a_new_connector_is_one_entry_that_says_what_it_reaches() {
        let mut l = Library::builtin();
        l.add(ext("notes-app")).unwrap();
        assert_eq!(l.get("notes-app").unwrap().kind, Kind::External);
        assert_eq!(l.add(ext("notes-app")), Err(Refused::Duplicate));
        assert_eq!(l.add(ext("mail")), Err(Refused::Duplicate));
        assert_eq!(l.add(ext("Bad Id")), Err(Refused::BadId));
        let mut blind = ext("blind");
        blind.reaches.clear();
        assert_eq!(l.add(blind), Err(Refused::NoReach));
    }

    #[test]
    fn a_choice_never_widens_what_the_entry_allows() {
        let mut l = Library::builtin();
        l.add(ext("notes-app")).unwrap();
        assert_eq!(l.allowed("notes-app", &Route::ALL), vec![Route::Device, Route::Own]);
        assert_eq!(l.allowed("notes-app", &[Route::Provider]), Vec::<Route>::new());
    }
}
