// A game server for the app (docs/design/games.md, Running a server): a
// device dials the box its server runs on with this ALPN, opens a stream and
// writes one ask, `{"node":"name.owner","req":<runner request>}` or
// `{"node":"name.owner","box":<verb>}` (commonty-compute-box games.rs); the
// box answers with the compute service's word as one line of JSON. Only a
// device on that server's own network is answered, by the private networks'
// signed records this box holds, and only with what its place there allows
// (commonty-accounts-guests access): the owner and managers everything, players
// and guests its status, its players and its mods. The server's credentials
// go to its owner only. Two asks are the box's own to answer: `{"servers":{..}}`,
// which servers a guest's device reaches (my_servers.rs), and
// `{"guests":<record>}`, the signed record of a server's guests as the device
// that took one off holds it: the box takes it and says which it has now, so
// the page says "removed" by the word of the box that lets guests in.
//
// And the network's wake: a packet for an asleep game server's node, which
// has no port here, asks the compute service's wake.sock to start it.
use commonty_accounts_guests::access::{may, Action, Place};
use commonty_network::kept::Keeper;
use commonty_network::rules::Kind;
use commonty_network::Router;
use commonty_transport::{Conn, Kind as PeerKind, NodeKey};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const ALPN: &[u8] = b"commonty/game/1";
/// an ask at most: a backup's piece, in base64
const ASK_MAX: u64 = 8 << 20;
/// the compute service's answer at most
#[cfg(unix)]
const ANSWER_MAX: u64 = 9 << 20;
/// asks at once on one connection
const PER_CONN: usize = 2;
/// asks a connection may make in a minute
const PER_MINUTE: u32 = 300;
/// one ask's time: a stop is the game's minute, then its world copied
const ASK_TIME: Duration = Duration::from_secs(200);

/// What an ask needs of the asker's place, or None for one never passed on
pub fn needs(ask: &Value) -> Option<Action> {
    if let Some(req) = ask.get("req") {
        return Some(match req["do"].as_str()? {
            // what a guest sees: whether it is up, who plays, which mods
            "status" | "players" | "mods" => Action::Join,
            "console" | "command" => Action::Console,
            "kick" | "ban" | "say" | "whitelist" => Action::KickBan,
            "start" | "stop" => Action::StartStop,
            "auto-stop" => Action::Settings,
            "save" | "saves" | "restore" | "backups" | "backup-read" | "backup-write" | "rollback" => Action::Worlds,
            // the world of a server on its way to another box
            "move-in" => Action::Delete,
            "mod-install" | "mod-write" | "mod-sums" | "mod-switch" | "mod-remove" | "mod-order" | "mod-id" => Action::Mods,
            _ => return None,
        });
    }
    Some(match ask.get("box")?["do"].as_str()? {
        "configure" | "settings" => Action::Settings,
        "backups" | "backup-get" | "backup-put" => Action::Worlds,
        // how hard its VM works
        "now" => Action::Console,
        // its VM is its owner's
        "rebuild" => Action::Delete,
        _ => return None,
    })
}

/// The answer as this place may see it: a server's credentials to its
/// owner only
pub fn shown(place: Place, ask: &Value, mut answer: Value) -> Value {
    let settings = matches!(ask.get("box").and_then(|b| b["do"].as_str()), Some("configure" | "settings"));
    if settings && !may(place, Action::Secrets) {
        if let Some(o) = answer.as_object_mut() {
            o.remove("secrets");
        }
    }
    answer
}

/// The asker's place at the game server this box carries as `node`, if
/// the router's records have the asker's device on that server's network
pub fn place_of(keeper: &Keeper, router: &Router, peer: &NodeKey, node: &str, now: u64) -> Place {
    let me = router.key();
    let on = router.networks().iter().filter(|n| n.kind == Kind::Game).any(|n| {
        n.nodes.iter().any(|s| s.hosted && s.carrier == me && s.key() == node) && n.nodes.iter().any(|d| !d.hosted && d.carrier == *peer && d.carrier != me)
    });
    if !on {
        return Place::Nobody;
    }
    commonty_network::records::game_place(&keeper.facts(now), &me, node, peer)
}

pub struct Game {
    pub socket: PathBuf,
    pub router: Arc<Router>,
    pub keeper: Arc<Keeper>,
    /// what tells a guest's device its servers
    pub mine: Option<Arc<crate::my_servers::MyServers>>,
}

impl Game {
    pub async fn answer(self: Arc<Self>, conn: Conn) {
        if conn.peer().kind != PeerKind::Device {
            conn.close("devices only");
            return;
        }
        let peer = conn.key();
        let at_once = Arc::new(tokio::sync::Semaphore::new(PER_CONN));
        let mut minute = (Instant::now(), 0u32);
        while let Ok(s) = conn.accept().await {
            if minute.0.elapsed() >= Duration::from_secs(60) {
                minute = (Instant::now(), 0);
            }
            minute.1 += 1;
            if minute.1 > PER_MINUTE {
                continue;
            }
            let Ok(permit) = at_once.clone().try_acquire_owned() else { continue };
            let me = self.clone();
            tokio::spawn(async move {
                let _ = tokio::time::timeout(ASK_TIME, me.one(s, peer)).await;
                drop(permit);
            });
        }
    }

