//! The in-memory stand-ins the screens and tests use until the store is on
//! Pages' engine and numbers come from the users Worker: an access record
//! that is a list, and blocks this device gives itself. Not for keeping
//! anything: nothing here is saved or sent
use crate::model::{Kind, Rung};
use crate::numbers::{Block, BLOCK};
use crate::store::{Access, BlockCheck, Person};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct LocalAccess {
    pub people: Mutex<Vec<(Person, Rung)>>,
    /// each account's devices; an account named here alone has `<account>-d`
    pub devices: Mutex<HashMap<String, Vec<String>>>,
}

impl LocalAccess {
    pub fn with(people: Vec<(Person, Rung)>) -> Arc<LocalAccess> {
        Arc::new(LocalAccess { people: Mutex::new(people), devices: Mutex::default() })
    }
    pub fn add_device(&self, account: &str, device: &str) {
        self.devices.lock().unwrap_or_else(|e| e.into_inner()).entry(account.into()).or_default().push(device.into());
    }
    pub fn set(&self, account: &str, rung: Rung) {
        let mut p = self.people.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(x) = p.iter_mut().find(|x| x.0.account == account) {
            x.1 = rung;
        }
    }
}

impl Access for LocalAccess {
    fn rung(&self, account: &str, _position: u64) -> Rung {
        self.people.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|p| p.0.account == account).map_or(Rung::None, |p| p.1)
    }
    fn kind(&self, account: &str) -> Kind {
        self.people.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|p| p.0.account == account).map_or(Kind::Person, |p| p.0.kind)
    }
    fn people(&self) -> Vec<Person> {
        self.people.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|p| p.0.clone()).collect()
    }
    fn holds(&self, account: &str, device: &str) -> bool {
        match self.devices.lock().unwrap_or_else(|e| e.into_inner()).get(account) {
            Some(d) => d.iter().any(|x| x == device),
            None => device == format!("{account}-d"),
        }
    }
}

/// Blocks "signed" `local`: only this stand-in takes them
pub struct LocalBlocks;

impl BlockCheck for LocalBlocks {
    fn valid(&self, b: &Block) -> bool {
        b.sig == "local"
    }
}

/// A counter per team, as the users Worker keeps one
#[derive(Default)]
pub struct LocalCounter {
    last: Mutex<HashMap<String, u64>>,
}

impl LocalCounter {
    pub fn give(&self, team: &str, device: &str) -> Block {
        let mut m = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let last = m.entry(team.to_string()).or_insert(0);
        let first = *last + 1;
        *last += BLOCK;
        Block { team: team.into(), first, last: *last, device: device.into(), sig: "local".into() }
    }
}
