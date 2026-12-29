// Devices in the home this box stands in (docs/design/compute.md, Devices at
// home), for the box's owner. A device of theirs dials the box with this
// ALPN, opens a stream and writes one JSON ask, answered with one line: what
// a look at the home found, the list of devices switched on, or a new list
// signed by that device. What is switched on is then a node on the owner's
// private network, answered here and carried to the device through the
// program that alone reaches the home (commonty_network::homelan).
//
// The box knows its owner by the control agent's word, which took it from
// the record the owner's device sealed to the box; the asker by the account
// chains held here. Anybody else is refused, whoever runs things on this box.
use commonty_network::addr::NetId;
use commonty_network::home::{node_name, For};
use commonty_network::homelan;
use commonty_network::kept::{Keeper, Refused};
use commonty_network::rules::Role;
use commonty_network::userspace::{Dial, Local, Stack};
use commonty_network::Router;
use commonty_transport::{Conn, Kind as PeerKind, NodeKey};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::UnixStream;

pub use commonty_network::home::{Ask, ALPN};
const ASK_MAX: u64 = 64 << 10;
const FOUND_MAX: u64 = 1 << 20;
const ASK_TIME: Duration = Duration::from_secs(60);
const PER_CONN: usize = 2;
const PER_MINUTE: u32 = 60;
/// connections into the home at once, all devices together
pub const MOST_OPEN: usize = 64;

