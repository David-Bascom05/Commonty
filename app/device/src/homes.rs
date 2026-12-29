//! Devices in the homes this account's boxes stand in (docs/design/compute.md,
//! Devices at home): what the person switched on or off, signed by this
//! device and given to the box, and the box's list read back for the private
//! network. A switch is taken at once and kept until its box has it: a box
//! that is away holds nobody up.

use crate::device::{now, Device};
use commonty_network::home::{switched, Ask, Device as HomeDevice, For, Found, Switch, ALPN, MOST_DEVICES};
use commonty_network::kept::Keeper;
use commonty_storage_net::home_list::settle;
use commonty_storage_net::remote::parse_spec;
use commonty_transport::{NodeAddr, NodeKey, Transport};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Key = [u8; 32];

/// a box's list is read again after this long, and sooner while its page is open
const READ_EVERY: u64 = 3600;
const READ_OPEN: u64 = 20;
const ASK_WAIT: Duration = Duration::from_secs(12);
const SCAN_WAIT: Duration = Duration::from_secs(60);

/// How a box answered last
#[derive(Clone, Debug, PartialEq, Eq)]
enum Said {
    /// it can look at its home
    Yes,
    No(String),
}

#[derive(Default)]
pub struct Homes {
    said: Arc<Mutex<BTreeMap<Key, Said>>>,
    read: Mutex<BTreeMap<Key, u64>>,
    // the boxes being asked now: one asking each
    busy: Arc<Mutex<BTreeSet<Key>>>,
}

struct Busy(Arc<Mutex<BTreeSet<Key>>>, Key);
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.1);
    }
}

/// One ask of a box, and its answer
pub(crate) async fn asked(t: Arc<dyn Transport>, addr: NodeAddr, alpn: &[u8], ask: &impl serde::Serialize, wait: Duration) -> Result<Value, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let out = tokio::time::timeout(wait, async {
        let conn = t.dial(&addr, alpn).await.map_err(|e| e.to_string())?;
        let mut s = conn.open().await.map_err(|e| e.to_string())?;
        s.send.write_all(&serde_json::to_vec(ask).map_err(|e| e.to_string())?).await.map_err(|e| e.to_string())?;
        s.send.shutdown().await.map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        (&mut s.recv).take(1 << 20).read_to_end(&mut out).await.map_err(|e| e.to_string())?;
        Ok::<_, String>(out)
    })
    .await
    .map_err(|_| "the box did not answer".to_string())??;
    let v: Value = serde_json::from_slice(&out).map_err(|_| "the box said something else".to_string())?;
    match v["error"].as_str() {
        Some(e) => Err(e.into()),
        None => Ok(v["ok"].clone()),
    }
}

impl Device {
    // the account's boxes by key, with their names
    pub(crate) fn home_boxes(&self) -> Result<Vec<(Key, String)>, String> {
        self.with_client(|c| {
            let on: BTreeSet<Key> = crate::boxes::seen(c).into_iter().filter(|b| !b.removed).map(|b| b.key).collect();
            let mut out: BTreeMap<Key, String> = BTreeMap::new();
            for b in &c.cat.boxes {
                if let Some((k, _)) = parse_spec(&b.path).filter(|(k, _)| on.contains(k)) {
                    out.insert(k, b.name.clone());
                }
            }
            Ok(out.into_iter().collect())
        })
    }

    /// After each sync: whose lists the network goes by, and each box asked
    /// again when its turn came or something waits for it
    pub(crate) fn homes_turn(&self) {
        if self.bound().is_some_and(|b| b.guest) {
            return;
        }
        self.homes_ask(READ_EVERY);
    }

    fn homes_ask(&self, every: u64) {
        let (Some(keeper), Ok(boxes), Ok(account)) = (self.privnet.held(), self.home_boxes(), self.account_key()) else { return };
        keeper.homes_for(For::Device { account, boxes: boxes.iter().map(|(k, _)| NodeKey(*k)).collect() });
        for (key, _) in boxes {
            let waits = !self.privnet.home.of(&key).is_empty();
            let last = self.homes.read.lock().unwrap_or_else(|e| e.into_inner()).get(&key).copied().unwrap_or(0);
            if waits || last + every <= now() {
                self.home_settle(&keeper, account, key);
            }
        }
    }

    // behind whatever asked: never waited for
    fn home_settle(&self, keeper: &Arc<Keeper>, account: Key, key: Key) {
        let Ok(Some(((addr, t, rt), device))) = self.with_client(|c| Ok(self.net.box_dial_key(c, &key).map(|d| (d, c.device_key())))) else { return };
        if !self.homes.busy.lock().unwrap_or_else(|e| e.into_inner()).insert(key) {
            return;
        }
        let busy = Busy(self.homes.busy.clone(), key);
        self.homes.read.lock().unwrap_or_else(|e| e.into_inner()).insert(key, now());
        let (keeper, said, waiting) = (keeper.clone(), self.homes.said.clone(), self.privnet.home.clone());
        rt.spawn(async move {
            let _busy = busy;
            let r = settle(&keeper, &account, &key, &*device, || waiting.of(&key), |took| waiting.done(&key, took), |a| { let (t, addr) = (t.clone(), addr.clone()); async move { asked(t, addr, ALPN, &a, ASK_WAIT).await } }).await;
            if let Err(e) = &r {
                eprintln!("home: {}: {e}", hex::encode(&key[..4]));
            }
            let mut said = said.lock().unwrap_or_else(|e| e.into_inner());
            // one that could once and is away now still can
            if r.is_ok() || said.get(&key) != Some(&Said::Yes) {
                said.insert(key, r.map(|_| Said::Yes).unwrap_or_else(Said::No));
            }
        });
    }

