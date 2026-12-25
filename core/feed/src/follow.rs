//! A device's side of the feed: one connection to the nearest box that
//! answers, carrying every space the device follows; the next box when it
//! drops or falls silent. Nothing is asked while nothing changes.

use crate::wire::{self, Follow, Frame, Key, Want};
use crate::{now, random, SpaceId, Topic};
use commonty_transport::{Connection, NodeAddr, NodeKey, Transport};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

const DIAL: Duration = Duration::from_secs(5);
const BACKOFF_FIRST: Duration = Duration::from_secs(1);
const BACKOFF_MOST: Duration = Duration::from_secs(30);
// A box whose packets are dropped closes nothing. The connection carries a
// keep-alive every 5 s, so one that has brought nothing for SILENT_LOOKS
// looks (6.5 s, a lost packet sent again within it) is silent. Looks are
// counted, not time: a device that was asleep has not looked
const LOOK: Duration = Duration::from_millis(500);
const SILENT_LOOKS: u32 = 13;

// returns once the box has not been heard for SILENT_LOOKS looks
async fn silence(conn: &dyn Connection) {
    let Some(mut heard) = conn.heard() else { return std::future::pending().await };
    let mut still = 0;
    while still < SILENT_LOOKS {
        tokio::time::sleep(LOOK).await;
        match conn.heard() {
            Some(now) if now != heard => (heard, still) = (now, 0),
            _ => still += 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// following on this box now
    Connected(NodeKey),
    /// something changed in this space: look
    Changed { prefix: String, topic: Topic },
    /// what changed while away is not known: look at the whole space
    Gap { prefix: String },
    /// the box will not send this space (the device may not read it)
    Refused { prefix: String },
    /// no box answers now
    Lost,
    /// signed records the box sent (the private networks'): check each
    Records(Vec<Vec<u8>>),
}

pub type Sign = Arc<dyn Fn(&[u8]) -> [u8; 64] + Send + Sync>;
/// a shared space's reader key signs its proof: (prefix, message) -> signature
pub type ReaderSign = Arc<dyn Fn(&str, &[u8]) -> Option<[u8; 64]> + Send + Sync>;

pub struct FollowerConfig {
    pub me: Key,
    pub seal: Key,
    pub push: Vec<u8>,
    pub sign: Sign,
    pub readers: ReaderSign,
}

/// One space to follow: its prefix and, for a shared one, its current
/// reader key's public half
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Space {
    pub prefix: String,
    pub reader: Option<Key>,
}

#[derive(Clone, Default)]
struct Wanted {
    boxes: Vec<NodeAddr>,
    spaces: Vec<Space>,
    push: Vec<u8>,
    // records this device offers each box it follows (checked there)
    records: Vec<Vec<u8>>,
}

pub struct Follower {
    want: watch::Sender<Wanted>,
    // where each space got to, on the box and run it came from
    cursors: Arc<Mutex<HashMap<String, (u64, u64)>>>,
    on: Arc<Mutex<Option<NodeKey>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Follower {
    /// Starts following on `rt`: `boxes` nearest first; `on` is called for
    /// every event, from the transport's threads
    pub fn start(
        rt: &tokio::runtime::Handle,
        transport: Arc<dyn Transport>,
        boxes: Vec<NodeAddr>,
        spaces: Vec<Space>,
        cfg: FollowerConfig,
        on: Arc<dyn Fn(Event) + Send + Sync>,
    ) -> Follower {
        let push = cfg.push.clone();
        let (want, rx) = watch::channel(Wanted { boxes, spaces, push, records: vec![] });
        let cursors = Arc::new(Mutex::new(HashMap::new()));
        let connected = Arc::new(Mutex::new(None));
        let task = rt.spawn(run(transport, rx, cfg, cursors.clone(), connected.clone(), on));
        Follower { want, cursors, on: connected, task }
    }

    pub fn set_boxes(&self, boxes: Vec<NodeAddr>) {
        self.want.send_if_modified(|w| {
            let same = w.boxes.iter().map(|b| b.key).eq(boxes.iter().map(|b| b.key));
            w.boxes = boxes;
            !same
        });
    }

    pub fn set_spaces(&self, spaces: Vec<Space>) {
        self.want.send_if_modified(|w| {
            let changed = w.spaces != spaces;
            w.spaces = spaces;
            changed
        });
    }

    /// the spaces sent to the box again even if unchanged: one it refused
    /// may be readable now (a shared space's reader key named since)
    pub fn follow_again(&self, spaces: Vec<Space>) {
        self.want.send_modify(|w| w.spaces = spaces);
    }

    /// Records to offer the box followed, now and on every box after: the
    /// device's own (its organisations' access records, the log it read)
    pub fn offer(&self, records: Vec<Vec<u8>>) {
        self.want.send_if_modified(|w| {
            let changed = w.records != records;
            w.records = records;
            changed
        });
    }

    pub fn set_push(&self, push: Vec<u8>) {
        self.want.send_if_modified(|w| {
            let changed = w.push != push;
            w.push = push;
            changed
        });
    }

    /// the box followed now, if any
    pub fn connected(&self) -> Option<NodeKey> {
        *self.on.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn cursor(&self, prefix: &str) -> Option<(u64, u64)> {
        self.cursors.lock().unwrap_or_else(|e| e.into_inner()).get(prefix).copied()
    }
}

fn follow_for(to: &NodeKey, w: &Wanted, cfg: &FollowerConfig, cursors: &HashMap<String, (u64, u64)>) -> Follow {
    let mut f = Follow {
        to: to.0,
        device: cfg.me,
        seal: cfg.seal,
        time: now(),
        nonce: random(),
        push: w.push.clone(),
        wants: w
            .spaces
            .iter()
            .map(|s| {
                let (run, seq) = cursors.get(&s.prefix).copied().unwrap_or((0, 0));
                Want { prefix: s.prefix.clone(), run, seq, proof: s.reader.map(|k| (k, [0; 64])) }
            })
            .collect(),
        sig: [0; 64],
    };
    let (sign, readers) = (cfg.sign.clone(), cfg.readers.clone());
    f.sign(&move |m| sign(m), &move |p, m| readers(p, m));
    f
}

async fn run(
    transport: Arc<dyn Transport>,
    mut rx: watch::Receiver<Wanted>,
    cfg: FollowerConfig,
    cursors: Arc<Mutex<HashMap<String, (u64, u64)>>>,
    connected: Arc<Mutex<Option<NodeKey>>>,
    on: Arc<dyn Fn(Event) + Send + Sync>,
) {
    let mut backoff = BACKOFF_FIRST;
    let mut next = 0usize;
    loop {
        let w = rx.borrow_and_update().clone();
        if w.boxes.is_empty() || w.spaces.is_empty() {
            if rx.changed().await.is_err() {
                return;
            }
            continue;
        }
        let to = w.boxes[next % w.boxes.len()].clone();
        let followed = tokio::time::timeout(DIAL, transport.dial(&to, crate::ALPN)).await;
        let Ok(Ok(conn)) = followed else {
            next += 1;
            // every box tried once: wait before the next round
            if next.is_multiple_of(w.boxes.len()) {
                on(Event::Lost);
                tokio::select! {
                    _ = tokio::time::sleep(backoff) => {}
                    r = rx.changed() => if r.is_err() { return },
                }
                backoff = (backoff * 2).min(BACKOFF_MOST);
            }
            continue;
        };
        let Ok(s) = conn.open().await else {
            next += 1;
            continue;
        };
        let commonty_transport::Stream { send: mut tx_half, recv: mut rx_half } = s;
        let snapshot = cursors.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if wire::write(&mut tx_half, &Frame::Follow(follow_for(&to.key, &w, &cfg, &snapshot))).await.is_err() {
            next += 1;
            continue;
        }
        let mut offered = w.records.clone();
        let mut sent_ok = true;
        for f in wire::record_frames(offered.clone()) {
            sent_ok &= wire::write(&mut tx_half, &f).await.is_ok();
        }
        if !sent_ok {
            next += 1;
            continue;
        }
        *connected.lock().unwrap_or_else(|e| e.into_inner()) = Some(to.key);
        on(Event::Connected(to.key));
        backoff = BACKOFF_FIRST;
        let mut prefixes: HashMap<SpaceId, String> = w.spaces.iter().map(|s| (SpaceId::of(&s.prefix), s.prefix.clone())).collect();
        let mut run_of = 0u64;
        let quiet = silence(conn.as_ref());
        tokio::pin!(quiet);
        let mut silent = false;
        loop {
            tokio::select! {
                _ = conn.closed() => break,
                _ = &mut quiet => {
                    silent = true;
                    break;
                }
                frame = wire::read(&mut rx_half) => {
                    let Ok(frame) = frame else { break };
                    match frame {
                        Frame::Followed { space, ok, run, seq } => {
                            run_of = run;
                            let Some(p) = prefixes.get(&space) else { continue };
                            if ok {
                                // on this box's run the signals and gaps that
                                // follow move the cursor; otherwise it starts here
                                let mut c = cursors.lock().unwrap_or_else(|e| e.into_inner());
                                if c.get(p).map(|(r, _)| *r) != Some(run) {
                                    c.insert(p.clone(), (run, seq));
                                }
                            } else {
                                on(Event::Refused { prefix: p.clone() });
                            }
                        }
                        Frame::Signal { space, seq, topic } => {
                            let Some(p) = prefixes.get(&space) else { continue };
                            cursors.lock().unwrap_or_else(|e| e.into_inner()).insert(p.clone(), (run_of, seq));
                            on(Event::Changed { prefix: p.clone(), topic });
                        }
                        Frame::Gap { space, run, seq } => {
                            let Some(p) = prefixes.get(&space) else { continue };
                            cursors.lock().unwrap_or_else(|e| e.into_inner()).insert(p.clone(), (run, seq));
                            on(Event::Gap { prefix: p.clone() });
                        }
                        Frame::Records(recs) => on(Event::Records(recs)),
                        _ => break,
                    }
                }
                r = rx.changed() => {
                    if r.is_err() {
                        conn.close("done");
                        return;
                    }
                    let w2 = rx.borrow_and_update().clone();
                    if !w2.boxes.iter().any(|b| b.key == to.key) {
                        break;
                    }
                    prefixes = w2.spaces.iter().map(|s| (SpaceId::of(&s.prefix), s.prefix.clone())).collect();
                    if w2.records != offered {
                        let new: Vec<Vec<u8>> = w2.records.iter().filter(|r| !offered.contains(r)).cloned().collect();
                        offered = w2.records.clone();
                        let mut ok = true;
                        for f in wire::record_frames(new) {
                            ok &= wire::write(&mut tx_half, &f).await.is_ok();
                        }
                        if !ok {
                            break;
                        }
                        if w2.spaces == w.spaces && w2.push == w.push {
                            continue;
                        }
                    }
                    let snapshot = cursors.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if wire::write(&mut tx_half, &Frame::Follow(follow_for(&to.key, &w2, &cfg, &snapshot))).await.is_err() {
                        break;
                    }
                }
            }
        }
        *connected.lock().unwrap_or_else(|e| e.into_inner()) = None;
        conn.close("done");
        on(Event::Lost);
        // a silent box is not dialled again while there is another: the one
        // after it, at once
        if silent && w.boxes.len() > 1 {
            next = w.boxes.iter().position(|b| b.key == to.key).map_or(0, |i| i + 1);
            continue;
        }
        // the nearest again first: it may only have restarted
        next = 0;
        tokio::select! {
            _ = tokio::time::sleep(backoff) => {}
            r = rx.changed() => if r.is_err() { return },
        }
        backoff = (backoff * 2).min(BACKOFF_MOST);
    }
}
