//! The live change feed on this device (docs/design/feed.md): one
//! connection to the nearest box, following the spaces this device reads;
//! a signal syncs at once what changed and tells the window. Nothing is
//! asked while nothing changes; the hourly safety sync stays (core's sync.rs).

use commonty_feed::follow::Space;
use commonty_feed::{Event, Follower, FollowerConfig, Topic};
use commonty_storage::client::Client;
use commonty_transport::{NodeAddr, NodeKey};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// A shared namespace's space: its storage prefix (docs/design/feed.md)
pub fn shared_prefix(n: &commonty_accounts_worker::content::Namespace) -> String {
    format!("s/{}/{}/{}/", n.record, n.service, n.thing)
}

/// A space's feed id (notify.rs names each preview key's space by it)
pub fn space_id(prefix: &str) -> [u8; 32] {
    commonty_feed::SpaceId::of(prefix).0
}

/// The namespace a shared space is, read back from its prefix
pub fn shared_namespace(prefix: &str) -> Option<commonty_accounts_worker::content::Namespace> {
    let mut p = prefix.strip_prefix("s/")?.strip_suffix('/')?.split('/');
    let (record, service, thing) = (p.next()?, p.next()?, p.next()?);
    if p.next().is_some() {
        return None;
    }
    let n = commonty_accounts_worker::content::Namespace { record: record.into(), service: service.into(), thing: thing.into() };
    n.parsed().ok()?;
    Some(n)
}

// the namespace's service: "files", "photos", "movies", "music" or "git"
fn shared_service(prefix: &str) -> Option<&str> {
    prefix.strip_prefix("s/")?.split('/').nth(1)
}

/// What signals came since the last sync they caused
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub topics: BTreeSet<u8>,
    /// a gap: what changed is not known, look at everything
    pub gap: bool,
    /// the shared spaces a signal or gap named
    pub shared: BTreeSet<String>,
}

impl Pending {
    pub fn any(&self) -> bool {
        self.gap || !self.topics.is_empty()
    }

    pub fn has(&self, t: Topic) -> bool {
        self.gap || self.topics.contains(&(t as u8))
    }

    /// the services the window should look at again, by name
    pub fn services(&self) -> Vec<&'static str> {
        let mut out = vec![];
        let all = self.gap;
        let t = |x: Topic| all || self.topics.contains(&(x as u8));
        // the person's own storage: their files, photos and settings, and
        // Movies' places, ratings and list (movies/p/, another device's
        // position shows as Continue watching here), and Music's playlists,
        // marks, history and queue (music/p/)
        if t(Topic::Files) {
            out.extend(["files", "photos", "home", "movies", "music"]);
        }
        // a shared space's own service; a sealed signal names none: all
        if self.topics.contains(&(Topic::Shared as u8)) && self.shared.is_empty() {
            out.extend(["files", "photos", "home", "git", "movies", "music"]);
        }
        for p in &self.shared {
            match shared_service(p) {
                Some("files") => out.extend(["files", "home"]),
                Some("photos") => out.extend(["photos", "home"]),
                Some("movies") => out.extend(["movies", "home"]),
                Some("music") => out.extend(["music", "home"]),
                Some("git") => out.push("git"),
                _ => {}
            }
        }
        if t(Topic::Mail) {
            out.push("mail");
        }
        if t(Topic::Git) || t(Topic::Ci) {
            out.push("git");
        }
        if t(Topic::Ci) || t(Topic::Notice) || t(Topic::Mail) || t(Topic::Git) {
            out.push("bell");
        }
        if t(Topic::Account) {
            out.push("settings");
        }
        out.sort();
        out.dedup();
        out
    }
}

struct Running {
    follower: Arc<Follower>,
    // the transport it rides on: a new one (an unlock) starts it again
    endpoint: usize,
    // the storage Worker, for the fallback socket
    storage: Arc<Mutex<Option<String>>>,
    fallback: tokio::task::JoinHandle<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.fallback.abort();
    }
}

/// how long no box answers before the fallback socket is opened, and how
/// long between its tries
const NO_BOX_FOR: Duration = Duration::from_secs(30);
const SOCKET_AGAIN: Duration = Duration::from_secs(120);

