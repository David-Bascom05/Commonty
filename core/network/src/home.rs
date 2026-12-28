//! Devices in the home a box stands in (docs/design/compute.md, Devices at
//! home): a printer, a NAS or a camera the box's owner switched on, reached
//! from their own devices as `<name>.home.<owner>.internal`, carried by that
//! box. Which ones is a list one of the owner's devices signs. The list goes
//! to that box and to the owner's devices only, never with the records every
//! box passes on: what stands in somebody's home is nobody else's to know.
//!
//! A device is known by its hardware address, never by the address the
//! router lent it: that one is not in the list at all, so an address that
//! moved on to another device opens nothing.

use crate::addr::{label, valid_name};
use crate::records::Key;
use crate::rules::{Entry, Role};
use commonty_transport::NodeKey;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

/// The protocol a box answers its owner's devices on: one JSON `Ask` a
/// stream, one line back
pub const ALPN: &[u8] = b"commonty/home/1";
/// how far past a node's clock a list's version (a time) may lie: a device
/// since removed must not have signed one that no later list passes
pub const AHEAD: u64 = 24 * 3600;

const DOMAIN: &[u8] = b"commonty network home devices v1\0";
/// devices switched on in one home, at most
pub const MOST_DEVICES: usize = 16;
/// ports of one device, at most
pub const MOST_PORTS: usize = 32;
/// a signed list's bytes, at most
pub const MOST_BYTES: usize = 32 << 10;
const MOST_TITLE: usize = 60;

/// What the owner's device asks of a box
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum Ask {
    /// a look at the home, now
    Scan,
    /// the list the box goes by, and the highest version it took
    List,
    Set { list: Signed },
}

/// A device a look at the home found
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub mac: String,
    pub address: Ipv4Addr,
    pub title: String,
    pub maker: String,
    pub kind: String,
    pub ports: Vec<u16>,
}

/// One device the owner switched on
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// its label on the network: `printer` is `printer.home.<owner>.internal`
    pub name: String,
    /// what it calls itself, shown and never run
    pub title: String,
    /// `printer`, `nas`, `camera`, `tv`, `router` or `other`
    pub kind: String,
    /// its hardware address, `aa:bb:cc:dd:ee:ff`: which device it is
    pub mac: String,
    /// the ports switched on with it (TCP)
    pub ports: Vec<u16>,
}

/// What one box may reach in its home, as its owner's device signs it
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// the owner's account and the box's key, hex
    pub account: String,
    #[serde(rename = "box")]
    pub box_key: String,
    pub version: u64,
    pub devices: Vec<Device>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    pub body: String,
    pub by: String,
    pub sig: String,
}

fn key(s: &str) -> Option<Key> {
    let mut k = [0; 32];
    hex::decode_to_slice(s, &mut k).ok()?;
    (hex::encode(k) == s).then_some(k)
}

/// A hardware address of one device as a list writes it: lower case, not
/// none and not a group's
pub fn valid_mac(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    let hex2 = |p: &&str| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    parts.len() == 6
        && parts.iter().all(hex2)
        && s != "00:00:00:00:00:00"
        && u8::from_str_radix(parts[0], 16).is_ok_and(|b| b & 1 == 0)
}

/// Words a device says of itself, fit to be shown: one line, no control or
/// direction-changing characters, at most 60 letters
pub fn title(s: &str) -> String {
    let odd = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let words: String = s.chars().filter(|c| !odd(*c)).collect();
    words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MOST_TITLE).collect::<String>().trim_end().to_string()
}

impl Device {
    fn ok(&self) -> bool {
        valid_name(&self.name)
            && !self.name.contains('.')
            && title(&self.title) == self.title
            && matches!(self.kind.as_str(), "printer" | "nas" | "camera" | "tv" | "router" | "other")
            && valid_mac(&self.mac)
            && !self.ports.is_empty()
            && self.ports.len() <= MOST_PORTS
            && !self.ports.contains(&0)
    }
}

impl List {
    pub fn account(&self) -> Option<Key> {
        key(&self.account)
    }

    pub fn on(&self) -> Option<NodeKey> {
        key(&self.box_key).map(NodeKey)
    }

    fn ok(&self) -> bool {
        let one_each = |of: fn(&Device) -> &String| self.devices.iter().map(of).collect::<BTreeSet<_>>().len() == self.devices.len();
        self.account().is_some()
            && self.on().is_some()
            && self.devices.len() <= MOST_DEVICES
            && self.devices.iter().all(Device::ok)
            && one_each(|d| &d.name)
            && one_each(|d| &d.mac)
    }

    /// Signed by a device's key (a keystore's signs for itself). None for a
    /// list no node would take
    pub fn sign(&self, by: Key, sign: impl Fn(&[u8]) -> [u8; 64]) -> Option<Signed> {
        if !self.ok() {
            return None;
        }
        let body = serde_json::to_string(self).ok()?;
        let sig = hex::encode(sign(&bytes(&body)));
        (body.len() <= MOST_BYTES).then_some(Signed { body, by: hex::encode(by), sig })
    }

    // what it adds to its owner's network
    pub(crate) fn entries<'a>(&'a self, owner: &'a str) -> impl Iterator<Item = Entry> + 'a {
        let carrier = self.on();
        self.devices.iter().filter_map(move |d| {
            Some(Entry { name: node_name(&d.name), owner: owner.to_string(), carrier: carrier?, device: None, role: Role::Home, hosted: true })
        })
    }
}

fn bytes(body: &str) -> Vec<u8> {
    let mut m = DOMAIN.to_vec();
    m.extend_from_slice(body.as_bytes());
    m
}

