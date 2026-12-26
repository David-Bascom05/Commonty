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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

/// Serves one connection of an own device on a protocol.
pub type Handler = Arc<dyn Fn(Conn) + Send + Sync>;

/// When a check of the log was asked for, in locks (`Own::asked`)
#[derive(Clone, Copy)]
pub struct Asked(u64);

#[derive(Default)]
pub struct Own {
    keys: RwLock<Vec<Key>>,
    owner: RwLock<String>,
    // how many locks have cleared the list: moved and read with `keys` held
    locks: AtomicU64,
}

impl Own {
    /// Taken before the log is asked for, given back with its answer (`set`).
    pub fn asked(&self) -> Asked {
        let _held = self.keys.read().unwrap_or_else(|e| e.into_inner());
        Asked(self.locks.load(Ordering::SeqCst))
    }

    /// The list as the checked log names it now (the member's other devices, not this one). An answer
    /// asked for before a lock is dropped: nothing fills the list again after the lock cleared it.
    pub fn set(&self, asked: Asked, owner: &Key, keys: Vec<Key>) {
        let mut held = self.keys.write().unwrap_or_else(|e| e.into_inner());
        if self.locks.load(Ordering::SeqCst) != asked.0 {
            return;
        }
        *self.owner.write().unwrap_or_else(|e| e.into_inner()) = hex::encode(owner);
        *held = keys;
    }

    /// A lock: the list is empty until a check of the log asked for after it.
    pub fn clear(&self) {
        let mut held = self.keys.write().unwrap_or_else(|e| e.into_inner());
        self.locks.fetch_add(1, Ordering::SeqCst);
        held.clear();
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
/// no longer on the list is closed before a byte is read). The transport also trusts boxes and the
/// private networks' nodes, so the list is asked here again, whatever the app's handler checks itself.
pub async fn serve(t: Arc<dyn Transport>, router: Arc<commonty_network::Router>, protocols: Arc<Protocols>, own: Arc<Own>) {
    while let Some(c) = t.accept().await {
        if c.alpn() == commonty_network::ALPN {
            router.take(c);
        } else if !own.has(&c.key().0) {
            c.close("not one of the member's own devices");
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
        own.set(own.asked(), &[9; 32], vec![[1; 32], [2; 32]]);
        assert!(trusted(&own, 1) && trusted(&own, 2));
        assert!(!trusted(&own, 3), "a device that is not on the list");
    }

    #[test]
    fn a_device_the_newest_list_drops_is_refused_from_then_on() {
        let own = Own::default();
        own.set(own.asked(), &[9; 32], vec![[1; 32], [2; 32]]);
        own.set(own.asked(), &[9; 32], vec![[1; 32]]);
        assert!(trusted(&own, 1));
        assert!(!trusted(&own, 2));
        assert!(!own.has(&[2; 32]) && own.hex() == vec![hex::encode([1u8; 32])]);
    }

    #[test]
    fn a_lock_forgets_the_list() {
        let own = Own::default();
        own.set(own.asked(), &[9; 32], vec![[1; 32]]);
        own.clear();
        assert!(!trusted(&own, 1));
    }

    #[test]
    fn an_answer_asked_for_before_a_lock_is_dropped_after_it() {
        let own = Own::default();
        let before = own.asked();
        own.clear();
        own.set(before, &[9; 32], vec![[1; 32]]);
        assert!(own.list().is_empty(), "the lock stays the last word");
        // unlocked again: a check asked for since then counts, the old one still does not
        own.set(own.asked(), &[9; 32], vec![[2; 32]]);
        own.set(before, &[9; 32], vec![[1; 32]]);
        assert_eq!(own.list(), vec![[2; 32]]);
    }

    #[test]
    fn a_box_and_another_persons_device_the_transport_trusts_are_refused_an_apps_protocol() {
        const APP: &[u8] = b"commonty/test/1";
        let (mine, a_box, theirs, dropped) = (NodeKey([1; 32]), NodeKey([7; 32]), NodeKey([5; 32]), NodeKey([2; 32]));
        let device = |owner: u8| Peer { kind: Kind::Device, name: "d".into(), owner: hex::encode([owner; 32]) };
        // the transport itself lets all of them in: what is refused is refused by `serve`
        let all = commonty_transport::Roster::new();
        all.set(NodeKey([8; 32]), device(9));
        all.set(mine, device(9));
        all.set(dropped, device(9));
        all.set(theirs, device(4));
        all.set(a_box, Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
        let own = Arc::new(Own::default());
        own.set(own.asked(), &[9; 32], vec![mine.0]);
        let protocols = Arc::new(Protocols::default());
        let served = Arc::new(Mutex::new(Vec::new()));
        let seen = served.clone();
        protocols.serve(APP, Arc::new(move |c| seen.lock().unwrap().push(c.key())));
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let hub = commonty_transport::mem::Hub::new();
            let me = hub.node(NodeKey([8; 32]), all.clone(), vec![APP.to_vec()]);
            tokio::spawn(serve(me.clone(), commonty_network::Router::new(me.clone()), protocols, own));
            for from in [a_box, theirs, dropped] {
                let c = hub.node(from, all.clone(), vec![]).dial(&me.addr(), APP).await.expect("the transport lets it in");
                tokio::time::timeout(std::time::Duration::from_secs(20), c.closed()).await.expect("closed");
            }
            assert!(served.lock().unwrap().is_empty(), "none of them reached the app");
            let _c = hub.node(mine, all.clone(), vec![]).dial(&me.addr(), APP).await.unwrap();
            for _ in 0..2000 {
                if !served.lock().unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            assert_eq!(*served.lock().unwrap(), vec![mine], "the member's own device is served");
        });
    }

    #[test]
    fn an_own_device_is_a_device_of_the_account_and_a_box_stays_a_box() {
        let boxes = commonty_transport::Roster::new();
        boxes.set(NodeKey([7; 32]), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
        let own = Arc::new(Own::default());
        own.set(own.asked(), &[9; 32], vec![[1; 32]]);
        let both = Both { first: boxes, second: own };
        let d = futures_executor_block(both.check(&NodeKey([1; 32]))).unwrap();
        assert_eq!((d.kind, d.owner), (Kind::Device, hex::encode([9u8; 32])));
        assert_eq!(futures_executor_block(both.check(&NodeKey([7; 32]))).unwrap().kind, Kind::Box);
        assert!(futures_executor_block(both.check(&NodeKey([5; 32]))).is_none());
    }
}
