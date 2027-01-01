//! The private networks on this device (docs/design/compute.md, Networking).
//! The device keeps the signed records (a `Keeper`, beside its other state):
//! what its box sends on the live change feed, every record checked here,
//! and what it reads itself, offered to the box (its users log, its
//! organisations' access records, the guests ledger, its servers' invite
//! lists). A router on its transport follows the records; how the device
//! joins each network it is on, and its forwards: commonty-app-network.

use commonty_accounts_core::access;
use commonty_app_network::Joins;
pub use commonty_app_network::{carry, forward_name_ok, system_offered, Forward, Joined, Settings};
#[cfg(target_os = "linux")]
pub use commonty_app_network::{drive::carrying::started as service, helper, notice::started as notice, signin::started as signin};
#[cfg(target_os = "linux")]
pub use commonty_app_network::{limits::not_the_persons, signin::{told as sign_in_told, SIGNED_IN}};
#[cfg(target_os = "linux")]
pub use commonty_network::out::signin::{clock, FIRST as SIGN_IN_FIRST, LASTS as SIGN_IN_LASTS, USER as SIGN_IN_USER};
use commonty_network::home::Switch;
use commonty_network::kept::{self, Keeper, Signers};
use commonty_network::records::Org;
use commonty_network::Router;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const RECORDS_FILE: &str = "network-records.json";
pub const HOME_FILE: &str = "network-home.json";
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// what runs on one transport: a new one (an unlock) starts it again
struct Running {
    endpoint: usize,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

/// Who may join a game server by its owner's list
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerList {
    pub invited: Vec<[u8; 32]>,
    pub managers: Vec<[u8; 32]>,
}

// what one signed list is called where another names it
fn list_id(by: &str, body: &str) -> String {
    blake3::hash(format!("{by}{body}").as_bytes()).to_hex()[..32].to_string()
}

/// Whose game servers this device joins the networks of, beside this person's
/// own and those of the organisations they are a member of. An invitation from
/// anybody else is asked about first (docs/design/games.md)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LetIn {
    /// a guest: each server came by a link they opened themselves
    pub all: bool,
    /// this person's friends
    pub owners: BTreeSet<[u8; 32]>,
    /// servers this person said yes to
    pub things: BTreeSet<String>,
    /// organisations this person said yes to, by their access records' ids
    pub orgs: BTreeSet<[u8; 32]>,
}

impl LetIn {
    fn has(&self, owner: &[u8; 32], thing: &str) -> bool {
        self.all || self.owners.contains(owner) || self.things.contains(thing)
    }
}

#[derive(Default)]
struct Gate {
    me: Option<[u8; 32]>,
    // None: not known yet in this sitting, which lets nobody else in
    known: Option<LetIn>,
}

impl Gate {
    fn has(&self, orgs: &[Org], owner: &[u8; 32], thing: &str) -> Option<bool> {
        if self.me == Some(*owner) {
            return Some(true);
        }
        let org = orgs.iter().find(|o| o.key == *owner).map(|o| self.org(o));
        match (org, &self.known) {
            (Some(Some(true)), _) => Some(true),
            (_, known) => known.as_ref().map(|l| l.has(owner, thing)),
        }
    }

    // An organisation adds whom it likes, so being in one is no yes to it;
    // founding it is, for as long as they are in it
    fn org(&self, o: &Org) -> Option<bool> {
        let me = self.me?;
        if !access::belongs(&o.access, &me) {
            return Some(false);
        }
        if o.founder == me {
            return Some(true);
        }
        self.known.as_ref().map(|l| l.all || l.orgs.contains(&o.record))
    }
}

#[derive(Default)]
pub struct Privnet {
    let_in: Arc<Mutex<Gate>>,
    // one_list
    lists: Mutex<()>,
    keeper: Mutex<Option<Arc<Keeper>>>,
    running: Mutex<Option<Running>>,
    // the guests ledger as last read or answered, and when it was read
    ledger: Mutex<(Option<Vec<u8>>, u64)>,
    // invite lists this device signed, by thing
    invites: Mutex<BTreeMap<String, Vec<u8>>>,
    /// how this device joins its networks, and its forwards
    joins: Joins,
    /// its network key, and the service that has the networks while locked
    pub drive: commonty_app_network::drive::Drive,
    /// the sitting of the last turn of the network key, and one more
    pub turned: std::sync::atomic::AtomicU64,
    /// whether the account says the person was told that it stays on; None
    /// before a sync has looked
    pub told: Mutex<Option<bool>>,
    /// devices at home switched and not yet with their box
    pub home: Switches,
}

/// The devices at home switched since their box last took a list, by the
/// box's key, kept on disk (homes.rs)
#[derive(Clone, Default)]
pub struct Switches {
    waiting: Arc<Mutex<BTreeMap<String, Vec<Switch>>>>,
    dir: Arc<Mutex<Option<PathBuf>>>,
}