    /// What the window shows: each box that can look at its home, and what is
    /// switched on there, from what this device holds
    pub fn homes_shown(&self) -> Result<Value, String> {
        self.homes_ask(READ_OPEN);
        let lists = self.privnet.held().map(|k| k.home_lists()).unwrap_or_default();
        let said = self.homes.said.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let busy = self.homes.busy.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let me = self.username().unwrap_or_default();
        let boxes: Vec<Value> = self
            .home_boxes()?
            .into_iter()
            .filter_map(|(key, name)| {
                let list = lists.iter().find(|(_, l, _)| l.on() == Some(NodeKey(key))).map(|(_, l, _)| l.devices.clone());
                let waiting = self.privnet.home.of(&key);
                if list.is_none() && waiting.is_empty() && said.get(&key) != Some(&Said::Yes) {
                    return None;
                }
                let held = list.unwrap_or_default();
                let on: Vec<Value> = switched(held, &waiting).into_iter().map(|d| {
                    let late = waiting.iter().any(|s| s.device.mac == d.mac);
                    json!({ "mac": d.mac, "title": d.title, "kind": d.kind, "ports": d.ports, "waiting": late,
                        "address": format!("{}.{}.internal", commonty_network::home::node_name(&d.name), commonty_network::addr::label(&me)) })
                }).collect();
                Some(json!({ "key": hex::encode(key), "name": name, "on": on, "waiting": !waiting.is_empty() }))
            })
            .collect();
        Ok(json!({ "boxes": boxes, "asking": !busy.is_empty() }))
    }

    /// A look at the home one of the account's boxes stands in, now
    pub fn home_scan(&self, key: &str) -> Result<Value, String> {
        let key = self.home_box(key)?;
        let (addr, t, rt) = self.with_client(|c| self.net.box_dial_key(c, &key).ok_or_else(|| "not connected to the fleet".to_string()))?;
        let v = crate::net::off_runtime(|| rt.block_on(asked(t, addr, ALPN, &Ask::Scan, SCAN_WAIT)))?;
        let found: Vec<Found> = serde_json::from_value(v["found"].clone()).map_err(|_| "the box said something else".to_string())?;
        // the box's words, made fit to show here too
        let found: Vec<Value> = found.into_iter().filter(|f| commonty_network::home::valid_mac(&f.mac)).map(|f| {
            json!({ "mac": f.mac, "address": f.address, "kind": f.kind, "ports": f.ports,
                "title": commonty_network::home::title(&f.title), "maker": commonty_network::home::title(&f.maker) })
        }).collect();
        Ok(json!({ "found": found }))
    }

    /// A device there switched on or off, taken at once
    pub fn home_switch(&self, key: &str, device: &Value, on: bool) -> Result<(), String> {
        let key = self.home_box(key)?;
        let text = |k: &str| commonty_network::home::title(device[k].as_str().unwrap_or_default());
        let mac = device["mac"].as_str().filter(|m| commonty_network::home::valid_mac(m)).ok_or("which device")?.to_string();
        let mut ports: Vec<u16> = serde_json::from_value(device["ports"].clone()).unwrap_or_default();
        ports.retain(|p| *p != 0);
        ports.truncate(commonty_network::home::MOST_PORTS);
        if on && ports.is_empty() {
            return Err("nothing answers on this device".into());
        }
        let kind = text("kind");
        let kind = if ["printer", "nas", "camera", "tv", "router"].contains(&kind.as_str()) { kind } else { "other".into() };
        let keeper = self.privnet_keeper().ok_or("this device has no private networks")?;
        let held = keeper.home_lists().into_iter().find(|(_, l, _)| l.on() == Some(NodeKey(key))).map(|(_, l, _)| l.devices).unwrap_or_default();
        let one = Switch { device: HomeDevice { name: String::new(), title: text("title"), kind, mac, ports }, on };
        let mut all = self.privnet.home.of(&key);
        all.push(one.clone());
        if on && switched(held, &all).len() > MOST_DEVICES {
            return Err(format!("at most {MOST_DEVICES} devices in one home"));
        }
        self.privnet.home.add(&key, one)?;
        self.home_settle(&keeper, self.account_key()?, key);
        Ok(())
    }

    pub(crate) fn home_box(&self, key: &str) -> Result<Key, String> {
        self.home_boxes()?.into_iter().map(|(k, _)| k).find(|k| hex::encode(k) == key).ok_or_else(|| "no box of yours by that key".into())
    }
}