pub struct Home {
    /// the home program's socket
    pub socket: PathBuf,
    /// where the control agent says whose this box is (feed.rs, OwnerSpace)
    pub owner: PathBuf,
    pub router: Arc<Router>,
    pub keeper: Arc<Keeper>,
    open: Arc<tokio::sync::Semaphore>,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// None: this box has no owner. Err: whether it has is not known now
pub(crate) fn owner_space(file: &Path) -> std::io::Result<Option<[u8; 32]>> {
    let Some(b) = commonty_storage::kept::read(file)? else { return Ok(None) };
    let v: Value = serde_json::from_slice(&b)?;
    Ok(v["space"].as_str().and_then(crate::wire::unhex32))
}

/// Answers a connection's asks, one JSON a stream, so many at once and a
/// minute
pub(crate) async fn answer_asks<F>(conn: Conn, one: impl Fn(Vec<u8>) -> F + Send + Sync + 'static)
where
    F: std::future::Future<Output = Result<Value, String>> + Send + 'static,
{
    let at_once = Arc::new(tokio::sync::Semaphore::new(PER_CONN));
    let mut minute = (Instant::now(), 0u32);
    let one = Arc::new(one);
    while let Ok(mut s) = conn.accept().await {
        if minute.0.elapsed() >= Duration::from_secs(60) {
            minute = (Instant::now(), 0);
        }
        minute.1 += 1;
        if minute.1 > PER_MINUTE {
            continue;
        }
        let Ok(permit) = at_once.clone().try_acquire_owned() else { continue };
        let one = one.clone();
        tokio::spawn(async move {
            let _ = tokio::time::timeout(ASK_TIME, async {
                let mut ask = Vec::new();
                if (&mut s.recv).take(ASK_MAX).read_to_end(&mut ask).await.is_err() {
                    return;
                }
                let v = match one(ask).await {
                    Ok(v) => json!({ "ok": v }),
                    Err(e) => json!({ "error": e }),
                };
                let _ = s.send.write_all(format!("{v}\n").as_bytes()).await;
                let _ = s.send.shutdown().await;
            })
            .await;
            drop(permit);
        });
    }
}

type Running = HashMap<(NetId, String), (String, Vec<u16>, Arc<Stack>)>;

impl Home {
    pub fn new(socket: PathBuf, owner: PathBuf, router: Arc<Router>, keeper: Arc<Keeper>) -> Arc<Home> {
        Arc::new(Home { socket, owner, router, keeper, open: Arc::new(tokio::sync::Semaphore::new(MOST_OPEN)) })
    }

    /// Whose lists count here now
    fn whose(&self) -> std::io::Result<For> {
        Ok(match owner_space(&self.owner)?.and_then(|s| self.keeper.account_at(&s)) {
            Some(owner) => For::Box { me: self.router.key(), owner },
            None => For::None,
        })
    }

    /// Follows the owner and the list: each device switched on is answered
    /// for, each switched off ends with its connections. Never returns
    pub async fn follow(self: Arc<Self>) {
        let mut running = Running::new();
        loop {
            self.turn(&mut running);
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    fn turn(&self, running: &mut Running) {
        match self.whose() {
            Ok(w) => self.keeper.homes_for(w),
            // as it was until it reads
            Err(e) => eprintln!("home: whose box this is, not read: {e}"),
        }
        let me = self.router.key();
        let lists = self.keeper.home_lists();
        let mut wanted = HashMap::new();
        for n in self.router.networks() {
            for x in n.nodes.iter().filter(|x| x.role == Role::Home && x.carrier == me) {
                if let Some(d) = lists.iter().flat_map(|(_, l, _)| &l.devices).find(|d| node_name(&d.name) == x.name) {
                    wanted.insert((n.id, x.key()), (d.mac.clone(), d.ports.clone()));
                }
            }
        }
        // dropped, a stack ends, and every connection through it
        running.retain(|k, (mac, ports, s)| !s.ended() && wanted.get(k).is_some_and(|(m, p)| m == mac && p == ports));
        for (k, (mac, ports)) in wanted {
            if running.contains_key(&k) {
                continue;
            }
            let Some(port) = self.router.attach(&k.0, &k.1) else { continue };
            if let Some(s) = Stack::serve(self.router.clone(), port, ports.clone(), self.dial(mac.clone())) {
                running.insert(k, (mac, ports, s));
            }
        }
    }

    fn dial(&self, mac: String) -> Dial {
        let (socket, open) = (self.socket.clone(), self.open.clone());
        Arc::new(move |port| {
            let (socket, open, mac) = (socket.clone(), open.clone(), mac.clone());
            Box::pin(async move {
                let permit = open.try_acquire_owned().ok()?;
                let s = homelan::dial(&socket, &mac, port).await.ok()?;
                Some(Box::new(Held { s, _permit: permit }) as Box<dyn Local>)
            })
        })
    }

    pub async fn answer(self: Arc<Self>, conn: Conn) {
        if conn.peer().kind != PeerKind::Device {
            conn.close("devices only");
            return;
        }
        let peer = conn.key();
        answer_asks(conn, move |ask| {
            let me = self.clone();
            async move { me.one(&ask, &peer).await }
        })
        .await
    }

    /// One ask of the device whose proven key is `peer`
    pub async fn one(&self, ask: &[u8], peer: &NodeKey) -> Result<Value, String> {
        let whose = self.whose().map_err(|_| "this box cannot tell its owner now")?;
        let For::Box { owner, .. } = &whose else { return Err("this box does not know its owner yet".into()) };
        // a device its owner's newest chain lists now
        if !self.keeper.lists(owner, &peer.0) {
            return Err("not your box".into());
        }
        let ask: Ask = serde_json::from_slice(ask).map_err(|_| "not an ask".to_string())?;
        self.keeper.homes_for(whose);
        match ask {
            Ask::List => Ok(json!({ "list": self.keeper.home_lists().into_iter().next().map(|(_, _, s)| s), "mark": self.keeper.home_mark(&self.router.key()) })),
            Ask::Set { list } => match self.keeper.take_home(&list, now()) {
                Ok(()) => Ok(json!(true)),
                Err(Refused::Stale) => Err("stale".into()),
                Err(Refused::Early) => Err("this box could not keep it, or its clock is behind".into()),
                Err(_) => Err("not a list for this box".into()),
            },
            Ask::Scan => self.scan().await,
        }
    }

    async fn scan(&self) -> Result<Value, String> {
        let mut s = UnixStream::connect(&self.socket).await.map_err(|_| "this box does not reach its home".to_string())?;
        let ask = serde_json::to_string(&homelan::Ask::Scan).map_err(|e| e.to_string())?;
        s.write_all(format!("{ask}\n").as_bytes()).await.map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        s.take(FOUND_MAX).read_to_end(&mut out).await.map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_slice(&out).map_err(|_| "the look at the home did not finish".to_string())?;
        if let Some(e) = v["error"].as_str() {
            return Err(e.into());
        }
        // read as what it must be, so nothing else passes on
        let found: Vec<homelan::Found> = serde_json::from_value(v["found"].clone()).map_err(|_| "the look at the home did not finish".to_string())?;
        Ok(json!({ "found": found }))
    }
}

// a connection into the home and its place among MOST_OPEN
struct Held {
    s: UnixStream,
    _permit: tokio::sync::OwnedSemaphorePermit,
}

impl AsyncRead for Held {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.s).poll_read(cx, b)
    }
}

impl AsyncWrite for Held {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.s).poll_write(cx, b)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.s).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.s).poll_shutdown(cx)
    }
}

/// The home program (`commonty-storage-box home <socket>`), as its own user;
/// where devices were seen is kept in its state folder. Never returns
pub async fn serve(socket: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::remove_file(socket);
    let l = tokio::net::UnixListener::bind(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o660)).map_err(|e| e.to_string())?;
    let state = std::env::var_os("STATE_DIRECTORY").map(|d| PathBuf::from(d).join("seen.json"));
    homelan::Home::new(state).serve(l).await;
    Ok(())
}