// While the feed follows no box, a hibernating socket at the storage Worker
// (`/feed/socket`) carries the signals boxes send it there, sealed to this
// device (docs/design/feed.md, Away and push); closed once a box answers
async fn fallback(
    follower: std::sync::Weak<Follower>,
    storage: Arc<Mutex<Option<String>>>,
    device: Arc<dyn commonty_storage::keys::DeviceKey>,
    pending: Arc<(Mutex<Pending>, Condvar)>,
) {
    use futures_util::StreamExt;
    let mut lost_since: Option<Instant> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let Some(f) = follower.upgrade() else { return };
        if f.connected().is_some() {
            lost_since = None;
            continue;
        }
        let since = *lost_since.get_or_insert_with(Instant::now);
        let base = storage.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(base) = base.filter(|_| since.elapsed() >= NO_BOX_FOR) else { continue };
        // only the configured storage Worker, only over TLS
        let Some(host) = base.strip_prefix("https://").map(|h| h.trim_end_matches('/').to_string()).filter(|h| !h.is_empty() && !h.contains('/')) else {
            continue;
        };
        let origin = format!("https://{host}");
        let challenge = {
            let origin = origin.clone();
            tokio::task::spawn_blocking(move || -> Option<String> {
                let text = ureq::get(&format!("{origin}/feed/challenge")).call().ok()?.body_mut().read_to_string().ok()?;
                let v: serde_json::Value = serde_json::from_str(&text).ok()?;
                v["challenge"].as_str().map(str::to_string)
            })
            .await
            .ok()
            .flatten()
        };
        let Some(challenge) = challenge.filter(|c| c.len() < 200 && c.bytes().all(|b| b.is_ascii_hexdigit() || b == b'.')) else {
            tokio::time::sleep(SOCKET_AGAIN).await;
            continue;
        };
        let me = device.public();
        let sig = device.sign(&commonty_feed::socket_message(&origin, &me, &challenge));
        let url = format!("wss://{host}/feed/socket?device={}&challenge={challenge}&sig={}", hex::encode(me), hex::encode(sig));
        drop(f);
        let Ok((mut ws, _)) = tokio_tungstenite::connect_async(url.as_str()).await else {
            tokio::time::sleep(SOCKET_AGAIN).await;
            continue;
        };
        loop {
            let next = tokio::time::timeout(Duration::from_secs(10), ws.next()).await;
            if follower.upgrade().is_none_or(|f| f.connected().is_some()) {
                break;
            }
            match next {
                Err(_) => continue,
                Ok(Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(b)))) => {
                    let Some((_, _, topic)) = device.unseal(&b).ok().and_then(|p| commonty_feed::parse_signal(&p)) else { continue };
                    let (lock, cv) = &*pending;
                    lock.lock().unwrap_or_else(|e| e.into_inner()).topics.insert(topic as u8);
                    cv.notify_all();
                }
                Ok(Some(Ok(_))) => {}
                _ => break,
            }
        }
        let _ = ws.close(None).await;
        tokio::time::sleep(SOCKET_AGAIN).await;
    }
}

#[derive(Default)]
pub struct Feed {
    running: Mutex<Option<Running>>,
    // this account's own space
    own: Mutex<String>,
    // each shared space followed, by prefix: its current reader key's seed
    shared: Arc<Mutex<BTreeMap<String, Zeroizing<[u8; 32]>>>>,
    // shared spaces a box refused: followed again when the keys are next looked at
    refused: Arc<Mutex<BTreeSet<String>>>,
    // the phone's FCM handle from the storage Worker (empty: none)
    push: Mutex<Vec<u8>>,
    pending: Arc<(Mutex<Pending>, Condvar)>,
    // the private networks' keeper: every record the box sends goes to it
    // (privnet.rs), checked there
    records: Arc<Mutex<Option<Arc<commonty_network::kept::Keeper>>>>,
    // what this device offers its box, as last set
    offered: Mutex<Vec<Vec<u8>>>,
    offering: Mutex<()>,
    // since when a box is followed without a break
    since: Arc<Mutex<Option<Instant>>>,
}

impl Feed {
    /// The keeper the records the box sends go to
    pub fn set_keeper(&self, k: Option<Arc<commonty_network::kept::Keeper>>) {
        *self.records.lock().unwrap_or_else(|e| e.into_inner()) = k;
    }

