// What a computer is doing now, for its owner's page (docs/design/compute.md,
// Built and not yet): a device dials the box its computer runs on with this
// ALPN, opens a stream and writes `{"node":"name.owner"}`; the box answers
// with the compute service's word (commonty-compute-box now.rs) as one line
// of JSON. Only the owner's own devices are answered: the asker's proven key
// must carry a device of the member whose network the computer is on, by the
// private networks' signed records this box already holds, and the computer
// must be on this box.
//
// The same ask with `save` in it is about the computer's saves (Backups
// there): its owner's device takes a copy of its disks out piece by piece, or
// puts one back. The compute service reads what `save` holds.
use commonty_network::rules::{Kind, Network};
use commonty_network::Router;
use commonty_transport::{Conn, Kind as PeerKind, NodeKey};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const ALPN: &[u8] = b"commonty/compute-now/1";
/// an ask at most
const ASK_MAX: u64 = 1024;
/// the same from a device that has a computer here: a piece of a disk put back
const SAVE_ASK_MAX: u64 = 8 << 20;
/// the compute service's answer at most
#[cfg(unix)]
const ANSWER_MAX: u64 = 64 << 10;
/// a piece of a disk
#[cfg(unix)]
const SAVE_ANSWER_MAX: u64 = 8 << 20;
const TIME: Duration = Duration::from_secs(15);
/// a save's ask waits for an order under way
const SAVE_TIME: Duration = Duration::from_secs(200);
/// asks at once on one connection
const PER_CONN: usize = 2;

/// Whether `peer` may hear of `node`: a hosted node this box carries on a
/// member's network, and `peer` the key of one of that member's devices there
pub fn may_ask(nets: &[Network], me: &NodeKey, peer: &NodeKey, node: &str) -> bool {
    nets.iter().filter(|n| n.kind == Kind::Member).any(|n| {
        n.nodes.iter().any(|c| c.hosted && c.carrier == *me && c.key() == node)
            && n.nodes.iter().any(|d| !d.hosted && d.carrier == *peer && d.carrier != *me)
    })
}

/// Whether `peer` has any computer on this box to ask about
pub fn has_one(nets: &[Network], me: &NodeKey, peer: &NodeKey) -> bool {
    nets.iter().flat_map(|n| &n.nodes).any(|c| c.hosted && c.carrier == *me && may_ask(nets, me, peer, &c.key()))
}

pub struct ComputeNow {
    pub socket: PathBuf,
    pub router: Arc<Router>,
}

impl ComputeNow {
    pub async fn answer(self: Arc<Self>, conn: Conn) {
        if conn.peer().kind != PeerKind::Device {
            conn.close("devices only");
            return;
        }
        let peer = conn.key();
        let at_once = Arc::new(tokio::sync::Semaphore::new(PER_CONN));
        while let Ok(s) = conn.accept().await {
            let Ok(permit) = at_once.clone().try_acquire_owned() else { continue };
            let me = self.clone();
            tokio::spawn(async move {
                me.one(s, peer).await;
                drop(permit);
            });
        }
    }

    async fn one(&self, mut s: commonty_transport::Stream, peer: NodeKey) {
        let mut ask = Vec::new();
        let max = if has_one(&self.router.networks(), &self.router.key(), &peer) { SAVE_ASK_MAX } else { ASK_MAX };
        if !matches!(tokio::time::timeout(SAVE_TIME, (&mut s.recv).take(max).read_to_end(&mut ask)).await, Ok(Ok(_))) {
            return;
        }
        let answer = match self.check(&ask, &peer) {
            Ok((line, save)) => tokio::time::timeout(if save { SAVE_TIME } else { TIME }, self.ask_service(&line, save))
                .await
                .unwrap_or_else(|_| Err("the computers service took too long".into()))
                .unwrap_or_else(|e| serde_json::json!({ "error": e }).to_string()),
            Err(e) => serde_json::json!({ "error": e }).to_string(),
        };
        let _ = tokio::time::timeout(SAVE_TIME, async {
            s.send.write_all(answer.trim_end().as_bytes()).await?;
            s.send.write_all(b"\n").await?;
            s.send.shutdown().await
        })
        .await;
    }

