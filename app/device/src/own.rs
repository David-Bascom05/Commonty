//! The member's own devices on the transport (docs/design/dictation.md, Helpers).
//!
//! A device the account's checked list names is trusted on the protocols apps serve for the
//! member's own devices, and on nothing else: the list is replaced whole each time the log is
//! checked, so a device it drops is refused from the next handshake and from the next request on
//! a connection it already held (the serving app asks `Own::has` again at each request).
//! Boxes and other members' devices are never in it. An app registers a protocol with `Protocols`
//! before the transport starts; the device only hands over the connections of its own devices.
use commonty_storage::keys::Key;
use commonty_transport::{Conn, Kind, NodeKey, Peer, Transport, Trust};
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

/// Serves one connection of an own device on a protocol.
pub type Handler = Arc<dyn Fn(Conn) + Send + Sync>;

#[derive(Default)]
pub struct Own {
    keys: RwLock<Vec<Key>>,
    owner: RwLock<String>,
}

impl Own {
    /// The list as the checked log names it now (the member's other devices, not this one).
    pub fn set(&self, owner: &Key, keys: Vec<Key>) {
        *self.owner.write().unwrap_or_else(|e| e.into_inner()) = hex::encode(owner);
        *self.keys.write().unwrap_or_else(|e| e.into_inner()) = keys;
    }

    pub fn clear(&self) {
        self.keys.write().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn has(&self, key: &Key) -> bool {
        self.keys.read().unwrap_or_else(|e| e.into_inner()).contains(key)
    }

    /// The keys, hex, as the helper protocol compares them.
    pub fn hex(&self) -> Vec<String> {
        self.keys.read().unwrap_or_else(|e| e.into_inner()).iter().map(hex::encode).collect()
    }

    pub fn list(&self) -> Vec<Key> {
        self.keys.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Trust for Own {
    fn check<'a>(&'a self, key: &'a NodeKey) -> BoxFuture<'a, Option<Peer>> {
        Box::pin(async move {
            self.has(&key.0).then(|| Peer {
                kind: Kind::Device,
                name: "own device".into(),
                owner: self.owner.read().unwrap_or_else(|e| e.into_inner()).clone(),
            })
        })
    }
}

/// Two trusts, the first answering first.
pub struct Both {
    pub first: Arc<dyn Trust>,
    pub second: Arc<dyn Trust>,
}

impl Trust for Both {
    fn check<'a>(&'a self, key: &'a NodeKey) -> BoxFuture<'a, Option<Peer>> {
        Box::pin(async move {
            match self.first.check(key).await {
                Some(p) => Some(p),
                None => self.second.check(key).await,
            }
        })
    }
}

/// The protocols apps will serve for the member's own devices, named at the app's start so the
/// transport binds with them (only their names are kept here: the handlers are the device's own,
/// set at an unlock and dropped at the lock).
pub fn announce(alpn: &[u8]) {
    let mut all = ANNOUNCED.lock().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|a| a == alpn) {
        all.push(alpn.to_vec());
    }
}

pub fn announced() -> Vec<Vec<u8>> {
    ANNOUNCED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// names only: nothing of a member's lives here
static ANNOUNCED: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

#[derive(Default)]
pub struct Protocols {
    by_alpn: Mutex<HashMap<Vec<u8>, Handler>>,
}

impl Protocols {
    /// An app serves `alpn` for the member's own devices, from this unlock until the lock.
    pub fn serve(&self, alpn: &[u8], handler: Handler) {
        self.by_alpn.lock().unwrap_or_else(|e| e.into_inner()).insert(alpn.to_vec(), handler);
    }

    /// Forgets every handler (a lock).
    pub fn clear(&self) {
        self.by_alpn.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn get(&self, alpn: &[u8]) -> Option<Handler> {
        self.by_alpn.lock().unwrap_or_else(|e| e.into_inner()).get(alpn).cloned()
    }
}

/// Takes every connection the transport accepts: the private networks' on theirs, an app's
/// protocol from a device of the member's own, and nothing else (a box, a stranger, or a device
/// no longer on the list is closed before a byte is read).
pub async fn serve(t: Arc<dyn Transport>, router: Arc<commonty_network::Router>, protocols: Arc<Protocols>) {
    while let Some(c) = t.accept().await {
        if c.alpn() == commonty_network::ALPN {
            router.take(c);
        } else if let Some(h) = protocols.get(c.alpn()) {
            h(c);
        } else {
            c.close("no such protocol");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trusted(own: &Own, k: u8) -> bool {
        futures_executor_block(own.check(&NodeKey([k; 32]))).is_some()
    }

    fn futures_executor_block<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(f)
    }

    #[test]
    fn only_the_devices_the_checked_list_names_are_trusted() {
        let own = Own::default();
        assert!(!trusted(&own, 1), "nothing is trusted before a list is known");
        own.set(&[9; 32], vec![[1; 32], [2; 32]]);
        assert!(trusted(&own, 1) && trusted(&own, 2));
        assert!(!trusted(&own, 3), "a device that is not on the list");
    }

    #[test]
    fn a_device_the_newest_list_drops_is_refused_from_then_on() {
        let own = Own::default();
        own.set(&[9; 32], vec![[1; 32], [2; 32]]);
        own.set(&[9; 32], vec![[1; 32]]);
        assert!(trusted(&own, 1));
        assert!(!trusted(&own, 2));
        assert!(!own.has(&[2; 32]) && own.hex() == vec![hex::encode([1u8; 32])]);
    }

    #[test]
    fn a_lock_forgets_the_list() {
        let own = Own::default();
        own.set(&[9; 32], vec![[1; 32]]);
        own.clear();
        assert!(!trusted(&own, 1));
    }

    #[test]
    fn an_own_device_is_a_device_of_the_account_and_a_box_stays_a_box() {
        let boxes = commonty_transport::Roster::new();
        boxes.set(NodeKey([7; 32]), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
        let own = Arc::new(Own::default());
        own.set(&[9; 32], vec![[1; 32]]);
        let both = Both { first: boxes, second: own };
        let d = futures_executor_block(both.check(&NodeKey([1; 32]))).unwrap();
        assert_eq!((d.kind, d.owner), (Kind::Device, hex::encode([9u8; 32])));
        assert_eq!(futures_executor_block(both.check(&NodeKey([7; 32]))).unwrap().kind, Kind::Box);
        assert!(futures_executor_block(both.check(&NodeKey([5; 32]))).is_none());
    }
}