impl Switches {
    pub fn of(&self, on: &[u8; 32]) -> Vec<Switch> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).get(&hex::encode(on)).cloned().unwrap_or_default()
    }

    /// The last word on a device is the one that counts
    pub fn add(&self, on: &[u8; 32], s: Switch) -> Result<(), String> {
        self.change(on, |of| {
            of.retain(|x| x.device.mac != s.device.mac);
            of.push(s);
        })
    }

    /// These are in a list the box took; one switched again since stays
    pub fn done(&self, on: &[u8; 32], took: &[Switch]) {
        if let Err(e) = self.change(on, |of| of.retain(|x| !took.contains(x))) {
            eprintln!("home: what the box took, not kept: {e}");
        }
    }

    fn change(&self, on: &[u8; 32], f: impl FnOnce(&mut Vec<Switch>)) -> Result<(), String> {
        let mut now = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = now.clone();
        f(next.entry(hex::encode(on)).or_default());
        next.retain(|_, of| !of.is_empty());
        if next != *now {
            if let Some(dir) = self.dir.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                write(dir, HOME_FILE, &next)?;
            }
            *now = next;
        }
        Ok(())
    }

    fn read(&self, dir: &Path) {
        use commonty_storage::kept;
        let f = dir.join(HOME_FILE);
        let kept = match kept::read(&f) {
            Ok(None) => Default::default(),
            Ok(Some(b)) => serde_json::from_slice(&b).unwrap_or_else(|_| {
                eprintln!("home: the switches waiting are damaged, kept beside: {:?}", kept::set_aside(&f, &b));
                Default::default()
            }),
            // left as it is: this run's switches are held in memory alone
            Err(e) => return eprintln!("home: the switches waiting are not read: {e}"),
        };
        *self.waiting.lock().unwrap_or_else(|e| e.into_inner()) = kept;
        *self.dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_path_buf());
    }
}

fn write(dir: &Path, name: &str, what: &impl Serialize) -> Result<(), String> {
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec(what).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(name)).map_err(|e| e.to_string())
}

/// The controller's key as fleet.json names it
pub fn control_key() -> Option<String> {
    let f: Value = crate::signin::fleet();
    f["controlKey"].as_str().map(str::to_string)
}

/// The keeper's signers, from fleet.json: the users log's owner and admins,
/// the names key, the controller's key
pub fn signers(owner: Option<[u8; 32]>, admins: &[String], names: Option<[u8; 32]>, control_key: Option<&str>) -> Option<Signers> {
    let mut controller = [0u8; 32];
    hex::decode_to_slice(control_key?, &mut controller).ok()?;
    Some(Signers { owner: owner?, admins: (!admins.is_empty()).then(|| admins.to_vec())?, names: names?, controller })
}

// its forwards and how it joins, as the window asks for them
impl std::ops::Deref for Privnet {
    type Target = Joins;
    fn deref(&self) -> &Joins {
        &self.joins
    }
}

impl Privnet {
    /// The keeper, made once with the fleet's signers (None: this build
    /// does not know them, so there are no private networks)
    pub fn keeper(&self, dir: &Path, signers: Option<Signers>) -> Option<Arc<Keeper>> {
        let mut k = self.keeper.lock().unwrap_or_else(|e| e.into_inner());
        if k.is_none() {
            let s = signers?;
            let made = Arc::new(Keeper::new(s, Some(dir.join(RECORDS_FILE))));
            let let_in = self.let_in.clone();
            made.join_only(Box::new(move |f, of| {
                let gate = let_in.lock().unwrap_or_else(|e| e.into_inner());
                match of {
                    kept::Joining::Thing(h) => h.kind != commonty_network::records::HostedKind::GameServer || gate.has(&f.orgs, &h.owner, &h.thing) == Some(true),
                    kept::Joining::Org(o) => gate.org(o) == Some(true),
                }
            }));
            *k = Some(made);
            #[cfg(target_os = "android")]
            commonty_app_network::set_phone(crate::android::phone_for_networks());
            self.joins.open(dir);
            self.drive.open(dir);
            self.drive.leaves_the_vpn(&self.joins);
            self.home.read(dir);
        }
        k.clone()
    }

