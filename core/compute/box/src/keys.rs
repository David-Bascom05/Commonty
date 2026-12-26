// The SSH keys a computer lets in, changed by its owner after it was made
// (docs/design/compute.md, Remote computers). The box's record has the list:
// a new system disk is set up from it. The computer itself is told through
// its guest agent, at once when it runs, else once it does; until then the
// change is `due` and the owner's page says so. Keys the owner put in
// ~/.ssh/authorized_keys inside the computer are never touched.

use crate::computer::Os;
use crate::host::{self, Host, Record};
use crate::order::{bare_keys, check_keys};
use crate::{now, qmp};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::Duration;

/// keys a computer lets in, at most (order.rs `check_keys`)
pub const MOST: usize = 16;
/// what the guest agent has to take the changes in
const AGENT: Duration = Duration::from_secs(5);
const NAME: usize = 64;

/// What the owner's device asks
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Change {
    Add { key: String, name: String },
    Remove { key: String },
}

/// A change the computer has not taken yet
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    pub key: String,
    pub name: String,
    /// let in, or no more
    pub add: bool,
}

fn bare(key: &str) -> Result<String, String> {
    let key = key.trim().to_string();
    check_keys(std::slice::from_ref(&key))?;
    bare_keys(&[key]).pop().ok_or_else(|| "not an SSH public key".into())
}

/// The keys as the page shows them: let in, each with whether the computer
/// still has to take it, and those it still has to let go of
pub fn shown(r: &Record, v: &mut Value) {
    let due = |k: &str| r.keys_due.iter().any(|d| d.add && d.key == k);
    v["keys"] = bare_keys(&r.ssh_keys).iter().map(|k| json!({ "key": k, "name": r.key_names.get(k), "due": due(k) })).collect();
    v["leaving"] = r.keys_due.iter().filter(|d| !d.add).map(|d| json!({ "key": d.key, "name": d.name })).collect();
}

impl Record {
    fn change_key(&mut self, change: Change) -> Result<(), String> {
        let mut have = bare_keys(&self.ssh_keys);
        let (due, what) = match change {
            Change::Add { key, name } => {
                let key = bare(&key)?;
                let name: String = name.trim().chars().filter(|c| !c.is_control()).take(NAME).collect();
                self.key_names.insert(key.clone(), name.clone());
                if have.contains(&key) {
                    return Ok(());
                }
                if have.len() >= MOST {
                    return Err(format!("a computer lets in {MOST} keys at most: remove one first"));
                }
                have.push(key.clone());
                (Due { key, name, add: true }, "key-added")
            }
            Change::Remove { key } => {
                let key = bare(&key)?;
                let at = have.iter().position(|k| *k == key).ok_or("the computer does not let that key in")?;
                if have.len() == 1 {
                    return Err("it is the only key the computer lets in: add another first".into());
                }
                have.remove(at);
                let name = self.key_names.remove(&key).unwrap_or_default();
                (Due { key, name, add: false }, "key-removed")
            }
        };
        self.ssh_keys = have;
        let name = due.name.clone();
        self.keys_due.retain(|d| d.key != due.key);
        self.keys_due.push(due);
        now::push(self, what, Some(name).filter(|n| !n.is_empty()));
        Ok(())
    }
}

impl Host {
    /// A key changed in the record of the computer at `node`; its id
    pub fn change_key(&mut self, node: &str, change: Change) -> Result<String, String> {
        let r = self.state.computers.values_mut().find(|r| r.settings.networks.iter().any(|n| n.node == node)).ok_or("no such computer on this box")?;
        if r.trashed.is_some() {
            return Err("that computer is in Trash".into());
        }
        if r.settings.os == Os::Games {
            return Err("nobody logs in to a game server".into());
        }
        let before = r.clone();
        let id = r.settings.id.clone();
        r.change_key(change)?;
        if let Err(e) = self.save() {
            self.state.computers.insert(id, before);
            return Err(e);
        }
        Ok(id)
    }

    /// The computers with a key change still to take
    pub fn keys_due(&self) -> Vec<String> {
        self.state.computers.values().filter(|r| r.running && r.trashed.is_none() && !r.keys_due.is_empty()).map(|r| r.settings.id.clone()).collect()
    }
}

/// What the guest agent is asked for one change, as root in the computer.
/// It joins the lines it knows and ends the file with no line break, so a
/// key its owner then appended by hand would be one line with the last one
/// and neither would open it. An empty line, taken out and put last, is
/// that break. Asked again, both change nothing
fn asks(user: &str, d: &Due) -> [Value; 2] {
    let one = |execute: &str, keys: Vec<&str>| json!({ "execute": execute, "arguments": { "username": user, "keys": keys } });
    let (add, remove) = ("guest-ssh-add-authorized-keys", "guest-ssh-remove-authorized-keys");
    match d.add {
        true => [one(remove, vec![""]), one(add, vec![&d.key, ""])],
        false => [one(remove, vec![&d.key, ""]), one(add, vec![""])],
    }
}

/// The changes the computer has still to take, given to it if it runs and
/// no order is at work on it
pub fn settle(host: &Mutex<Host>, id: &str) -> Result<(), String> {
    settle_with(host, id, |c, r| {
        let mut line = qmp::agent(&host::dirs(c, id).agent(), r.uid, AGENT)?;
        Ok(Box::new(move |v: &Value| line.ask(&v.to_string())))
    })
}

/// A way to a guest agent: an ask in, its answer out
pub type Agent = Box<dyn FnMut(&Value) -> Result<Value, String>>;

/// `settle` through another way to the guest agent (tests)
pub fn settle_with(host: &Mutex<Host>, id: &str, agent: impl FnOnce(&host::Config, &Record) -> Result<Agent, String>) -> Result<(), String> {
    let (config, r) = {
        let h = host::lock(host);
        let Some(r) = h.state.computers.get(id).filter(|r| !r.keys_due.is_empty() && !h.is_busy(&r.settings.id)) else { return Ok(()) };
        (h.config.clone(), r.clone())
    };
    if !host::running(&config, id) {
        return Ok(());
    }
    let mut agent = agent(&config, &r)?;
    for d in &r.keys_due {
        for a in asks(&r.user, d) {
            agent(&a)?;
        }
        // taken: unless it was changed again meanwhile
        let mut h = host::lock(host);
        if let Some(now) = h.state.computers.get_mut(id) {
            now.keys_due.retain(|x| x != d);
        }
        h.save()?;
    }
    Ok(())
}
