//! Internet through home on this computer (docs/design/network-way-out.md),
//! carried by the networks' service, so that it goes on while Commonty is
//! locked or closed. Whether it is on is whether the interface is there: that
//! alone holds everything else shut, and it goes only by the person's word or
//! when they sign out of the computer.
use crate::own::Own;
use commonty_network::out::closed;
use commonty_network::out::device::{carry, Is};
use commonty_storage::kept;
use commonty_transport::{NodeAddr, NodeKey, Transport};
use serde::{Deserialize, Serialize};
use std::io;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

/// through which box
#[derive(Serialize, Deserialize)]
struct Chosen {
    #[serde(rename = "box")]
    by: String,
}

fn file(own: &Own) -> io::Result<PathBuf> {
    own.file("way-out.json")
}

fn me() -> u32 {
    // SAFETY: asks for this process's user, no pointers
    unsafe { libc::geteuid() }
}

/// Whether this person has it on
pub fn on() -> bool {
    closed::made(me())
}

/// Through which box, as the service was last told
pub fn chosen(own: &Own) -> Option<NodeKey> {
    let c: Chosen = serde_json::from_slice(&kept::read(&file(own).ok()?).ok()??).ok()?;
    NodeKey::from_hex(&c.by)
}

fn choose(own: &Own, by: &NodeKey) -> Result<(), String> {
    let b = serde_json::to_vec(&Chosen { by: by.hex() }).map_err(|e| e.to_string())?;
    kept::write(&file(own).map_err(|e| e.to_string())?, &b).map_err(|e| format!("this device could not keep it: {e}"))
}

/// Ended by whoever may open the interface, once nobody carries it
pub fn end() -> Result<(), String> {
    if !on() {
        return Ok(());
    }
    // the one that carried it lets go of it at its own end
    let mut r = closed::open(me());
    for _ in 0..20 {
        if r.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        r = closed::open(me());
    }
    gone(r.map_err(|e| e.to_string())?)
}

fn gone(fd: OwnedFd) -> Result<(), String> {
    closed::open_again(fd).map_err(|e| e.to_string())?;
    // closed with the descriptor, and the system takes a moment
    for _ in 0..50 {
        if !on() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("the interface did not go".into())
}

struct Carried {
    by: NodeKey,
    at: watch::Sender<NodeAddr>,
    is: watch::Receiver<Is>,
    task: tokio::task::JoinHandle<()>,
    last: OwnedFd,
}

/// The service's part
pub(crate) struct WayOut {
    own: Own,
    transport: Arc<dyn Transport>,
    rt: tokio::runtime::Handle,
    now: Mutex<Option<Carried>>,
}

impl WayOut {
    pub fn new(own: Own, transport: Arc<dyn Transport>, rt: tokio::runtime::Handle) -> WayOut {
        WayOut { own, transport, rt, now: Mutex::default() }
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Option<Carried>> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Through `at` from now on. The interface is there, or nothing begins
    pub fn through(&self, at: NodeAddr) -> Result<(), String> {
        let mut now = self.held();
        if let Some(c) = now.as_ref().filter(|c| c.by == at.key && !c.task.is_finished()) {
            c.at.send_replace(at);
            return Ok(());
        }
        choose(&self.own, &at.key)?;
        let _in = self.rt.enter();
        // the same interface goes on, so that it is never without anybody
        let last = match now.take() {
            Some(c) => {
                c.task.abort();
                c.last
            }
            None => closed::open(me()).map_err(|e| format!("the interface is not there: {e}"))?,
        };
        let fd = last.try_clone().map_err(|e| e.to_string())?;
        let ((to, from), (tell, is)) = (watch::channel(at.clone()), watch::channel(Is::Trying));
        let t = self.transport.clone();
        let task = self.rt.spawn(async move {
            if let Err(e) = carry(t, from, fd, tell).await {
                eprintln!("internet through home: {e}");
            }
        });
        *now = Some(Carried { by: at.key, at: to, is, task, last });
        Ok(())
    }

    /// What was on when the service began goes on
    pub fn again(&self, boxes: &[NodeAddr]) {
        if !on() {
            return;
        }
        let Some(at) = chosen(&self.own).and_then(|k| boxes.iter().find(|b| b.key == k)) else { return };
        if let Err(e) = self.through(at.clone()) {
            eprintln!("internet through home: {e}");
        }
    }

    /// "Use this connection instead"
    pub fn end(&self) -> Result<(), String> {
        let mut now = self.held();
        let Some(c) = now.take() else { return end() };
        c.task.abort();
        // until it has let go: its own descriptor goes with it
        while !c.task.is_finished() {
            std::thread::sleep(Duration::from_millis(10));
        }
        gone(c.last)
    }

    /// How it goes; none while nobody carries it
    pub fn is(&self) -> Option<(NodeKey, Is)> {
        self.held().as_ref().filter(|c| !c.task.is_finished()).map(|c| (c.by, *c.is.borrow()))
    }
}
