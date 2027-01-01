//! The app's side of the network key (docs/design/network-locked.md, The
//! change-over): this device's record signed when it is due, everybody asked
//! whether they know such records, and the networks handed to the service and
//! taken back. A turn blocks on boxes, so it runs on a thread of its own:
//! nothing the person does waits for it.
use crate::Joins;
use commonty_network::kept::{Keeper, Rec};
use commonty_network::locked::mine::{self, Signed, Which};
use commonty_network::locked::service::Mine;
use commonty_network::records::Key;
use commonty_network::netkey;
use commonty_network::userspace::Stack;
use commonty_storage::kept;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// In the app's folder
pub const FILE: &str = "network-key.json";

fn yes() -> bool {
    true
}

/// What stays between two starts of the app. No secret
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    /// the person's switch: the networks stay on while Commonty is locked
    #[serde(default = "yes")]
    on: bool,
    #[serde(default)]
    signed: Signed,
    /// the network key's public half, while the service has the networks
    #[serde(default)]
    over: Option<String>,
}

impl Default for State {
    fn default() -> State {
        State { on: true, signed: Signed::default(), over: None }
    }
}

/// What the unlocked app knows and can do at one turn
pub struct Turn<'a> {
    pub mine: Mine,
    /// signs with the device's own key
    pub by: &'a (dyn Fn(&[u8]) -> [u8; 64] + Sync),
    pub keeper: &'a Arc<Keeper>,
    pub joins: &'a Joins,
    /// the account's other devices, with their names
    pub others: Vec<(Key, String)>,
    /// whether the keeper's networks are those the person said yes to: not
    /// known at once after an unlock
    pub lets_known: &'a (dyn Fn() -> bool + Sync),
    /// the first turn after an unlock
    pub unlocked: bool,
    /// this device's records changed: offered to its box
    pub offer: &'a (dyn Fn() + Sync),
    /// Commonty is not locked yet
    pub still: &'a (dyn Fn() -> bool + Sync),
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub way: carrying::Way<'a>,
}

/// For the window
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    /// this device can
    pub offered: bool,
    pub on: bool,
    /// the service has the networks
    pub started: bool,
    /// the names of whom it waits for
    pub waits: Vec<String>,
    /// why it did not start, when it was tried
    pub why: Option<String>,
    /// no hardware keeps the key: it ends when the computer restarts
    pub until_restart: bool,
}