    // the ask, checked, as the line the compute service takes, and whether
    // it is about a save
    fn check(&self, ask: &[u8], peer: &NodeKey) -> Result<(String, bool), String> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Ask {
            node: String,
            // which of that name: a namesake may be in Trash
            #[serde(default)]
            id: Option<String>,
            #[serde(default)]
            save: Option<serde_json::Value>,
        }
        let a: Ask = serde_json::from_slice(ask).map_err(|_| "not an ask".to_string())?;
        if !may_ask(&self.router.networks(), &self.router.key(), peer, &a.node) {
            return Err("no computer of yours on this box".into());
        }
        Ok(match a.save {
            Some(s) => (serde_json::json!({ "node": a.node, "id": a.id, "save": s }).to_string(), true),
            None => (serde_json::json!({ "node": a.node }).to_string(), false),
        })
    }

    #[cfg(not(unix))]
    async fn ask_service(&self, _line: &str, _save: bool) -> Result<String, String> {
        Err("no computers here".into())
    }

    #[cfg(unix)]
    async fn ask_service(&self, line: &str, save: bool) -> Result<String, String> {
        use tokio::io::AsyncBufReadExt;
        let mut c = tokio::net::UnixStream::connect(&self.socket).await.map_err(|_| "the computers service is not answering".to_string())?;
        c.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
        c.write_all(b"\n").await.map_err(|e| e.to_string())?;
        let mut out = String::new();
        tokio::io::BufReader::new(c.take(if save { SAVE_ANSWER_MAX } else { ANSWER_MAX })).read_line(&mut out).await.map_err(|e| e.to_string())?;
        let v: serde_json::Value = serde_json::from_str(&out).map_err(|_| "the computers service said something else".to_string())?;
        match v.get("ok") {
            Some(ok) => Ok(ok.to_string()),
            None => Err(v["error"].as_str().unwrap_or("no answer").chars().take(200).collect()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_network::addr::NetId;
    use commonty_network::rules::{Node, Role};

    fn node(name: &str, owner: &str, carrier: u8, hosted: bool) -> Node {
        Node { name: name.into(), owner: owner.into(), carrier: NodeKey([carrier; 32]), role: Role::Full, hosted, v6: "fd00::1".parse().unwrap(), v4: None }
    }

    #[test]
    fn only_the_owners_devices_hear_of_a_computer_here() {
        let me = NodeKey([1; 32]);
        let alice = Network {
            id: NetId([7; 32]),
            kind: Kind::Member,
            label: "alice".into(),
            nodes: vec![node("dev", "alice", 1, true), node("laptop", "alice", 2, false), node("far", "alice", 9, true)],
        };
        let bob = Network { id: NetId([8; 32]), kind: Kind::Member, label: "bob".into(), nodes: vec![node("phone", "bob", 3, false)] };
        let game = Network {
            id: NetId([9; 32]),
            kind: Kind::Game,
            label: "alice".into(),
            nodes: vec![node("mc", "alice", 1, true), node("friend", "carol", 4, false)],
        };
        let nets = [alice, bob, game];
        assert!(may_ask(&nets, &me, &NodeKey([2; 32]), "dev.alice"));
        assert!(!may_ask(&nets, &me, &NodeKey([3; 32]), "dev.alice"), "another member's device");
        assert!(!may_ask(&nets, &me, &NodeKey([4; 32]), "mc.alice"), "a player on a game server's network");
        assert!(!may_ask(&nets, &me, &NodeKey([2; 32]), "far.alice"), "a computer on another box");
        assert!(!may_ask(&nets, &me, &NodeKey([2; 32]), "laptop.alice"), "a device, not a computer");
        assert!(!may_ask(&nets, &me, &me, "dev.alice"), "the box itself");
        assert!(!may_ask(&nets, &me, &NodeKey([2; 32]), "nothing.alice"));
        assert!(has_one(&nets, &me, &NodeKey([2; 32])));
        assert!(!has_one(&nets, &me, &NodeKey([3; 32])) && !has_one(&nets, &me, &NodeKey([4; 32])), "no long asks from anyone else");
    }
}
