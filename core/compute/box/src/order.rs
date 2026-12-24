// What the controller may ask of a box's computers, and how the box knows
// the controller asked it: each order is an envelope signed with the
// controller's key, for this fleet, this box and this controller epoch, with
// a sequence above every order taken before (so none is taken twice).

use crate::computer::{Computer, Os};
use commonty_control_worker::wire::Envelope;
use serde::{Deserialize, Serialize};

pub const OPERATION: &str = "compute-v1";

/// What the box trusts orders from, from its installed settings
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pins {
    pub fleet: String,
    pub controller_key: String,
    pub controller_epoch: u64,
    pub box_id: u64,
}

impl Pins {
    pub fn audience(&self) -> String {
        format!("compute/box/{}", self.box_id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Order {
    /// a new computer: its disks made, its first-boot seed settled
    Create { settings: Computer, user: String, ssh_keys: Vec<String> },
    Start { id: String },
    /// the controller's word, asked for after this service started, that the
    /// computer is still this box's: what its record says should run may
    Keep { id: String },
    /// it runs elsewhere, from its saved disk, under a newer placement: this
    /// box's copy is stopped and cleared (nothing sends this until computers
    /// are moved)
    Replaced { id: String },
    Stop { id: String },
    SaveNow { id: String },
    /// new cores, memory or disk sizes: disks only grow
    Resize { settings: Computer },
    /// a new system disk from the image (another OS if named); /home kept
    /// unless `wipe`
    Rebuild {
        id: String,
        #[serde(default)]
        os: Option<Os>,
        #[serde(default)]
        wipe: bool,
    },
    /// to Trash: stopped, its disks kept aside until purged. `closing`: its
    /// owner closed their account, and the box notes when by signed time
    /// (one in Trash already only notes it)
    Delete {
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        closing: bool,
    },
    /// back from Trash, stopped
    Restore { id: String },
    /// gone for good: its disks, key and user freed. `closed`: a closed
    /// account's, freed only once signed time is 90 days past the closing
    /// delete (accounts.md, Closing an account)
    Purge {
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        closed: bool,
    },
}

impl Order {
    /// its `do`
    pub fn verb(&self) -> &'static str {
        match self {
            Order::Create { .. } => "create",
            Order::Start { .. } => "start",
            Order::Keep { .. } => "keep",
            Order::Replaced { .. } => "replaced",
            Order::Stop { .. } => "stop",
            Order::SaveNow { .. } => "save-now",
            Order::Resize { .. } => "resize",
            Order::Rebuild { .. } => "rebuild",
            Order::Delete { .. } => "delete",
            Order::Restore { .. } => "restore",
            Order::Purge { .. } => "purge",
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Order::Create { settings, .. } | Order::Resize { settings } => &settings.id,
            Order::Start { id }
            | Order::Keep { id }
            | Order::Replaced { id }
            | Order::Stop { id }
            | Order::SaveNow { id }
            | Order::Rebuild { id, .. }
            | Order::Delete { id, .. }
            | Order::Restore { id }
            | Order::Purge { id, .. } => id,
        }
    }
}

/// The number of the placement an order is for: it only grows, each time the
/// computer is put somewhere else. 0, and not written, for the first
pub fn placement(envelope: &Envelope) -> u64 {
    serde_json::from_str::<serde_json::Value>(&envelope.payload).ok().and_then(|p| p["placement"].as_u64()).unwrap_or(0)
}

/// The order an envelope carries, if the controller signed it for this box
/// and its sequence is past `last`. The caller keeps the sequence once the
/// order is taken.
pub fn verify(pins: &Pins, envelope: &Envelope, last: u64, now: u64) -> Result<Order, String> {
    envelope.verify(&pins.controller_key, &pins.fleet, &pins.audience(), now)?;
    if envelope.sender != 0 || envelope.operation != OPERATION || envelope.epoch != pins.controller_epoch {
        return Err("not a compute order from this controller".into());
    }
    if envelope.sequence <= last {
        return Err("an order already taken, or older than one".into());
    }
    let mut payload: serde_json::Value = serde_json::from_str(&envelope.payload).map_err(|e| format!("not an order: {e}"))?;
    // the placement it is for goes with any order (`placement`)
    if let Some(o) = payload.as_object_mut() {
        if o.remove("placement").is_some_and(|p| !p.is_u64()) {
            return Err("not an order: its placement is a number".into());
        }
    }
    let order: Order = serde_json::from_value(payload).map_err(|e| format!("not an order: {e}"))?;
    if let Order::Create { settings, user, ssh_keys } = &order {
        settings.check()?;
        check_user(user)?;
        check_keys(ssh_keys)?;
    }
    if let Order::Resize { settings } = &order {
        settings.check()?;
    }
    let id = order.id();
    if id.len() != 16 || !id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err("a computer's id is 16 lowercase hex digits".into());
    }
    Ok(order)
}

// names a Linux distribution keeps for itself, or that would act as root
const SYSTEM_USERS: &[&str] = &[
    "root", "daemon", "bin", "sys", "sync", "games", "man", "lp", "mail", "news", "uucp", "proxy", "backup", "list",
    "irc", "gnats", "nobody", "systemd-network", "systemd-resolve", "messagebus", "sshd", "syslog", "admin", "adm",
    "wheel", "sudo", "ubuntu", "debian", "fedora", "nixos", "operator", "ftp", "halt", "shutdown", "polkitd", "tss",
];

/// The member's login on the computer: a plain Linux user name
pub fn check_user(user: &str) -> Result<(), String> {
    let ok = !user.is_empty()
        && user.len() <= 32
        && user.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
        && user.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if !ok {
        return Err("a user name: lowercase letters, digits, - and _, starting with a letter, at most 32".into());
    }
    if SYSTEM_USERS.contains(&user) || user.starts_with("systemd-") {
        return Err(format!("{user} is a system user's name"));
    }
    Ok(())
}

/// The keys the app made for this member: each one line, a public key in
/// OpenSSH's form, nothing more (no options a line could smuggle in)
pub fn check_keys(keys: &[String]) -> Result<(), String> {
    if keys.is_empty() || keys.len() > 16 {
        return Err("one to 16 SSH keys".into());
    }
    for k in keys {
        if k.len() > 1024 || k.chars().any(char::is_control) {
            return Err("an SSH key is one line".into());
        }
        let parsed = ssh_key::PublicKey::from_openssh(k).map_err(|_| "not an SSH public key".to_string())?;
        match parsed.algorithm() {
            ssh_key::Algorithm::Ed25519 | ssh_key::Algorithm::Ecdsa { .. } => {}
            _ => return Err("an Ed25519 or ECDSA key".into()),
        }
        // the type and key only: a comment could carry anything
        let mut parts = k.split(' ');
        let (Some(_), Some(_)) = (parts.next(), parts.next()) else { return Err("not an SSH public key".into()) };
    }
    Ok(())
}

/// The key and type of each, with any comment dropped
pub fn bare_keys(keys: &[String]) -> Vec<String> {
    keys.iter().map(|k| k.split(' ').take(2).collect::<Vec<_>>().join(" ")).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::computer::{Where, GIB};
    use ed25519_dalek::SigningKey;

    pub const SSH: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEdI+TVBXYlu7jmlev7EteKTU0Y8HmuLpbvNrIoEhYri dana@laptop";

    pub fn pins(key: &SigningKey) -> Pins {
        Pins { fleet: "06".repeat(32), controller_key: hex::encode(key.verifying_key().to_bytes()), controller_epoch: 1, box_id: 7 }
    }

    pub fn settings() -> Computer {
        Computer {
            id: "0123456789abcdef".into(),
            name: "dev".into(),
            os: Os::Nixos,
            cpu_millis: 1000,
            memory: GIB,
            root_bytes: 8 * GIB,
            home_bytes: GIB,
            place: Where::Any,
            nested: false,
            networks: vec![],
        }
    }

    pub fn signed(key: &SigningKey, p: &Pins, sequence: u64, order: &Order, now: u64) -> Envelope {
        Envelope {
            fleet: p.fleet.clone(),
            audience: p.audience(),
            sender: 0,
            epoch: p.controller_epoch,
            sequence,
            expires: now + 60,
            operation: OPERATION.into(),
            payload: serde_json::to_string(order).unwrap(),
            signature: String::new(),
        }
        .sign(key)
        .unwrap()
    }

    #[test]
    fn only_the_controllers_fresh_orders() {
        let key = SigningKey::from_bytes(&[9; 32]);
        let p = pins(&key);
        let create = Order::Create { settings: settings(), user: "dana".into(), ssh_keys: vec![SSH.into()] };
        let e = signed(&key, &p, 5, &create, 1000);
        assert_eq!(verify(&p, &e, 4, 1000).unwrap(), create);
        assert!(verify(&p, &e, 5, 1000).is_err(), "never twice");
        assert!(verify(&p, &e, 4, 2000).is_err(), "expired");
        let other = SigningKey::from_bytes(&[8; 32]);
        assert!(verify(&p, &signed(&other, &p, 6, &create, 1000), 4, 1000).is_err(), "another key");
        let elsewhere = Pins { box_id: 8, ..p.clone() };
        assert!(verify(&elsewhere, &e, 4, 1000).is_err(), "another box's");
        let later = Pins { controller_epoch: 2, ..p.clone() };
        assert!(verify(&later, &signed(&key, &later, 6, &create, 1000), 4, 1000).is_ok());
        assert!(verify(&later, &e, 4, 1000).is_err(), "an old epoch's");
        let mut tampered = e.clone();
        tampered.payload = tampered.payload.replace("dana", "root");
        assert!(verify(&p, &tampered, 4, 1000).is_err());
    }

    #[test]
    fn what_an_order_may_carry() {
        let key = SigningKey::from_bytes(&[9; 32]);
        let p = pins(&key);
        for (user, keys) in [
            ("root", vec![SSH.to_string()]),
            ("Dana", vec![SSH.to_string()]),
            ("dana", vec![]),
            ("dana", vec![format!("command=\"sh\" {SSH}")]),
            ("dana", vec![format!("{SSH}\nssh-ed25519 AAAA")]),
            ("dana", vec!["ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAAAgQC".into()]),
        ] {
            let o = Order::Create { settings: settings(), user: user.into(), ssh_keys: keys };
            assert!(verify(&p, &signed(&key, &p, 9, &o, 1000), 0, 1000).is_err(), "{o:?}");
        }
        let bad = Order::Start { id: "../../etc".into() };
        assert!(verify(&p, &signed(&key, &p, 9, &bad, 1000), 0, 1000).is_err());
        let mut odd = serde_json::to_value(Order::Start { id: "0123456789abcdef".into() }).unwrap();
        odd["shell"] = "rm -rf /".into();
        let mut e = signed(&key, &p, 9, &Order::Stop { id: "0123456789abcdef".into() }, 1000);
        e.payload = odd.to_string();
        let e = e.sign(&key).unwrap();
        assert!(verify(&p, &e, 0, 1000).is_err(), "nothing unknown is taken");
        assert_eq!(bare_keys(&[SSH.into()]), vec![SSH.rsplit_once(' ').unwrap().0.to_string()]);
    }

    // the controller's own orders (commonty-control-worker, compute.rs) are
    // what this box takes, in their order
    #[test]
    fn the_controllers_orders_are_taken() {
        use commonty_control_worker::compute::{Ask, Candidate, Computers};
        let key = SigningKey::from_bytes(&[9; 32]);
        let p = pins(&key);
        let mut c = Computers::default();
        let on = Candidate {
            id: p.box_id, key: "07".repeat(32), name: "home7".into(), active: true, ours: false, genuine: true,
            capabilities: vec![], kvm: true, images: vec!["nixos".into()], jobs: Default::default(),
        };
        let ask = Ask {
            id: "0123456789abcdef".into(), name: "dev".into(), os: String::new(), image: Some("commonty/nixos".into()), cpu_millis: 1000, memory: GIB,
            root_bytes: 8 * GIB, home_bytes: GIB, place: "any".into(), user: "dana".into(), ssh_keys: vec![SSH.into()],
        };
        c.create(&[1; 32], "Dana", &ask, &on, 1000).unwrap();
        c.change(&[1; 32], "0123456789abcdef", "delete", 1001).unwrap();
        let orders = c.answer(p.box_id, 0, &p.fleet, p.controller_epoch, 1000, &key).unwrap();
        let mut last = 0;
        let mut taken = vec![];
        for e in &orders {
            taken.push(verify(&p, e, last, 1000).unwrap());
            last = e.sequence;
        }
        let Order::Create { settings, user, .. } = &taken[0] else { panic!("{taken:?}") };
        assert_eq!((settings.name.as_str(), user.as_str(), settings.place), ("dev", "dana", Where::Any));
        assert_eq!(settings.networks[0].node, "dev.dana");
        assert_eq!(taken[1], Order::Start { id: "0123456789abcdef".into() });
        assert_eq!(taken[2], Order::Delete { id: "0123456789abcdef".into(), closing: false });
    }

    // and a game server's (games.rs there): the games image, on its owner's
    // network and its own, then a resize of it running
    #[test]
    fn the_controllers_game_server_orders_are_taken() {
        use commonty_control_worker::compute::{Candidate, Computers, Policy};
        use commonty_control_worker::games::{game_network, GameAsk};
        let key = SigningKey::from_bytes(&[9; 32]);
        let p = pins(&key);
        let mut c = Computers::default();
        let on = Candidate {
            id: p.box_id, key: "07".repeat(32), name: "home7".into(), active: true, ours: true, genuine: false,
            capabilities: vec![], kvm: true, images: vec!["games".into()], jobs: Default::default(),
        };
        let ask = GameAsk {
            id: "0123456789abcdef".into(), name: "craft".into(), game: "minecraft-vanilla".into(), cpu_millis: 2000, memory: 4 * GIB,
            disk: 40 * GIB, place: "myHardwareOnly".into(), ssh_keys: vec![SSH.into()],
        };
        c.create_game(&[1; 32], "Dana", &ask, &on, 1000).unwrap();
        // their boxes, as the engine counts them before a member's request
        let own = commonty_control_worker::compute::Res { cpu_millis: 8000, memory: 32 * GIB };
        c.allowances.insert("01".repeat(32), commonty_control_worker::compute::Counted { own, ..Default::default() });
        c.change_game(&[1; 32], "Dana", "0123456789abcdef", "resize", Some((3000, 6 * GIB, 48 * GIB)), std::slice::from_ref(&on), &Policy::default(), 1000).unwrap();
        // four an answer: asked again past the last
        let mut last = 0;
        let mut taken = vec![];
        loop {
            let orders = c.answer(p.box_id, last, &p.fleet, p.controller_epoch, 1000, &key).unwrap();
            if orders.is_empty() {
                break;
            }
            for e in &orders {
                taken.push(verify(&p, e, last, 1000).unwrap());
                last = e.sequence;
            }
        }
        let Order::Create { settings, user, .. } = &taken[0] else { panic!("{taken:?}") };
        assert_eq!((settings.os, settings.place, user.as_str()), (Os::Games, Where::MyHardwareOnly, "owner"));
        assert_eq!((settings.root_bytes, settings.home_bytes), (10 * GIB, 30 * GIB));
        assert_eq!(settings.networks.iter().map(|n| n.node.as_str()).collect::<Vec<_>>(), ["craft.dana", "craft.dana"]);
        assert_eq!(settings.networks[1].network, game_network(&hex::encode([1u8; 32]), "craft"));
        let Order::Resize { settings: to } = &taken[2] else { panic!("{taken:?}") };
        settings.resize(to).unwrap();
        assert_eq!(&taken[3..], &[Order::Stop { id: "0123456789abcdef".into() }, Order::Start { id: "0123456789abcdef".into() }]);
    }
}