    async fn one(&self, mut s: commonty_transport::Stream, peer: NodeKey) {
        let mut ask = Vec::new();
        if (&mut s.recv).take(ASK_MAX + 1).read_to_end(&mut ask).await.is_err() {
            return;
        }
        let own = match self.servers(&ask, &peer).await {
            None => self.guests(&ask, &peer).await,
            a => a,
        };
        if let Some(answer) = own {
            let _ = s.send.write_all(format!("{answer}\n").as_bytes()).await;
            let _ = s.send.shutdown().await;
            return;
        }
        let answer = match self.check(&ask, &peer) {
            Ok((line, place, v)) => match self.ask_service(&line).await {
                Ok(a) => json!({"ok": shown(place, &v, a)}).to_string(),
                Err(e) => json!({ "error": e }).to_string(),
            },
            Err(e) => json!({ "error": e }).to_string(),
        };
        let _ = s.send.write_all(answer.as_bytes()).await;
        let _ = s.send.write_all(b"\n").await;
        let _ = s.send.shutdown().await;
    }

    // the answer to `{"servers":{..}}`, None for any other ask
    async fn servers(&self, ask: &[u8], peer: &NodeKey) -> Option<Value> {
        let v: Value = serde_json::from_slice(ask).ok()?;
        let shown = v.get("servers")?.clone();
        let (Some(m), key) = (self.mine.clone(), peer.0) else { return Some(json!({ "error": "no game servers here" })) };
        // signatures are checked and records written
        tokio::task::spawn_blocking(move || json!({ "ok": m.list(&key, &shown) })).await.ok()
    }

    // the answer to `{"guests":<record>}`, None for any other ask
    async fn guests(&self, ask: &[u8], peer: &NodeKey) -> Option<Value> {
        let v: Value = serde_json::from_slice(ask).ok()?;
        let record = v.get("guests")?.as_str().unwrap_or_default().to_string();
        let (Some(m), here, peer) = (self.mine.clone(), self.router.key(), *peer) else { return Some(json!({ "error": "no game servers here" })) };
        tokio::task::spawn_blocking(move || match m.told(&here, &peer, &record) {
            Ok(version) => json!({ "ok": { "version": version } }),
            Err(e) => json!({ "error": e }),
        })
        .await
        .ok()
    }

    // the ask, checked against the asker's place, as the line the compute
    // service takes
    fn check(&self, ask: &[u8], peer: &NodeKey) -> Result<(String, Place, Value), String> {
        if ask.len() as u64 > ASK_MAX {
            return Err("an ask too long".into());
        }
        let v: Value = serde_json::from_slice(ask).map_err(|_| "not an ask".to_string())?;
        let node = v["node"].as_str().filter(|n| !n.is_empty() && n.len() <= 253).ok_or("not an ask")?;
        let action = needs(&v).ok_or("not something a server is asked")?;
        let place = place_of(&self.keeper, &self.router, peer, node, crate::wire::now());
        if place == Place::Nobody {
            return Err("no game server of yours on this box".into());
        }
        if !may(place, action) {
            return Err("only the server's owner and managers may".into());
        }
        Ok((v.to_string(), place, v))
    }

    #[cfg(not(unix))]
    async fn ask_service(&self, _line: &str) -> Result<Value, String> {
        Err("no game servers here".into())
    }

    #[cfg(unix)]
    async fn ask_service(&self, line: &str) -> Result<Value, String> {
        use tokio::io::AsyncBufReadExt;
        let mut c = tokio::net::UnixStream::connect(&self.socket).await.map_err(|_| "the game servers service is not answering".to_string())?;
        c.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
        c.write_all(b"\n").await.map_err(|e| e.to_string())?;
        let mut out = String::new();
        tokio::io::BufReader::new(c.take(ANSWER_MAX)).read_line(&mut out).await.map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&out).map_err(|_| "the game servers service said something else".to_string())?;
        match v.get("ok") {
            Some(ok) => Ok(ok.clone()),
            None => Err(v["error"].as_str().unwrap_or("no answer").chars().take(300).collect()),
        }
    }
}

/// Whether `node` is a game server this box carries
pub fn is_game_server(router: &Router, node: &str) -> bool {
    let me = router.key();
    router.networks().iter().any(|n| n.kind == Kind::Game && n.nodes.iter().any(|s| s.hosted && s.carrier == me && s.key() == node))
}