/// A home device's node name: `printer` is `printer.home`
pub fn node_name(name: &str) -> String {
    format!("{name}.home")
}

impl Signed {
    /// The list and the device key that signed it. Whether that device may
    /// say so is for whoever holds the records
    pub fn open(&self) -> Option<(Key, List)> {
        if self.body.len() > MOST_BYTES {
            return None;
        }
        let by = key(&self.by)?;
        let mut sig = [0; 64];
        hex::decode_to_slice(&self.sig, &mut sig).ok()?;
        let vk = VerifyingKey::from_bytes(&by).ok().filter(|v| !v.is_weak())?;
        vk.verify_strict(&bytes(&self.body), &Signature::from_bytes(&sig)).ok()?;
        let list: List = serde_json::from_str(&self.body).ok()?;
        list.ok().then_some((by, list))
    }
}

/// A free label for a device called `title`, or of this kind when it says
/// nothing a label can be made of
pub fn free_name(title: &str, kind: &str, taken: &BTreeSet<String>) -> String {
    let mut first: String = label(title).chars().take(40).collect();
    while first.ends_with('-') {
        first.pop();
    }
    if first.is_empty() {
        first = if kind == "other" { "device".into() } else { label(kind) };
    }
    (1..).map(|i| if i == 1 { first.clone() } else { format!("{first}-{i}") }).find(|n| !taken.contains(n)).expect("a free name")
}

/// A device switched on or off, not yet in a signed list
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switch {
    /// its name is given when it is put in the list
    pub device: Device,
    pub on: bool,
}

/// `devices` with the switches made, in their order: a device already on
/// keeps its name
pub fn switched(mut devices: Vec<Device>, switches: &[Switch]) -> Vec<Device> {
    for s in switches {
        let had = devices.iter().position(|d| d.mac == s.device.mac).map(|i| devices.remove(i));
        if !s.on {
            continue;
        }
        let taken = devices.iter().map(|d| d.name.clone()).collect();
        let name = had.map(|d| d.name).unwrap_or_else(|| free_name(&s.device.title, &s.device.kind, &taken));
        devices.push(Device { name, ..s.device.clone() });
    }
    devices
}

/// Whose lists a node goes by
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum For {
    /// none: a box that does not know its owner
    #[default]
    None,
    /// this box, in its owner's home
    Box { me: NodeKey, owner: Key },
    /// a device of this account, and the boxes the account has now
    Device { account: Key, boxes: BTreeSet<NodeKey> },
}

impl For {
    pub fn takes(&self, l: &List) -> bool {
        let (Some(account), Some(on)) = (l.account(), l.on()) else { return false };
        match self {
            For::None => false,
            For::Box { me, owner } => *me == on && *owner == account,
            For::Device { account: mine, boxes } => *mine == account && boxes.contains(&on),
        }
    }
}

/// What a node keeps of them, by box
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Kept {
    pub lists: BTreeMap<String, Signed>,
    /// the highest version taken of each box's: an older one said again,
    /// with a device since switched off, is stale
    pub marks: BTreeMap<String, u64>,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    pub(crate) fn printer() -> Device {
        Device { name: "printer".into(), title: "HP LaserJet".into(), kind: "printer".into(), mac: "3c:2a:f4:00:00:01".into(), ports: vec![631, 9100] }
    }

    fn list(devices: Vec<Device>) -> List {
        List { account: hex::encode([1; 32]), box_key: hex::encode([50; 32]), version: 1, devices }
    }

    #[test]
    fn a_list_is_whole_and_its_signers() {
        let k = SigningKey::from_bytes(&[7; 32]);
        let s = list(vec![printer()]).sign(k.verifying_key().to_bytes(), |m| k.sign(m).to_bytes()).unwrap();
        assert_eq!(s.open().unwrap(), (k.verifying_key().to_bytes(), list(vec![printer()])));
        let changed = Signed { body: s.body.replace("9100", "9101"), ..s.clone() };
        assert!(changed.open().is_none(), "a port added after it was signed");
        let other = SigningKey::from_bytes(&[8; 32]);
        assert!(Signed { by: hex::encode(other.verifying_key().to_bytes()), ..s }.open().is_none());
    }

    #[test]
    fn a_list_no_node_should_take_is_not_signed() {
        let refused = |d: Vec<Device>| list(d).sign([0; 32], |_| [0; 64]).is_none();
        assert!(refused(vec![Device { mac: "ff:ff:ff:ff:ff:ff".into(), ..printer() }]), "everybody's address");
        assert!(refused(vec![Device { mac: "3C:2A:F4:00:00:01".into(), ..printer() }]));
        assert!(refused(vec![Device { name: "a.b".into(), ..printer() }]));
        assert!(refused(vec![Device { ports: vec![], ..printer() }]));
        assert!(refused(vec![Device { title: "HP\u{202e}TV".into(), ..printer() }]));
        assert!(refused(vec![printer(), Device { name: "other".into(), ..printer() }]), "one device twice");
        assert!(refused((0..=MOST_DEVICES as u8).map(|i| Device { name: format!("d{i}"), mac: format!("3c:2a:f4:00:00:{i:02x}"), ..printer() }).collect()));
    }

    #[test]
    fn names_are_free_and_plain() {
        let mut taken = BTreeSet::new();
        assert_eq!(free_name("HP LaserJet", "printer", &taken), "hp-laserjet");
        taken.insert("hp-laserjet".into());
        assert_eq!(free_name("HP LaserJet", "printer", &taken), "hp-laserjet-2");
        assert_eq!(free_name("打印机", "printer", &taken), "printer");
        assert_eq!(free_name("", "other", &taken), "device");
    }
}
