// Internet through home (docs/design/network-way-out.md): this box as the way
// to the internet of its owner's own devices, once one of them allowed it
// from an unlocked app. The connections end here, with whose they are; their
// packets go on to a program of its own user (program.rs), which opens the
// connections to the internet, holds no key and stands behind a firewall.
pub mod program;

use crate::home::{answer_asks, owner_space};
use commonty_network::kept::Keeper;
use commonty_network::NET_ONLY;
use commonty_network::out::frames::{self, Frame};
use commonty_network::out::{link, Ask, State, MOST_DEVICES, SAY};
use commonty_storage::kept;
use commonty_transport::{Conn, Kind as PeerKind, NodeKey, Path as Way, Peer, Trust};
use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

const LOOK: Duration = Duration::from_secs(1);
const LINE: Duration = Duration::from_millis(100);
/// a connection that begins has this long to become a direct one
const DIRECT: Duration = Duration::from_secs(10);

type Addresses = Arc<dyn Fn() -> Vec<IpAddr> + Send + Sync>;

pub struct WayOut {
    socket: PathBuf,
    // where the control agent says whose this box is
    owner: PathBuf,
    // the owner's word
    file: PathBuf,
    keeper: Arc<Keeper>,
    // where this box is known to be reached, the home's outside address among them
    addresses: Addresses,
    running: Mutex<HashMap<NodeKey, (u64, Conn)>>,
    ids: AtomicU64,
    // the day, and what was carried in it
    today: Mutex<(u64, u64)>,
}

/// Who the box lets in, and the owner's devices while they may use its way
/// out: a locked one's network key is on no other list of a box that carries
/// nothing else of its owner's. Let in for that alone (`only_network`)
pub struct Trusts {
    pub others: Arc<dyn Trust>,
    pub way: Arc<OnceLock<Arc<WayOut>>>,
}

impl Trust for Trusts {
    fn check<'a>(&'a self, key: &'a NodeKey) -> BoxFuture<'a, Option<Peer>> {
        Box::pin(async move {
            if let Some(p) = self.others.check(key).await {
                return Some(p);
            }
            let may = self.way.get().is_some_and(|w| w.may(key));
            may.then(|| Peer { kind: PeerKind::Device, name: hex::encode(&key.0[..8]), owner: NET_ONLY.into() })
        })
    }
}