    /// The signed records this device offers its box (its users log pages,
    /// its organisations' access records, a guests ledger it was given, its
    /// servers' invite lists): the box checks each
    pub fn offer(&self, gather: impl FnOnce() -> Vec<Vec<u8>>) {
        // one at a time: gathered before a list was signed, and handed over
        // after it, they would take the new one back
        let _one = self.offering.lock().unwrap_or_else(|e| e.into_inner());
        let recs = gather();
        *self.offered.lock().unwrap_or_else(|e| e.into_inner()) = recs.clone();
        if let Some(r) = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            r.follower.offer(recs);
        }
    }

    /// Following, on the transport now running, the spaces this device
    /// reads, at the boxes nearest first; started or brought up to date
    pub fn follow(
        &self,
        transport: Option<(Arc<dyn commonty_transport::Transport>, tokio::runtime::Handle)>,
        boxes: Vec<NodeAddr>,
        storage: Option<String>,
        client: &Client,
    ) {
        let Some((transport, rt)) = transport else {
            self.stop();
            return;
        };
        let endpoint = Arc::as_ptr(&transport) as *const () as usize;
        *self.own.lock().unwrap_or_else(|e| e.into_inner()) = format!("o/{}/", hex::encode(client.owner()));
        let spaces = self.spaces();
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = running.as_ref().filter(|r| r.endpoint == endpoint) {
            r.follower.set_boxes(boxes);
            r.follower.set_spaces(spaces);
            *r.storage.lock().unwrap_or_else(|e| e.into_inner()) = storage;
            return;
        }
        let device = client.device_key();
        let signer = device.clone();
        let cfg = FollowerConfig {
            me: device.public(),
            seal: device.seal_public(),
            push: self.push.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            sign: Arc::new(move |m| signer.sign(m)),
            readers: {
                let shared = self.shared.clone();
                Arc::new(move |prefix, m| {
                    use commonty_storage::keys::KeySigner;
                    let seed = **shared.lock().unwrap_or_else(|e| e.into_inner()).get(prefix)?;
                    Some(commonty_storage::keys::FileDeviceKey::from_secret(seed).sign(m))
                })
            },
        };
        let pending = self.pending.clone();
        let refused = self.refused.clone();
        let records = self.records.clone();
        let since = self.since.clone();
        *since.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let on = Arc::new(move |e: Event| {
            let (lock, cv) = &*pending;
            let mut p = lock.lock().unwrap_or_else(|e| e.into_inner());
            match e {
                Event::Changed { topic, prefix } => {
                    p.topics.insert(topic as u8);
                    if prefix.starts_with("s/") {
                        p.shared.insert(prefix);
                    }
                }
                // a shared space's gap is that space's alone
                Event::Gap { prefix } if prefix.starts_with("s/") => {
                    p.topics.insert(Topic::Shared as u8);
                    p.shared.insert(prefix);
                }
                Event::Gap { .. } => p.gap = true,
                Event::Refused { prefix } => {
                    refused.lock().unwrap_or_else(|e| e.into_inner()).insert(prefix);
                    return;
                }
                Event::Records(r) => {
                    let k = records.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if let Some(k) = k {
                        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                        k.take(&r, t);
                    }
                    return;
                }
                Event::Connected(_) => {
                    *since.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
                    return;
                }
                Event::Lost => {
                    *since.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    return;
                }
            }
            cv.notify_all();
        });
        let follower = Arc::new(Follower::start(&rt, transport, boxes, spaces, cfg, on));
        let offered = self.offered.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if !offered.is_empty() {
            follower.offer(offered);
        }
        let storage = Arc::new(Mutex::new(storage));
        let fallback = rt.spawn(fallback(Arc::downgrade(&follower), storage.clone(), client.device_key(), self.pending.clone()));
        *running = Some(Running { follower, endpoint, storage, fallback });
    }

    /// On lock: the connection goes with the transport and the key, and
    /// the shared reader keys with them
    pub fn stop(&self) {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).take();
        *self.since.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.shared.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.refused.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    // this account's space, then each shared one with its reader key
    fn spaces(&self) -> Vec<Space> {
        let own = self.own.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<Space> = Vec::new();
        if !own.is_empty() {
            out.push(Space { prefix: own, reader: None });
        }
        out.extend(shared.iter().map(|(prefix, seed)| Space {
            prefix: prefix.clone(),
            reader: Some(commonty_accounts_keys::content::reader_public(seed)),
        }));
        out
    }

    // the follower told the spaces as they are now; once more anyway when
    // a box refused one (its reader key may have been named since)
    fn refollow(&self) {
        let spaces = self.spaces();
        let retry = !std::mem::take(&mut *self.refused.lock().unwrap_or_else(|e| e.into_inner())).is_empty();
        if let Some(r) = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if retry {
                r.follower.follow_again(spaces);
            } else {
                r.follower.set_spaces(spaces);
            }
        }
    }

    /// The shared spaces this account reads, each with its current reader
    /// key's seed (shared.rs, shared_maintenance): followed from now on,
    /// those no longer listed not
    pub fn set_shared(&self, readers: BTreeMap<String, Zeroizing<[u8; 32]>>) {
        *self.shared.lock().unwrap_or_else(|e| e.into_inner()) = readers;
        self.refollow();
    }

    /// One shared space's reader key, as the users Worker names it now
    /// (a namespace opened, shared.rs)
    pub fn set_reader(&self, prefix: String, seed: Zeroizing<[u8; 32]>) {
        {
            let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if shared.get(&prefix).is_some_and(|s| **s == *seed) {
                return;
            }
            shared.insert(prefix, seed);
        }
        self.refollow();
    }

    /// Each shared space followed, with its current reader key's seed (the
    /// notify store's preview keys come from them, notify.rs; a space whose
    /// record could not be read this time keeps its own, shared.rs)
    pub fn readers(&self) -> BTreeMap<String, Zeroizing<[u8; 32]>> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The reader key's seed of one shared space followed, if any
    pub fn reader(&self, prefix: &str) -> Option<Zeroizing<[u8; 32]>> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner()).get(prefix).cloned()
    }

    /// The box followed now, if any: while none, the app syncs on its old
    /// timer (core's sync.rs)
    pub fn following(&self) -> Option<NodeKey> {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|r| r.follower.connected())
    }

    /// Since when that is so without a break: what the box held for this device
    /// then has come
    pub fn following_since(&self) -> Option<Instant> {
        self.following()?;
        *self.since.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What this device offers its box now
    pub fn offered(&self) -> Vec<Vec<u8>> {
        self.offered.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Waits up to `most` for signals; those that come close together are
    /// taken as one (a burst of writes is one sync)
    pub fn wait(&self, most: Duration) -> Pending {
        let (lock, cv) = &*self.pending;
        let mut p = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !p.any() {
            p = cv.wait_timeout_while(p, most, |p| !p.any()).map(|(p, _)| p).unwrap_or_else(|e| e.into_inner().0);
        }
        if p.any() {
            drop(p);
            std::thread::sleep(Duration::from_millis(30));
            p = lock.lock().unwrap_or_else(|e| e.into_inner());
        }
        std::mem::take(&mut *p)
    }

    /// The phone's push handle: kept, and told to the box followed
    #[cfg(any(test, target_os = "android"))]
    pub fn set_push(&self, handle: Vec<u8>) {
        *self.push.lock().unwrap_or_else(|e| e.into_inner()) = handle.clone();
        if let Some(r) = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            r.follower.set_push(handle);
        }
    }

    #[cfg(test)]
    pub(crate) fn push_now(&self) -> Vec<u8> {
        self.push.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// a signal as if a box had sent it (tests, and an FCM wake: what
    /// changed is not known, so a gap)
    #[cfg(any(test, target_os = "android"))]
    pub fn signal(&self, p: Pending) {
        let (lock, cv) = &*self.pending;
        let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
        held.topics.extend(p.topics);
        held.shared.extend(p.shared);
        held.gap |= p.gap;
        cv.notify_all();
    }
}

/// The phone's FCM token: waits for Google's services, up to 20 s
#[cfg(target_os = "android")]
pub fn push_token() -> Option<String> {
    crate::android::fcm_token(&crate::signin::fleet().get("fcm")?.to_string())
}

/// The phone's FCM handle, asked of the storage Worker when its FCM token or
/// its notify key is new (docs/design/feed.md, Push handles, Notify-only
/// key): kept beside the device's files with the token and key it is for, so
/// an unchanged pair costs nothing
#[cfg(target_os = "android")]
pub fn push_handle(dir: &std::path::Path, storage: Option<&str>, device: Arc<dyn commonty_storage::keys::DeviceKey>, notify: Option<&str>, token: &str) -> Option<Vec<u8>> {
    let notify = notify.unwrap_or_default();
    let file = dir.join("feed-push.json");
    let kept: serde_json::Value = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if kept["token"].as_str() == Some(token) && kept["notify"].as_str().unwrap_or_default() == notify {
        return hex::decode(kept["handle"].as_str()?).ok();
    }
    let worker = commonty_storage_net::arbiter::Worker::new(storage?, device);
    let ask = if notify.is_empty() { serde_json::json!({ "token": token }) } else { serde_json::json!({ "token": token, "notify": notify }) };
    let answer = match worker.post("feed/handle", "push-handle", ask) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("push: no handle: {e}");
            return None;
        }
    };
    let handle = answer["handle"].as_str()?.to_string();
    let _ = std::fs::write(&file, serde_json::json!({ "token": token, "notify": notify, "handle": handle }).to_string());
    hex::decode(handle).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_gathered_first_is_never_handed_over_last() {
        let (feed, newest) = (Feed::default(), Mutex::new(1u8));
        let gather = || vec![vec![*newest.lock().unwrap()]];
        let (ready, gathered) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| feed.offer(|| {
                let old = gather();
                ready.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(300));
                old
            }));
            gathered.recv().unwrap();
            *newest.lock().unwrap() = 2;
            feed.offer(gather);
        });
        assert_eq!(feed.offered(), [[2]]);
    }

    #[test]
    fn signals_close_together_are_one_and_say_their_services() {
        let f = Feed::default();
        f.signal(Pending { topics: [Topic::Mail as u8].into(), ..Default::default() });
        f.signal(Pending { topics: [Topic::Files as u8].into(), ..Default::default() });
        let p = f.wait(Duration::from_millis(10));
        assert!(p.has(Topic::Mail) && p.has(Topic::Files) && !p.has(Topic::Git));
        assert_eq!(p.services(), vec!["bell", "files", "home", "mail", "movies", "music", "photos"]);
        assert!(!f.wait(Duration::from_millis(10)).any(), "taken once");
        let gap = Pending { topics: BTreeSet::new(), gap: true, ..Default::default() };
        assert!(gap.services().contains(&"git"));
    }

    // a shared space's signal names its own screens, and its prefix reads
    // back as its namespace
    #[test]
    fn a_shared_signal_tells_its_own_service() {
        let r = "ab".repeat(32);
        let album = format!("s/{r}/photos/{}/", "cd".repeat(32));
        let p = Pending { topics: [Topic::Shared as u8].into(), shared: [album.clone()].into(), ..Default::default() };
        assert_eq!(p.services(), vec!["home", "photos"]);
        let ns = shared_namespace(&album).unwrap();
        assert_eq!((ns.service.as_str(), shared_prefix(&ns)), ("photos", album));
        assert!(shared_namespace(&format!("s/{r}/photos/x/y/")).is_none());
        // a sealed signal names no space: every screen looks
        let sealed = Pending { topics: [Topic::Shared as u8].into(), ..Default::default() };
        assert!(sealed.services().contains(&"git") && sealed.services().contains(&"files"));
    }

    // following a shared space signs with its reader key; locking forgets it
    #[test]
    fn shared_spaces_are_followed_with_their_reader_key_until_locked() {
        let f = Feed::default();
        *f.own.lock().unwrap() = "o/aa/".into();
        let seed = Zeroizing::new([7u8; 32]);
        f.set_shared([("s/r/photos/t/".to_string(), seed.clone())].into());
        let spaces = f.spaces();
        assert_eq!(spaces.len(), 2);
        assert_eq!(spaces[1].reader, Some(commonty_accounts_keys::content::reader_public(&seed)));
        f.stop();
        assert_eq!(f.spaces().len(), 1, "the reader keys go with the lock");
    }
}
