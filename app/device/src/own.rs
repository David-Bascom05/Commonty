//! The member's own devices on the transport (docs/design/dictation.md, Helpers).
//!
//! A device is trusted on the protocols apps serve for the member's own devices, and on nothing
//! else, while the checked sign-in log names it with no removal waiting *and* the storage account
//! lists it (`trusted`). The log keeps a removed device for as long as its removal waits, the storage
//! account drops it at once. Both are looked at again at every handshake, request and dial
//! (`Own::has`), so a removed device is refused on a connection it already held too.
//! Boxes and other members' devices are never in it. An app registers a protocol with `Protocols`
//! before the transport starts; the device only hands over the connections of its own devices.
use commonty_accounts_core::signin::{self, Pending, Way};
use commonty_storage::keys::Key;
use commonty_transport::{Conn, Kind, NodeKey, Peer, Transport, Trust};
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

/// Serves one connection of an own device on a protocol.
pub type Handler = Arc<dyn Fn(Conn) + Send + Sync>;

/// The devices to trust as the account stands at the moment it is called
pub type Now = Arc<dyn Fn() -> Vec<Key> + Send + Sync>;

/// The account's other devices that may be served and asked: named by the sign-in log (`ways`) as
/// a device, with no removal waiting (`pending`, whoever asked for it), and listed by the storage account (`members`).
pub fn trusted(ways: &[Way], pending: &[Pending], members: &[Key], me: Option<Key>) -> Vec<Key> {
    let named = ways.iter().filter(|w| w.kind == signin::DEVICE).map(|w| w.key);
    named.filter(|k| Some(*k) != me && members.contains(k) && signin::pending_of(pending, k).is_none()).collect()
}

/// When a check of the log was asked for, in locks (`Own::asked`)
#[derive(Clone, Copy)]
pub struct Asked(u64);

#[derive(Default)]
pub struct Own {
    keys: RwLock<Vec<Key>>,
    // what the account says when asked: none while locked
    now: RwLock<Option<Now>>,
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
    /// `now` is asked at every use, and only a device it still names is trusted.
    pub fn set(&self, asked: Asked, owner: &Key, keys: Vec<Key>, now: Now) {
        let mut held = self.keys.write().unwrap_or_else(|e| e.into_inner());
        if self.locks.load(Ordering::SeqCst) != asked.0 {
            return;
        }
        *self.owner.write().unwrap_or_else(|e| e.into_inner()) = hex::encode(owner);
        *self.now.write().unwrap_or_else(|e| e.into_inner()) = Some(now);
        *held = keys;
    }

    /// A lock: the list is empty until a check of the log asked for after it.
    pub fn clear(&self) {
        let mut held = self.keys.write().unwrap_or_else(|e| e.into_inner());
        self.locks.fetch_add(1, Ordering::SeqCst);
        *self.now.write().unwrap_or_else(|e| e.into_inner()) = None;
        held.clear();
    }

    /// Whether `key` is trusted at this moment.
    pub fn has(&self, key: &Key) -> bool {
        self.list().contains(key)
    }

    /// The keys, hex, as the helper protocol compares them.
    pub fn hex(&self) -> Vec<String> {
        self.list().iter().map(hex::encode).collect()
    }

