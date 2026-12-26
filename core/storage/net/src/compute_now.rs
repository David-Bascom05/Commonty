// What a computer is doing now, for its owner's page (docs/design/compute.md,
// Built and not yet): a device dials the box its computer runs on with this
// ALPN, opens a stream and writes `{"node":"name.owner"}`; the box answers
// with the compute service's word (commonty-compute-box now.rs) as one line
// of JSON. Only the owner's own devices are answered: the asker's proven key
// must carry a device of the member whose network the computer is on, by the
// private networks' signed records this box already holds, and the computer
// must be on this box. An ask with `key` changes which SSH keys the computer
// lets in (commonty-compute-box keys.rs, which checks the key); nothing else
// is changed by one.
use commonty_network::addr::NetId;
use commonty_network::rules::{Kind, Network, Role};
use commonty_network::Router;
use commonty_transport::{Conn, Kind as PeerKind, NodeKey};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const ALPN: &[u8] = b"commonty/compute-now/1";
/// an ask at most
const ASK_MAX: u64 = 1536;
/// the compute service's answer at most
#[cfg(unix)]
const ANSWER_MAX: u64 = 64 << 10;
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

/// The member's network on which `peer` may change which keys `node` lets
/// in: by the record `peer` is there as the member's own device in full,
/// never one that another member brought. Its id goes with the change, and
/// the box checks whose computer it is by it
pub fn may_change(nets: &[Network], me: &NodeKey, peer: &NodeKey, node: &str) -> Option<NetId> {
    nets.iter().filter(|n| n.kind == Kind::Member).find(|n| {
        n.nodes.iter().any(|c| c.hosted && c.carrier == *me && c.key() == node && c.owner == n.label)
            && n.nodes.iter().any(|d| !d.hosted && d.carrier == *peer && d.carrier != *me && d.owner == n.label && d.role == Role::Full)
    }).map(|n| n.id)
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
                let _ = tokio::time::timeout(Duration::from_secs(15), me.one(s, peer)).await;
                drop(permit);
            });
        }
    }

    async fn one(&self, mut s: commonty_transport::Stream, peer: NodeKey) {
        let mut ask = Vec::new();
        if (&mut s.recv).take(ASK_MAX).read_to_end(&mut ask).await.is_err() {
            return;
        }
        let answer = match self.check(&ask, &peer) {
            Ok(line) => self.ask_service(&line).await.unwrap_or_else(|e| serde_json::json!({ "error": e }).to_string()),
            Err(e) => serde_json::json!({ "error": e }).to_string(),
        };
        let _ = s.send.write_all(answer.trim_end().as_bytes()).await;
        let _ = s.send.write_all(b"\n").await;
        let _ = s.send.shutdown().await;
    }

    // the ask, checked, as the line the compute service takes
    fn check(&self, ask: &[u8], peer: &NodeKey) -> Result<String, String> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Ask {
            node: String,
            #[serde(default)]
            key: Option<serde_json::Map<String, serde_json::Value>>,
        }
        let a: Ask = serde_json::from_slice(ask).map_err(|_| "not an ask".to_string())?;
        if !may_ask(&self.router.networks(), &self.router.key(), peer, &a.node) {
            return Err("no computer of yours on this box".into());
        }
        // a box before keys could be changed reads no `key`, so none is sent
        // unless one was asked
        let mut line = serde_json::json!({ "node": a.node });
        if let Some(key) = a.key {
            let on = may_change(&self.router.networks(), &self.router.key(), peer, &a.node)
                .ok_or("only its owner's own devices change who it lets in")?;
            line["key"] = key.into();
            line["network"] = hex::encode(on.0).into();
        }
        Ok(line.to_string())
    }

    #[cfg(not(unix))]
    async fn ask_service(&self, _line: &str) -> Result<String, String> {
        Err("no computers here".into())
    }

    #[cfg(unix)]
    async fn ask_service(&self, line: &str) -> Result<String, String> {
        use tokio::io::AsyncBufReadExt;
        let mut c = tokio::net::UnixStream::connect(&self.socket).await.map_err(|_| "the computers service is not answering".to_string())?;
        c.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
        c.write_all(b"\n").await.map_err(|e| e.to_string())?;
        let mut out = String::new();
        tokio::io::BufReader::new(c.take(ANSWER_MAX)).read_line(&mut out).await.map_err(|e| e.to_string())?;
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
        // a key is changed on the network of the member whose device asks
        assert_eq!(may_change(&nets, &me, &NodeKey([2; 32]), "dev.alice"), Some(NetId([7; 32])));
        for (peer, node) in [(3, "dev.alice"), (4, "mc.alice"), (2, "far.alice"), (2, "laptop.alice"), (1, "dev.alice")] {
            assert_eq!(may_change(&nets, &me, &NodeKey([peer; 32]), node), None, "{peer} {node}");
        }
    }
}
