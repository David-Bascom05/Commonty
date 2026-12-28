//! A box as a locked phone's add key asks it: a part put down, or asked about,
//! in the account's space (docs/design/add-key.md, "What a box lets it do").
use crate::link::Link;
use crate::remote::{RemoteStore, Route};
use crate::wire::{Key, Op, Status};
use commonty_storage::boxes::{owner_prefix, PieceStore};
use commonty_storage::keys::KeySigner;
use commonty_storage::sending::DropBox;
use std::io;
use std::sync::Arc;

pub struct DropAt {
    store: RemoteStore,
    prefix: String,
}

impl DropAt {
    /// None for a box that only the Cloudflare relay reaches: an add key sends
    /// nothing that way
    pub fn new(owner: &Key, key: Key, adder: Arc<dyn KeySigner>, mut routes: Vec<Route>, link: Option<Arc<Link>>) -> Option<DropAt> {
        routes.retain(|r| !matches!(r, Route::Relay(_)));
        if routes.is_empty() {
            return None;
        }
        let mut store = RemoteStore::new(key, adder, routes);
        if let Some(l) = link {
            store = store.with_link(l);
        }
        Some(DropAt { store, prefix: owner_prefix(owner) })
    }
}

impl DropBox for DropAt {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.store.put(&format!("{}{name}", self.prefix), bytes)
    }

    fn whole(&self, name: &str, len: u64, hash: &[u8; 32]) -> io::Result<bool> {
        let a = self.store.call(Op::Exists, &format!("{}{name}", self.prefix), len, 0, hash.to_vec())?;
        if a.status != Status::Ok {
            return Err(io::Error::other(String::from_utf8_lossy(&a.body).into_owned()));
        }
        Ok(a.body == [1])
    }
}
