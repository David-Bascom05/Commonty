//! The live change feed on this device (docs/design/feed.md): one
//! connection to the nearest box, following the spaces this device reads;
//! a signal syncs at once what changed and tells the window. Nothing is
//! asked while nothing changes; the hourly safety sync stays (core's sync.rs).

use commonty_feed::follow::Space;
use commonty_feed::{Event, Follower, FollowerConfig, Topic};
use commonty_storage::client::Client;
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
    follower: Follower,
    // the transport it rides on: a new one (an unlock) starts it again
    endpoint: usize,
}

#[derive(Default)]
pub struct Feed {
    running: Mutex<Option<Running>>,
    pending: Arc<(Mutex<Pending>, Condvar)>,
}

impl Feed {
    /// Following, on the transport now running, the spaces this device
    /// reads, at the boxes nearest first; started or brought up to date
    pub fn follow(&self, transport: Option<(Arc<dyn commonty_transport::Transport>, tokio::runtime::Handle)>, boxes: Vec<NodeAddr>, client: &Client) {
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
        let follower = Follower::start(&rt, transport, boxes, spaces, cfg, on);
        *running = Some(Running { follower, endpoint });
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
