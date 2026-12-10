// The live change feed on a box (docs/design/feed.md): who may follow a
// space here, by the same records reads are gated by, and the storage
// Worker that wakes devices away from every box.

use crate::server::{owner_parts, PieceServer};
use crate::wire::Key;
use commonty_feed::{Gate, Hub, Wake, WakeItem};
use serde_json::json;
use std::sync::{Arc, OnceLock, Weak};

pub struct BoxGate {
    // the box's piece servers, one a disk
    pub servers: Vec<Arc<PieceServer>>,
}

impl BoxGate {
    fn check(&self, device: &Key, prefix: &str, reader: Option<&Key>, at_follow: bool) -> bool {
        self.check_as(device, prefix, reader, if at_follow { Mode::Follow } else { Mode::Signal })
    }

    fn check_as(&self, device: &Key, prefix: &str, reader: Option<&Key>, mode: Mode) -> bool {
        if let Some((owner, "")) = owner_parts(prefix) {
            return self.servers.iter().any(|s| s.may_read(&owner, device));
        }
        let Some(reader) = reader else { return false };
        prefix.starts_with("s/")
            && self
                .servers
                .iter()
                .find_map(|s| s.shared_gate())
                .is_some_and(|g| match mode {
                    Mode::Keep => g.feed_keeps(prefix, reader),
                    m => g.feed_reads(prefix, reader, crate::wire::now(), m == Mode::Follow),
                })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Follow,
    Signal,
    Keep,
}

impl Gate for BoxGate {
    fn may_read(&self, device: &Key, prefix: &str, reader: Option<&Key>) -> bool {
        self.check(device, prefix, reader, false)
    }
    fn may_follow(&self, device: &Key, prefix: &str, reader: Option<&Key>) -> bool {
        self.check(device, prefix, reader, true)
    }
    fn may_keep(&self, device: &Key, prefix: &str, reader: Option<&Key>) -> bool {
        self.check_as(device, prefix, reader, Mode::Keep)
    }
    fn serves(&self, prefix: &str) -> bool {
        match owner_parts(prefix) {
            Some((owner, "")) => self.servers.iter().any(|s| s.serves(&owner)),
            _ => prefix.starts_with("s/") && self.servers.iter().any(|s| s.shared_gate().is_some()),
        }
    }
}

// Wakes as the storage Worker takes them: one signed request a batch
// (`/feed/wake`); a handle FCM no longer knows comes back, and the hub keeps
// that device without it
pub struct WorkerWake {
    pub worker: crate::arbiter::Worker,
    pub hub: OnceLock<Weak<Hub>>,
}

impl Wake for WorkerWake {
    fn wake(&self, items: Vec<WakeItem>) {
        let items: Vec<_> = items
            .iter()
            .map(|i| {
                let mut item = json!({ "device": hex::encode(i.device), "push": hex::encode(&i.push), "sealed": hex::encode(&i.sealed) });
                // a shared space's preview, sealed by a member's app: the
                // Worker seals it once more to the phone's notify key
                if !i.note.is_empty() {
                    item["note"] = json!(hex::encode(&i.note));
                }
                item
            })
            .collect();
        match self.worker.post("feed/wake", "wake", json!({ "items": items })) {
            Ok(answer) => {
                let gone = answer["gone"].as_array().cloned().unwrap_or_default();
                if let Some(hub) = self.hub.get().and_then(|h| h.upgrade()) {
                    for d in gone.iter().filter_map(|d| d.as_str()) {
                        let mut k = [0u8; 32];
                        if hex::decode_to_slice(d, &mut k).is_ok() {
                            hub.push_gone(&k);
                        }
                    }
                }
            }
            Err(e) => eprintln!("feed: wakes not sent: {e}"),
        }
    }
}