// what the owner said, beside the control agent's word of who that is
#[derive(serde::Serialize, serde::Deserialize)]
struct Said {
    account: String,
    on: bool,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl WayOut {
    /// `file` is where the owner's word is kept
    pub fn new(socket: PathBuf, owner: PathBuf, file: PathBuf, keeper: Arc<Keeper>, addresses: Addresses) -> Arc<WayOut> {
        Arc::new(WayOut { socket, owner, file, keeper, addresses, running: Default::default(), ids: AtomicU64::new(0), today: Default::default() })
    }

    fn account(&self) -> Option<[u8; 32]> {
        owner_space(&self.owner).ok().flatten().and_then(|s| self.keeper.account_at(&s))
    }

    // off unless the owner's word is there and reads: a box that changed
    // hands, or lost it, carries nobody until it is said again
    fn on(&self, account: &[u8; 32]) -> bool {
        let said = kept::read(&self.file).ok().flatten().and_then(|b| serde_json::from_slice::<Said>(&b).ok());
        said.is_some_and(|s| s.on && s.account == hex::encode(account))
    }

    // the owner's own device by its own key, or by its network key while it
    // is locked
    fn may(&self, key: &NodeKey) -> bool {
        self.account().is_some_and(|a| self.on(&a) && self.keeper.accounts_on_networks(&key.0, now()).contains(&a))
    }

    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<NodeKey, (u64, Conn)>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn carried(&self, n: usize) -> u64 {
        let mut t = self.today.lock().unwrap_or_else(|e| e.into_inner());
        let day = now() / 86400;
        if t.0 != day {
            *t = (day, 0);
        }
        t.1 += n as u64;
        t.1
    }

    pub async fn answer(self: Arc<Self>, conn: Conn) {
        if conn.peer().kind != PeerKind::Device {
            conn.close("devices only");
            return;
        }
        if conn.alpn() != SAY {
            return self.carry(conn).await;
        }
        let peer = conn.key();
        answer_asks(conn, move |ask| {
            let me = self.clone();
            async move { me.one(&ask, &peer) }
        })
        .await
    }

    /// One ask of the device whose proven key is `peer`: its own, which it
    /// has only while Commonty is unlocked, so that word needs no signature
    pub fn one(&self, ask: &[u8], peer: &NodeKey) -> Result<Value, String> {
        let account = self.account().ok_or("this box does not know its owner yet")?;
        if !self.keeper.lists(&account, &peer.0) {
            return Err("not your box".into());
        }
        if let Ask::Allow { on } = serde_json::from_slice(ask).map_err(|_| "not an ask")? {
            let said = serde_json::to_vec(&Said { account: hex::encode(account), on }).map_err(|e| e.to_string())?;
            kept::write(&self.file, &said).map_err(|_| "this box could not keep it")?;
        }
        let on = self.on(&account);
        if !on {
            self.end_all();
        }
        let s = State { on, devices: self.running().len(), today: self.carried(0) };
        Ok(json!(s))
    }

    fn end_all(&self) {
        for (_, (_, c)) in self.running().drain() {
            c.close("off");
        }
    }

    async fn carry(&self, conn: Conn) {
        let key = conn.key();
        if !self.may(&key) {
            conn.close("not for this device");
            return;
        }
        let id = self.ids.fetch_add(1, SeqCst);
        {
            let mut r = self.running();
            if r.len() >= MOST_DEVICES && !r.contains_key(&key) {
                drop(r);
                conn.close("full");
                return;
            }
            // the same device again: it lost the one it had
            if let Some((_, old)) = r.insert(key, (id, conn.clone())) {
                old.close("again");
            }
        }
        let why = self.pass(&conn, &key).await;
        conn.close(why);
        let mut r = self.running();
        if r.get(&key).is_some_and(|(i, _)| *i == id) {
            r.remove(&key);
        }
    }

    // until it may no longer, or either side ends
    async fn pass(&self, conn: &Conn, key: &NodeKey) -> &'static str {
        let Ok(s) = UnixStream::connect(&self.socket).await else { return "no way out here" };
        let (mut read, mut write) = s.into_split();
        let mut home = (self.addresses)();
        if frames::write(&mut write, &Frame::Home(home.clone())).await.is_err() {
            return "no way out here";
        }
        let (from_device, mut packets) = mpsc::channel(link::QUEUE);
        let (to_device, out) = mpsc::channel(link::QUEUE);
        let linked = link::carry(conn.clone(), out, from_device);
        let up = async {
            let mut line = tokio::time::interval(LINE);
            let mut moved = tokio::time::interval(LOOK);
            loop {
                let f = tokio::select! {
                    p = packets.recv() => match p {
                        Some(p) => {
                            self.carried(p.len());
                            Frame::Packet(p)
                        }
                        None => return,
                    },
                    _ = line.tick() => match conn.line() {
                        Some(l) => Frame::Line(l),
                        None => continue,
                    },
                    _ = moved.tick() => {
                        let now = (self.addresses)();
                        if now == home {
                            continue;
                        }
                        home = now;
                        Frame::Home(home.clone())
                    }
                };
                if frames::write(&mut write, &f).await.is_err() {
                    return;
                }
            }
        };
        let down = async {
            while let Ok(Frame::Packet(p)) = frames::read(&mut read).await {
                self.carried(p.len());
                if to_device.send(p).await.is_err() {
                    return;
                }
            }
        };
        let began = tokio::time::Instant::now();
        let look = async {
            loop {
                tokio::time::sleep(LOOK).await;
                if !self.may(key) {
                    return "off";
                }
                // others' homes carry nobody's internet
                if matches!(conn.path(), Way::Relayed(_)) && began.elapsed() > DIRECT {
                    return "only through a relay";
                }
            }
        };
        tokio::select! {
            why = look => why,
            _ = linked => "over",
            _ = up => "over",
            _ = down => "over",
        }
    }
}