#[derive(Default)]
pub struct Drive {
    state: Mutex<Option<State>>,
    dir: Mutex<Option<PathBuf>>,
    // signed, and not yet with this device's own records
    pending: Mutex<Option<Vec<u8>>>,
    // the highest number of this device's a box gave back
    accepted: Mutex<u64>,
    // one turn at a time
    turning: Mutex<()>,
    said: Mutex<(Vec<String>, Option<String>)>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    carrying: carrying::Carrying,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Drive {
    /// What is kept in `dir`, the app's folder. One that cannot be read now
    /// is not written over: this run does nothing
    pub fn open(&self, dir: &Path) {
        if self.state().is_some() {
            return;
        }
        let f = dir.join(FILE);
        let s = match kept::read(&f) {
            Ok(None) => State::default(),
            Ok(Some(b)) => serde_json::from_slice(&b).unwrap_or_else(|_| {
                eprintln!("network key: its state is damaged, kept beside: {:?}", kept::set_aside(&f, &b));
                // it may have said off
                State { on: false, ..State::default() }
            }),
            Err(e) => return eprintln!("network key: its state is not read: {e}"),
        };
        #[cfg(target_os = "android")]
        self.carrying.at(crate::door::address(dir));
        *held(&self.dir) = Some(dir.to_path_buf());
        *held(&self.state) = Some(s);
    }

    fn state(&self) -> Option<State> {
        held(&self.state).clone()
    }

    fn change(&self, f: impl FnOnce(&mut State)) -> Result<State, String> {
        let mut at = held(&self.state);
        let mut s = at.clone().ok_or("this device's network settings are not read")?;
        f(&mut s);
        let dir = held(&self.dir).clone().ok_or("no folder")?;
        kept::write(&dir.join(FILE), &serde_json::to_vec(&s).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        *at = Some(s.clone());
        Ok(s)
    }

    /// This device's record, as its box is offered it
    pub fn record(&self, keeper: &Keeper, mine: &Mine) -> Option<Vec<u8>> {
        held(&self.pending).clone().or_else(|| keeper.net_key_of(&mine.account, &mine.device).map(|(_, r)| r.encode()))
    }

    // the next record, its number on the disk before anybody hears it
    fn sign(&self, t: &Turn, which: Which, own: Option<&SigningKey>) -> Result<Rec, String> {
        let now = now();
        let (account, device) = (t.mine.account, t.mine.device);
        t.keeper.right_the_clock(&account, &device, now);
        let back = t.keeper.net_key_of(&account, &device).map(|(n, _)| n);
        let heard = Some(*held(&self.accepted)).filter(|n| *n <= now.saturating_add(netkey::AHEAD)).unwrap_or(0);
        let accepted = mine::accepted(back.as_ref(), &account, &device, now).max(heard);
        let mut number = 0;
        self.change(|s| {
            number = mine::number(&s.signed, accepted, now);
            s.signed = s.signed.after(which, number, now);
        })?;
        Ok(netkey::sign(account, device, t.by, own, number))
    }

    // with this device's own records, which its networks go by, and offered
    fn tell(&self, t: &Turn, rec: &Rec) {
        t.keeper.take(&[rec.encode()], now());
        *held(&self.pending) = None;
        (t.offer)();
    }

    // carried by the device's own key: a record without another says that this
    // device knows them, and that an older one is over
    fn without(&self, t: &Turn) -> Result<(), String> {
        let rec = self.sign(t, Which::None, None)?;
        self.tell(t, &rec);
        Ok(())
    }

    /// One turn, after each sync while unlocked. Another under way is enough
    pub fn turn(&self, t: &Turn) {
        let Ok(_one) = self.turning.try_lock() else { return };
        let Some(s) = self.state() else { return };
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let r = self.carried(t, &s);
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let r = match mine::due(&s.signed, false, t.unlocked, now()) {
            Some(_) => self.without(t),
            None => Ok(()),
        };
        if let Err(e) = r {
            eprintln!("network key: {e}");
        }
        self.leaves_the_vpn(t.joins);
    }

    /// Whether the app keeps off the system: a phone has one VPN, which the
    /// service has while it carries the networks. Said before the app joins
    /// anything, and again whenever that changes
    pub fn leaves_the_vpn(&self, joins: &Joins) {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        joins.in_app_only(self.carrying.one_vpn() && self.state().is_some_and(|s| s.on && s.over.is_some()));
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let _ = joins;
    }

    pub fn shown(&self) -> Shown {
        let s = self.state();
        let (waits, why) = held(&self.said).clone();
        let started = s.as_ref().is_some_and(|s| s.over.is_some());
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let (offered, until_restart) = (s.is_some() && self.carrying.able(), self.carrying.in_memory());
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let (offered, until_restart) = (false, false);
        Shown { offered, on: s.is_some_and(|s| s.on), started, waits, why, until_restart: started && until_restart }
    }
}

/// A connection to a name on a network, whoever carries it
pub enum Opened {
    App(tokio::runtime::Handle, Arc<Stack>, std::net::SocketAddr),
    #[cfg(any(target_os = "linux", target_os = "android"))]
    Service(commonty_agent::ipc::Halves, carrying::Ends),
}

impl Opened {
    /// Carried between `from` and `into` until either side closes
    pub fn carry(self, from: Box<dyn Read + Send>, into: Box<dyn Write + Send>) {
        match self {
            Opened::App(rt, stack, to) => crate::carry(&rt, &stack, to, from, into),
            #[cfg(any(target_os = "linux", target_os = "android"))]
            Opened::Service(halves, ends) => carrying::carried_by_it(halves, ends, from, into),
        }
    }

    /// One try at it, as a packet that wakes what sleeps there
    pub fn poke(self, most: Duration) {
        match self {
            Opened::App(rt, stack, to) => {
                let _ = rt.block_on(tokio::time::timeout(most, async move {
                    if let Some((_up, mut down)) = stack.open(to).await {
                        down.recv().await;
                    }
                }));
            }
            // its first packet goes before the service answers us; held a
            // little, since letting go ends the try
            #[cfg(any(target_os = "linux", target_os = "android"))]
            Opened::Service(halves, ends) => {
                std::thread::sleep(most);
                drop((halves, ends));
            }
        }
    }
}

// without a service of its own yet, the app alone
#[cfg(not(any(target_os = "linux", target_os = "android")))]
impl Drive {
    pub fn connect(&self, joins: &Joins, rt: tokio::runtime::Handle, name: &str, port: u16) -> Result<Opened, String> {
        let (stack, ip) = joins.reach(name).ok_or_else(|| format!("{name} is not on a network this device is on"))?;
        Ok(Opened::App(rt, stack, (ip, port).into()))
    }

    pub fn forward(&self, joins: &Joins, _: &Keeper, _: &Key, name: &str, port: u16) -> Result<crate::Forward, String> {
        joins.forward(name, port)
    }

    pub fn unforward(&self, joins: &Joins, local: u16) -> Result<(), String> {
        joins.unforward(local)
    }

    pub fn set_system(&self, joins: &Joins, on: bool) -> Result<(), String> {
        joins.set_system(on)
    }

    pub fn switch(&self, on: bool) -> Result<(), String> {
        self.change(|s| s.on = on).map(|_| ())
    }

    pub fn up(&self) -> bool {
        false
    }

    pub fn status(&self, joins: &Joins, router: Option<&Arc<commonty_network::Router>>) -> serde_json::Value {
        let mut v = joins.status(router);
        v["locked"] = serde_json::json!(self.shown());
        v
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod carrying;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_on_until_turned_off_and_what_cannot_be_read_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let d = Drive::default();
        assert!(d.change(|s| s.on = false).is_err(), "not opened");
        d.open(dir.path());
        assert!(d.state().unwrap().on);
        d.change(|s| s.on = false).unwrap();
        let again = Drive::default();
        again.open(dir.path());
        assert!(!again.state().unwrap().on);
        // damaged: kept beside, begun anew, and off, as it may have said
        std::fs::write(dir.path().join(FILE), b"{\"on").unwrap();
        let anew = Drive::default();
        anew.open(dir.path());
        assert_eq!(anew.state(), Some(State { on: false, ..State::default() }));
        assert!(std::fs::read_dir(dir.path()).unwrap().any(|f| f.unwrap().file_name().to_string_lossy().contains("unreadable")));
        // not to be read: nothing is done, nothing written over
        std::fs::remove_file(dir.path().join(FILE)).ok();
        std::fs::create_dir(dir.path().join(FILE)).unwrap();
        let none = Drive::default();
        none.open(dir.path());
        assert!(none.state().is_none() && none.change(|s| s.on = false).is_err());
    }
}