/// The router's wake (commonty_network::Wake): a packet for a game server
/// this box carries with no port here asks `socket` (the compute service's
/// wake.sock) to start it; on its own thread, never on the packet's path
#[cfg(unix)]
pub fn wake_hook(router: std::sync::Weak<Router>, socket: PathBuf) -> commonty_network::Wake {
    Arc::new(move |node: &str| {
        let Some(r) = router.upgrade() else { return };
        if !is_game_server(&r, node) {
            return;
        }
        let (socket, line) = (socket.clone(), json!({ "node": node }).to_string());
        std::thread::spawn(move || {
            use std::io::{BufRead, Read, Write};
            let asked = std::os::unix::net::UnixStream::connect(&socket).and_then(|mut c| {
                c.set_read_timeout(Some(Duration::from_secs(10)))?;
                writeln!(c, "{line}")?;
                let mut out = String::new();
                std::io::BufReader::new(c.take(4096)).read_line(&mut out)?;
                Ok(out)
            });
            match asked {
                Ok(a) if a.contains("\"ok\"") => {}
                Ok(a) => eprintln!("network: a wake of {line} not taken: {}", a.trim()),
                Err(e) => eprintln!("network: {}: {e}", socket.display()),
            }
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_accounts_guests::access::Place::*;

    fn ask(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn only_its_owner_has_a_server_rebuilt() {
        let action = needs(&ask(r#"{"node":"craft.alice","box":{"do":"rebuild"}}"#)).unwrap();
        assert!(may(Owner, action) && ![Manager, Player, Guest].iter().any(|p| may(*p, action)));
    }

    #[test]
    fn players_and_guests_see_and_managers_run() {
        let open = [r#"{"node":"craft.alice","req":{"do":"status"}}"#, r#"{"node":"craft.alice","req":{"do":"players"}}"#, r#"{"node":"craft.alice","req":{"do":"mods"}}"#];
        let managed = [
            r#"{"node":"craft.alice","req":{"do":"console","after":0}}"#,
            r#"{"node":"craft.alice","req":{"do":"command","line":"op me"}}"#,
            r#"{"node":"craft.alice","req":{"do":"stop"}}"#,
            r#"{"node":"craft.alice","req":{"do":"kick","name":"x"}}"#,
            r#"{"node":"craft.alice","req":{"do":"mod-install","name":"a.jar","bytes_b64":""}}"#,
            r#"{"node":"craft.alice","req":{"do":"mod-write","name":"a.jar","offset":0,"bytes_b64":"","end":true}}"#,
            r#"{"node":"craft.alice","req":{"do":"mod-order","names":["a"]}}"#,
            r#"{"node":"craft.alice","req":{"do":"mod-sums"}}"#,
            r#"{"node":"craft.alice","req":{"do":"mod-id","mod":"123"}}"#,
            r#"{"node":"craft.alice","req":{"do":"rollback","save":3}}"#,
            r#"{"node":"craft.alice","req":{"do":"backup-read","save":3,"offset":0}}"#,
            r#"{"node":"craft.alice","box":{"do":"settings"}}"#,
            r#"{"node":"craft.alice","box":{"do":"now"}}"#,
            r#"{"node":"craft.alice","box":{"do":"configure","settings":{}}}"#,
            r#"{"node":"craft.alice","box":{"do":"backup-get","save":3,"offset":0}}"#,
        ];
        for a in open {
            let n = needs(&ask(a)).unwrap();
            assert!(may(Guest, n) && may(Player, n) && !may(Nobody, n), "{a}");
        }
        for a in managed {
            let n = needs(&ask(a)).unwrap();
            assert!(!may(Guest, n) && !may(Player, n) && may(Manager, n) && may(Owner, n), "{a}");
        }
        let moved = needs(&ask(r#"{"node":"craft.alice","req":{"do":"move-in","save":3}}"#)).unwrap();
        assert!(!may(Manager, moved) && may(Owner, moved));
        for a in [r#"{"node":"x","req":{"do":"spec","spec":{}}}"#, r#"{"node":"x","req":{"do":"rm"}}"#, r#"{"node":"x","box":{"do":"wake"}}"#, r#"{"node":"x"}"#] {
            assert!(needs(&ask(a)).is_none(), "{a}");
        }
    }

    #[test]
    fn credentials_to_the_owner_only() {
        let settings = ask(r#"{"node":"craft.alice","box":{"do":"settings"}}"#);
        let answer = json!({"settings": {"MOTD": "hi"}, "secrets": [{"label": "RCON password", "value": "s3cret"}]});
        assert!(shown(Manager, &settings, answer.clone()).get("secrets").is_none());
        assert_eq!(shown(Owner, &settings, answer.clone())["secrets"][0]["value"], "s3cret");
        assert_eq!(shown(Manager, &settings, answer.clone())["settings"]["MOTD"], "hi");
        let status = ask(r#"{"node":"craft.alice","req":{"do":"status"}}"#);
        assert_eq!(shown(Guest, &status, json!({"status": "running"})), json!({"status": "running"}));
    }
}
