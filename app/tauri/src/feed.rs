//! The live change feed on this device (docs/design/feed.md): one
//! connection to the nearest box, following the spaces this device reads;
//! a signal syncs at once what changed and tells the window. Nothing is
//! asked while nothing changes; the hourly safety sync stays (core's sync.rs).

use commonty_feed::follow::Space;
use commonty_feed::{Event, Follower, FollowerConfig, Topic};
use commonty_storage::client::Client;
use commonty_storage::keys::{DeviceKey, KeySigner};
use commonty_transport::{NodeAddr, NodeKey};
use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// What signals came since the last sync they caused
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub topics: BTreeSet<u8>,
    /// a gap: what changed is not known, look at everything
    pub gap: bool,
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
        if t(Topic::Files) || t(Topic::Shared) {
            out.extend(["files", "photos", "home"]);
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
    let mut lost_since: Option<std::time::Instant> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let Some(f) = follower.upgrade() else { return };
        if f.connected().is_some() {
            lost_since = None;
            continue;
        }
        let since = *lost_since.get_or_insert_with(std::time::Instant::now);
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
    pending: Arc<(Mutex<Pending>, Condvar)>,
}

impl Feed {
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
        let spaces = vec![Space { prefix: format!("o/{}/", hex::encode(client.owner())), reader: None }];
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
            push: push_handle(),
            sign: Arc::new(move |m| signer.sign(m)),
            readers: Arc::new(|_, _| None),
        };
        let pending = self.pending.clone();
        let on = Arc::new(move |e: Event| {
            let (lock, cv) = &*pending;
            let mut p = lock.lock().unwrap_or_else(|e| e.into_inner());
            match e {
                Event::Changed { topic, .. } => {
                    p.topics.insert(topic as u8);
                }
                Event::Gap { .. } => p.gap = true,
                Event::Connected(_) | Event::Lost | Event::Refused { .. } => return,
            }
            cv.notify_all();
        });
        let follower = Arc::new(Follower::start(&rt, transport, boxes, spaces, cfg, on));
        let storage = Arc::new(Mutex::new(storage));
        let fallback = rt.spawn(fallback(Arc::downgrade(&follower), storage.clone(), client.device_key(), self.pending.clone()));
        *running = Some(Running { follower, endpoint, storage, fallback });
    }

    /// On lock: the connection goes with the transport and the key
    pub fn stop(&self) {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    /// The box followed now, if any: while none, the app syncs on its old
    /// timer (core's sync.rs)
    pub fn following(&self) -> Option<NodeKey> {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|r| r.follower.connected())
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

    /// a signal as if a box had sent it (tests, and a wake from a push)
    pub fn signal(&self, p: Pending) {
        let (lock, cv) = &*self.pending;
        let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
        held.topics.extend(p.topics);
        held.gap |= p.gap;
        cv.notify_all();
    }
}

// the phone's FCM handle from the storage Worker, if it has one
#[cfg(target_os = "android")]
fn push_handle() -> Vec<u8> {
    crate::android::push_handle().unwrap_or_default()
}

#[cfg(not(target_os = "android"))]
fn push_handle() -> Vec<u8> {
    vec![]
}

/// The window told which services changed: each screen showing one of
/// them reads it again (app.js, `commonty-changed`)
pub fn tell(app: &tauri::AppHandle, p: &Pending) {
    use tauri::Manager;
    let services = p.services();
    if services.is_empty() {
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let list = services.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(",");
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('commonty-changed', {{ detail: {{ services: [{list}] }} }}));"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signals_close_together_are_one_and_say_their_services() {
        let f = Feed::default();
        f.signal(Pending { topics: [Topic::Mail as u8].into(), gap: false });
        f.signal(Pending { topics: [Topic::Files as u8].into(), gap: false });
        let p = f.wait(Duration::from_millis(10));
        assert!(p.has(Topic::Mail) && p.has(Topic::Files) && !p.has(Topic::Git));
        assert_eq!(p.services(), vec!["bell", "files", "home", "mail", "photos"]);
        assert!(!f.wait(Duration::from_millis(10)).any(), "taken once");
        let gap = Pending { topics: BTreeSet::new(), gap: true };
        assert!(gap.services().contains(&"git"));
    }
}