    pub fn list(&self) -> Vec<Key> {
        // asked with nothing held: it reads the device's own state
        let Some(now) = self.now.read().unwrap_or_else(|e| e.into_inner()).clone() else { return Vec::new() };
        let now = now();
        self.keys.read().unwrap_or_else(|e| e.into_inner()).iter().filter(|k| now.contains(k)).copied().collect()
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

    /// The app serves `alpn` no more (it was turned off).
    pub fn end(&self, alpn: &[u8]) {
        self.by_alpn.lock().unwrap_or_else(|e| e.into_inner()).remove(alpn);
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

    fn trusted_now(own: &Own, k: u8) -> bool {
        futures_executor_block(own.check(&NodeKey([k; 32]))).is_some()
    }

    fn futures_executor_block<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(f)
    }

    // an account in which nothing changes meanwhile
    fn any() -> Now {
        Arc::new(|| (0..=255).map(|k| [k; 32]).collect())
    }

    #[test]
    fn a_removed_device_is_not_trusted_while_its_removal_waits() {
        let way = |k: u8, kind| Way { kind, key: [k; 32] };
        let waits = |k: u8, contestable| Pending { key: [k; 32], since: 1, by: [8; 32], wait: 86_400, contestable, disputed: false };
        let ways = [way(1, signin::DEVICE), way(2, signin::DEVICE), way(3, signin::DEVICE), way(4, signin::PASSWORD), way(8, signin::DEVICE)];
        let (members, me) = ([[1; 32], [2; 32], [3; 32], [4; 32], [8; 32]], Some([8; 32]));
        assert_eq!(trusted(&ways, &[], &members, me), vec![[1; 32], [2; 32], [3; 32]], "devices, and never this one");
        // the storage account lists it no more, and the log still names it and says nothing yet
        assert_eq!(trusted(&ways, &[], &members[1..], me), vec![[2; 32], [3; 32]]);
        // a removal waits, whoever asked for it, though the storage account still lists the device
        assert_eq!(trusted(&ways, &[waits(2, false), waits(3, true)], &members, me), vec![[1; 32]]);
        assert!(trusted(&ways, &[], &[], me).is_empty());
    }

    #[test]
    fn a_device_the_account_drops_after_the_list_was_made_is_refused_at_once() {
        let own = Own::default();
        let account = Arc::new(Mutex::new(vec![[1; 32], [2; 32]]));
        let now = account.clone();
        own.set(own.asked(), &[9; 32], vec![[1; 32], [2; 32]], Arc::new(move || now.lock().unwrap().clone()));
        assert!(trusted_now(&own, 1) && trusted_now(&own, 2));
        account.lock().unwrap().remove(0);
        assert!(!trusted_now(&own, 1) && trusted_now(&own, 2));
        assert_eq!((own.has(&[1; 32]), own.hex()), (false, vec![hex::encode([2u8; 32])]), "neither a request nor a dial");
    }

    #[test]
    fn only_the_devices_the_checked_list_names_are_trusted() {
        let own = Own::default();
        assert!(!trusted_now(&own, 1), "nothing is trusted before a list is known");
        own.set(own.asked(), &[9; 32], vec![[1; 32], [2; 32]], any());
        assert!(trusted_now(&own, 1) && trusted_now(&own, 2));
        assert!(!trusted_now(&own, 3), "a device that is not on the list");
    }

    #[test]
    fn a_device_the_newest_list_drops_is_refused_from_then_on() {
        let own = Own::default();
        own.set(own.asked(), &[9; 32], vec![[1; 32], [2; 32]], any());
        own.set(own.asked(), &[9; 32], vec![[1; 32]], any());
        assert!(trusted_now(&own, 1));
        assert!(!trusted_now(&own, 2));
        assert!(!own.has(&[2; 32]) && own.hex() == vec![hex::encode([1u8; 32])]);
    }

    #[test]
    fn a_lock_forgets_the_list() {
        let own = Own::default();
        own.set(own.asked(), &[9; 32], vec![[1; 32]], any());
        own.clear();
        assert!(!trusted_now(&own, 1));
    }

    #[test]
    fn an_answer_asked_for_before_a_lock_is_dropped_after_it() {
        let own = Own::default();
        let before = own.asked();
        own.clear();
        own.set(before, &[9; 32], vec![[1; 32]], any());
        assert!(own.list().is_empty(), "the lock stays the last word");
        // unlocked again: a check asked for since then counts, the old one still does not
        own.set(own.asked(), &[9; 32], vec![[2; 32]], any());
        own.set(before, &[9; 32], vec![[1; 32]], any());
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
        own.set(own.asked(), &[9; 32], vec![mine.0], any());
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
        own.set(own.asked(), &[9; 32], vec![[1; 32]], any());
        let both = Both { first: boxes, second: own };
        let d = futures_executor_block(both.check(&NodeKey([1; 32]))).unwrap();
        assert_eq!((d.kind, d.owner), (Kind::Device, hex::encode([9u8; 32])));
        assert_eq!(futures_executor_block(both.check(&NodeKey([7; 32]))).unwrap().kind, Kind::Box);
        assert!(futures_executor_block(both.check(&NodeKey([5; 32]))).is_none());
    }
}