    pub fn held(&self) -> Option<Arc<Keeper>> {
        self.keeper.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whose servers are joined, from now on
    pub fn let_in(&self, now: LetIn) {
        let mut l = self.let_in.lock().unwrap_or_else(|e| e.into_inner());
        if l.known.as_ref() != Some(&now) {
            l.known = Some(now);
            drop(l);
            if let Some(k) = self.held() {
                k.rule_changed();
            }
        }
    }

    /// Whose device this is: their own servers wait for nothing
    pub fn mine(&self, me: [u8; 32]) {
        let mut l = self.let_in.lock().unwrap_or_else(|e| e.into_inner());
        if l.me != Some(me) {
            l.me = Some(me);
            drop(l);
            if let Some(k) = self.held() {
                k.rule_changed();
            }
        }
    }

    /// Whether `let_in` was said in this sitting
    pub fn lets_known(&self) -> bool {
        self.let_in.lock().unwrap_or_else(|e| e.into_inner()).known.is_some()
    }

    /// Whether `owner`'s server `thing` is joined, or its invitation is still
    /// to be asked about, by the keeper's organisations. None: not known yet
    pub fn lets(&self, orgs: &[Org], owner: &[u8; 32], thing: &str) -> Option<bool> {
        self.let_in.lock().unwrap_or_else(|e| e.into_inner()).has(orgs, owner, thing)
    }

    /// A guests ledger this device was given (a step's answer, a read):
    /// kept and offered to the box
    pub fn set_ledger(&self, record: &Value, read: bool) {
        if record["k"].as_str() != Some("guests") {
            return;
        }
        let mut l = self.ledger.lock().unwrap_or_else(|e| e.into_inner());
        l.0 = Some(record.to_string().into_bytes());
        if read {
            l.1 = now();
        }
        if let Some(k) = self.held() {
            k.take(&[record.to_string().into_bytes()], now());
        }
    }

    /// A read of the ledger that failed: tried again at the next turn
    pub fn ledger_tried(&self) {
        self.ledger.lock().unwrap_or_else(|e| e.into_inner()).1 = now();
    }

    /// Whether the guests ledger is due to be read again
    pub fn ledger_due(&self) -> bool {
        self.ledger.lock().unwrap_or_else(|e| e.into_inner()).1 + commonty_accounts_worker::guestbook::READ_EVERY <= now()
    }

    /// A game server's invite list, signed by this device for its account's
    /// server `name`: the members it invites and those who manage it, a
    /// version past any held, kept and offered to the box
    pub fn sign_invites(&self, account: &[u8; 32], name: &str, invited: &[[u8; 32]], managers: &[[u8; 32]], device: &dyn commonty_storage::keys::KeySigner) -> Result<(), String> {
        // never below the clock, so a list made on another device is passed
        let version = self.newest_list(account, name).map_or(0, |h| h.version.saturating_add(1)).max(now());
        let list = ServerList { invited: invited.to_vec(), managers: managers.to_vec() };
        self.set_invites(self.signed_list(account, name, &list, version, device)?.1);
        Ok(())
    }

    /// A list signed and not kept yet, and its id
    pub(crate) fn signed_list(&self, account: &[u8; 32], name: &str, list: &ServerList, version: u64, device: &dyn commonty_storage::keys::KeySigner) -> Result<(String, Vec<u8>), String> {
        let thing = commonty_accounts_guests::game_thing(account, name);
        if !commonty_accounts_guests::valid_thing(&thing) || list.invited.len() + list.managers.len() > kept::MOST_INVITED {
            return Err("a server's name, and at most 1000 people".into());
        }
        let list = kept::Invites {
            thing,
            version,
            managers: list.managers.iter().map(hex::encode).collect(),
            invited: list.invited.iter().map(hex::encode).collect(),
        };
        let rec = kept::sign_invites_with(device.public(), |m| device.sign(m), &list);
        let kept::Rec::Invites { body, by, .. } = &rec else { return Err("no invite list".into()) };
        Ok((list_id(by, body), rec.encode()))
    }

    /// Held from reading an invite list to signing the next one: two changes at
    /// once would each miss the other's, and bring back whom one took off
    pub fn one_list(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lists.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The newest invite list held for `owner`'s server `name`: whom it
    /// invites, and who manages it. None: none has reached this device
    pub fn server_list(&self, owner: &[u8; 32], name: &str) -> Option<ServerList> {
        self.newest_list(owner, name).map(|h| h.list)
    }

    /// The same, with its id and version
    pub fn newest_list(&self, owner: &[u8; 32], name: &str) -> Option<crate::invites::Held> {
        let thing = commonty_accounts_guests::game_thing(owner, name);
        let mut all = self.held().map(|k| k.all()).unwrap_or_default();
        all.extend(self.invites.lock().unwrap_or_else(|e| e.into_inner()).get(&thing).cloned());
        let lists = all.iter().filter_map(|r| match kept::Rec::decode(r) {
            Some(kept::Rec::Invites { body, by, .. }) => {
                let l = serde_json::from_str::<kept::Invites>(&body).ok().filter(|l| l.thing == thing)?;
                Some((l, list_id(&by, &body)))
            }
            _ => None,
        });
        let (list, id) = lists.max_by_key(|(l, id)| (l.version, id.clone()))?;
        let keys = |v: &[String]| v.iter().filter_map(|h| commonty_accounts::users::hex32(h).ok()).collect();
        Some(crate::invites::Held { id, version: list.version, list: ServerList { invited: keys(&list.invited), managers: keys(&list.managers) } })
    }

    /// Whether the controller has `owner`'s server `name` on a box now, as far
    /// as this device was told
    pub fn has_server(&self, owner: &[u8; 32], name: &str) -> bool {
        let thing = commonty_accounts_guests::game_thing(owner, name);
        self.held().is_some_and(|k| k.facts(now()).hosted.iter().any(|h| h.thing == thing))
    }

    /// An invite list this device signed for a server of its account
    pub fn set_invites(&self, rec: Vec<u8>) {
        let Some(kept::Rec::Invites { body, .. }) = kept::Rec::decode(&rec) else { return };
        let Ok(list) = serde_json::from_str::<kept::Invites>(&body) else { return };
        if let Some(k) = self.held() {
            k.take(std::slice::from_ref(&rec), now());
        }
        self.invites.lock().unwrap_or_else(|e| e.into_inner()).insert(list.thing, rec);
    }

    /// What this device offers its box: its users log, its organisations'
    /// access records, the guests ledger it holds, the invite lists it (`me`)
    /// signed, those of before the app was last closed among them, the access
    /// records as well (`Device::hand_over`)
    pub fn offered(&self, me: &[u8; 32], log: &[commonty_accounts_worker::wire::Record], head: Option<commonty_accounts_worker::wire::SignedHead>, access: &[([u8; 32], Vec<commonty_accounts_worker::orgs::Stored>)]) -> Vec<Vec<u8>> {
        let mut out = kept::log_pages(log);
        // the head the Worker signed: boxes count the log only up to one, and
        // one that parts from theirs is the Worker's second history
        out.extend(head.map(|head| kept::Rec::Head { head }.encode()));
        for (id, changes) in access {
            out.extend(kept::access_pages(id, changes));
        }
        if let Some(l) = self.ledger.lock().unwrap_or_else(|e| e.into_inner()).0.clone() {
            out.push(l);
        }
        let signed = self.invites.lock().unwrap_or_else(|e| e.into_inner());
        out.extend(signed.values().cloned());
        let me = hex::encode(me);
        let read: std::collections::BTreeSet<String> = access.iter().map(|(id, _)| hex::encode(id)).collect();
        out.extend(self.held().map(|k| k.all()).unwrap_or_default().into_iter().filter(|r| match kept::Rec::decode(r) {
            Some(kept::Rec::Invites { by, .. }) => by == me && !signed.values().any(|s| s == r),
            Some(kept::Rec::Access { id, .. }) => !read.contains(&id),
            _ => false,
        }));
        out
    }

    /// On the transport now running: its router follows the records, and
    /// this device joins its networks as the person chose
    pub fn run(&self, router: Option<(Arc<Router>, tokio::runtime::Handle, usize)>) {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let (Some((router, rt, endpoint)), Some(keeper)) = (router, self.held()) else {
            *running = None;
            self.joins.leave();
            return;
        };
        if running.as_ref().is_some_and(|r| r.endpoint == endpoint) {
            return;
        }
        self.joins.leave();
        let follow = rt.spawn(commonty_network::follow_records(keeper, router.clone()));
        let join = rt.spawn(self.joins.keep(router));
        *running = Some(Running { endpoint, tasks: vec![follow, join] });
    }

    /// On lock: the networks are left with the transport, and the app's own
    /// connections over those the service has end
    pub fn stop(&self) {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        self.drive.lock();
        self.run(None);
        *self.let_in.lock().unwrap_or_else(|e| e.into_inner()) = Gate::default();
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_at_home_waits_for_its_box_over_a_restart_and_the_last_word_counts() {
        use commonty_network::home::Device;
        let dir = tempfile::tempdir().unwrap();
        let sw = |on, port| Switch { device: Device { name: String::new(), title: "HP".into(), kind: "printer".into(), mac: "3c:2a:f4:00:00:01".into(), ports: vec![port] }, on };
        let s = Switches::default();
        s.read(dir.path());
        s.add(&[1; 32], sw(true, 631)).unwrap();
        let sent = s.of(&[1; 32]);
        // switched off while the box is being told it is on
        s.add(&[1; 32], sw(false, 631)).unwrap();
        s.done(&[1; 32], &sent);
        let again = Switches::default();
        again.read(dir.path());
        assert_eq!(again.of(&[1; 32]), vec![sw(false, 631)]);
        assert!(again.of(&[2; 32]).is_empty());
        again.done(&[1; 32], &[sw(false, 631)]);
        again.read(dir.path());
        assert!(again.of(&[1; 32]).is_empty());
    }
}
