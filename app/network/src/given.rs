//! The service's own folder, and what the unlocked app puts there for it:
//! whose networks they are, whose word its records need, and where the
//! person's boxes are. Beside it lie the records (`Keeper`), the forwards
//! (`Settings`) and, sealed, the network key. Never in the app's own folder
use commonty_network::addr::NetId;
use commonty_network::kept::Signers;
use commonty_network::locked::service::Mine;
use commonty_network::records::Key;
use crate::own::Own;
use commonty_storage::kept;
use commonty_transport::{NodeAddr, NodeKey, RelaySpec};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;

/// the network key's name in the key store
pub const KEY: &str = "network-key";

pub fn records(own: &Own) -> io::Result<PathBuf> {
    own.file("network-records.json")
}

fn file(own: &Own) -> io::Result<PathBuf> {
    own.file("given.json")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ABox {
    pub name: String,
    pub at: NodeAddr,
}

#[derive(Clone, Debug)]
pub struct Given {
    pub mine: Mine,
    pub signers: Signers,
    /// every box of the person's
    pub boxes: Vec<ABox>,
    pub relays: Vec<String>,
    pub pinned: Vec<RelaySpec>,
    /// the game servers' networks this device joins by the person's word
    pub games: BTreeSet<NetId>,
}

#[derive(Serialize, Deserialize)]
struct Written {
    account: String,
    device: String,
    owner: String,
    admins: Vec<String>,
    names: String,
    controller: String,
    // name, key, addresses
    boxes: Vec<(String, String, String)>,
    relays: Vec<String>,
    pinned: Vec<String>,
    games: Vec<String>,
}

fn key(s: &str) -> Option<Key> {
    NodeKey::from_hex(s).map(|k| k.0)
}

impl Given {
    /// Whether anything changed
    pub fn write(&self, own: &Own) -> io::Result<bool> {
        let w = Written {
            account: hex::encode(self.mine.account),
            device: hex::encode(self.mine.device),
            owner: hex::encode(self.signers.owner),
            admins: self.signers.admins.clone(),
            names: hex::encode(self.signers.names),
            controller: hex::encode(self.signers.controller),
            boxes: self.boxes.iter().map(|b| (b.name.clone(), b.at.key.hex(), b.at.spec())).collect(),
            relays: self.relays.clone(),
            pinned: self.pinned.iter().map(|r| r.to_string()).collect(),
            games: self.games.iter().map(|g| hex::encode(g.0)).collect(),
        };
        let bytes = serde_json::to_vec(&w)?;
        let at = file(own)?;
        if kept::read(&at)?.as_ref() == Some(&bytes) {
            return Ok(false);
        }
        kept::write(&at, &bytes).map(|()| true)
    }

    /// All of it or nothing: a part left out would be a box not asked
    pub fn read(own: &Own) -> io::Result<Given> {
        let b = kept::read(&file(own)?)?.ok_or(io::ErrorKind::NotFound)?;
        let w: Written = serde_json::from_slice(&b)?;
        w.whole().ok_or_else(|| io::ErrorKind::InvalidData.into())
    }
}

impl Written {
    fn whole(self) -> Option<Given> {
        let boxes = self.boxes.into_iter().map(|(name, k, spec)| Some(ABox { name, at: NodeAddr::parse(NodeKey(key(&k)?), &spec)? }));
        Some(Given {
            mine: Mine { account: key(&self.account)?, device: key(&self.device)? },
            signers: Signers { owner: key(&self.owner)?, admins: self.admins, names: key(&self.names)?, controller: key(&self.controller)? },
            boxes: boxes.collect::<Option<_>>()?,
            relays: self.relays,
            pinned: self.pinned.iter().map(|r| RelaySpec::parse(r)).collect::<Option<_>>()?,
            games: self.games.iter().map(|g| key(g).map(NetId)).collect::<Option<_>>()?,
        })
    }
}
